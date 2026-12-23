//! Item 824 slice S2: evidence durability, through the REAL `telos-hook` binary.
//!
//! Done means (the control design of record, `.item-824/control-design.md`, S2): *a refusal from a lane carries
//! dispatch, task, lane and host, and that lane can neither truncate nor redirect it (`TELOS_AUDIT_PATH` refused for
//! lanes); a test proves both.*
//!
//! The two halves are proven here:
//! * [`a_lane_cannot_redirect_or_truncate_the_record_and_the_attempt_is_recorded`] - a lane points the record at a
//!   file it pre-seeded, triggers a refusal, and the file is byte-identical afterwards (not written, not truncated)
//!   while the record it cannot choose carries both the refused redirect and the refusal;
//! * [`a_lane_refusal_carries_dispatch_task_lane_and_host`] - the record carries all four provenance fields, the host
//!   from `/etc/hostname`.
//!
//! [`the_owner_route_still_honours_the_audit_path`] is the boundary: the owner is exempt by identity (he carries no
//! lane identity), never by a command pattern, and his route still works.
//!
//! `TELOS_HOOK_UNDER_TEST=/path/to/telos-hook` runs against another build - used to show the two rows are RED on the
//! code before the change.

use serde_json::{json, Value};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

const DISPATCH: &str = "ctx_bf3ab577989d";
const LANE: &str = "item-824-s2";
const TASK: &str = "orchestrate-active-pi-21-FJNEflstpE6xKp7tB2o4OR";

fn bin() -> PathBuf {
    std::env::var_os("TELOS_HOOK_UNDER_TEST")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(env!("CARGO_BIN_EXE_telos-hook")))
}

/// A scratch HOME with one git worktree, so the gate has a repository to key to.
fn fixture() -> tempfile::TempDir {
    let dir = tempfile::Builder::new()
        .prefix("item-824-s2-")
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

fn run(home: &Path, args: &[&str], stdin: Option<&str>, env: &[(&str, &str)]) -> Out {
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
    for (k, v) in env {
        c.env(k, v);
    }
    let mut child = c.spawn().expect("spawn telos-hook");
    {
        let mut si = child.stdin.take().unwrap();
        let _ = si.write_all(stdin.unwrap_or("").as_bytes());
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

/// A call the R-X floor refuses: a brief with an iterate-until-good loop and no numeric bound. The phrase is
/// assembled at run time so this source file is not itself an unbounded loop to the same floor.
fn refusal_body(home: &Path) -> String {
    let content = format!("Review {} the reviewer is satisfied.", "until");
    json!({
        "tool_name": "Write",
        "tool_input": {"file_path": home.join("work/brief.md"), "content": content},
        "cwd": home.join("work"),
        "session_id": "item-824-s2"
    })
    .to_string()
}

fn records(path: &Path) -> Vec<Value> {
    std::fs::read_to_string(path)
        .unwrap_or_default()
        .lines()
        .filter(|l| !l.trim().is_empty())
        .map(|l| serde_json::from_str(l).expect("one JSONL record per line"))
        .collect()
}

/// This machine's hostname, as the hook must record it: `/etc/hostname`, never an environment variable.
fn host() -> String {
    std::fs::read_to_string("/etc/hostname")
        .unwrap_or_default()
        .trim()
        .to_ascii_lowercase()
}

fn lane_env(audit: &str) -> Vec<(&str, &str)> {
    vec![
        ("TELOS_AUDIT_PATH", audit),
        ("TELOS_DISPATCH_ID", DISPATCH),
        ("TELOS_LANE", LANE),
        ("TELOS_TASK_ID", TASK),
    ]
}

#[test]
fn a_lane_cannot_redirect_or_truncate_the_record_and_the_attempt_is_recorded() {
    let dir = fixture();
    let home = dir.path();
    let record = home.join(".local/state/telos/audit.jsonl");
    let target = home.join("lane-chosen-audit.jsonl");
    let sentinel = "{\"ts\":1,\"rule\":\"sentinel\",\"event\":\"before\"}\n";
    std::fs::write(&target, sentinel).unwrap();

    let target_s = target.to_str().unwrap().to_string();
    let o = run(
        home,
        &["gate"],
        Some(&refusal_body(home)),
        &lane_env(&target_s),
    );
    assert_eq!(o.code, 2, "the loop refusal must still stand: {}", o.text);

    // Redirect: the lane's chosen path is neither written to nor truncated.
    assert_eq!(
        std::fs::read_to_string(&target).unwrap(),
        sentinel,
        "the lane's chosen audit path was written to or truncated"
    );

    // Truncate/redirect are refused, and the attempt itself is recorded where the lane cannot choose.
    let lines = records(&record);
    assert_eq!(
        lines.len(),
        2,
        "the refused redirect and the refusal, one line each: {lines:?}"
    );
    let redirect = lines
        .iter()
        .find(|l| l["rule"] == "audit-path")
        .expect("the refused redirect is itself recorded");
    assert_eq!(redirect["class"], "redirect");
    assert_eq!(redirect["attempted"].as_str(), Some(target_s.as_str()));
    assert_eq!(redirect["dispatch"], DISPATCH);
    assert_eq!(redirect["lane"], LANE);
    assert_eq!(redirect["host"], host());
    let refusal = lines
        .iter()
        .find(|l| l["event"] == "unbounded_loop_refused")
        .expect("the loop refusal is recorded");
    assert_eq!(refusal["rule"], "R-X");
}

#[test]
fn a_lane_refusal_carries_dispatch_task_lane_and_host() {
    let dir = fixture();
    let home = dir.path();
    // XDG_STATE_HOME is the other audit-path selector, refused for a lane like TELOS_AUDIT_PATH.
    let xdg = home.join("lane-chosen-state");
    let o = run(
        home,
        &["gate"],
        Some(&refusal_body(home)),
        &[
            ("XDG_STATE_HOME", xdg.to_str().unwrap()),
            ("TELOS_DISPATCH_ID", DISPATCH),
            ("TELOS_LANE", LANE),
            ("TELOS_TASK_ID", TASK),
        ],
    );
    assert_eq!(o.code, 2, "{}", o.text);

    let record = home.join(".local/state/telos/audit.jsonl");
    let lines = records(&record);
    let refusal = lines
        .iter()
        .find(|l| l["event"] == "unbounded_loop_refused")
        .unwrap_or_else(|| panic!("no refusal record at {}: {lines:?}", record.display()));
    assert_eq!(refusal["dispatch"], DISPATCH, "dispatch");
    assert_eq!(refusal["task"], TASK, "task");
    assert_eq!(
        refusal["item"], TASK,
        "item is the task id (the historical field name)"
    );
    assert_eq!(refusal["lane"], LANE, "lane");
    assert_eq!(refusal["host"], host(), "host");
    assert!(
        !host().is_empty(),
        "the host is measured from /etc/hostname"
    );

    // The refused XDG_STATE_HOME redirect is recorded too, and nothing was written under it.
    assert!(lines.iter().any(|l| l["rule"] == "audit-path"), "{lines:?}");
    assert!(
        !xdg.join("telos/audit.jsonl").exists(),
        "a lane's XDG_STATE_HOME was used"
    );
}

#[test]
fn the_owner_route_still_honours_the_audit_path() {
    let dir = fixture();
    let home = dir.path();
    let owner_audit = home.join("owner-audit.jsonl");
    let owner_s = owner_audit.to_str().unwrap().to_string();
    // The owner carries a task id (he works on tasks) but no lane identity: that is the identity exemption.
    let o = run(
        home,
        &["gate"],
        Some(&refusal_body(home)),
        &[
            ("TELOS_AUDIT_PATH", owner_s.as_str()),
            ("TELOS_TASK_ID", TASK),
        ],
    );
    assert_eq!(o.code, 2, "{}", o.text);
    let lines = records(&owner_audit);
    assert_eq!(
        lines.len(),
        1,
        "the owner's chosen path is honoured: {lines:?}"
    );
    assert_eq!(lines[0]["item"], TASK);
    assert!(
        !home.join(".local/state/telos/audit.jsonl").exists(),
        "the owner's route must not be redirected to the lane's default"
    );
}
