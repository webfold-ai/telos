//! R-C remote-build table, in-process half (Orca item 495, fix round 2). The rows live in `r_c_remote_table.tsv`,
//! shared with `telos-hook/tests/r_c_remote_table.rs`, which runs the same rows through the real `telos-hook` binary.
//!
//! Three modes, one table: DEFAULT (recognised workstation, no policy) is item 220's STRICT; STRICT is an owner policy
//! that says strict; OFF is a host that is not a recognised workstation, where R-C is inert. ADVISORY can only be
//! selected by a root-owned file under /etc, which a test cannot place; the advisory branch is covered by the
//! owner_floor unit tests with an injected policy.

use serde_json::json;
use telos_harness::owner_floor::{check, Host, RemoteBuild, RemoteBuildSource, SANCTIONED_REMOTE_COMMAND};

pub const TABLE: &str = include_str!("r_c_remote_table.tsv");

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Default,
    Strict,
    Off,
}

pub fn rows() -> Vec<(Mode, i32, &'static str)> {
    TABLE
        .lines()
        .filter(|l| !l.trim().is_empty() && !l.starts_with('#'))
        .map(|l| {
            let mut it = l.splitn(3, '\t');
            let mode = match it.next().unwrap_or_else(|| panic!("row without a mode: {l:?}")) {
                "default" => Mode::Default,
                "strict" => Mode::Strict,
                "off" => Mode::Off,
                other => panic!("bad mode {other:?} in {l:?}"),
            };
            let code = it.next().unwrap_or_else(|| panic!("row without an exit: {l:?}")).trim().parse().unwrap();
            (mode, code, it.next().unwrap_or_else(|| panic!("row without a command: {l:?}")))
        })
        .collect()
}

fn policy(mode: Mode) -> RemoteBuild {
    match mode {
        Mode::Default | Mode::Off => RemoteBuild::default(),
        Mode::Strict => RemoteBuild::parse(
            r#"{"policy":"remote-build","owner":"test","mode":"strict","remote_builders":["build-host-a","build-host-b"]}"#,
            RemoteBuildSource::Default,
        )
        .unwrap(),
    }
}

pub fn host(mode: Mode) -> Host {
    Host { workstation: mode != Mode::Off, remote_build: policy(mode), ..Host::default() }
}

/// A local build the remote route covers (so a refusal must print the sanctioned command).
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
            }
            Err(r) => {
                if want != 2 {
                    bad.push(format!("want {want} got 2 :: {cmd} :: {}", r.message));
                }
                if mode != Mode::Off && is_local_build(cmd) && !r.message.contains(SANCTIONED_REMOTE_COMMAND) {
                    bad.push(format!("refusal without the sanctioned command :: {cmd} :: {}", r.message));
                }
            }
        }
    }
    assert!(bad.is_empty(), "{} row(s) wrong:\n{}", bad.len(), bad.join("\n"));
}

#[test]
fn the_table_covers_all_three_modes_and_the_route() {
    let rows = rows();
    assert!(rows.iter().any(|(m, w, _)| *m == Mode::Default && *w == 2));
    assert!(rows.iter().any(|(m, w, _)| *m == Mode::Strict && *w == 2));
    assert!(rows.iter().any(|(m, w, _)| *m == Mode::Off && *w == 0));
    assert!(rows.iter().any(|(_, w, c)| *w == 0 && c.starts_with("cargo remote")));
}
