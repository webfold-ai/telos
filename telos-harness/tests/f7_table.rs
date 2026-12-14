//! F7 floor regression table, in-process half. The rows live in `f7_table.tsv`, shared with
//! `telos-hook/tests/f7_table.rs`, which runs the same rows through the real `telos-hook` binary.
//!
//! The table is the proposal's statement of scope: every refused row is a shape the F7 ledger
//! actually produced (fixture numbers as results, split-mismatch comparisons, unnameable
//! capacity claims, unnamed box-run, desktop builds and lease-less model runs, clean-review
//! claims), and every allowed row is the same class honestly tagged. R-O is not a row here: its
//! mechanical gate is `telos-hook drift-check`, covered in `telos-hook/tests/drift_check.rs`.

use serde_json::{json, Value};
use telos_harness::owner_floor::{check, Host};

pub const TABLE: &str = include_str!("f7_table.tsv");

pub fn rows() -> Vec<(i32, &'static str, &'static str, String)> {
    TABLE
        .lines()
        .filter(|l| !l.trim().is_empty() && !l.starts_with('#'))
        .map(|l| {
            let mut it = l.splitn(4, '\t');
            let code = it.next().unwrap();
            let tool = it.next().unwrap();
            let rule = it.next().unwrap();
            let payload = it.next().unwrap();
            (
                code.trim().parse().unwrap(),
                tool.trim(),
                rule.trim(),
                if tool.trim() == "Bash" { unescape(payload) } else { payload.to_string() },
            )
        })
        .collect()
}

fn unescape(s: &str) -> String {
    s.replace("\\n", "\n").replace("\\t", "\t")
}

pub fn input_of(tool: &str, payload: &str) -> Value {
    match tool {
        "Bash" => json!({ "command": payload }),
        _ => serde_json::from_str(payload).unwrap_or_else(|e| panic!("bad JSON payload {payload:?}: {e}")),
    }
}

fn outcome(tool: &str, payload: &str) -> Result<String, String> {
    match check(tool, &input_of(tool, payload), &Host::default()) {
        Ok(()) => Ok(String::new()),
        Err(r) => Err(format!("{} {}", r.rule, r.message)),
    }
}

#[test]
fn every_row_has_the_expected_exit() {
    let bad: Vec<String> = rows()
        .into_iter()
        .filter_map(|(want, tool, _rule, payload)| {
            let denied = outcome(tool, &payload).is_err();
            let got = if denied { 2 } else { 0 };
            (got != want).then(|| format!("want {want} got {got} :: {tool} :: {}", payload.replace('\n', "\\n")))
        })
        .collect();
    assert!(bad.is_empty(), "{} row(s) wrong:\n{}", bad.len(), bad.join("\n"));
}

#[test]
fn every_refused_row_carries_its_rule_tag_and_asks_for_the_next_action() {
    let mut bad = Vec::new();
    for (_, tool, rule, payload) in rows().into_iter().filter(|(w, _, _, _)| *w == 2) {
        let Err(text) = outcome(tool, &payload) else { continue };
        let tag = format!("[owner-floor {rule}]");
        // a refusal names what is missing and the next action: it always carries a verb of repair
        let asks_for_next = ["add ", "name ", "restate", "re-measure", "record ", "rebase", "run ", "build ", "lower ", "set ", "remove", "obtain", "drop the", "mark the", "cite", "state ", "tag", "extend the", "push", "register", "must "]
            .iter()
            .any(|w| text.to_ascii_lowercase().contains(w));
        if !text.contains(&tag) || !asks_for_next {
            bad.push(format!("missing {tag} or next action :: {tool} :: {} :: {}", payload.replace('\n', "\\n"), text));
        }
    }
    assert!(bad.is_empty(), "{} refused row(s) wrong:\n{}", bad.len(), bad.join("\n"));
}

#[test]
fn refusals_cite_their_incident_class() {
    // the owner-facing wrong numbers of META-ANALYSIS §9, by shape: 28.9 % (F7-01), 87.5 % (F7-03),
    // the +4 split mismatch (F7-04)
    let cases = [
        (
            "Bash",
            "orca bot item comment --text \"prerouter hit rate 28.9% (111/384), design-default predictor.\"",
            "F7-01",
        ),
        (
            "Bash",
            "orca orchestration send --subject h --body \"the head is predictive at 87.5% (fit on the same trace)\"",
            "F7-03",
        ),
        (
            "Bash",
            "orca orchestration send --subject h --body \"hidden beats logits 63.7 to 59.8 out-of-sample\"",
            "F7-04",
        ),
    ];
    for (tool, cmd, class) in cases {
        let Err(text) = outcome(tool, cmd) else {
            panic!("should deny: {cmd}");
        };
        assert!(text.contains(class), "{text}");
    }
}
