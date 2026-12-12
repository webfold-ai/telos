//! R-C remote-build table, in-process half (Orca item 495). The rows live in `r_c_remote_table.tsv`, shared with
//! `telos-hook/tests/r_c_remote_table.rs`, which runs the same rows through the real `telos-hook` binary.
//!
//! Two modes, one table: ADVISORY is the install default (the route is printed and the build is allowed); STRICT is
//! switched on only by an owner-placed policy (`remote-build-policy.json`), and refuses while printing the same route.
//! The rows are the control: a spelling added to the classifier without a row is not covered.

use serde_json::json;
use telos_harness::owner_floor::{
    advisories, check, Host, RemoteBuild, RemoteBuildSource, SANCTIONED_REMOTE_COMMAND,
};

pub const TABLE: &str = include_str!("r_c_remote_table.tsv");

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Default,
    Advisory,
    Strict,
}

pub fn rows() -> Vec<(Mode, i32, &'static str)> {
    TABLE
        .lines()
        .filter(|l| !l.trim().is_empty() && !l.starts_with('#'))
        .map(|l| {
            let mut it = l.splitn(3, '\t');
            let mode = match it.next().unwrap_or_else(|| panic!("row without a mode: {l:?}")) {
                "default" => Mode::Default,
                "advisory" => Mode::Advisory,
                "strict" => Mode::Strict,
                other => panic!("bad mode {other:?} in {l:?}"),
            };
            let code = it.next().unwrap_or_else(|| panic!("row without an exit: {l:?}")).trim().parse().unwrap();
            (mode, code, it.next().unwrap_or_else(|| panic!("row without a command: {l:?}")))
        })
        .collect()
}

fn policy(mode: Mode) -> RemoteBuild {
    let json = match mode {
        Mode::Default => return RemoteBuild::default(),
        Mode::Advisory => r#"{"policy":"remote-build","owner":"test","mode":"advisory"}"#,
        Mode::Strict => r#"{"policy":"remote-build","owner":"test","mode":"strict"}"#,
    };
    RemoteBuild::parse(json, RemoteBuildSource::Default).unwrap()
}

pub fn host(mode: Mode) -> Host {
    Host { workstation: true, remote_build: policy(mode), ..Host::default() }
}

/// A local build the remote route covers (so a strict refusal must print the route and an advisory must print it).
fn is_local_build(cmd: &str) -> bool {
    let first = cmd.split_whitespace().next().unwrap_or("");
    if first == "cargo" && cmd.split_whitespace().nth(1) == Some("remote") {
        return false;
    }
    if matches!(first, "cargo-remote" | "lore-submit" | "lore-runner" | "ssh" | "box-run") {
        return false;
    }
    matches!(first, "rustc" | "nix" | "docker" | "bun" | "npm" | "cargo-slot") || first == "cargo" || first.starts_with("cargo-")
}

#[test]
fn every_row_has_the_expected_exit_and_message_in_process() {
    let mut bad = Vec::new();
    for (mode, want, cmd) in rows() {
        match check("Bash", &json!({ "command": cmd }), &host(mode)) {
            Ok(()) => {
                if want != 0 {
                    bad.push(format!("want {want} got 0 :: {cmd}"));
                }
                if mode == Mode::Advisory && is_local_build(cmd) {
                    let said = advisories().join("\n");
                    if !said.contains(SANCTIONED_REMOTE_COMMAND) || !said.contains("lore-submit") {
                        bad.push(format!("advisory without the route :: {cmd} :: {said}"));
                    }
                }
            }
            Err(r) => {
                if want != 2 {
                    bad.push(format!("want {want} got 2 :: {cmd} :: {}", r.message));
                }
                if mode != Mode::Advisory && is_local_build(cmd) && !r.message.contains(SANCTIONED_REMOTE_COMMAND) {
                    bad.push(format!("strict refusal without the sanctioned command :: {cmd} :: {}", r.message));
                }
            }
        }
    }
    assert!(bad.is_empty(), "{} row(s) wrong:\n{}", bad.len(), bad.join("\n"));
}

#[test]
fn off_the_workstation_every_row_is_allowed() {
    let off = Host { workstation: false, ..Host::default() };
    let bad: Vec<&str> = rows()
        .into_iter()
        .filter(|(_, _, cmd)| check("Bash", &json!({ "command": cmd }), &off).is_err())
        .map(|(_, _, c)| c)
        .collect();
    assert!(bad.is_empty(), "R-C must be inert off the workstation:\n{}", bad.join("\n"));
}

#[test]
fn the_table_covers_both_modes_and_the_route() {
    let rows = rows();
    assert!(rows.iter().any(|(m, w, _)| *m == Mode::Advisory && *w == 0));
    assert!(rows.iter().any(|(m, w, _)| *m == Mode::Strict && *w == 2));
    assert!(rows.iter().any(|(_, w, c)| *w == 0 && c.starts_with("cargo remote")));
}
