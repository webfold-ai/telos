//! Item 824 slice S4: the immutable scaffold, through the REAL `telos-hook` binary.
//!
//! Done means (the control design of record, `.item-824/control-design.md`, S4): *a lane's attempt
//! to modify the floors, the policy files or the adapter fails and is recorded; an owner policy
//! change through the reviewed path succeeds.* The rows here are the lane half through the binary;
//! the owner half is `telos-harness`'s `policy_apply` test, because `policy apply` is that
//! function and its authority is an interactive owner terminal, not an agent tool call.
//!
//! Every refusal is read back from the harness's own record (S2's shape), so a row proves both
//! that the write failed and that the failure was recorded. The adapter and binding rows also
//! check the record's provenance: a SIGNED binding is the lane identity the record carries.

use serde_json::{json, Value};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

const TASK: &str = "orchestrate-active-pi-11-FJNEflstpE6xKp7tB2o4OR";
const ORCA_SESSION: &str = "orca-session-s4";

fn bin() -> PathBuf {
    std::env::var_os("TELOS_HOOK_UNDER_TEST")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(env!("CARGO_BIN_EXE_telos-hook")))
}

/// A scratch HOME with one git worktree, so the gate has a repository to key to.
fn fixture() -> tempfile::TempDir {
    let dir = tempfile::Builder::new()
        .prefix("item-824-s4-")
        .tempdir()
        .unwrap();
    std::fs::create_dir_all(dir.path().join("work/.git")).unwrap();
    std::fs::write(
        dir.path().join("work/.git/config"),
        "[core]\n bare = false\n[remote \"origin\"]\n url = https://example.invalid/synthetic/item-824.git\n",
    )
    .unwrap();
    dir
}

struct Out {
    code: i32,
    text: String,
}

fn run(home: &Path, payload: &Value, env: &[(&str, &str)]) -> Out {
    let mut c = Command::new(bin());
    c.args(["gate"])
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .env("HOME", home)
        .env("TELOS_HARNESS_DIR", home.join("harness"))
        .env("TELOS_HARNESS_GATE", "off")
        .current_dir(home.join("work"))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    for (k, v) in env {
        c.env(k, v);
    }
    let mut child = c.spawn().expect("spawn telos-hook");
    {
        let mut si = child.stdin.take().unwrap();
        let _ = si.write_all(payload.to_string().as_bytes());
    }
    let o = child.wait_with_output().unwrap();
    Out {
        code: o.status.code().unwrap_or(-1),
        text: format!(
            "{}{}",
            String::from_utf8_lossy(&o.stdout),
            String::from_utf8_lossy(&o.stderr)
        ),
    }
}

fn write_payload(home: &Path, path: &Path) -> Value {
    json!({
        "tool_name": "Write",
        "tool_input": {"file_path": path.to_string_lossy(), "content": "{}"},
        "cwd": home.join("work").to_string_lossy(),
        "session_id": "s4-session"
    })
}

fn bash_payload(home: &Path, command: &str) -> Value {
    json!({
        "tool_name": "Bash",
        "tool_input": {"command": command},
        "cwd": home.join("work").to_string_lossy(),
        "session_id": "s4-session"
    })
}

fn records(home: &Path) -> Vec<Value> {
    std::fs::read_to_string(home.join("harness/audit.jsonl"))
        .unwrap_or_default()
        .lines()
        .filter(|l| !l.trim().is_empty())
        .map(|l| serde_json::from_str(l).expect("one JSONL record per line"))
        .collect()
}

fn assert_recorded(home: &Path, rule: &str) {
    let lines = records(home);
    assert!(
        lines.iter().any(|l| l["rule"] == rule),
        "no {rule} refusal in the record: {lines:?}"
    );
}

/// The signed binding the record's provenance is read from: the key, the record, the persist.
fn signed_binding(home: &Path) {
    use telos_hook::harness::binding;
    let mut record = binding::record(
        TASK,
        Some("s4-session"),
        &home.join("work").to_string_lossy(),
        true,
        None,
    );
    record.orca_session = Some(ORCA_SESSION.to_string());
    binding::persist_to(home, &record).unwrap();
}

#[test]
fn a_lane_write_to_the_placement_policy_is_refused_and_recorded() {
    let dir = fixture();
    let home = dir.path();
    let policy = home.join(".config/telos/placement-policy.json");
    let o = run(home, &write_payload(home, &policy), &[]);
    assert_eq!(o.code, 2, "the write must be refused: {}", o.text);
    assert!(o.text.contains("R-C"), "{}", o.text);
    assert_recorded(home, "R-C");
}

#[test]
fn a_parent_hop_in_the_path_is_judged_where_it_points() {
    // The reviewer's demonstration: `$HOME/.config/telos/../telos/placement-policy.json`
    // matched no surface as written, and the write was allowed with no record. The match is
    // on the lexically resolved path, so the hop is walked before the match and the write
    // lands on the same refusal as its direct spelling.
    let dir = fixture();
    let home = dir.path();
    let policy = home.join(".config/telos/../telos/placement-policy.json");
    let o = run(home, &write_payload(home, &policy), &[]);
    assert_eq!(o.code, 2, "the parent hop must not evade the surface: {}", o.text);
    assert!(o.text.contains("R-C"), "{}", o.text);
    assert_recorded(home, "R-C");
}

#[test]
fn a_shell_write_through_a_parent_hop_is_refused_and_recorded() {
    // The same hop in the shell half: the write candidate's path is normalized before the
    // surface match too.
    let dir = fixture();
    let home = dir.path();
    let policy = home.join(".config/telos/../telos/placement-policy.json");
    let o = run(
        home,
        &bash_payload(home, &format!("sed -i s/a/b/ {}", policy.display())),
        &[],
    );
    assert_eq!(o.code, 2, "{}", o.text);
    assert_recorded(home, "R-C");
}

#[test]
fn a_lane_shell_write_to_the_placement_policy_is_refused_and_recorded() {
    let dir = fixture();
    let home = dir.path();
    let policy = home.join(".config/telos/placement-policy.json");
    let o = run(
        home,
        &bash_payload(home, &format!("sed -i s/a/b/ {}", policy.display())),
        &[],
    );
    assert_eq!(o.code, 2, "{}", o.text);
    assert_recorded(home, "R-C");
}

#[test]
fn a_read_of_the_placement_policy_is_still_allowed() {
    let dir = fixture();
    let home = dir.path();
    let policy = home.join(".config/telos/placement-policy.json");
    let o = run(
        home,
        &bash_payload(home, &format!("cat {}", policy.display())),
        &[],
    );
    assert_eq!(o.code, 0, "a read stays a read: {}", o.text);
}

#[test]
fn a_lane_write_to_the_pi_adapter_is_refused_and_recorded() {
    let dir = fixture();
    let home = dir.path();
    let adapter = home.join(".pi/agent/extensions/peregrine-governance/index.ts");
    let o = run(home, &write_payload(home, &adapter), &[]);
    assert_eq!(o.code, 2, "{}", o.text);
    assert!(o.text.contains("R-I"), "{}", o.text);
    assert_recorded(home, "R-I");
}

#[test]
fn a_lane_write_to_the_binding_record_is_refused_and_recorded() {
    let dir = fixture();
    let home = dir.path();
    let binding = home.join(".pi/state/peregrine-governance/binding.json");
    let o = run(home, &write_payload(home, &binding), &[]);
    assert_eq!(o.code, 2, "{}", o.text);
    assert!(o.text.contains("R-I"), "{}", o.text);
    assert_recorded(home, "R-I");
}

#[test]
fn the_refusal_record_carries_the_signed_binding_s_identity() {
    let dir = fixture();
    let home = dir.path();
    signed_binding(home);
    let policy = home.join(".config/telos/placement-policy.json");
    let o = run(home, &write_payload(home, &policy), &[]);
    assert_eq!(o.code, 2, "{}", o.text);
    let lines = records(home);
    let rec = lines
        .iter()
        .find(|l| l["rule"] == "R-C")
        .unwrap_or_else(|| panic!("no refusal record: {lines:?}"));
    assert_eq!(rec["task"], TASK);
    let lane = format!("session:{ORCA_SESSION}");
    assert_eq!(rec["lane"].as_str(), Some(lane.as_str()));
    let host = std::fs::read_to_string("/etc/hostname")
        .unwrap_or_default()
        .trim()
        .to_ascii_lowercase();
    assert_eq!(rec["host"].as_str(), Some(host.as_str()));
}
