//! R-C remote-build table through the REAL `telos-hook` binary (Orca item 495, fix round 2).
//!
//! The rows are `telos-harness/tests/r_c_remote_table.tsv`: DEFAULT (recognised workstation, no policy) must still be
//! item 220's STRICT, STRICT is an owner policy, and OFF is a host that is not a recognised workstation (R-C inert).
//! ADVISORY is not reachable here: only a root-owned file under /etc may select it.

use serde_json::json;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};

const TABLE: &str = include_str!("../../telos-harness/tests/r_c_remote_table.tsv");

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    Default,
    Strict,
    Off,
}

fn rows() -> Vec<(Mode, i32, &'static str)> {
    TABLE
        .lines()
        .filter(|l| !l.trim().is_empty() && !l.starts_with('#'))
        .map(|l| {
            let mut it = l.splitn(3, '\t');
            let mode = match it.next().unwrap() {
                "default" => Mode::Default,
                "strict" => Mode::Strict,
                "off" => Mode::Off,
                other => panic!("bad mode {other:?}"),
            };
            (mode, it.next().unwrap().trim().parse().unwrap(), it.next().unwrap())
        })
        .collect()
}

fn bin() -> PathBuf {
    std::env::var_os("TELOS_HOOK_UNDER_TEST").map(PathBuf::from).unwrap_or_else(|| PathBuf::from(env!("CARGO_BIN_EXE_telos-hook")))
}

/// A per-run scratch home under the test target tmp, removed when the test ends.
///
/// The name carries the process id, a per-process counter and the clock, so a second run of the
/// binary never reuses a first run's files: the hook writes state into HOME, and a fixed shared
/// directory made the second run read the first one's (Orca item 794; the PR 53 review's
/// pass-then-fail on a re-run).
struct ScratchHome(PathBuf);

impl ScratchHome {
    fn new(label: &str) -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("the clock is after the epoch")
            .as_nanos();
        let home = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!(
            "r-c-remote-table-home-{label}-{}-{n}-{nanos}",
            std::process::id()
        ));
        std::fs::create_dir_all(&home).unwrap();
        Self(home)
    }
}

impl std::ops::Deref for ScratchHome {
    type Target = Path;

    fn deref(&self) -> &Path {
        &self.0
    }
}

impl Drop for ScratchHome {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn fixture(label: &str) -> ScratchHome {
    let home = ScratchHome::new(label);
    std::fs::create_dir_all(home.join("work/.git")).unwrap();
    // The hook's binding record is the source of a bound session (never a tool argument).
    let binding = home.join(".pi/state/peregrine-governance");
    std::fs::create_dir_all(&binding).unwrap();
    std::fs::write(
        binding.join("binding.json"),
        r#"{"taskId":"orchestrate-active-pi-11-FJNEflstpE6xKp7tB2o4OR","sessionId":null,"cwd":"","verified":true,"at":"2026-12-18T00:00:00+00:00"}"#,
    )
    .unwrap();
    std::fs::write(home.join("work/.git/config"), "[core]\n bare = false\n[remote \"origin\"]\n url = https://example.invalid/synthetic/r-c-remote-table.git\n").unwrap();
    home
}

fn run(home: &Path, args: &[&str], stdin: Option<&str>, mode: Mode) -> (i32, String) {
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
    match mode {
        Mode::Off => {}
        Mode::Default => {
            c.env("TELOS_WORKSTATION", "1");
        }
        Mode::Strict => {
            c.env("TELOS_WORKSTATION", "1");
            c.env("TELOS_REMOTE_BUILD_POLICY_JSON", r#"{"policy":"remote-build","owner":"test","mode":"strict","remote_builders":["build-host-a","build-host-b"]}"#);
        }
    }
    let mut child = c.spawn().expect("spawn telos-hook");
    {
        let mut si = child.stdin.take().unwrap();
        let _ = si.write_all(stdin.unwrap_or("").as_bytes());
    }
    let o = child.wait_with_output().unwrap();
    (o.status.code().unwrap_or(-1), format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr)))
}

fn via_gate(home: &Path, cmd: &str, mode: Mode) -> (i32, String) {
    let payload = json!({"tool_name": "Bash", "tool_input": {"command": cmd}, "cwd": home.join("work"), "session_id": "r-c-remote-table"}).to_string();
    run(home, &["gate"], Some(&payload), mode)
}

fn via_pi(home: &Path, cmd: &str, mode: Mode) -> (i32, String) {
    let input = json!({"command": cmd, "cwd": home.join("work"), "bound_task": BOUND_TASK}).to_string();
    run(home, &["harness", "check", "--runtime", "pi", "--tool", "bash", "--input", &input], None, mode)
}

const TAG: &str = "[owner-floor R-C]";
const BOUND_TASK: &str = "orchestrate-active-pi-11-FJNEflstpE6xKp7tB2o4OR";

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
fn every_row_has_the_expected_exit_through_the_real_binary() {
    let home = fixture("rows");
    let mut bad = Vec::new();
    for (mode, want, cmd) in rows() {
        let (code, text) = via_gate(&home, cmd, mode);
        let tagged = text.contains(TAG);
        if code != want || (want == 2 && !tagged) {
            bad.push(format!("want {want} got {code} (tag {tagged}) :: {cmd}"));
        }
        if mode != Mode::Off && want == 2 && is_local_build(cmd) && !text.contains("cargo remote --") {
            bad.push(format!("refusal without the sanctioned command :: {cmd}"));
        }
    }
    assert!(bad.is_empty(), "{} row(s) wrong through the binary:\n{}", bad.len(), bad.join("\n"));
}

#[test]
fn gate_and_pi_agree_on_every_row() {
    let home = fixture("agree");
    let mut bad = Vec::new();
    for (mode, _, cmd) in rows() {
        let g = via_gate(&home, cmd, mode).0;
        let p = via_pi(&home, cmd, mode).0;
        if g != p {
            bad.push(format!("gate={g} pi={p} :: {cmd}"));
        }
    }
    assert!(bad.is_empty(), "the entry points diverge on {} row(s):\n{}", bad.len(), bad.join("\n"));
}

/// Run the gate with the pinned fixture environment plus an optional XDG config dir and policy env.
fn run_extra(home: &Path, cmd: &str, xdg: Option<&Path>, policy_env: Option<&str>) -> (i32, String) {
    let payload = json!({"tool_name": "Bash", "tool_input": {"command": cmd}, "cwd": home.join("work"), "session_id": "r-c-remote-extra"}).to_string();
    let mut c = Command::new(bin());
    c.arg("gate")
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .env("HOME", home)
        .env("TELOS_HARNESS_GATE", "off")
        .env("TELOS_WORKSTATION", "1")
        .current_dir(home.join("work"))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    if let Some(x) = xdg {
        c.env("XDG_CONFIG_HOME", x);
    }
    if let Some(p) = policy_env {
        c.env("TELOS_REMOTE_BUILD_POLICY_JSON", p);
    }
    let mut child = c.spawn().expect("spawn telos-hook");
    {
        let mut si = child.stdin.take().unwrap();
        let _ = si.write_all(payload.as_bytes());
    }
    let o = child.wait_with_output().unwrap();
    (o.status.code().unwrap_or(-1), format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr)))
}

#[test]
fn a_user_owned_policy_or_the_environment_can_never_select_advisory() {
    use std::os::unix::fs::PermissionsExt;
    let home = fixture("advisory");
    let xdg = home.join(".config");
    let dir = xdg.join("telos");
    std::fs::create_dir_all(&dir).unwrap();
    let policy = dir.join("remote-build-policy.json");
    let advisory = r#"{"policy":"remote-build","owner":"test","mode":"advisory"}"#;
    std::fs::write(&policy, advisory).unwrap();
    std::fs::set_permissions(&policy, std::fs::Permissions::from_mode(0o600)).unwrap();
    let (code, text) = run_extra(&home, "cargo build", Some(&xdg), None);
    assert_eq!(code, 2, "a user-owned advisory policy must not weaken: {text}");
    assert!(text.contains("item 220"), "{text}");
    // world-writable is ignored with a printed reason
    std::fs::set_permissions(&policy, std::fs::Permissions::from_mode(0o666)).unwrap();
    let (code, text) = run_extra(&home, "cargo build", Some(&xdg), None);
    assert_eq!(code, 2, "{text}");
    assert!(text.contains("group- or world-writable"), "{text}");
    // a symlink is refused everywhere, even at the policy path and pointing at a valid file
    let real = dir.join("real-policy.json");
    std::fs::write(&real, advisory).unwrap();
    std::fs::set_permissions(&real, std::fs::Permissions::from_mode(0o600)).unwrap();
    let _ = std::fs::remove_file(&policy);
    std::os::unix::fs::symlink(&real, &policy).unwrap();
    let (code, text) = run_extra(&home, "cargo build", Some(&xdg), None);
    assert_eq!(code, 2, "{text}");
    assert!(text.contains("symlink"), "{text}");
    // the environment override can only strengthen
    let (code, text) = run_extra(&home, "cargo build", None, Some(advisory));
    assert_eq!(code, 2, "an advisory environment override must not weaken: {text}");
    // and a strict environment override is honoured
    let (code, _) = run_extra(&home, "cargo build", None, Some(r#"{"policy":"remote-build","owner":"test","mode":"strict","remote_builders":["build-host-a","build-host-b"]}"#));
    assert_eq!(code, 2);
}
