//! `grep` — regex search across the work dir.
//!
//! Implemented natively (rather than as a vendored `CodeAction`) so an invalid
//! pattern is a typed denial at the *validate* stage, never a silent literal
//! search. Output is `path:line: text`, one hit per line, capped at [`MAX_HITS`].
//!
//! **Every result carries its search state.** A walk that cannot open a
//! directory, cannot read a file, meets a file that is not UTF-8, or stops at
//! [`MAX_HITS`] did not search everything under the root, so an empty hit list
//! from it is unsearched, not empty: the absence is not proven. Each result
//! therefore opens with a `[grep] state=…` line, and an incomplete one itemises
//! the paths that were not searched. Only `state=complete` licenses the reading
//! "there is nothing there". This is the rule `lsp::run` already follows when no
//! server answers: a notice, never an empty set.

use std::path::{Path, PathBuf};

use agent_loop::action::ActionResult;
use regex::Regex;

use super::path_jail;

const MAX_HITS: usize = 300;

/// Unsearched paths named under the state line. Past this the paths are counted
/// but not named, so a wholly unreadable tree cannot grow the result without
/// bound.
const MAX_NAMED_SKIPS: usize = 50;

/// Unsearched paths the report holds. Past this a path is counted only, so the
/// report is bounded the same way the result is.
const MAX_RECORDED_SKIPS: usize = 200;

/// Validated grep arguments. The compiled [`Regex`] is built once at validation.
#[derive(Debug)]
pub struct GrepRequest {
    pub pattern: String,
    pub include: Option<String>,
    pub root: String,
    pub regex: Regex,
}

impl GrepRequest {
    pub fn parse(args: &serde_json::Value) -> Result<Self, String> {
        let pattern = args
            .get("pattern")
            .and_then(|v| v.as_str())
            .ok_or_else(|| {
                "invalid arguments for grep: missing string field \"pattern\"".to_string()
            })?
            .to_string();
        let regex = Regex::new(&pattern).map_err(|e| format!("invalid pattern for grep: {e}"))?;
        Ok(Self {
            pattern,
            include: args
                .get("include")
                .and_then(|v| v.as_str())
                .map(str::to_string),
            root: args
                .get("root")
                .and_then(|v| v.as_str())
                .unwrap_or(".")
                .to_string(),
            regex,
        })
    }
}

/// Why the walk did not search a path.
#[derive(Debug, Clone, PartialEq, Eq)]
enum SkipReason {
    /// The directory or file would not open: permissions, an I/O error, a path
    /// removed mid-walk, a root that does not exist.
    Unreadable(String),
    /// Readable, but not UTF-8 — a line-oriented pattern cannot be applied to it.
    NotUtf8,
}

impl SkipReason {
    fn describe(&self) -> String {
        match self {
            SkipReason::Unreadable(e) => format!("unreadable: {e}"),
            SkipReason::NotUtf8 => "not utf-8: a line pattern cannot be applied".to_string(),
        }
    }
}

/// One path under the root the walk did not search.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Skipped {
    path: PathBuf,
    reason: SkipReason,
}

/// What the walk managed to inspect — the availability state the result carries.
/// This is the typed distinction between "searched everything, found nothing"
/// and "could not search, so nothing is known".
#[derive(Debug, Default, Clone, PartialEq, Eq)]
struct WalkReport {
    /// Files whose bytes were searched, line by line.
    searched: usize,
    /// The walk stopped at [`MAX_HITS`] instead of reaching the end of the root.
    capped: bool,
    /// Unsearched paths, named, up to [`MAX_RECORDED_SKIPS`].
    skipped: Vec<Skipped>,
    /// Unsearched paths past [`MAX_RECORDED_SKIPS`]: counted, not named.
    skipped_unnamed: usize,
}

impl WalkReport {
    /// True only when the walk reached the end of the root and searched every
    /// path under it. False means an empty hit list is not evidence of absence.
    fn absence_proven(&self) -> bool {
        self.unsearched() == 0 && !self.capped
    }

    /// Every path under the root that was not searched, named or not.
    fn unsearched(&self) -> usize {
        self.skipped.len() + self.skipped_unnamed
    }

    fn skip(&mut self, path: &Path, reason: SkipReason) {
        if self.skipped.len() < MAX_RECORDED_SKIPS {
            self.skipped.push(Skipped {
                path: path.to_path_buf(),
                reason,
            });
        } else {
            self.skipped_unnamed += 1;
        }
    }
}

/// Whether the walk keeps descending. `Stop` is also what the hit cap returns;
/// `WalkReport::capped` is what tells the two apart.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Flow {
    Continue,
    Stop,
}

pub(crate) fn run(req: &GrepRequest, work_dir: &Path) -> ActionResult {
    let root = match path_jail::resolve_within(work_dir, &req.root) {
        Ok(path) => path,
        Err(reason) => return failed(reason),
    };
    let mut hits: Vec<String> = Vec::new();
    let mut report = WalkReport::default();
    walk(&root, &mut report, &mut |path, report| {
        if let Some(include) = &req.include {
            let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("");
            if ext != include.trim_start_matches("*.") {
                return Flow::Continue;
            }
        }
        let bytes = match std::fs::read(path) {
            Ok(bytes) => bytes,
            // A file that will not open is unsearched, not empty: record it so
            // the state line says absence is unproven.
            Err(e) => {
                report.skip(path, SkipReason::Unreadable(e.to_string()));
                return Flow::Continue;
            }
        };
        let content = match std::str::from_utf8(&bytes) {
            Ok(content) => content,
            Err(_) => {
                report.skip(path, SkipReason::NotUtf8);
                return Flow::Continue;
            }
        };
        report.searched += 1;
        for (idx, line) in content.lines().enumerate() {
            if req.regex.is_match(line) {
                hits.push(format!("{}:{}: {}", path.display(), idx + 1, line.trim()));
                if hits.len() >= MAX_HITS {
                    report.capped = true;
                    return Flow::Stop;
                }
            }
        }
        Flow::Continue
    });
    ok(render(&hits, &report))
}

fn walk(
    path: &Path,
    report: &mut WalkReport,
    visit: &mut impl FnMut(&Path, &mut WalkReport) -> Flow,
) -> Flow {
    let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
    if matches!(name, ".git" | "target" | ".scratch" | ".intent") {
        return Flow::Continue;
    }
    if path.is_file() {
        return visit(path, report);
    }
    let entries = match std::fs::read_dir(path) {
        Ok(entries) => entries,
        // A directory that will not open hides whatever is under it. Skipping it
        // silently is the defect this report exists for.
        Err(e) => {
            report.skip(path, SkipReason::Unreadable(e.to_string()));
            return Flow::Continue;
        }
    };
    for entry in entries {
        match entry {
            // A per-entry failure (a path removed mid-walk, an I/O error on the
            // directory stream) loses exactly one candidate; name it.
            Ok(entry) => {
                if walk(&entry.path(), report, visit) == Flow::Stop {
                    return Flow::Stop;
                }
            }
            Err(e) => report.skip(path, SkipReason::Unreadable(e.to_string())),
        }
    }
    Flow::Continue
}

/// Render the result: the state line first, then every unsearched path, then the
/// hits. The state line leads so a reader who sees nothing else still cannot
/// read the result as a proven absence.
fn render(hits: &[String], report: &WalkReport) -> String {
    let state = if report.absence_proven() {
        "complete"
    } else {
        "incomplete"
    };
    let mut out = format!(
        "[grep] state={state} searched_files={} hits={} skipped_paths={} capped={} · {}\n",
        report.searched,
        hits.len(),
        report.unsearched(),
        report.capped,
        verdict(report)
    );
    for skip in report.skipped.iter().take(MAX_NAMED_SKIPS) {
        out.push_str(&format!(
            "  skipped {} · {}\n",
            skip.path.display(),
            skip.reason.describe()
        ));
    }
    let unnamed = report.unsearched().saturating_sub(MAX_NAMED_SKIPS);
    if unnamed > 0 {
        out.push_str(&format!(
            "  … {unnamed} further unsearched paths not listed\n"
        ));
    }
    if report.capped {
        out.push_str(&format!(
            "  stopped at the {MAX_HITS}-hit cap; the rest of the root was not searched\n"
        ));
    }
    for hit in hits {
        out.push_str(hit);
        out.push('\n');
    }
    out.pop();
    out
}

/// The sentence that tells a reader whether an empty hit list is evidence. Every
/// other field of the state line is a count; this is the reading.
fn verdict(report: &WalkReport) -> String {
    if report.absence_proven() {
        return "absence is proven: every file under the root was searched".to_string();
    }
    if report.unsearched() > 0 {
        return "absence is NOT proven: the paths named below were not searched, not empty"
            .to_string();
    }
    "absence is NOT proven: the walk stopped before the end of the root".to_string()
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

#[cfg(test)]
mod tests {
    use super::*;

    fn call(pattern: &str, root: &str) -> serde_json::Value {
        serde_json::json!({"pattern": pattern, "root": root})
    }

    fn workdir(label: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("intent-grep-{label}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("mkdir");
        dir
    }

    #[test]
    fn invalid_pattern_is_a_typed_error() {
        let err = GrepRequest::parse(&call("(unclosed", ".")).expect_err("must fail");
        assert!(err.contains("invalid pattern"), "{err}");
    }

    #[test]
    fn regex_matches_lines_with_line_numbers() {
        let dir = workdir("hits");
        std::fs::write(dir.join("a.txt"), "ok one\nnope\nok two\n").unwrap();
        let req = GrepRequest::parse(&serde_json::json!({"pattern": "^ok", "root": "."})).unwrap();
        let result = run(&req, &dir);
        assert!(result.ok, "{:?}", result.error);
        let lines: Vec<&str> = result.data.lines().collect();
        // line 0 is the state line; the two hits follow it.
        assert_eq!(lines.len(), 3, "{}", result.data);
        assert!(lines[0].contains("state=complete"), "{}", lines[0]);
        assert!(lines[1].ends_with("1: ok one"), "{}", lines[1]);
        assert!(lines[2].ends_with("3: ok two"), "{}", lines[2]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn no_match_is_a_proven_absence_not_an_empty_string() {
        let dir = workdir("none");
        std::fs::write(dir.join("a.txt"), "hello\n").unwrap();
        let req = GrepRequest::parse(&serde_json::json!({"pattern": "zzz"})).unwrap();
        let result = run(&req, &dir);
        assert!(result.ok);
        assert!(result.data.contains("state=complete"), "{}", result.data);
        assert!(result.data.contains("hits=0"), "{}", result.data);
        assert!(result.data.contains("absence is proven"), "{}", result.data);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The falsifiable control: a lookup that did not run must never read as a
    /// proven absence. Each case below is a path the walk cannot search; the
    /// result must name it and deny the absence.
    #[test]
    fn an_unsearched_path_is_labelled_and_absence_is_unproven() {
        // A non-UTF-8 file under the root: readable, but no line pattern applies.
        let dir = workdir("unsearched");
        std::fs::write(dir.join("a.txt"), "hello\n").unwrap();
        std::fs::write(dir.join("blob.bin"), [0xff, 0xfe, 0x00, 0x41]).unwrap();
        let req = GrepRequest::parse(&serde_json::json!({"pattern": "zzz"})).unwrap();
        let result = run(&req, &dir);
        assert!(result.ok, "{:?}", result.error);
        assert!(
            result.data.contains("state=incomplete"),
            "a non-utf-8 file was not searched, so the result MUST NOT read as complete: {}",
            result.data
        );
        assert!(
            result.data.contains("absence is NOT proven"),
            "{}",
            result.data
        );
        assert!(
            result.data.contains("blob.bin") && result.data.contains("not utf-8"),
            "the unsearched path MUST be named: {}",
            result.data
        );

        // A root inside the jail that does not exist: the whole lookup did not
        // run. (`resolve_within` admits it — the deepest existing ancestor is the
        // work dir — so the walk is what has to report it.)
        let req = GrepRequest::parse(&call("zzz", "no-such-subdir")).unwrap();
        let result = run(&req, &dir);
        assert!(result.ok, "{:?}", result.error);
        assert!(result.data.contains("state=incomplete"), "{}", result.data);
        assert!(
            result.data.contains("searched_files=0"),
            "nothing was searched: {}",
            result.data
        );
        assert!(
            result.data.contains("no-such-subdir") && result.data.contains("unreadable"),
            "the unsearched root MUST be named: {}",
            result.data
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The negative control for the control above: a fully searchable tree still
    /// reaches `state=complete`, and a skipped path alongside real hits keeps the
    /// hits rather than discarding them.
    #[test]
    fn a_searchable_tree_stays_complete_and_partial_results_keep_their_hits() {
        let dir = workdir("partial");
        std::fs::write(dir.join("a.txt"), "needle one\n").unwrap();
        std::fs::write(dir.join("blob.bin"), [0xff, 0xfe, 0x00]).unwrap();
        let req = GrepRequest::parse(&serde_json::json!({"pattern": "needle"})).unwrap();
        let result = run(&req, &dir);
        assert!(result.ok, "{:?}", result.error);
        assert!(result.data.contains("state=incomplete"), "{}", result.data);
        assert!(result.data.contains("hits=1"), "{}", result.data);
        assert!(result.data.contains("needle one"), "{}", result.data);

        // The same tree with the binary filtered out by `include` is complete.
        let req = GrepRequest::parse(&serde_json::json!({"pattern": "needle", "include": "*.txt"}))
            .unwrap();
        let result = run(&req, &dir);
        assert!(result.data.contains("state=complete"), "{}", result.data);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The report is bounded like the result: past [`MAX_NAMED_SKIPS`] a
    /// path is counted, not named, and the count is the true number of
    /// unsearched paths.
    #[test]
    fn a_wide_skip_list_is_counted_not_named_without_bound() {
        let dir = workdir("wide");
        let count = MAX_NAMED_SKIPS + 7;
        for i in 0..count {
            std::fs::write(dir.join(format!("blob{i}.bin")), [0xff, 0xfe, 0x00]).unwrap();
        }
        let req = GrepRequest::parse(&serde_json::json!({"pattern": "zzz"})).unwrap();
        let result = run(&req, &dir);
        assert!(result.ok, "{:?}", result.error);
        assert!(
            result.data.contains(&format!("skipped_paths={count}")),
            "the true count must survive the cut: {}",
            result.data
        );
        let named = result
            .data
            .lines()
            .filter(|l| l.trim_start().starts_with("skipped "))
            .count();
        assert_eq!(named, MAX_NAMED_SKIPS, "{}", result.data);
        assert!(
            result.data.contains(&format!(
                "{} further unsearched paths not listed",
                count - MAX_NAMED_SKIPS
            )),
            "{}",
            result.data
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The hit cap stops the walk, so an empty tail of the root is unsearched.
    #[test]
    fn the_hit_cap_marks_the_result_incomplete() {
        let dir = workdir("cap");
        let body: String = (0..MAX_HITS + 5).map(|i| format!("cap {i}\n")).collect();
        std::fs::write(dir.join("a.txt"), body).unwrap();
        let req = GrepRequest::parse(&serde_json::json!({"pattern": "cap"})).unwrap();
        let result = run(&req, &dir);
        assert!(result.ok, "{:?}", result.error);
        assert!(result.data.contains("capped=true"), "{}", result.data);
        assert!(result.data.contains("state=incomplete"), "{}", result.data);
        assert!(result.data.contains("hit cap"), "{}", result.data);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
