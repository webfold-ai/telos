//! R-C host recognition, in-process half (Orca item 220, review round 2). The rows live in `r_c_hosts.tsv`, shared with
//! `telos-hook/tests/r_c_hosts.rs` (the real binary). THE TABLE IS THE CONTROL: every recognition signal has rows, a
//! server-like host fixture where "unset" must mean allowed, and the opt-out and force-on rows.

use serde_json::json;
use std::path::Path;
use telos_harness::owner_floor::{check, recognise, Host, Signals};

const TABLE: &str = include_str!("r_c_hosts.tsv");
const HOSTNAME: &str = "ws-host";

struct Row {
    want: i32,
    name: &'static str,
    env: Vec<(String, String)>,
    flags: Vec<&'static str>,
}

fn rows() -> Vec<Row> {
    TABLE
        .lines()
        .filter(|l| !l.trim().is_empty() && !l.starts_with('#'))
        .map(|l| {
            let c: Vec<&str> = l.split('\t').collect();
            assert_eq!(c.len(), 5, "five columns: {l:?}");
            let env = if c[2] == "-" { vec![] } else { split_env(c[2]) };
            Row { want: c[0].parse().unwrap(), name: c[1], env, flags: if c[3] == "-" { vec![] } else { c[3].split(' ').collect() } }
        })
        .collect()
}

/// `A=1,B=2 3 4,C=` -> pairs; a comma followed by something that is not `KEY=` continues the previous value.
fn split_env(s: &str) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = Vec::new();
    for part in s.split(',') {
        let is_pair = part.split_once('=').map(|(k, _)| !k.is_empty() && k.chars().all(|c| c.is_ascii_uppercase() || c == '_')).unwrap_or(false);
        if is_pair {
            let (k, v) = part.split_once('=').unwrap();
            out.push((k.to_string(), v.to_string()));
        } else if let Some(last) = out.last_mut() {
            last.1.push(',');
            last.1.push_str(part);
        }
    }
    out
}

fn fake_proc(root: &Path, orca: bool, orca_exe: bool) {
    let w = |rel: &str, body: &str| {
        let p = root.join(rel);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, body).unwrap();
    };
    w("200/status", "Name:\ttool\nPPid:\t100\n");
    w("200/cmdline", "/usr/bin/telos-hook\0gate\0");
    w("100/status", "Name:\tclaude\nPPid:\t50\n");
    if orca {
        w("100/cmdline", "/home/u/.local/state/appimage-tmp/.mount_orcaAbC/resources/bin/orca-provider-exec\0--x\0");
    } else {
        w("100/cmdline", "/usr/bin/claude\0");
    }
    if orca_exe {
        std::os::unix::fs::symlink("/home/u/.local/state/appimage-tmp/.mount_orcaAbC/orca", root.join("100/exe")).unwrap();
    }
    w("50/status", "Name:\tinit-ish\nPPid:\t1\n");
    w("50/cmdline", "/sbin/init\0");
}

fn signals_of(r: &Row, tmp: &Path) -> Signals {
    let home = tmp.join("home");
    std::fs::create_dir_all(&home).unwrap();
    if r.flags.contains(&"home") {
        std::fs::create_dir_all(home.join("orca/workspaces")).unwrap();
    }
    if r.flags.contains(&"home-file") {
        std::fs::create_dir_all(home.join("orca")).unwrap();
        std::fs::write(home.join("orca/workspaces"), "x").unwrap();
    }
    let proc = tmp.join("proc");
    fake_proc(&proc, r.flags.contains(&"orca-ancestor"), r.flags.contains(&"orca-ancestor-exe"));
    let env = |k: &str| r.env.iter().find(|(n, _)| n == k).map(|(_, v)| v.replace("@self", HOSTNAME)).filter(|v| !v.trim().is_empty());
    Signals::gather(&env, &proc, Some(&home), HOSTNAME, 200)
}

#[test]
fn every_host_row_is_recognised_as_expected_in_process() {
    let mut bad = Vec::new();
    for r in rows() {
        let tmp = tempfile::tempdir().unwrap();
        let s = signals_of(&r, tmp.path());
        let (on, why) = recognise(&s);
        let host = Host { workstation: on, workstation_why: why, ..Host::default() };
        let got = match check("Bash", &json!({"command": "bun test"}), &host) {
            Ok(()) => 0,
            Err(e) => {
                assert!(e.message.contains("[R-C is active here:") && e.message.contains(why), "{}", e.message);
                2
            }
        };
        if got != r.want {
            bad.push(format!("want {} got {got} ({why}) :: {}", r.want, r.name));
        }
    }
    assert!(bad.is_empty(), "{} host row(s) wrong:\n{}", bad.len(), bad.join("\n"));
}

#[test]
fn the_host_table_covers_every_signal_and_both_outcomes() {
    let t = TABLE;
    for needle in ["WAYLAND_DISPLAY", "DISPLAY=:100", "XDG_SESSION_TYPE=wayland", "XDG_SESSION_TYPE=x11", "SSH_CONNECTION", "SSH_CLIENT", "SSH_TTY", "orca-ancestor", "TELOS_WORKSTATION_HOSTS", "TELOS_WORKSTATION=0", "TELOS_WORKSTATION=1"] {
        assert!(t.contains(needle), "no row for {needle}");
    }
}

#[test]
fn split_env_keeps_commas_inside_a_value() {
    assert_eq!(split_env("A=1,B=2,C"), vec![("A".into(), "1".into()), ("B".into(), "2,C".into())]);
}

#[test]
fn an_empty_hostname_never_matches_an_empty_list_entry() {
    let tmp = tempfile::tempdir().unwrap();
    let env = |k: &str| (k == "TELOS_WORKSTATION_HOSTS").then(|| ",".to_string());
    let s = Signals::gather(&env, tmp.path(), None, "", 1);
    assert!(!s.host_listed);
}
