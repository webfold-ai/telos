//! Item 824 slice S2, fix round for PR 60: evidence durability, through the REAL `telos-hook` binary.
//!
//! Done means (the control design of record, `.item-824/control-design.md`, S2): *a refusal from a lane carries
//! dispatch, task, lane and host, and that lane can neither truncate nor redirect it (`TELOS_AUDIT_PATH` refused for
//! lanes); a test proves both.* The independent review added four findings; the rows below are the two halves and
//! the review's demonstrations:
//!
//! * [`a_lane_cannot_redirect_or_truncate_the_record_and_the_attempt_is_recorded`] - a caller points the record at a
//!   file it pre-seeded, triggers a refusal, and the file is byte-identical afterwards while the record it cannot
//!   choose carries both the refused redirect and the refusal;
//! * [`a_process_that_clears_or_forges_the_lane_identity_cannot_take_the_owner_route`] - the review's demonstration:
//!   with `TELOS_LANE`/`TELOS_DISPATCH_ID` cleared and `HOME`, `XDG_STATE_HOME` and `TELOS_AUDIT_PATH` all pointed
//!   where the caller wants, the record still lands where the harness put it;
//! * [`the_provenance_is_harness_derived_not_caller_claimed`] - the dispatch, task and lane variables set to
//!   arbitrary values do not change what the record says: the task comes from the hook's own binding, the dispatch
//!   and the lane are `unknown` because no harness-side fact establishes them;
//! * [`a_process_with_no_lane_identity_still_gets_its_refusal_recorded`] - the route itself still works.
//!
//! `TELOS_HOOK_UNDER_TEST=/path/to/telos-hook` runs against another build - used to show the rows are RED on the
//! code before the change.

use serde_json::{json, Value};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

const TASK_FROM_BINDING: &str = "item-824-s2-binding";
const FORGED_DISPATCH: &str = "ctx_forged";
const FORGED_LANE: &str = "lane-forged";
const FORGED_TASK: &str = "item-forged";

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

/// The harness's own state root, which is where the record goes.
fn harness(home: &Path) -> PathBuf {
    home.join("harness")
}

fn record(home: &Path) -> PathBuf {
    harness(home).join("audit.jsonl")
}

fn bind_task(home: &Path, task: &str) {
    let dir = home.join(".pi/state/peregrine-governance");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("binding.json"),
        json!({
            "taskId": task,
            "sessionId": "s2-session",
            "cwd": home.join("work"),
            "verified": true,
            "at": "2026-12-23T00:00:00+00:00",
        })
        .to_string(),
    )
    .unwrap();
}

#[test]
fn a_lane_cannot_redirect_or_truncate_the_record_and_the_attempt_is_recorded() {
    let dir = fixture();
    let home = dir.path();
    let harness_s = harness(home);
    let target = home.join("lane-chosen-audit.jsonl");
    let sentinel = "{\"ts\":1,\"rule\":\"sentinel\",\"event\":\"before\"}\n";
    std::fs::write(&target, sentinel).unwrap();
    let target_s = target.to_str().unwrap().to_string();

    let o = run(
        home,
        &["gate"],
        Some(&refusal_body(home)),
        &[
            ("TELOS_HARNESS_DIR", harness_s.to_str().unwrap()),
            ("TELOS_AUDIT_PATH", &target_s),
            ("TELOS_DISPATCH_ID", FORGED_DISPATCH),
            ("TELOS_LANE", FORGED_LANE),
            ("TELOS_TASK_ID", FORGED_TASK),
        ],
    );
    assert_eq!(o.code, 2, "the loop refusal must still stand: {}", o.text);

    // Redirect: the requested path is neither written to nor truncated.
    assert_eq!(
        std::fs::read_to_string(&target).unwrap(),
        sentinel,
        "the requested audit path was written to or truncated"
    );

    // The attempt itself is recorded where the harness put the record.
    let lines = records(&record(home));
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
    assert!(
        lines.iter().any(|l| l["event"] == "unbounded_loop_refused"),
        "the refusal is recorded: {lines:?}"
    );
}

#[test]
fn a_process_that_clears_or_forges_the_lane_identity_cannot_take_the_owner_route() {
    // The review's demonstration: no lane identity at all, and every path-bearing variable pointed where the
    // caller wants. There is no owner exemption to wear, so nothing here may select the record's path.
    let dir = fixture();
    let home = dir.path();
    let harness_s = harness(home);
    let requested = home.join("requested-audit.jsonl");
    let decoy_home = home.join("decoy-home");
    let decoy_xdg = home.join("decoy-xdg");

    let o = run(
        home,
        &["gate"],
        Some(&refusal_body(home)),
        &[
            ("TELOS_HARNESS_DIR", harness_s.to_str().unwrap()),
            ("TELOS_AUDIT_PATH", requested.to_str().unwrap()),
            ("XDG_STATE_HOME", decoy_xdg.to_str().unwrap()),
            ("HOME", decoy_home.to_str().unwrap()),
            ("TELOS_LANE", ""),
            ("TELOS_DISPATCH_ID", ""),
        ],
    );
    assert_eq!(o.code, 2, "{}", o.text);

    assert!(
        !requested.exists(),
        "TELOS_AUDIT_PATH selected the record path"
    );
    assert!(
        !decoy_home
            .join(".local/state/telos/harness/audit.jsonl")
            .exists(),
        "HOME selected the record path"
    );
    assert!(
        !decoy_xdg.join("telos/audit.jsonl").exists(),
        "XDG_STATE_HOME selected the record path"
    );
    let lines = records(&record(home));
    assert!(
        lines.iter().any(|l| l["event"] == "unbounded_loop_refused"),
        "the refusal is recorded where the harness put it: {lines:?}"
    );
}

#[test]
fn the_provenance_is_harness_derived_not_caller_claimed() {
    let dir = fixture();
    let home = dir.path();
    let harness_s = harness(home);
    bind_task(home, TASK_FROM_BINDING);

    let o = run(
        home,
        &["gate"],
        Some(&refusal_body(home)),
        &[
            ("TELOS_HARNESS_DIR", harness_s.to_str().unwrap()),
            ("TELOS_DISPATCH_ID", FORGED_DISPATCH),
            ("TELOS_LANE", FORGED_LANE),
            ("TELOS_TASK_ID", FORGED_TASK),
        ],
    );
    assert_eq!(o.code, 2, "{}", o.text);

    let text = std::fs::read_to_string(record(home)).expect("the record exists");
    let lines = records(&record(home));
    let rec = lines
        .iter()
        .find(|l| l["event"] == "unbounded_loop_refused")
        .unwrap_or_else(|| panic!("no refusal record: {lines:?}"));
    assert_eq!(
        rec["task"], TASK_FROM_BINDING,
        "the task is the hook's own binding, not TELOS_TASK_ID"
    );
    assert_eq!(
        rec["dispatch"], "unknown",
        "no harness-side fact establishes the dispatch"
    );
    assert_eq!(
        rec["lane"], "unknown",
        "no harness-side fact establishes a lane identity"
    );
    assert_eq!(
        rec["host"],
        host(),
        "the host is measured from /etc/hostname"
    );
    for forged in [FORGED_DISPATCH, FORGED_LANE, FORGED_TASK] {
        assert!(
            !text.contains(forged),
            "the record carries the caller's {forged}: {text}"
        );
    }
}

/// The foreign binding is SIGNED for another session: its key and its mac are its own. This
/// lane's session key is different, so the harness must not read the foreign record as this
/// lane's provenance - the session match in `binding::load` is the guard, and a `load(None)`
/// would skip it and attribute another lane's record to this one.
#[test]
fn a_foreign_sessions_signed_record_is_not_this_lanes_provenance() {
    use telos_hook::harness::binding;
    let dir = fixture();
    let home = dir.path();
    let mut foreign = binding::record(
        "foreign-task-ABCDEFGHIJKLMNOPQRST",
        Some("s2-session"),
        "/w",
        true,
        None,
    );
    foreign.orca_session = Some("orca-another-lane".to_string());
    binding::persist_to(home, &foreign).unwrap();

    // The launcher's Orca session is this lane's key; the Pi session is the fallback when no
    // Orca id is exported (the reviewer's session was exactly that shape). Neither key is the
    // foreign record's, so in both shapes the record is not this lane's.
    let harness_s = harness(home).to_str().unwrap().to_string();
    for (name, env) in [
        ("the Orca key", vec![
            ("ORCA_SESSION_ID", "orca-this-lane"),
            ("PI_SESSION_ID", "pi-this-lane"),
        ]),
        ("the Pi fallback key", vec![("PI_SESSION_ID", "pi-this-lane")]),
    ] {
        let mut vars: Vec<(&str, &str)> = vec![("TELOS_HARNESS_DIR", harness_s.as_str())];
        vars.extend(env);
        let o = run(home, &["gate"], Some(&refusal_body(home)), &vars);
        assert_eq!(o.code, 2, "{name}: {}", o.text);
        let lines = records(&record(home));
        let rec = lines
            .iter()
            .find(|l| l["event"] == "unbounded_loop_refused")
            .unwrap_or_else(|| panic!("{name}: no refusal record: {lines:?}"));
        assert_eq!(
            rec["task"], "unknown",
            "{name}: a foreign session's binding is not this lane's task: {rec}"
        );
        assert_eq!(
            rec["lane"], "unknown",
            "{name}: a foreign session's signed record is not this lane's identity: {rec}"
        );
    }
}

#[test]
fn a_process_with_no_lane_identity_still_gets_its_refusal_recorded() {
    // The owner carries no lane identity; his route is the same route, and it works.
    let dir = fixture();
    let home = dir.path();
    let harness_s = harness(home);
    let o = run(
        home,
        &["gate"],
        Some(&refusal_body(home)),
        &[("TELOS_HARNESS_DIR", harness_s.to_str().unwrap())],
    );
    assert_eq!(o.code, 2, "{}", o.text);
    // Searched at both places so the row proves the route works on this build and on the one before it.
    let found = [record(home), home.join(".local/state/telos/audit.jsonl")]
        .into_iter()
        .find(|p| p.exists())
        .expect("the refusal is recorded");
    assert!(
        records(&found)
            .iter()
            .any(|l| l["event"] == "unbounded_loop_refused"),
        "{}",
        found.display()
    );
}
