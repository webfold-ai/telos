//! `read` — read files under the work dir and expose their content hash.
//!
//! Native so the output can carry the [`content_hash`] anchor an `edit`/`patch`
//! call needs (`design/documents-design.md` §6.1). The header is
//! `==> <path> <== sha256:<hash>`; non-UTF-8 files are reported as binary with
//! the same hash rather than failing the whole read.
//!
//! The body is line-numbered `<line>: <content>` and windowed by `offset`
//! (0-based, default 0) and `limit` (default [`DEFAULT_LIMIT_LINES`]). An
//! `offset` at or past the last line is **not** an error and **not** a fallback
//! to the whole file: the header and a past-EOF marker are emitted with no body
//! line. The rendered body of one file is capped at [`READ_OUTPUT_CAP_BYTES`];
//! a body that reaches the cap stops before the line that would cross it and is
//! closed with a marker naming the `offset` that continues it.

use std::path::Path;

use agent_loop::action::ActionResult;

use super::hash::content_hash;
use super::path_jail;

/// Default `limit`: how many lines a read emits when the caller names none.
/// Pinned so the default is testable from outside the crate.
pub const DEFAULT_LIMIT_LINES: usize = 2000;

/// Hard ceiling on the rendered body of **one** file, in bytes of the emitted
/// text — the `<line>: ` prefixes and the content, in UTF-8 bytes, excluding the
/// header and the range marker. The cut lands *between* lines, so a line longer
/// than the cap is not partially emitted; it is the line that is withheld.
/// Pinned so the boundary is testable from outside the crate.
pub const READ_OUTPUT_CAP_BYTES: usize = 50 * 1024;

/// Validated `read` arguments.
#[derive(Debug)]
pub struct ReadRequest {
    pub paths: Vec<String>,
    /// First line to emit, 0-based. Lines before it are skipped.
    pub offset: usize,
    /// Maximum body lines to emit; `None` means [`DEFAULT_LIMIT_LINES`].
    pub limit: Option<usize>,
}

impl ReadRequest {
    pub fn parse(args: &serde_json::Value) -> Result<Self, String> {
        Ok(Self {
            paths: parse_paths(args)?,
            offset: line_field(args, "offset")?.unwrap_or(0),
            limit: line_field(args, "limit")?,
        })
    }
}

fn parse_paths(args: &serde_json::Value) -> Result<Vec<String>, String> {
    match args.get("paths").and_then(|v| v.as_array()) {
        Some(list) => {
            let mut paths = Vec::with_capacity(list.len());
            for item in list {
                let p = item.as_str().ok_or_else(|| {
                    "invalid arguments for read: paths must be strings".to_string()
                })?;
                paths.push(p.to_string());
            }
            if paths.is_empty() {
                return Err("invalid arguments for read: paths is empty".into());
            }
            Ok(paths)
        }
        None => {
            let path = args
                .get("path")
                .and_then(|v| v.as_str())
                .ok_or_else(|| "invalid arguments: missing string field \"path\"".to_string())?;
            Ok(vec![path.to_string()])
        }
    }
}

/// One window field. An absent field and an explicit `null` are both "not
/// given". A present field must be a non-negative JSON integer that fits
/// `usize`; a negative, fractional, string or oversized value is a typed
/// refusal, never a silently clamped default.
fn line_field(args: &serde_json::Value, key: &str) -> Result<Option<usize>, String> {
    let Some(value) = args.get(key) else {
        return Ok(None);
    };
    if value.is_null() {
        return Ok(None);
    }
    let raw = value.as_u64().ok_or_else(|| {
        format!("invalid arguments for read: {key} must be a non-negative integer")
    })?;
    usize::try_from(raw)
        .map(Some)
        .map_err(|_| format!("invalid arguments for read: {key} exceeds the addressable range"))
}

/// Lines in `text`, counting a trailing newline as a terminator rather than a
/// line of its own — the count `str::lines` iterates. O(n) in bytes: one pass
/// over the text, constant extra space.
fn count_lines(text: &str) -> usize {
    if text.is_empty() {
        return 0;
    }
    text.bytes().filter(|b| *b == b'\n').count() + usize::from(!text.ends_with('\n'))
}

/// Read every requested file. O(sum of the files' bytes): one `fs::read` and
/// one UTF-8 check per path, in the order given.
pub(crate) fn run(req: &ReadRequest, work_dir: &Path) -> ActionResult {
    let mut out = String::new();
    for requested in &req.paths {
        let path = match path_jail::resolve_within(work_dir, requested) {
            Ok(path) => path,
            Err(reason) => return failed(reason),
        };
        let bytes = match std::fs::read(&path) {
            Ok(bytes) => bytes,
            Err(e) => return failed(format!("read failed for {requested}: {e}")),
        };
        let hash = content_hash(&bytes);
        match std::str::from_utf8(&bytes) {
            Ok(text) => render(&mut out, requested, &hash, text, req),
            Err(_) => {
                out.push_str(&format!(
                    "==> {requested} <== (binary file · {} bytes · sha256:{hash})\n",
                    bytes.len()
                ));
            }
        }
    }
    ok(out)
}

/// Append one file's header and its selected window to `out`.
///
/// O(window ∩ remaining lines) in body bytes: `str::lines` is scanned once from
/// `offset` and each selected line is formatted into a body that stops growing
/// at [`READ_OUTPUT_CAP_BYTES`]. The loop closes on the first of three
/// conditions — the window's end, the cap, or end of text — so it is linear in
/// the lines it renders and terminates on every input.
fn render(out: &mut String, requested: &str, hash: &str, text: &str, req: &ReadRequest) {
    let total = count_lines(text);
    let limit = req.limit.unwrap_or(DEFAULT_LIMIT_LINES);
    let start = req.offset;

    out.push_str(&format!("==> {requested} <== sha256:{hash}\n"));

    if start >= total {
        out.push_str(&format!(
            "[read] offset {start} is past EOF ({total} lines); no lines emitted\n"
        ));
        return;
    }
    if limit == 0 {
        out.push_str(&format!(
            "[read] limit 0; no lines emitted (file has {total} lines)\n"
        ));
        return;
    }

    let stop = start.saturating_add(limit).min(total);
    out.push_str(&format!(
        "[read] lines {}-{} of {total} (offset {start}, limit {limit})\n",
        start + 1,
        stop
    ));

    let mut body = String::new();
    let mut emitted = 0usize;
    let mut capped = false;
    for (index, line) in text.lines().enumerate().skip(start) {
        if index >= stop {
            break;
        }
        let entry = format!("{}: {line}\n", index + 1);
        if body.len() + entry.len() > READ_OUTPUT_CAP_BYTES {
            capped = true;
            break;
        }
        body.push_str(&entry);
        emitted += 1;
    }
    out.push_str(&body);

    // `last` is the 1-based number of the final emitted line, so it is also the
    // 0-based index the continuation window starts at. `stop < total` says the
    // window stopped short of the last line; the cap says the window stopped
    // short of its own end.
    let last = start + emitted;
    if capped && emitted == 0 {
        // A line longer than the whole cap fits no window at all. Naming an
        // offset here would send the caller back to the line it just refused,
        // so say which line was withheld instead.
        out.push_str(&format!(
            "[read] line {start_line} exceeds the {READ_OUTPUT_CAP_BYTES}-byte body cap and \
             was withheld; this read cannot return it\n",
            start_line = start + 1
        ));
    } else if capped {
        out.push_str(&format!(
            "[read] truncated at the {READ_OUTPUT_CAP_BYTES}-byte body cap; \
             continue with offset={last}\n"
        ));
    } else if stop < total {
        out.push_str(&format!(
            "[read] more lines follow; continue with offset={last}\n"
        ));
    }
}

fn ok(data: String) -> ActionResult {
    ActionResult {
        ok: true,
        data,
        error: None,
    }
}

fn failed(error: String) -> ActionResult {
    ActionResult {
        ok: false,
        data: String::new(),
        error: Some(error),
    }
}
