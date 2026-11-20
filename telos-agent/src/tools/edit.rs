//! `edit` — content-hash-anchored single substitution.
//!
//! The anchor is the whole-file [`content_hash`] the caller last read, and it is
//! REQUIRED: a call without a well-formed anchor is a typed denial at the
//! validate stage, exactly like `patch` (W02 fix pass, finding 1). If the file
//! changed since the read (a concurrent write, a stale model view), the anchor
//! no longer matches and the edit is rejected **before any matching is
//! attempted** — the tolerance below can never turn a drifted file into a fuzzy
//! apply (`docs/ROADMAP.md` W02: content-hash edit anchors with stale-anchor
//! rejection).
//!
//! Inside a file that passes the anchor check, `old_string` is located on a
//! ladder. First rung to yield exactly one span wins:
//!
//! 1. **exact** — the byte sequence occurs once.
//! 2. **whitespace-normalised** — a window of consecutive lines whose
//!    whitespace is collapsed to single spaces (ends dropped) equals
//!    `old_string` collapsed the same way. Indentation, line-ending style and
//!    runs of spaces are the only tolerated differences.
//! 3. **word-run** — a single-line `old_string` (two or more whitespace-
//!    separated words) whose words occur consecutively inside one line, so
//!    spacing inside the line is tolerated too.
//!
//! A rung that finds two or more spans does not pick one: the ladder falls
//! through, and if no rung is unique the call is a typed refusal naming the
//! span count and asking for more context. There is no similarity, case-folding
//! or Levenshtein fallback — a difference that is not whitespace is a refusal.
//! The `new_string` is written verbatim (apart from the line terminator, which
//! follows the matched span), so the caller owns the replacement's indentation.
//!
//! Applying an edit whose old and new text are identical is a recorded no-op,
//! not a rewrite.
//!
//! The W01 scripted vocabulary has no anchor field on `CodeAction::Edit`;
//! `host::action_to_call` synthesizes one from the current file content so the
//! scripted path and the acceptance archive carry real anchors.

use std::ops::Range;
use std::path::Path;

use agent_loop::action::ActionResult;

use super::hash::{self, content_hash};
use super::path_jail;

/// Validated `edit` arguments.
#[derive(Debug)]
pub struct EditRequest {
    pub path: String,
    /// Whole-file content hash the caller last read. Required.
    pub anchor: String,
    pub old_string: String,
    pub new_string: String,
}

impl EditRequest {
    pub fn parse(args: &serde_json::Value) -> Result<Self, String> {
        let path = string_field(args, "path")?;
        let anchor = match args.get("anchor").and_then(|v| v.as_str()) {
            Some(anchor) if hash::is_anchor(anchor) => anchor.to_string(),
            Some(bad) => {
                return Err(format!(
                    "invalid anchor for edit: {bad:?} is not a lowercase sha256 hex digest"
                ))
            }
            None => {
                return Err(
                    "invalid arguments for edit: missing string field \"anchor\"".to_string(),
                )
            }
        };
        let old_string = string_field(args, "old_string")?;
        let new_string = opt_str(args, "new_string").unwrap_or_default();
        Ok(Self {
            path,
            anchor,
            old_string,
            new_string,
        })
    }
}

/// How a span was found. Only `Exact` needs no note in the tool output.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum MatchKind {
    Exact,
    Whitespace,
}

/// One unique span of `old_string` in the file.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Found {
    span: Range<usize>,
    kind: MatchKind,
}

pub(crate) fn run(req: &EditRequest, work_dir: &Path) -> ActionResult {
    let path = match path_jail::resolve_within(work_dir, &req.path) {
        Ok(path) => path,
        Err(reason) => return failed(reason),
    };
    let bytes = match std::fs::read(&path) {
        Ok(bytes) => bytes,
        Err(e) => return failed(format!("edit failed: could not read {}: {e}", req.path)),
    };
    let current = match String::from_utf8(bytes) {
        Ok(text) => text,
        Err(_) => return failed(format!("edit failed: {} is not UTF-8", req.path)),
    };

    // Stale-anchor rejection happens BEFORE any matching, so a drifted file is
    // never fuzzy-applied. The anchor is required, so this always runs.
    if let Err(drift) = verify_anchor(&req.anchor, current.as_bytes()) {
        return failed(format!("stale anchor for {}: {drift}", req.path));
    }

    if req.old_string.is_empty() {
        return failed("edit failed: old string is empty".to_string());
    }
    if req.old_string == req.new_string {
        return ok(format!("edited {} (no change)", req.path));
    }
    if collapse(&req.old_string).is_empty() {
        return failed(
            "edit failed: old string is only whitespace, so it cannot be located".to_string(),
        );
    }
    let found = match locate(&current, &req.old_string) {
        Ok(Some(found)) => found,
        Ok(None) => {
            return failed(
                "edit failed: old string matched 0 times (expected exactly 1)".to_string(),
            )
        }
        Err(count) => {
            return failed(format!(
                "edit failed: old string matched {count} times (expected exactly 1); the exact, \
                 whitespace-normalised and word-run rungs were all tried, so include more \
                 surrounding context to make it unique"
            ))
        }
    };

    let span = with_quoted_terminator(&current, found.span.clone(), found.kind, &req.old_string);
    let replacement = to_line_ending_of(&current[span.clone()], &req.new_string);
    let mut replaced = String::with_capacity(current.len() + replacement.len());
    replaced.push_str(&current[..span.start]);
    replaced.push_str(&replacement);
    replaced.push_str(&current[span.end..]);
    let note = match found.kind {
        MatchKind::Exact => "",
        MatchKind::Whitespace => " (whitespace-normalised match)",
    };
    match std::fs::write(&path, &replaced) {
        Ok(()) => ok(format!(
            "edited {}{note} sha256:{}",
            req.path,
            content_hash(replaced.as_bytes())
        )),
        Err(e) => failed(format!("edit failed: could not write {}: {e}", req.path)),
    }
}

/// The anchor check shared with `patch`: `Ok(())` when `anchor` matches `bytes`.
pub(crate) fn verify_anchor(anchor: &str, bytes: &[u8]) -> Result<(), String> {
    let actual = content_hash(bytes);
    if actual == anchor {
        Ok(())
    } else {
        Err(format!("expected {anchor}, file is {actual}"))
    }
}

/// The exact-then-tolerance ladder. `Ok(Some(..))` is the first unique span,
/// `Ok(None)` means no rung matched at all, and `Err(count)` means some rung
/// matched `count` spans and none of them resolved it (`count` is the widest
/// candidate set any rung saw).
///
/// Cost: three passes over the file, no index. `block_spans` compares `L·W`
/// bytes (`L` file lines, `W` old-string lines) and allocates one collapsed
/// string per candidate window — `O(L·W·avg line)` bytes copied; `word_run_spans`
/// compares `L·T·K` bytes (`T` tokens per line, `K` old-string tokens) and
/// allocates `O(L·T)` ranges. Counted in byte comparisons and bytes copied.
fn locate(content: &str, old: &str) -> Result<Option<Found>, usize> {
    let mut widest = 0usize;
    for (kind, spans) in [
        (MatchKind::Exact, exact_spans(content, old)),
        (MatchKind::Whitespace, block_spans(content, old)),
        (MatchKind::Whitespace, word_run_spans(content, old)),
    ] {
        widest = widest.max(spans.len());
        if spans.len() == 1 {
            return Ok(Some(Found {
                span: spans.into_iter().next().expect("one span"),
                kind,
            }));
        }
    }
    if widest == 0 {
        Ok(None)
    } else {
        Err(widest)
    }
}

/// Rung 1 — byte-exact occurrences.
fn exact_spans(content: &str, old: &str) -> Vec<Range<usize>> {
    content
        .match_indices(old)
        .map(|(at, _)| at..at + old.len())
        .collect()
}

/// Rung 2 — line windows of `old`'s own line count whose collapsed text equals
/// `old`'s collapsed text. The span stops at the last line's last byte, so a
/// trailing newline the caller copied never eats the file's own terminator.
fn block_spans(content: &str, old: &str) -> Vec<Range<usize>> {
    let target = collapse(old);
    if target.is_empty() {
        return Vec::new();
    }
    let width = old.trim_end_matches(['\n', '\r']).lines().count().max(1);
    let lines = line_spans(content);
    let mut spans = Vec::new();
    for (first, last) in lines.iter().zip(lines.iter().skip(width - 1)) {
        let span = first.start..last.end;
        if collapse(&content[span.clone()]) == target {
            spans.push(span);
        }
    }
    spans
}

/// Rung 3 — the words of a single-line `old` occurring consecutively in one
/// line. A lone word is not a run: locating a bare identifier anywhere in the
/// file is the ambiguity this rung exists to avoid.
fn word_run_spans(content: &str, old: &str) -> Vec<Range<usize>> {
    let words: Vec<&str> = old.split_whitespace().collect();
    if words.len() < 2 || old.contains('\n') {
        return Vec::new();
    }
    let mut spans = Vec::new();
    for line in line_spans(content) {
        let text = &content[line.clone()];
        let tokens = token_spans(text);
        for run in tokens.windows(words.len()) {
            let (Some(first), Some(last)) = (run.first(), run.last()) else {
                continue;
            };
            if run
                .iter()
                .zip(&words)
                .all(|(token, word)| &text[token.clone()] == *word)
            {
                spans.push(line.start + first.start..line.start + last.end);
            }
        }
    }
    spans
}

/// Byte spans of each line, excluding its `\n` and any `\r` before it. A file
/// ending in a newline has no span for the empty line after it.
fn line_spans(text: &str) -> Vec<Range<usize>> {
    let bytes = text.as_bytes();
    let mut spans = Vec::new();
    let mut start = 0usize;
    for at in 0..bytes.len() {
        if bytes[at] != b'\n' {
            continue;
        }
        let end = if at > start && bytes[at - 1] == b'\r' {
            at - 1
        } else {
            at
        };
        spans.push(start..end);
        start = at + 1;
    }
    if start < bytes.len() {
        spans.push(start..bytes.len());
    }
    spans
}

/// Byte spans of the maximal non-whitespace runs in `text`.
fn token_spans(text: &str) -> Vec<Range<usize>> {
    let mut spans = Vec::new();
    let mut start: Option<usize> = None;
    for (at, ch) in text.char_indices() {
        if ch.is_whitespace() {
            if let Some(begun) = start.take() {
                spans.push(begun..at);
            }
        } else if start.is_none() {
            start = Some(at);
        }
    }
    if let Some(begun) = start {
        spans.push(begun..text.len());
    }
    spans
}

/// Every whitespace run to one space, both ends dropped. Two texts that collapse
/// to the same value differ in whitespace only.
fn collapse(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for word in text.split_whitespace() {
        if !out.is_empty() {
            out.push(' ');
        }
        out.push_str(word);
    }
    out
}

/// Extend a tolerant span over the file's line terminator when the caller's
/// quote ended with one. `block_spans` stops at the last line's last byte, so
/// without this a verbatim replacement of `"block\n"` would leave the file's own
/// terminator behind and double the newline. An exact match already carries its
/// terminator inside the span, and a quote with no trailing newline gets
/// nothing. `O(1)`.
fn with_quoted_terminator(
    content: &str,
    span: Range<usize>,
    kind: MatchKind,
    old: &str,
) -> Range<usize> {
    if kind != MatchKind::Whitespace || !old.ends_with('\n') {
        return span;
    }
    let rest = &content[span.end..];
    let taken = if rest.starts_with("\r\n") {
        2
    } else if rest.starts_with('\n') {
        1
    } else {
        0
    };
    span.start..span.end + taken
}

/// The replacement with the terminator the matched span already uses, so an
/// LF-only `new_string` cannot split a CRLF file's endings. `O(n)` in the
/// replacement's bytes, allocating one string.
fn to_line_ending_of(span: &str, new_string: &str) -> String {
    if !span.contains("\r\n") {
        return new_string.to_string();
    }
    new_string.replace("\r\n", "\n").replace('\n', "\r\n")
}

fn string_field(args: &serde_json::Value, key: &str) -> Result<String, String> {
    args.get(key)
        .and_then(|v| v.as_str())
        .map(str::to_string)
        .ok_or_else(|| format!("invalid arguments: missing string field {key:?}"))
}

fn opt_str(args: &serde_json::Value, key: &str) -> Option<String> {
    args.get(key).and_then(|v| v.as_str()).map(str::to_string)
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

    fn found(content: &str, old: &str) -> Option<(Range<usize>, MatchKind)> {
        locate(content, old)
            .ok()
            .flatten()
            .map(|f| (f.span, f.kind))
    }

    #[test]
    fn exact_rung_wins_and_reports_no_whitespace_note() {
        let (span, kind) = found("alpha\nbravo\n", "alpha").expect("exact match");
        assert_eq!(span, 0..5);
        assert_eq!(kind, MatchKind::Exact);
    }

    #[test]
    fn block_rung_tolerates_indentation_and_line_ending_style() {
        let (span, kind) = found("if x {\n    y();\n}\n", "if x {\ny();\n}\n").expect("block");
        assert_eq!(kind, MatchKind::Whitespace);
        // The span stops before the file's trailing newline.
        assert_eq!(&"if x {\n    y();\n}\n"[span], "if x {\n    y();\n}");
    }

    #[test]
    fn word_run_rung_tolerates_spacing_inside_a_line() {
        let content = "let total  =  1;\n";
        let (span, kind) = found(content, "total = 1;").expect("word run");
        assert_eq!(kind, MatchKind::Whitespace);
        // The run stops at the last matched token: the `let` prefix is kept.
        assert_eq!(&content[span], "total  =  1;");
    }

    #[test]
    fn a_single_word_is_not_a_word_run() {
        assert!(word_run_spans("a();\nb();\n", "a();").is_empty());
    }

    #[test]
    fn ambiguity_is_refused_not_resolved_by_picking_one() {
        let content = "  alpha\n  bravo\n\n  alpha\n  bravo\n";
        assert_eq!(locate(content, "alpha\nbravo\n"), Err(2));
        assert_eq!(locate("a();\na();\n", "a();"), Err(2));
    }

    #[test]
    fn a_tolerance_rung_can_resolve_an_ambiguous_exact_match() {
        // `a();` occurs twice exactly — once inside `b(); a();` and once as a
        // whole line. Only the whole line collapses to `a();`, so rung 2 picks
        // that span and rung 3 would have refused.
        let content = "b(); a();\na();\n";
        let (span, kind) = found(content, "a();").expect("resolved");
        assert_eq!(kind, MatchKind::Whitespace);
        assert_eq!(&content[span], "a();");
    }

    #[test]
    fn nothing_found_and_nothing_to_find_are_distinct() {
        assert_eq!(locate("alpha\n", "zzz"), Ok(None));
        assert!(block_spans("alpha\n", "   ").is_empty());
    }

    #[test]
    fn crlf_spans_exclude_the_carriage_return() {
        let content = "alpha\r\nbravo\r\n";
        let (span, _) = found(content, "alpha\nbravo\n").expect("crlf block");
        let matched = &content[span];
        assert_eq!(matched, "alpha\r\nbravo");
        assert_eq!(to_line_ending_of(matched, "one\ntwo"), "one\r\ntwo");
        assert_eq!(to_line_ending_of(matched, "one\r\ntwo"), "one\r\ntwo");
    }

    #[test]
    fn an_lf_span_keeps_an_lf_replacement() {
        assert_eq!(to_line_ending_of("alpha\n", "one\ntwo"), "one\ntwo");
    }

    #[test]
    fn a_quoted_terminator_is_taken_with_a_tolerant_span_only() {
        let content = "if x {\n    y();\n}\n";
        let quoted = with_quoted_terminator(content, 0..17, MatchKind::Whitespace, "}\n");
        assert_eq!(quoted, 0..18);
        // An exact span already holds its terminator, so nothing is added.
        let exact = with_quoted_terminator(content, 0..17, MatchKind::Exact, "}\n");
        assert_eq!(exact, 0..17);
        // A quote with no trailing newline takes nothing.
        let unquoted = with_quoted_terminator(content, 0..16, MatchKind::Whitespace, "}");
        assert_eq!(unquoted, 0..16);
        // A span not followed by a terminator takes nothing.
        let interior = with_quoted_terminator(content, 7..15, MatchKind::Whitespace, ";\n");
        assert_eq!(interior, 7..16);
    }
}
