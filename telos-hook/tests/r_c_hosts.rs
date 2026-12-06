//! R-C host recognition through the REAL `telos-hook` binary (Orca item 220, review round 2). Same rows as
//! `telos-harness/tests/r_c_hosts.rs` (`r_c_hosts.tsv`), minus the `orca-ancestor` rows (a process tree cannot be faked
//! for a child process). The environment is cleared and rebuilt from the row, so what decides is only what the row says:
//! a server-like fixture (no display session) must allow `bun test` when the variable is unset, a workstation-like one
//! must refuse it, `TELOS_WORKSTATION=0` is just an unknown value (no opt-out) and `=1` must refuse it anywhere. A refusal must carry
//! the `[owner-floor R-C]` tag and the one-line reason `[R-C is active here: ...]`.

use serde_json::json;
use std::io::Write;
use std::path::PathBuf;
use std::process::{Command, Stdio};

const TABLE: &str = include_str!("../../telos-harness/tests/r_c_hosts.tsv");

fn bin() -> PathBuf {
    std::env::var_os("TELOS_HOOK_UNDER_TEST").map(PathBuf::from).unwrap_or_else(|| PathBuf::from(env!("CARGO_BIN_EXE_telos-hook")))
}

fn split_env(s: &str) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = Vec::new();
    for part in s.split(',') {
        let pair = part.split_once('=').filter(|(k, _)| !k.is_empty() && k.chars().all(|c| c.is_ascii_uppercase() || c == '_'));
        if let Some((k, v)) = pair {
            out.push((k.to_string(), v.to_string()));
        } else if let Some(last) = out.last_mut() {
            last.1.push(',');
            last.1.push_str(part);
        }
    }
    out
}

#[test]
fn every_host_row_through_the_gate_binary() {
    let hostname = std::fs::read_to_string("/etc/hostname").unwrap_or_default().trim().to_string();
    let mut bad = Vec::new();
    let mut ran = 0;
    for (i, l) in TABLE.lines().filter(|l| !l.trim().is_empty() && !l.starts_with('#')).enumerate() {
        let c: Vec<&str> = l.split('\t').collect();
        let (want, name, flags, why) = (c[0].parse::<i32>().unwrap(), c[1], c[3], c[4]);
        if flags.contains("orca-ancestor") || flags.contains("orca-ancestor-exe") || (c[2].contains("@self") && hostname.is_empty()) {
            continue;
        }
        let home = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("r-c-hosts-{i}"));
        let _ = std::fs::remove_dir_all(&home);
        std::fs::create_dir_all(home.join("work")).unwrap();
        if flags.contains("home-file") {
            std::fs::create_dir_all(home.join("orca")).unwrap();
            std::fs::write(home.join("orca/workspaces"), "x").unwrap();
        }
        if flags.contains("home") && !flags.contains("home-file") {
            std::fs::create_dir_all(home.join("orca/workspaces")).unwrap();
        }
        let payload = json!({"tool_name": "Bash", "tool_input": {"command": "bun test"}, "cwd": home.join("work"), "session_id": "r-c-hosts"}).to_string();
        let mut cmd = Command::new(bin());
        cmd.arg("gate").env_clear().env("PATH", "/usr/bin:/bin").env("HOME", &home).env("TELOS_HARNESS_GATE", "off").current_dir(home.join("work")).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
        if c[2] != "-" {
            for (k, v) in split_env(c[2]) {
                if k != "HOME" {
                    cmd.env(k, v.replace("@self", &hostname));
                }
            }
        }
        let mut child = cmd.spawn().unwrap();
        let _ = child.stdin.take().unwrap().write_all(payload.as_bytes());
        let o = child.wait_with_output().unwrap();
        let text = format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr));
        let code = o.status.code().unwrap_or(-1);
        let tagged = text.contains("[owner-floor R-C]") && text.contains("[R-C is active here:") && (why == "-" || text.contains(why));
        ran += 1;
        if code != want || (want == 2 && !tagged) {
            bad.push(format!("want {want} got {code} (tag+reason {tagged}) :: {name}   [{}]", text.lines().next().unwrap_or("").chars().take(90).collect::<String>()));
        }
    }
    assert!(ran >= 30, "only {ran} rows ran");
    assert!(bad.is_empty(), "{} host row(s) wrong through the gate binary:\n{}", bad.len(), bad.join("\n"));
}
