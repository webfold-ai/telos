//! R-M model-pool floor regression table, in-process half (Orca item: owner floors in telos-hook). The rows live in
//! `r_m_table.tsv` (clock independent) and `r_m_exhausted.tsv` (a pinned clock), shared with
//! `telos-hook/tests/r_m_table.rs`, which runs the same rows through the real `telos-hook` binary.
//!
//! The exhausted pools are the only time-dependent part of R-M, so their rows carry an explicit RFC3339 clock and are
//! checked with `check_at`. That is deliberate: the floor reads the real clock in production, and a table that
//! silently depended on today's date would go red on 2026-12-11 without anyone changing a line.

use serde_json::{json, Value};
use telos_harness::owner_floor::{check, check_at, rfc3339_to_unix, Host};

pub const TABLE: &str = include_str!("r_m_table.tsv");
pub const EXHAUSTED: &str = include_str!("r_m_exhausted.tsv");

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

pub fn exhausted_rows() -> Vec<(i32, &'static str, String, i64)> {
    EXHAUSTED
        .lines()
        .filter(|l| !l.trim().is_empty() && !l.starts_with('#'))
        .map(|l| {
            let mut it = l.splitn(4, '\t');
            let code = it.next().unwrap();
            let tool = it.next().unwrap();
            let payload = it.next().unwrap();
            let when = it.next().unwrap();
            (code.trim().parse().unwrap(), tool.trim(), if tool.trim() == "Bash" { unescape(payload) } else { payload.to_string() }, rfc3339_to_unix(when.trim()).unwrap_or_else(|| panic!("bad clock {when:?}")))
        })
        .collect()
}

pub fn input_of(tool: &str, payload: &str) -> Value {
    match tool {
        "Bash" => json!({ "command": payload }),
        _ => serde_json::from_str(payload).unwrap_or_else(|e| panic!("bad JSON payload {payload:?}: {e}")),
    }
}

fn exit_of(tool: &str, payload: &str, now: Option<i64>) -> i32 {
    let input = input_of(tool, payload);
    let r = match now {
        Some(t) => check_at(tool, &input, &Host::default(), t),
        None => check(tool, &input, &Host::default()),
    };
    match r {
        Ok(()) => 0,
        Err(_) => 2,
    }
}

#[test]
fn every_clock_independent_row_has_the_expected_exit() {
    let bad: Vec<String> = rows()
        .into_iter()
        .filter_map(|(want, tool, payload)| {
            let got = exit_of(tool, &payload, None);
            (got != want).then(|| format!("want {want} got {got} :: {tool} :: {}", payload.replace('\n', "\\n")))
        })
        .collect();
    assert!(bad.is_empty(), "{} row(s) wrong:\n{}", bad.len(), bad.join("\n"));
}

#[test]
fn every_exhausted_row_has_the_expected_exit_at_its_pinned_clock() {
    let bad: Vec<String> = exhausted_rows()
        .into_iter()
        .filter_map(|(want, tool, payload, when)| {
            let got = exit_of(tool, &payload, Some(when));
            (got != want).then(|| format!("want {want} got {got} at {when} :: {tool} :: {}", payload.replace('\n', "\\n")))
        })
        .collect();
    assert!(bad.is_empty(), "{} row(s) wrong:\n{}", bad.len(), bad.join("\n"));
}

#[test]
fn every_refused_row_carries_the_r_m_tag_and_names_the_remedy() {
    let mut bad = Vec::new();
    for (want, tool, payload) in rows().into_iter().filter(|(w, _, _)| *w == 2) {
        match check(tool, &input_of(tool, &payload), &Host::default()) {
            Err(r) if r.rule == "R-M" && r.message.contains("[owner-floor R-M]") && r.message.contains("telos-harness/policy/pools.toml") => {}
            Err(r) => bad.push(format!("wrong rule or message ({}) :: {tool} :: {payload}", r.rule)),
            Ok(()) => bad.push(format!("allowed :: {tool} :: {payload}")),
        }
        let _ = want;
    }
    for (want, tool, payload, when) in exhausted_rows().into_iter().filter(|(w, _, _, _)| *w == 2) {
        match check_at(tool, &input_of(tool, &payload), &Host::default(), when) {
            Err(r) if r.rule == "R-M" && r.message.contains("[owner-floor R-M]") && r.message.contains("telos-harness/policy/pools.toml") => {}
            Err(r) => bad.push(format!("wrong rule or message ({}) :: {tool} :: {payload}", r.rule)),
            Ok(()) => bad.push(format!("allowed :: {tool} :: {payload}")),
        }
        let _ = want;
    }
    assert!(bad.is_empty(), "{} refused row(s) without the tag and the remedy:\n{}", bad.len(), bad.join("\n"));
}

#[test]
fn the_table_is_not_trivial() {
    let rows = rows();
    let refused = rows.iter().filter(|(w, _, _)| *w == 2).count();
    let allowed = rows.iter().filter(|(w, _, _)| *w == 0).count();
    assert!(refused >= 120 && allowed >= 60, "{refused} refused / {allowed} allowed rows");
}

/// A row is one line; `\n` stands for a newline and `\t` for a tab.
fn unescape(cmd: &str) -> String {
    if cmd.contains("\\n") || cmd.contains("\\t") {
        cmd.replace("\\n", "\n").replace("\\t", "\t")
    } else {
        cmd.to_string()
    }
}
