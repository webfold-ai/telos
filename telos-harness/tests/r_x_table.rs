//! R-X bounded-experiment-loop floor regression table, in-process half (Orca item 308). The rows live in
//! `r_x_table.tsv`, shared with `telos-hook/tests/r_x_table.rs`, which runs the same rows through the real `telos-hook`
//! binary.
//!
//! The table is the floor's statement of scope: every refused row is a loop phrase with no numeric bound, and every
//! allowed row is either a bounded loop, ordinary prose that merely says "until", or the fleet's Qwen correction.

use serde_json::{json, Value};
use telos_harness::owner_floor::{
    brief_launch_refusal, brief_refusal, check, line_has_round_bound, loop_phrases, parse_verdict, unbounded_loops,
    AuditEvent, Host, Verdict, LOOP_PHRASES,
};

pub const TABLE: &str = include_str!("r_x_table.tsv");

pub fn rows() -> Vec<(i32, &'static str, String)> {
    TABLE
        .lines()
        .filter(|l| !l.trim().is_empty() && !l.starts_with('#'))
        .map(|l| {
            let mut it = l.splitn(3, '\t');
            let code = it.next().unwrap();
            let tool = it.next().unwrap();
            let payload = it.next().unwrap();
            (code.trim().parse().unwrap(), tool.trim(), if tool.trim() == "Bash" { unescape(payload) } else { payload.to_string() })
        })
        .collect()
}

pub fn input_of(tool: &str, payload: &str) -> Value {
    match tool {
        "Bash" => json!({ "command": payload }),
        _ => serde_json::from_str(payload).unwrap_or_else(|e| panic!("bad JSON payload {payload:?}: {e}")),
    }
}

fn exit_of(tool: &str, payload: &str) -> i32 {
    match check(tool, &input_of(tool, payload), &Host::default()) {
        Ok(()) => 0,
        Err(_) => 2,
    }
}

#[test]
fn every_row_has_the_expected_exit() {
    let bad: Vec<String> = rows()
        .into_iter()
        .filter_map(|(want, tool, payload)| {
            let got = exit_of(tool, &payload);
            (got != want).then(|| format!("want {want} got {got} :: {tool} :: {}", payload.replace('\n', "\\n")))
        })
        .collect();
    assert!(bad.is_empty(), "{} row(s) wrong:\n{}", bad.len(), bad.join("\n"));
}

#[test]
fn every_refused_row_carries_the_r_x_tag_and_asks_for_the_bound() {
    let mut bad = Vec::new();
    for (want, tool, payload) in rows().into_iter().filter(|(w, _, _)| *w == 2) {
        match check(tool, &input_of(tool, &payload), &Host::default()) {
            Err(r)
                if r.rule == "R-X"
                    && r.message.contains("[owner-floor R-X]")
                    && r.message.contains("max_rounds")
                    && r.audit.as_ref().map(|a| a.event) == Some("unbounded_loop_refused") => {}
            Err(r) => bad.push(format!("wrong rule, message or audit ({}) :: {tool} :: {payload}", r.rule)),
            Ok(()) => bad.push(format!("allowed :: {tool} :: {payload}")),
        }
        let _ = want;
    }
    assert!(bad.is_empty(), "{} refused row(s) without the tag and the bound: \n{}", bad.len(), bad.join("\n"));
}

#[test]
fn the_table_is_not_trivial() {
    let rows = rows();
    let refused = rows.iter().filter(|(w, _, _)| *w == 2).count();
    let allowed = rows.iter().filter(|(w, _, _)| *w == 0).count();
    assert!(refused >= 30 && allowed >= 25, "{refused} refused / {allowed} allowed rows");
    // every control's positive row: each phrase in the list is exercised by at least one refused row
    let refused_text: Vec<String> = rows
        .iter()
        .filter(|(w, _, _)| *w == 2)
        .map(|(_, _, p)| p.clone())
        .collect();
    let missing: Vec<&&str> = LOOP_PHRASES
        .iter()
        .filter(|phrase| !refused_text.iter().any(|p| p.to_ascii_lowercase().contains(**phrase)))
        .collect();
    assert!(missing.is_empty(), "loop phrase(s) with no refused row: {missing:?}");
}

#[test]
fn a_bound_is_numeric_and_a_bare_count_is_not_a_bound() {
    for bounded in [
        "max_rounds: 6",
        "rounds: 4",
        "at most 3 rounds",
        "bounded by 2 rounds",
        "5 rounds max",
        "<= 3 rounds",
        "rounds left: 2",
    ] {
        assert!(line_has_round_bound(bounded), "{bounded}");
    }
    for not_a_bound in ["7 round-trips", "8 commits", "rounds of review", "max_rounds (none)"] {
        assert!(!line_has_round_bound(not_a_bound), "{not_a_bound}");
    }
}

#[test]
fn one_standalone_max_rounds_line_bounds_every_loop_in_the_brief() {
    let brief = "max_rounds: 8\n\nReview the PR until the reviewer is satisfied.\nThen build until green.\n";
    assert!(unbounded_loops(brief).is_empty());
    assert!(brief_refusal(brief).is_none());
}

#[test]
fn a_loop_far_from_its_bound_is_still_unbounded() {
    // a local bound is the line before the loop or the three after it; a loop ten lines later is not covered by it
    let brief = "The build is bounded by 2 rounds.\n\n\n\n\n\n\n\n\n\nThen review until the reviewer is satisfied.\n";
    let loops = unbounded_loops(brief);
    assert_eq!(loops.len(), 1, "{loops:?}");
    assert_eq!(loops[0].phrase, "until the reviewer is satisfied");
}

#[test]
fn prose_until_is_not_a_loop_phrase() {
    for prose in [
        "Wait until the build finishes.",
        "Do not merge until CI is green.",
        "The allow-list stays until the next release.",
        "Until further notice the pool is exhausted.",
        "Wait until cleanup completes.",
        "Never substitute or test Qwen3.6-35B-A3B where Qwen4 is named.",
    ] {
        assert!(loop_phrases(prose).is_empty(), "{prose}");
        assert!(brief_refusal(prose).is_none(), "{prose}");
    }
}

#[test]
fn the_inline_brief_is_read_as_a_whole_quoted_word() {
    let r = brief_launch_refusal("orca orchestration worker-start --spec \"Loop until green.\"").expect("refused");
    assert!(r.message.contains("until green"));
    assert!(r.message.contains("--spec"));
    // a bounded inline brief passes
    assert!(brief_launch_refusal("orca orchestration worker-start --spec \"Loop until green. max_rounds: 6\"").is_none());
    // `-p` is a brief only after intent or an agent runtime, never after mkdir
    assert!(brief_launch_refusal("mkdir -p /repo/work").is_none());
    assert!(brief_launch_refusal("intent agent -p \"keep going until it works\"").is_some());
}

// ---------------------------------------------------------------------------
// The three-way verdict contract
// ---------------------------------------------------------------------------

#[test]
fn the_three_verdicts_map_to_the_fleet_vocabulary() {
    assert_eq!(parse_verdict("MERGE-READY: parity is green", 3), Ok(Verdict::Accept));
    assert_eq!(
        parse_verdict("MERGE-AFTER-DISPOSITION: fix the two nits. rounds left: 2", 3),
        Ok(Verdict::Refine { feedback: "fix the two nits. rounds left: 2".into(), rounds_used: 1, rounds_left: 2 })
    );
    assert_eq!(parse_verdict("REJECT: the claim is not measured", 3), Ok(Verdict::Discard { reason: "the claim is not measured".into() }));
    // the canonical words are accepted too
    assert_eq!(parse_verdict("accept", 3), Ok(Verdict::Accept));
    assert!(matches!(parse_verdict("refine rounds_left=1", 3), Ok(Verdict::Refine { rounds_left: 1, .. })));
    assert!(matches!(parse_verdict("discard: duplicate of #12", 3), Ok(Verdict::Discard { .. })));
}

#[test]
fn a_malformed_verdict_is_refused() {
    for bad in [
        "",
        "looks good to me",
        "MERGE-READY-ish",
        // a refine with no remaining-rounds count is an unbounded loop
        "MERGE-AFTER-DISPOSITION: fix it",
        // a reject with no reason cannot be audited
        "REJECT",
        // more rounds left than the item was given
        "MERGE-AFTER-DISPOSITION: keep going. rounds left: 9",
    ] {
        assert!(parse_verdict(bad, 3).is_err(), "{bad:?} should be malformed");
    }
}

#[test]
fn zero_rounds_left_closes_the_pr_and_audits_the_exhausted_budget() {
    let e = parse_verdict("MERGE-AFTER-DISPOSITION: one more look. rounds left: 0", 3).expect_err("zero rounds is not a refine");
    assert!(e.message.contains("exhausted"));
    let audit = e.audit.expect("an exhausted budget is audited");
    assert_eq!(audit.event, "rounds_exhausted");
    assert_eq!(audit.rounds, Some(0));
    // a constructed verdict at zero still owes the same audit, and a discard is what closes a PR
    let exhausted = Verdict::Refine { feedback: String::new(), rounds_used: 3, rounds_left: 0 };
    assert_eq!(exhausted.audit().map(|a| a.event), Some("rounds_exhausted"));
    assert!(Verdict::Discard { reason: "done".into() }.closes_pr());
    assert!(!Verdict::Accept.closes_pr() && Verdict::Accept.merge_ready());
}

#[test]
fn the_audit_line_is_jsonl_and_carries_no_brief_text() {
    let event = AuditEvent::new("unbounded_loop_refused", "until green", None);
    let line = event.jsonl(1_766_000_000, "telos-floor", "item-308");
    let v: Value = serde_json::from_str(&line).expect("JSONL");
    assert_eq!(v["rule"], "R-X");
    assert_eq!(v["event"], "unbounded_loop_refused");
    assert_eq!(v["loop"], "until green");
    assert_eq!(v["lane"], "telos-floor");
    assert_eq!(v["item"], "item-308");
    assert_eq!(v["rounds"], Value::Null);
    assert_eq!(v["ts"], 1_766_000_000);
    assert!(!line.contains('\n'));
}

/// A row is one line; `\n` stands for a newline and `\t` for a tab.
fn unescape(cmd: &str) -> String {
    cmd.replace("\\n", "\n").replace("\\t", "\t")
}
