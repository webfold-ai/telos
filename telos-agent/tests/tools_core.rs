//! W02-T1 — core file tools, exercised through the one dispatch seam.
//!
//! Every test crosses `seam::dispatch` → `host::run_tool_once`, so a negative
//! fixture proves the *pipeline* rejects it, not merely a helper. The control
//! `ctrl-w02-tool-negative` deletes a negative handler and requires one of these
//! tests to redden.
//!
//! The seam helpers are in `tests/common/mod.rs`, shared with
//! `tests/tools_webfetch.rs`, which carries the `webfetch` (C8) cases.

use std::path::{Path, PathBuf};

use common::{dispatch, host, reason, workdir, Dir};

mod common;

fn fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../domains/tiny/fixtures/tools")
}

#[test]
fn read_missing_file_is_a_typed_denial() {
    let dir = workdir("read-missing");
    let mut host = host(&dir.0);
    let result = dispatch(
        &mut host,
        "read",
        serde_json::json!({"paths": ["nope.txt"]}),
    );
    assert!(!result.ok);
    let error = reason(&result);
    assert!(error.contains("read failed"), "{error}");
}

#[test]
fn read_non_utf8_is_reported_as_binary_never_a_panic() {
    let dir = workdir("read-binary");
    std::fs::copy(fixtures().join("non-utf8.bin"), dir.0.join("blob.bin")).expect("copy fixture");
    let mut host = host(&dir.0);
    let result = dispatch(
        &mut host,
        "read",
        serde_json::json!({"paths": ["blob.bin"]}),
    );
    assert!(result.ok, "{:?}", result.error);
    assert!(result.output.contains("binary file"), "{}", result.output);
}

// ── INTENT-P0-T1: line-numbered, windowed, capped `read` ─────────────────

/// Numbered body lines present in `output`, i.e. the `NN: ` prefix rows the
/// model is meant to see. Header and marker rows do not carry the prefix.
fn numbered_body(output: &str) -> Vec<&str> {
    output
        .lines()
        .filter(|l| {
            let Some(digits) = l.split_once(": ").map(|(n, _)| n) else {
                return false;
            };
            !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit())
        })
        .collect()
}

/// The `read` tool's own output. A window large enough to reach the 2000-line
/// default or the body cap is also past the host's 16 KB inline threshold, so
/// the assertion has to look at the stored bytes, not the event preview.
fn read_body(dir: &Dir, output: &str) -> String {
    if !output.contains("output spilled") {
        return output.to_string();
    }
    let pointer = spill_pointer(output);
    std::fs::read_to_string(dir.0.join(pointer)).expect("stored spill file")
}

#[test]
fn read_numbers_every_body_line_and_keeps_the_hash_anchor() {
    let dir = workdir("read-numbered");
    std::fs::write(dir.0.join("a.txt"), "alpha\nbravo\ncharlie\n").expect("seed");
    let mut host = host(&dir.0);
    let result = dispatch(&mut host, "read", serde_json::json!({"paths": ["a.txt"]}));
    assert!(result.ok, "{:?}", result.error);
    assert_eq!(
        numbered_body(&result.output),
        vec!["1: alpha", "2: bravo", "3: charlie"]
    );
    assert!(
        result.output.contains(&format!(
            "sha256:{}",
            telos_agent::tools::hash::content_hash(b"alpha\nbravo\ncharlie\n")
        )),
        "the edit anchor must survive line numbering: {}",
        result.output
    );
    assert!(
        result.output.contains("[read] lines 1-3 of 3"),
        "{}",
        result.output
    );
}

#[test]
fn read_offset_and_limit_select_a_line_window() {
    let dir = workdir("read-window");
    std::fs::write(dir.0.join("a.txt"), "l0\nl1\nl2\nl3\nl4\n").expect("seed");
    let mut host = host(&dir.0);
    let result = dispatch(
        &mut host,
        "read",
        serde_json::json!({"paths": ["a.txt"], "offset": 2, "limit": 2}),
    );
    assert!(result.ok, "{:?}", result.error);
    // The window is 0-based: lines 3 and 4 of the file, numbered as the model
    // sees them.
    assert_eq!(numbered_body(&result.output), vec!["3: l2", "4: l3"]);
    assert!(
        result.output.contains("[read] lines 3-4 of 5"),
        "{}",
        result.output
    );
    assert!(
        result.output.contains("continue with offset=4"),
        "an unfinished window must name its continuation: {}",
        result.output
    );
    // The continuation offset really resumes where the window stopped.
    let next = dispatch(
        &mut host,
        "read",
        serde_json::json!({"paths": ["a.txt"], "offset": 4}),
    );
    assert!(next.ok, "{:?}", next.error);
    assert_eq!(numbered_body(&next.output), vec!["5: l4"]);
}

/// CONTROL 1 — `offset` at or past the last line is empty, never the file.
#[test]
fn read_offset_past_eof_returns_empty_not_the_file() {
    let dir = workdir("read-past-eof");
    std::fs::write(dir.0.join("a.txt"), "alpha\nbravo\ncharlie\n").expect("seed");
    let mut host = host(&dir.0);
    let result = dispatch(
        &mut host,
        "read",
        serde_json::json!({"paths": ["a.txt"], "offset": 99}),
    );
    assert!(
        result.ok,
        "a past-EOF offset is empty, not a refusal: {:?}",
        result.error
    );
    assert_eq!(
        numbered_body(&result.output),
        Vec::<&str>::new(),
        "no body line may be emitted: {}",
        result.output
    );
    for line in ["alpha", "bravo", "charlie"] {
        assert!(
            !result.output.contains(line),
            "the file must not come back through an out-of-range offset: {}",
            result.output
        );
    }
    assert!(
        result.output.contains("past EOF"),
        "the empty window must say why: {}",
        result.output
    );
    // One past the last line is already empty; `offset` is 0-based.
    let at_last = dispatch(
        &mut host,
        "read",
        serde_json::json!({"paths": ["a.txt"], "offset": 3}),
    );
    assert!(at_last.ok, "{:?}", at_last.error);
    assert_eq!(numbered_body(&at_last.output), Vec::<&str>::new());
}

/// CONTROL 2 — an invalid range is a typed refusal, not a clamped default.
#[test]
fn read_an_invalid_range_is_a_typed_refusal() {
    let dir = workdir("read-bad-range");
    std::fs::write(dir.0.join("a.txt"), "alpha\nbravo\n").expect("seed");
    let mut host = host(&dir.0);
    for (label, args) in [
        (
            "negative offset",
            serde_json::json!({"paths": ["a.txt"], "offset": -1}),
        ),
        (
            "negative limit",
            serde_json::json!({"paths": ["a.txt"], "limit": -3}),
        ),
        (
            "fractional offset",
            serde_json::json!({"paths": ["a.txt"], "offset": 1.5}),
        ),
        (
            "string limit",
            serde_json::json!({"paths": ["a.txt"], "limit": "2"}),
        ),
        (
            "boolean offset",
            serde_json::json!({"paths": ["a.txt"], "offset": true}),
        ),
    ] {
        let result = dispatch(&mut host, "read", args);
        assert!(
            !result.ok,
            "{label} MUST be refused, got {:?}",
            result.output
        );
        let error = reason(&result);
        assert!(
            error.contains("must be a non-negative integer"),
            "{label}: {error}"
        );
    }
    // A zero limit is a legal empty window, not a refusal, and not the file.
    let zero = dispatch(
        &mut host,
        "read",
        serde_json::json!({"paths": ["a.txt"], "limit": 0}),
    );
    assert!(zero.ok, "{:?}", zero.error);
    assert!(
        numbered_body(&zero.output).is_empty(),
        "a zero limit is an empty window, not the file: {}",
        zero.output
    );
}

#[test]
fn read_defaults_to_the_documented_line_limit() {
    let dir = workdir("read-default-limit");
    let total = telos_agent::tools::read::DEFAULT_LIMIT_LINES + 500;
    let text = (0..total).map(|i| format!("line{i}\n")).collect::<String>();
    std::fs::write(dir.0.join("a.txt"), &text).expect("seed");
    let mut host = host(&dir.0);
    let result = dispatch(&mut host, "read", serde_json::json!({"paths": ["a.txt"]}));
    assert!(result.ok, "{:?}", result.error);
    let full = read_body(&dir, &result.output);
    let body = numbered_body(&full);
    assert_eq!(
        body.len(),
        telos_agent::tools::read::DEFAULT_LIMIT_LINES,
        "the default limit must bound the emitted window"
    );
    assert_eq!(body[0], "1: line0");
    assert!(
        full.contains(&format!(
            "continue with offset={}",
            telos_agent::tools::read::DEFAULT_LIMIT_LINES
        )),
        "{}",
        &full[..full.len().min(400)]
    );
}

#[test]
fn read_body_is_capped_and_names_the_continuation_offset() {
    let dir = workdir("read-cap");
    let cap = telos_agent::tools::read::READ_OUTPUT_CAP_BYTES;
    // Lines long enough that the window limit alone would not bound the body.
    let chunk = "z".repeat(1024);
    let text = (0..200)
        .map(|i| format!("{i}{chunk}\n"))
        .collect::<String>();
    assert!(text.len() > cap * 4, "fixture must exceed the cap");
    std::fs::write(dir.0.join("a.txt"), &text).expect("seed");
    let mut host = host(&dir.0);
    let result = dispatch(&mut host, "read", serde_json::json!({"paths": ["a.txt"]}));
    assert!(result.ok, "{:?}", result.error);
    let full = read_body(&dir, &result.output);
    assert!(
        full.contains(&format!("{cap}-byte body cap")),
        "the cap must be named: {}",
        &full[..full.len().min(400)]
    );
    let body = numbered_body(&full);
    let emitted = body.len();
    assert!(emitted > 0 && emitted < 200, "capped at {emitted} lines");
    let rendered: usize = body.iter().map(|l| l.len() + 1).sum();
    assert!(
        rendered <= cap,
        "rendered body {rendered} exceeds the {cap} cap"
    );
    // The named offset resumes exactly at the first withheld line.
    let next = dispatch(
        &mut host,
        "read",
        serde_json::json!({"paths": ["a.txt"], "offset": emitted, "limit": 1}),
    );
    assert!(next.ok, "{:?}", next.error);
    // `offset: emitted` is the 0-based index of the first withheld line, which
    // is numbered `emitted + 1`.
    assert_eq!(
        numbered_body(&next.output),
        vec![&format!("{}: {emitted}{chunk}", emitted + 1)]
    );
}

/// A line longer than the whole body cap fits no window. The marker must name
/// the withheld line, not an offset that re-reads it forever.
#[test]
fn read_withholds_a_line_longer_than_the_cap_without_a_continuation_loop() {
    let dir = workdir("read-long-line");
    let cap = telos_agent::tools::read::READ_OUTPUT_CAP_BYTES;
    std::fs::write(
        dir.0.join("a.txt"),
        format!("{}\nshort\n", "y".repeat(cap + 10)),
    )
    .expect("seed");
    let mut host = host(&dir.0);
    let result = dispatch(&mut host, "read", serde_json::json!({"paths": ["a.txt"]}));
    assert!(result.ok, "{:?}", result.error);
    let full = read_body(&dir, &result.output);
    assert_eq!(numbered_body(&full), Vec::<&str>::new());
    assert!(
        full.contains("line 1 exceeds the"),
        "the withheld line must be named: {}",
        &full[..full.len().min(300)]
    );
    assert!(
        !full.contains("continue with offset=0"),
        "a non-advancing offset would loop the caller: {}",
        &full[..full.len().min(300)]
    );
    // The next line is reachable by skipping the oversized one.
    let next = dispatch(
        &mut host,
        "read",
        serde_json::json!({"paths": ["a.txt"], "offset": 1}),
    );
    assert!(next.ok, "{:?}", next.error);
    assert_eq!(numbered_body(&next.output), vec!["2: short"]);
}

#[test]
fn glob_no_match_is_an_empty_success() {
    let dir = workdir("glob-none");
    let mut host = host(&dir.0);
    let result = dispatch(
        &mut host,
        "glob",
        serde_json::json!({"pattern": "*.definitely-not-here", "root": "."}),
    );
    assert!(result.ok, "{:?}", result.error);
    assert_eq!(result.output, "");
}

#[test]
fn grep_invalid_pattern_is_a_typed_denial() {
    let dir = workdir("grep-bad");
    let mut host = host(&dir.0);
    let result = dispatch(
        &mut host,
        "grep",
        serde_json::json!({"pattern": "(unclosed", "root": "."}),
    );
    assert!(!result.ok);
    assert!(
        reason(&result).contains("invalid pattern"),
        "{:?}",
        result.error
    );
}

#[test]
fn shell_nonzero_exit_is_an_error_result() {
    let dir = workdir("shell-fail");
    let mut host = host(&dir.0);
    let result = dispatch(&mut host, "shell", serde_json::json!({"command": "exit 7"}));
    assert!(!result.ok);
    assert!(reason(&result).contains("exit"), "{:?}", result.error);
}

#[test]
fn bash_alias_still_resolves_to_the_shell_tool() {
    let dir = workdir("shell-alias");
    let mut host = host(&dir.0);
    let result = dispatch(
        &mut host,
        "bash",
        serde_json::json!({"command": "echo alias-ok"}),
    );
    assert!(result.ok, "{:?}", result.error);
    assert!(result.output.contains("alias-ok"), "{}", result.output);
}

#[test]
fn edit_no_match_is_a_typed_denial() {
    let dir = workdir("edit-none");
    std::fs::write(dir.0.join("a.txt"), "hello\n").expect("seed");
    let anchor = telos_agent::tools::hash::content_hash(b"hello\n");
    let mut host = host(&dir.0);
    let result = dispatch(
        &mut host,
        "edit",
        serde_json::json!({"path": "a.txt", "anchor": anchor,
            "old_string": "zzz", "new_string": "y"}),
    );
    assert!(!result.ok);
    assert!(
        reason(&result).contains("matched 0 times"),
        "{:?}",
        result.error
    );
}

#[test]
fn un_anchored_edit_is_refused_and_cannot_apply_after_a_concurrent_write() {
    let dir = workdir("edit-unanchored");
    std::fs::write(dir.0.join("a.txt"), "hello\n").expect("seed");
    // The model last saw "hello\n"; a concurrent writer changed it.
    std::fs::write(dir.0.join("a.txt"), "hello there\n").expect("concurrent write");
    let mut host = host(&dir.0);
    // No anchor: the validate stage MUST refuse before anything is applied.
    let result = dispatch(
        &mut host,
        "edit",
        serde_json::json!({"path": "a.txt", "old_string": "hello", "new_string": "goodbye"}),
    );
    assert!(!result.ok);
    assert!(
        reason(&result).contains("missing string field \"anchor\""),
        "{:?}",
        result.error
    );
    assert_eq!(
        std::fs::read_to_string(dir.0.join("a.txt")).expect("read"),
        "hello there\n",
        "an un-anchored edit MUST NOT be applied"
    );
}

#[test]
fn patch_no_match_is_a_typed_denial() {
    let dir = workdir("patch-none");
    std::fs::write(dir.0.join("a.txt"), "hello\n").expect("seed");
    let anchor = telos_agent::tools::hash::content_hash(b"hello\n");
    let mut host = host(&dir.0);
    let result = dispatch(
        &mut host,
        "patch",
        serde_json::json!({"path": "a.txt", "anchor": anchor,
            "edits": [{"old_string": "zzz", "new_string": "y"}]}),
    );
    assert!(!result.ok);
    assert!(
        reason(&result).contains("matched 0 times"),
        "{:?}",
        result.error
    );
}

#[test]
fn patch_applies_ordered_hunks() {
    let dir = workdir("patch-ok");
    std::fs::write(dir.0.join("a.txt"), "one\ntwo\n").expect("seed");
    let anchor = telos_agent::tools::hash::content_hash(b"one\ntwo\n");
    let mut host = host(&dir.0);
    let result = dispatch(
        &mut host,
        "patch",
        serde_json::json!({"path": "a.txt", "anchor": anchor, "edits": [
            {"old_string": "one", "new_string": "1"},
            {"old_string": "two", "new_string": "2"}
        ]}),
    );
    assert!(result.ok, "{:?}", result.error);
    assert_eq!(
        std::fs::read_to_string(dir.0.join("a.txt")).expect("read"),
        "1\n2\n"
    );
}

// ── W02-T2: content-hash anchors ───────────────────────────────────────

#[test]
fn read_exposes_the_shared_content_hash() {
    let dir = workdir("read-hash");
    std::fs::write(dir.0.join("a.txt"), "hello\n").expect("seed");
    let mut host = host(&dir.0);
    let result = dispatch(&mut host, "read", serde_json::json!({"paths": ["a.txt"]}));
    assert!(result.ok, "{:?}", result.error);
    let expected = telos_agent::tools::hash::content_hash(b"hello\n");
    assert!(
        result.output.contains(&format!("sha256:{expected}")),
        "{}",
        result.output
    );
}

#[test]
fn edit_with_a_fresh_anchor_applies() {
    let dir = workdir("edit-fresh");
    std::fs::write(dir.0.join("a.txt"), "hello\n").expect("seed");
    let anchor = telos_agent::tools::hash::content_hash(b"hello\n");
    let mut host = host(&dir.0);
    let result = dispatch(
        &mut host,
        "edit",
        serde_json::json!({"path": "a.txt", "anchor": anchor,
            "old_string": "hello", "new_string": "goodbye"}),
    );
    assert!(result.ok, "{:?}", result.error);
    assert_eq!(
        std::fs::read_to_string(dir.0.join("a.txt")).expect("read"),
        "goodbye\n"
    );
}

#[test]
fn edit_after_a_concurrent_write_is_rejected_as_stale() {
    let dir = workdir("edit-stale");
    std::fs::write(dir.0.join("a.txt"), "hello\n").expect("seed");
    let anchor = telos_agent::tools::hash::content_hash(b"hello\n");
    // Concurrent writer changes the file AFTER the anchor was taken.
    std::fs::write(dir.0.join("a.txt"), "hello there\n").expect("concurrent write");
    let mut host = host(&dir.0);
    let result = dispatch(
        &mut host,
        "edit",
        serde_json::json!({"path": "a.txt", "anchor": anchor,
            "old_string": "hello", "new_string": "goodbye"}),
    );
    assert!(!result.ok, "a stale anchor MUST be rejected");
    assert!(
        reason(&result).contains("stale anchor"),
        "{:?}",
        result.error
    );
    // never fuzzy-applied: the concurrent content is untouched.
    assert_eq!(
        std::fs::read_to_string(dir.0.join("a.txt")).expect("read"),
        "hello there\n"
    );
}

#[test]
fn edit_with_a_wrong_anchor_is_rejected_as_drift() {
    let dir = workdir("edit-drift");
    std::fs::write(dir.0.join("a.txt"), "hello\n").expect("seed");
    let drift = telos_agent::tools::hash::content_hash(b"a different revision\n");
    let mut host = host(&dir.0);
    let result = dispatch(
        &mut host,
        "edit",
        serde_json::json!({"path": "a.txt", "anchor": drift,
            "old_string": "hello", "new_string": "goodbye"}),
    );
    assert!(!result.ok);
    assert!(
        reason(&result).contains("stale anchor"),
        "{:?}",
        result.error
    );
}

#[test]
fn identical_content_edit_is_a_recorded_no_op() {
    let dir = workdir("edit-noop");
    std::fs::write(dir.0.join("a.txt"), "hello\n").expect("seed");
    let anchor = telos_agent::tools::hash::content_hash(b"hello\n");
    let mut host = host(&dir.0);
    let result = dispatch(
        &mut host,
        "edit",
        serde_json::json!({"path": "a.txt", "anchor": anchor,
            "old_string": "hello", "new_string": "hello"}),
    );
    assert!(result.ok, "{:?}", result.error);
    assert!(result.output.contains("no change"), "{}", result.output);
    assert_eq!(
        std::fs::read_to_string(dir.0.join("a.txt")).expect("read"),
        "hello\n"
    );
}

#[test]
fn patch_with_a_stale_anchor_is_rejected_before_any_hunk() {
    let dir = workdir("patch-stale");
    std::fs::write(dir.0.join("a.txt"), "one\ntwo\n").expect("seed");
    let anchor = telos_agent::tools::hash::content_hash(b"one\ntwo\n");
    std::fs::write(dir.0.join("a.txt"), "one\ntwo\nthree\n").expect("concurrent write");
    let mut host = host(&dir.0);
    let result = dispatch(
        &mut host,
        "patch",
        serde_json::json!({"path": "a.txt", "anchor": anchor,
            "edits": [{"old_string": "one", "new_string": "1"}]}),
    );
    assert!(!result.ok);
    assert!(
        reason(&result).contains("stale anchor"),
        "{:?}",
        result.error
    );
    assert_eq!(
        std::fs::read_to_string(dir.0.join("a.txt")).expect("read"),
        "one\ntwo\nthree\n"
    );
}

#[test]
fn malformed_anchor_is_a_typed_denial_not_a_mismatch() {
    let dir = workdir("edit-malformed");
    std::fs::write(dir.0.join("a.txt"), "hello\n").expect("seed");
    let mut host = host(&dir.0);
    let result = dispatch(
        &mut host,
        "edit",
        serde_json::json!({"path": "a.txt", "anchor": "not-a-hash",
            "old_string": "hello", "new_string": "goodbye"}),
    );
    assert!(!result.ok);
    assert!(
        reason(&result).contains("not a lowercase sha256"),
        "{:?}",
        result.error
    );
}

// ── INTENT-P0-T2: whitespace-tolerant, still anchor-guarded `edit` ────────

/// CONTROL — the tolerance runs *below* the anchor check. A file that drifted
/// under the caller, where the model's old_string still matches the new
/// whitespace exactly under the tolerant rungs, is refused and left untouched.
#[test]
fn edit_with_a_stale_anchor_is_refused_even_when_only_whitespace_differs() {
    let dir = workdir("edit-stale-ws");
    let anchor = telos_agent::tools::hash::content_hash(b"alpha\n    bravo\n");
    std::fs::write(dir.0.join("a.txt"), "alpha\n    bravo\n").expect("seed");
    // A concurrent writer re-indents the block: the anchor is now stale, and
    // `alpha\nbravo\n` would match the tab-indented file under rung 2.
    std::fs::write(dir.0.join("a.txt"), "alpha\n\tbravo\n").expect("concurrent write");
    let mut host = host(&dir.0);
    let result = dispatch(
        &mut host,
        "edit",
        serde_json::json!({"path": "a.txt", "anchor": anchor,
            "old_string": "alpha\nbravo\n", "new_string": "alpha\ncharlie\n"}),
    );
    assert!(!result.ok, "a stale anchor MUST be refused: {result:?}");
    assert!(
        reason(&result).contains("stale anchor"),
        "{:?}",
        result.error
    );
    assert_eq!(
        std::fs::read_to_string(dir.0.join("a.txt")).expect("read"),
        "alpha\n\tbravo\n",
        "the drifted file MUST NOT be edited"
    );
}

#[test]
fn edit_tolerates_a_whitespace_only_difference_behind_the_anchor() {
    let dir = workdir("edit-ws");
    let file = "if x {\n    y();\n}\n";
    std::fs::write(dir.0.join("a.txt"), file).expect("seed");
    let anchor = telos_agent::tools::hash::content_hash(file.as_bytes());
    let mut host = host(&dir.0);
    // The model reproduced the block without the file's indentation.
    let result = dispatch(
        &mut host,
        "edit",
        serde_json::json!({"path": "a.txt", "anchor": anchor,
            "old_string": "if x {\ny();\n}\n", "new_string": "if x {\n    z();\n}\n"}),
    );
    assert!(result.ok, "{:?}", result.error);
    assert!(
        result.output.contains("whitespace-normalised"),
        "the tool must say the match was not byte-exact: {}",
        result.output
    );
    assert_eq!(
        std::fs::read_to_string(dir.0.join("a.txt")).expect("read"),
        "if x {\n    z();\n}\n"
    );
}

#[test]
fn edit_tolerates_repeated_spacing_inside_a_single_line_fragment() {
    let dir = workdir("edit-spacing");
    std::fs::write(dir.0.join("a.txt"), "let total  =  1;\n").expect("seed");
    let anchor = telos_agent::tools::hash::content_hash(b"let total  =  1;\n");
    let mut host = host(&dir.0);
    // Neither the whole line nor the fragment is byte-exact: the `let` prefix
    // and the doubled spaces both differ.
    let result = dispatch(
        &mut host,
        "edit",
        serde_json::json!({"path": "a.txt", "anchor": anchor,
            "old_string": "total = 1;", "new_string": "total = 9;"}),
    );
    assert!(result.ok, "{:?}", result.error);
    assert_eq!(
        std::fs::read_to_string(dir.0.join("a.txt")).expect("read"),
        "let total = 9;\n",
        "the word run must not swallow the `let` prefix"
    );
}

#[test]
fn edit_resolves_an_ambiguous_exact_match_to_the_uniquely_normalising_line() {
    let dir = workdir("edit-resolve");
    std::fs::write(dir.0.join("a.txt"), "b(); a();\na();\n").expect("seed");
    let anchor = telos_agent::tools::hash::content_hash(b"b(); a();\na();\n");
    let mut host = host(&dir.0);
    let result = dispatch(
        &mut host,
        "edit",
        serde_json::json!({"path": "a.txt", "anchor": anchor,
            "old_string": "a();", "new_string": "c();"}),
    );
    assert!(result.ok, "{:?}", result.error);
    assert_eq!(
        std::fs::read_to_string(dir.0.join("a.txt")).expect("read"),
        "b(); a();\nc();\n",
        "the whole-line span is the only one that normalises uniquely"
    );
}

#[test]
fn edit_refuses_an_ambiguous_whitespace_match_instead_of_guessing() {
    let dir = workdir("edit-ambiguous");
    let file = "  alpha\n  bravo\n\n  alpha\n  bravo\n";
    std::fs::write(dir.0.join("a.txt"), file).expect("seed");
    let anchor = telos_agent::tools::hash::content_hash(file.as_bytes());
    let mut host = host(&dir.0);
    let result = dispatch(
        &mut host,
        "edit",
        serde_json::json!({"path": "a.txt", "anchor": anchor,
            "old_string": "alpha\nbravo\n", "new_string": "one\ntwo\n"}),
    );
    assert!(!result.ok);
    let error = reason(&result);
    assert!(error.contains("matched 2 times"), "{error}");
    assert!(error.contains("surrounding context"), "{error}");
    assert_eq!(
        std::fs::read_to_string(dir.0.join("a.txt")).expect("read"),
        file,
        "an ambiguous match MUST NOT be applied"
    );
}

#[test]
fn edit_refuses_an_empty_and_a_whitespace_only_old_string() {
    let dir = workdir("edit-blank");
    std::fs::write(dir.0.join("a.txt"), "hello\n").expect("seed");
    let anchor = telos_agent::tools::hash::content_hash(b"hello\n");
    let mut host = host(&dir.0);
    for (old_string, expected) in [("", "old string is empty"), ("   \t  ", "only whitespace")] {
        let result = dispatch(
            &mut host,
            "edit",
            serde_json::json!({"path": "a.txt", "anchor": anchor,
                "old_string": old_string, "new_string": "x"}),
        );
        assert!(!result.ok, "{old_string:?} MUST be refused");
        let error = reason(&result);
        assert!(error.contains(expected), "{error}");
    }
    assert_eq!(
        std::fs::read_to_string(dir.0.join("a.txt")).expect("read"),
        "hello\n"
    );
}

#[test]
fn edit_writes_the_replacement_with_the_files_own_line_ending() {
    let dir = workdir("edit-crlf");
    let file = "alpha\r\nbravo\r\n";
    std::fs::write(dir.0.join("a.txt"), file).expect("seed");
    let mut host = host(&dir.0);
    // The quote carries no terminator, so the file's own CRLF survives and the
    // LF-only replacement adopts it.
    let first = dispatch(
        &mut host,
        "edit",
        serde_json::json!({"path": "a.txt",
            "anchor": telos_agent::tools::hash::content_hash(file.as_bytes()),
            "old_string": "alpha\nbravo", "new_string": "one\ntwo"}),
    );
    assert!(first.ok, "{:?}", first.error);
    assert_eq!(
        std::fs::read_to_string(dir.0.join("a.txt")).expect("read"),
        "one\r\ntwo\r\n",
        "an LF replacement must not split a CRLF file's endings"
    );
    // The quote carries the terminator, so it is replaced with the span rather
    // than left behind as a second newline.
    let second = dispatch(
        &mut host,
        "edit",
        serde_json::json!({"path": "a.txt",
            "anchor": telos_agent::tools::hash::content_hash(b"one\r\ntwo\r\n"),
            "old_string": "one\ntwo\n", "new_string": "three\nfour\n"}),
    );
    assert!(second.ok, "{:?}", second.error);
    assert_eq!(
        std::fs::read_to_string(dir.0.join("a.txt")).expect("read"),
        "three\r\nfour\r\n"
    );
}

// ── W02-T3: output spill ───────────────────────────────────────────────

fn spill_pointer(output: &str) -> String {
    // The preview may itself contain a path mentioning `.intent/spill/`; the
    // marker's pointer is the LAST occurrence.
    let start = output
        .rfind(".intent/spill/")
        .unwrap_or_else(|| panic!("no spill pointer in {output:?}"));
    let rest = &output[start..];
    let end = rest.find(']').unwrap_or(rest.len());
    rest[..end].to_string()
}

#[test]
fn small_output_stays_inline() {
    let dir = workdir("spill-small");
    std::fs::write(dir.0.join("a.txt"), "small\n").expect("seed");
    let mut host = host(&dir.0);
    let result = dispatch(&mut host, "read", serde_json::json!({"paths": ["a.txt"]}));
    assert!(result.ok, "{:?}", result.error);
    assert!(
        !result.output.contains("output spilled"),
        "{}",
        result.output
    );
    assert!(
        !dir.0.join(".intent").exists(),
        "no spill store for small output"
    );
}

#[test]
fn large_output_spills_and_the_event_carries_the_pointer_not_the_bytes() {
    let dir = workdir("spill-large");
    let payload = "a".repeat(20_000);
    std::fs::write(dir.0.join("big.txt"), &payload).expect("seed");
    let mut host = host(&dir.0);
    let result = dispatch(&mut host, "read", serde_json::json!({"paths": ["big.txt"]}));
    assert!(result.ok, "{:?}", result.error);
    assert!(
        result.output.contains("output spilled"),
        "{}",
        &result.output[..result.output.len().min(200)]
    );
    let pointer = spill_pointer(&result.output);
    assert!(pointer.starts_with(".intent/spill/"), "{pointer}");
    // the event does NOT carry the full bytes
    assert!(
        !result.output.contains(&payload),
        "the spilled payload must not be in the event text"
    );
    // the full bytes are on disk
    let stored = std::fs::read_to_string(dir.0.join(&pointer)).expect("stored spill file");
    assert!(stored.contains(&payload));
}

/// W02 fix pass, finding 2: the retrieval exemption is a resolved-containment
/// check, not a string prefix. A `..`-spelled path that merely *names*
/// `.intent/spill` must still spill.
#[test]
fn read_through_a_dotdot_path_named_like_spill_still_spills() {
    let dir = workdir("spill-escape");
    let payload = "c".repeat(20_000);
    std::fs::create_dir_all(dir.0.join(".intent")).expect("mkdir .intent");
    std::fs::write(dir.0.join(".intent/big.txt"), &payload).expect("seed");
    let mut host = host(&dir.0);
    let result = dispatch(
        &mut host,
        "read",
        serde_json::json!({"paths": [".intent/spill/../big.txt"]}),
    );
    assert!(result.ok, "{:?}", result.error);
    assert!(
        result.output.contains("output spilled"),
        "the traversal form MUST still spill: {}",
        &result.output[..result.output.len().min(200)]
    );
    assert!(
        !result.output.contains(&payload),
        "the payload MUST NOT land inline through a spelled prefix"
    );
    let pointer = spill_pointer(&result.output);
    let stored = std::fs::read_to_string(dir.0.join(&pointer)).expect("stored spill file");
    assert!(stored.contains(&payload));
}

#[test]
fn spilled_output_is_retrievable_through_the_read_tool() {
    let dir = workdir("spill-read");
    let payload = "b".repeat(20_000);
    std::fs::write(dir.0.join("big.txt"), &payload).expect("seed");
    let mut host = host(&dir.0);
    let first = dispatch(&mut host, "read", serde_json::json!({"paths": ["big.txt"]}));
    let pointer = spill_pointer(&first.output);
    let retrieved = dispatch(&mut host, "read", serde_json::json!({"paths": [pointer]}));
    assert!(retrieved.ok, "{:?}", retrieved.error);
    assert!(
        retrieved.output.contains(&payload),
        "retrieval must return the spilled bytes"
    );
}

#[test]
fn absolute_path_escape_is_rejected_before_execution() {
    let dir = workdir("abs-escape");
    let mut host = host(&dir.0);
    let result = dispatch(
        &mut host,
        "read",
        serde_json::json!({"paths": ["/etc/passwd"]}),
    );
    assert!(!result.ok);
    assert!(reason(&result).contains("path jail"), "{:?}", result.error);
}

#[cfg(unix)]
#[test]
fn symlink_escape_is_rejected_before_execution() {
    let dir = workdir("link-escape");
    let outside = std::env::temp_dir().join(format!("intent-tools-outside-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&outside);
    std::fs::create_dir_all(&outside).expect("mkdir outside");
    std::fs::write(outside.join("secret.txt"), "secret").expect("write secret");
    std::os::unix::fs::symlink(&outside, dir.0.join("link")).expect("symlink");
    let mut host = host(&dir.0);
    let result = dispatch(
        &mut host,
        "read",
        serde_json::json!({"paths": ["link/secret.txt"]}),
    );
    assert!(
        !result.ok,
        "a symlink escape MUST NOT read outside the work dir"
    );
    assert!(reason(&result).contains("path jail"), "{:?}", result.error);
    let _ = std::fs::remove_dir_all(&outside);
}
