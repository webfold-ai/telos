//! R-C regression table through the REAL `telos-hook` binary (Orca item 220).
//!
//! THE TABLE IS THE CONTROL: see the header of `telos-harness/tests/r_c_table.rs` (the rows are the same file,
//! `telos-harness/tests/r_c_table.tsv`). Item 220 is the second time in one day that a rule covered one command family
//! and not its siblings; the table lists every spelling and a rule change starts with a row that is red.
//!
//! Why a binary test as well as the in-process one: the in-crate tests of `owner_floor` call `check` with an INJECTED
//! `Host`, while the live gate builds its host from the environment and then goes on to other layers (read floor,
//! harness gate: "no harness for this key and `curl` is not read-only" exits 2 as well). Two probes that both exit 2 or
//! both exit 0 proved nothing about which layer decided. So here:
//!   * the environment is PINNED (env_clear, a fixture HOME, `TELOS_WORKSTATION=1`, `TELOS_HARNESS_GATE=off`, no lead or
//!     session-cap variables), so only the always-on floors can decide, never a missing harness;
//!   * a refusal must carry the `[owner-floor R-C]` tag, not just exit 2;
//!   * the same row goes through `gate` (the Claude Code hook), `harness check --runtime pi` and the in-process
//!     `owner_floor::check`, and the three must agree: a divergence test that fails if the harness and the live
//!     classifier ever test different rules.
//!
//! CANARY (item 220 review): R-C used to be inert on a runtime that did not get `TELOS_WORKSTATION=1`. It is now ON by
//! default on a recognised desktop (`r_c_hosts.tsv`) and stays inert on a host with no display session. This canary pins
//! the server-like case: unset, no display session, `bun test` is allowed, and a listed hostname turns it on (it was inert
//! on a runtime that did not get `TELOS_WORKSTATION=1` or a hostname listed in
//! `TELOS_WORKSTATION_HOSTS`). `~/.claude/settings.json` sets the variable for Claude Code; the codex config, the pi
//! settings and opencode were checked and set nothing, which is why the default recognition exists: those runtimes now
//! get R-C when their session is a desktop one. `unset_workstation_flag_is_a_canary` pins the facts.
//!
//! `TELOS_HOOK_UNDER_TEST=/path/to/telos-hook` runs the table against another build; `RC_REPORT=1` prints one line per
//! row (the re-probe receipt) and run with `--nocapture`.

use serde_json::json;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use telos_harness::owner_floor::{check, Host, RemoteBuild, RemoteBuildSource};

/// The table is the STRICT refusal contract; advisory is a separate table (r_c_remote_table.tsv).
const STRICT_POLICY: &str = r#"{"policy":"remote-build","owner":"test","mode":"strict","remote_builders":["build-host-a","build-host-b"]}"#;

const TABLE: &str = include_str!("../../telos-harness/tests/r_c_table.tsv");

fn rows() -> Vec<(i32, &'static str)> {
    TABLE
        .lines()
        .filter(|l| !l.trim().is_empty() && !l.starts_with('#'))
        .map(|l| {
            let (code, cmd) = l.split_once('\t').unwrap_or_else(|| panic!("row without a tab: {l:?}"));
            (code.trim().parse().unwrap(), unescape(cmd))
        })
        .collect()
}

fn bin() -> PathBuf {
    std::env::var_os("TELOS_HOOK_UNDER_TEST").map(PathBuf::from).unwrap_or_else(|| PathBuf::from(env!("CARGO_BIN_EXE_telos-hook")))
}

fn fixture() -> PathBuf {
    let home = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("r-c-table-home");
    std::fs::create_dir_all(home.join("work/.git")).unwrap();
    // The hook's binding record is the source of a bound session (never a tool argument).
    let binding = home.join(".pi/state/peregrine-governance");
    std::fs::create_dir_all(&binding).unwrap();
    std::fs::write(
        binding.join("binding.json"),
        r#"{"taskId":"orchestrate-active-pi-11-FJNEflstpE6xKp7tB2o4OR","sessionId":null,"cwd":"","verified":true,"at":"2026-12-18T00:00:00+00:00"}"#,
    )
    .unwrap();
    // a repository with a remote, so the harness gate has a key to look for (the stateful-layer test needs one)
    std::fs::write(home.join("work/.git/config"), "[core]\n bare = false\n[remote \"origin\"]\n url = https://example.invalid/synthetic/r-c-table.git\n").unwrap();
    home
}

struct Out {
    code: i32,
    text: String,
}

fn run(home: &Path, args: &[&str], stdin: Option<&str>, workstation: bool) -> Out {
    let mut c = Command::new(bin());
    c.args(args)
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .env("HOME", home)
        .env("TELOS_HARNESS_GATE", "off")
        .current_dir(home.join("work"))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    if workstation {
        c.env("TELOS_WORKSTATION", "1");
        c.env("TELOS_REMOTE_BUILD_POLICY_JSON", STRICT_POLICY);
    }
    let mut child = c.spawn().expect("spawn telos-hook");
    {
        let mut si = child.stdin.take().unwrap();
        let _ = si.write_all(stdin.unwrap_or("").as_bytes());
    }
    let o = child.wait_with_output().unwrap();
    Out { code: o.status.code().unwrap_or(-1), text: format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr)) }
}

fn via_gate(home: &Path, cmd: &str, workstation: bool) -> Out {
    let payload = json!({"tool_name": "Bash", "tool_input": {"command": cmd}, "cwd": home.join("work"), "session_id": "r-c-table"}).to_string();
    run(home, &["gate"], Some(&payload), workstation)
}

fn via_pi(home: &Path, cmd: &str, workstation: bool) -> Out {
    let input = json!({"command": cmd, "cwd": home.join("work"), "bound_task": BOUND_TASK}).to_string();
    run(home, &["harness", "check", "--runtime", "pi", "--tool", "bash", "--input", &input], None, workstation)
}

fn in_process(cmd: &str) -> i32 {
    let strict = RemoteBuild::parse(STRICT_POLICY, RemoteBuildSource::Default).unwrap();
    match check("Bash", &json!({ "command": cmd }), &Host { workstation: true, remote_build: strict, ..Host::default() }) {
        Ok(()) => 0,
        Err(_) => 2,
    }
}

const TAG: &str = "[owner-floor R-C]";
const BOUND_TASK: &str = "orchestrate-active-pi-11-FJNEflstpE6xKp7tB2o4OR";
/// The Rust destructive-command floor's tag (T4): always on, on both seams, judged on the command position.
const DESTRUCTIVE_TAG: &str = "[harness] blocked (destructive-command)";

/// The table's wrapper rows that the destructive floor owns on the seams since T4: a command whose first word is
/// the privilege wrapper. The wrapper itself was never R-C's to judge - the rows exist to show R-C reads THROUGH
/// it (`sudo bun test` is a JS run) - and on main the gate's `authorize` refused the wrapper only behind the task
/// key while the Pi seam never reached that half. Since T4 both seams refuse it always (rank 0, like the read
/// floor), so through the binaries these rows exit 2 with the destructive tag, on or off the workstation, while
/// R-C's own classification of them - the in-process check - is the row's `want`, unchanged.
fn destructive_wrapper_row(cmd: &str) -> bool {
    let first = cmd.split_whitespace().next().unwrap_or("");
    first == "sudo"
}

#[test]
fn every_row_has_the_expected_exit_through_the_gate_binary_with_the_rc_tag() {
    let home = fixture();
    let report = std::env::var_os("RC_REPORT").is_some();
    let mut bad = Vec::new();
    for (want, cmd) in rows() {
        let o = via_gate(&home, cmd, true);
        let tagged = o.text.contains(TAG);
        if report {
            println!("gate exit={} want={} rc_tag={} :: {}", o.code, want, tagged, cmd.replace('\n', "\\n"));
        }
        let ok = if destructive_wrapper_row(cmd) {
            o.code == 2 && o.text.contains(DESTRUCTIVE_TAG)
        } else {
            o.code == want && (want == 0 || tagged)
        };
        if !ok {
            bad.push(format!(
                "want {want} got {} (R-C tag {tagged}) :: {cmd}   [{}]",
                o.code,
                o.text
                    .lines()
                    .next()
                    .unwrap_or("")
                    .chars()
                    .take(110)
                    .collect::<String>()
            ));
        }
    }
    assert!(
        bad.is_empty(),
        "{} row(s) wrong through the gate binary:\n{}",
        bad.len(),
        bad.join("\n")
    );
}

#[test]
fn gate_pi_and_in_process_check_agree_on_every_row() {
    let home = fixture();
    let mut bad = Vec::new();
    for (want, cmd) in rows() {
        let g = via_gate(&home, cmd, true).code;
        let p = via_pi(&home, cmd, true).code;
        let i = in_process(cmd);
        // A wrapper row: the two seams agree on the destructive floor's refusal, and R-C's own verdict is the row's.
        let ok = if destructive_wrapper_row(cmd) { g == p && p == 2 && i == want } else { g == p && p == i };
        if !ok {
            bad.push(format!("gate={g} pi={p} in-process={i} :: {cmd}"));
        }
    }
    assert!(bad.is_empty(), "the entry points diverge on {} row(s):\n{}", bad.len(), bad.join("\n"));
}

#[test]
fn off_the_workstation_every_row_exits_0_through_both_entry_points_except_a_policy_write() {
    let home = fixture();
    let mut bad = Vec::new();
    for (want, cmd) in rows() {
        // Always on, off the workstation: the remote-build policy write-target check (R-C's) and the destructive
        // floor's refusal of the wrapper rows (not R-C's). Every other R-C row is inert off the workstation.
        let expect = if (want == 2 && cmd.contains("remote-build-policy.json")) || destructive_wrapper_row(cmd) { 2 } else { 0 };
        let g = via_gate(&home, cmd, false);
        let p = via_pi(&home, cmd, false);
        if g.code != expect || p.code != expect {
            bad.push(format!(
                "want {expect} gate={} pi={} :: {cmd}   [{}]",
                g.code,
                p.code,
                g.text.lines().next().unwrap_or("")
            ));
        }
    }
    assert!(
        bad.is_empty(),
        "R-C must be inert off the workstation (except the policy write):\n{}",
        bad.join("\n")
    );
}

#[test]
fn a_stateful_layer_cannot_masquerade_as_the_rule() {
    // Without TELOS_HARNESS_GATE=off a key with no harness refuses `curl -s` (not read-only) with exit 2, the same exit
    // an R-C refusal has. The tag is what tells the layers apart, and R-C itself allows `curl -s`.
    let home = fixture();
    let payload = json!({"tool_name": "Bash", "tool_input": {"command": "curl -s https://example.org/x"}, "cwd": home.join("work"), "session_id": "r-c-table-no-harness"}).to_string();
    let mut c = Command::new(bin());
    c.arg("gate").env_clear().env("PATH", "/usr/bin:/bin").env("HOME", &home).env("TELOS_WORKSTATION", "1").current_dir(home.join("work")).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
    let mut child = c.spawn().unwrap();
    let _ = child.stdin.take().unwrap().write_all(payload.as_bytes());
    let o = child.wait_with_output().unwrap();
    let text = format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr));
    assert_eq!(o.status.code(), Some(2), "{text}");
    assert!(text.contains("[harness] blocked (no-harness)"), "{text}");
    assert!(!text.contains(TAG), "an R-C tag on a command R-C allows: {text}");
}

#[test]
fn unset_workstation_flag_is_a_canary() {
    let home = fixture();
    // 1. no TELOS_WORKSTATION, no host list: `bun test` goes through. This is the known hole, pinned on purpose.
    let g = via_gate(&home, "bun test", false);
    assert_eq!(g.code, 0, "a host with no display session must stay allowed when the variable is unset: {}", g.text);
    // 2. the hostname route: TELOS_WORKSTATION_HOSTS naming this machine's /etc/hostname turns R-C on without the flag.
    let host = std::fs::read_to_string("/etc/hostname").unwrap_or_default();
    if host.trim().is_empty() {
        return; // no /etc/hostname on this machine: nothing to pin
    }
    let payload = json!({"tool_name": "Bash", "tool_input": {"command": "bun test"}, "cwd": home.join("work"), "session_id": "r-c-table"}).to_string();
    let mut c = Command::new(bin());
    c.arg("gate").env_clear().env("PATH", "/usr/bin:/bin").env("HOME", &home).env("TELOS_HARNESS_GATE", "off").env("TELOS_WORKSTATION_HOSTS", host.trim()).env("TELOS_REMOTE_BUILD_POLICY_JSON", STRICT_POLICY).current_dir(home.join("work")).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
    let mut child = c.spawn().unwrap();
    let _ = child.stdin.take().unwrap().write_all(payload.as_bytes());
    let o = child.wait_with_output().unwrap();
    let text = format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr));
    assert_eq!(o.status.code(), Some(2), "{text}");
    assert!(text.contains(TAG), "{text}");
}

/// A row is one line; the two characters `\n` stand for a newline and `\t` for a tab (heredoc rows).
fn unescape(cmd: &'static str) -> &'static str {
    if cmd.contains("\\n") || cmd.contains("\\t") {
        Box::leak(cmd.replace("\\n", "\n").replace("\\t", "\t").into_boxed_str())
    } else {
        cmd
    }
}
