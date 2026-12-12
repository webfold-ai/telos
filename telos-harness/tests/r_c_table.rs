//! R-C regression table, in-process half (Orca item 220). The rows live in `r_c_table.tsv`, shared with
//! `telos-hook/tests/r_c_table.rs`, which runs the same rows through the real `telos-hook` binary.
//!
//! THE TABLE IS THE CONTROL. Item 220 is the second time in one day that a rule covered one command family and not its
//! siblings (the first: push-scope missed seven spellings of `git add -A`; this one: the R-C rule refused `bun install`
//! and let `bun test|run|build`, `npm test`, `node x.js` and `yarn build` through). A rule is not reviewed by reading it:
//! it is reviewed by its table. Add a row for every spelling you can think of BEFORE you touch the rule, run it on a
//! rule that should refuse it (the row must be red), then make it green. A new alternative in the rule with no row that
//! only it kills is an untested alternative: mutate it and see which row fails (the PR body of item 220 shows this for
//! every new alternative).

use serde_json::json;
use telos_harness::owner_floor::{check, Host, RemoteBuild, RemoteBuildSource};

pub const TABLE: &str = include_str!("r_c_table.tsv");

pub fn rows() -> Vec<(i32, &'static str)> {
    TABLE
        .lines()
        .filter(|l| !l.trim().is_empty() && !l.starts_with('#'))
        .map(|l| {
            let (code, cmd) = l.split_once('\t').unwrap_or_else(|| panic!("row without a tab: {l:?}"));
            (code.trim().parse().unwrap_or_else(|_| panic!("bad expected exit in {l:?}")), unescape(cmd))
        })
        .collect()
}

fn workstation() -> Host {
    // The table is the STRICT rows (the refusal contract). Advisory is a separate table, r_c_remote_table.tsv.
    let strict = RemoteBuild::parse(
        r#"{"policy":"remote-build","owner":"test","mode":"strict","remote_builders":["build-host-a","build-host-b"]}"#,
        RemoteBuildSource::Default,
    )
    .unwrap();
    Host { workstation: true, remote_build: strict, ..Host::default() }
}

fn exit_of(cmd: &str, host: &Host) -> i32 {
    match check("Bash", &json!({ "command": cmd }), host) {
        Ok(()) => 0,
        Err(_) => 2,
    }
}

#[test]
fn every_row_has_the_expected_exit_in_process_on_the_workstation() {
    let host = workstation();
    let bad: Vec<String> = rows()
        .into_iter()
        .filter_map(|(want, cmd)| {
            let got = exit_of(cmd, &host);
            (got != want).then(|| format!("want {want} got {got} :: {cmd}"))
        })
        .collect();
    assert!(bad.is_empty(), "{} row(s) wrong:\n{}", bad.len(), bad.join("\n"));
}

#[test]
fn off_the_workstation_every_row_is_allowed_except_a_policy_write() {
    let off = Host { workstation: false, ..Host::default() };
    // The remote-build policy write-target check is always on (a policy is host-wide, not a workstation matter);
    // every other R-C row is inert off the workstation.
    let bad: Vec<String> = rows()
        .into_iter()
        .filter_map(|(want, cmd)| {
            let expect = if want == 2 && cmd.contains("remote-build-policy.json") { 2 } else { 0 };
            let got = exit_of(cmd, &off);
            (got != expect).then(|| format!("want {expect} got {got} :: {cmd}"))
        })
        .collect();
    assert!(bad.is_empty(), "R-C must be inert off the workstation (except the policy write):\n{}", bad.join("\n"));
}

#[test]
fn the_table_is_not_trivial() {
    let rows = rows();
    let refused = rows.iter().filter(|(w, _)| *w == 2).count();
    let allowed = rows.iter().filter(|(w, _)| *w == 0).count();
    assert!(refused >= 250 && allowed >= 60, "{refused} refused / {allowed} allowed rows");
}

/// A row is one line; the two characters `\n` stand for a newline and `\t` for a tab (heredoc rows).
fn unescape(cmd: &'static str) -> &'static str {
    if cmd.contains("\\n") || cmd.contains("\\t") {
        Box::leak(cmd.replace("\\n", "\n").replace("\\t", "\t").into_boxed_str())
    } else {
        cmd
    }
}
