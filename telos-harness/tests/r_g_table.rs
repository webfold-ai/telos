//! R-G source-basis floor regression table, in process.
//!
//! The rows live in `r_g_table.tsv`. Every refused row is a first-party git dependency pinned by `rev` or `branch`
//! instead of `tag`, or a git URL on a retired org; every allowed row is a `tag` pin, a third-party ref, or a write
//! outside a Cargo.toml. The org lists the floor judges by are `FIRST_PARTY_GIT_ORGS` and `RETIRED_GIT_ORGS`, and
//! this table exercises every one of them.
//!
//! R-G is ALWAYS on: the rows run with a default `Host` (not a workstation), because the source basis of a
//! dependency is the owner's decision wherever the manifest is written.

use serde_json::{json, Value};
use telos_harness::owner_floor::{
    check, Host, FIRST_PARTY_GIT_ORGS, RETIRED_GIT_ORGS,
};

pub const TABLE: &str = include_str!("r_g_table.tsv");

pub fn rows() -> Vec<(i32, &'static str, String)> {
    TABLE
        .lines()
        .filter(|l| !l.trim().is_empty() && !l.starts_with('#'))
        .map(|l| {
            let mut it = l.splitn(3, '\t');
            let code = it.next().unwrap_or_else(|| panic!("row without an exit code: {l:?}"));
            let tool = it.next().unwrap_or_else(|| panic!("row without a tool: {l:?}"));
            let payload = it.next().unwrap_or_else(|| panic!("row without a payload: {l:?}"));
            (
                code.trim().parse().unwrap_or_else(|_| panic!("bad expected exit in {l:?}")),
                tool.trim(),
                if tool.trim() == "Bash" { unescape(payload) } else { payload.to_string() },
            )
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
fn every_refused_row_carries_the_r_g_tag_and_the_tag_route() {
    let mut bad = Vec::new();
    for (want, tool, payload) in rows().into_iter().filter(|(w, _, _)| *w == 2) {
        match check(tool, &input_of(tool, &payload), &Host::default()) {
            Err(r) if r.rule == "R-G" && r.message.contains("[owner-floor R-G]") && r.message.contains("tag") => {}
            Err(r) => bad.push(format!("wrong rule or message ({}): {} :: {tool} :: {payload}", r.rule, r.message)),
            Ok(()) => bad.push(format!("allowed :: {tool} :: {payload}")),
        }
        let _ = want;
    }
    assert!(bad.is_empty(), "{} refused row(s) without the tag and the route:\n{}", bad.len(), bad.join("\n"));
}

#[test]
fn the_table_exercises_every_org_the_floor_judges_by() {
    let refused: Vec<String> = rows()
        .into_iter()
        .filter(|(w, _, _)| *w == 2)
        .map(|(_, _, p)| p.to_ascii_lowercase())
        .collect();
    for org in FIRST_PARTY_GIT_ORGS.iter().chain(RETIRED_GIT_ORGS.iter()) {
        let org = org.to_ascii_lowercase();
        assert!(
            refused.iter().any(|p| p.contains(&org)),
            "no refused row names `{org}`: the table does not exercise the constant"
        );
    }
}

#[test]
fn the_table_is_not_trivial() {
    let rows = rows();
    let refused = rows.iter().filter(|(w, _, _)| *w == 2).count();
    let allowed = rows.iter().filter(|(w, _, _)| *w == 0).count();
    assert!(refused >= 12 && allowed >= 10, "{refused} refused / {allowed} allowed rows");
}

/// A row is one line; `\n` stands for a newline and `\t` for a tab.
fn unescape(cmd: &str) -> String {
    cmd.replace("\\n", "\n").replace("\\t", "\t")
}
