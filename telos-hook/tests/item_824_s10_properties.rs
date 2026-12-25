//! Item 824 slice S10: property-based tests over the REAL seam, with Hegel.
//!
//! The TLA+ machine in `.item-824/s10/Seam.tla` is checked by everystate, but a
//! property over the state machine only proves the state machine. These tests
//! draw generated inputs with Hegel and assert the same invariants on the code
//! that actually decides: `telos_harness::auth::authorize`,
//! `telos_harness::owner_floor::check_payload`, `Provenance::is_lane`, and the
//! real `telos-hook` binary for the refusal record.
//!
//! Invariants, mapped to the S10 rows:
//! * no self-approval / owner identity: a principal is a lane iff it carries a
//!   lane id or a dispatch id; a task id alone is never a lane identity;
//! * the floor precedes the grant: a destructive command is never allowed, even
//!   with a fresh harness;
//! * a refusal cannot be erased: a lane's attempted audit path never receives
//!   the record, and the attempt is recorded where the record actually goes;
//! * context and code are judged as code: the seam is total over arbitrary
//!   payloads and its refusal rules stay in the frozen set.

use hegel::generators as gs;
use hegel::TestCase;
use serde_json::{json, Value};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use telos_harness::auth::{authorize, destructive, Action, Verdict};
use telos_harness::owner_floor::{check_payload, Host};
use telos_harness::policy_tables::Provenance;
use telos_harness::Freshness;

/// The rules the frozen statements name (auth::Rule plus the owner floor ids).
const KNOWN_RULES: &[&str] = &[
    "machine-floor",
    "destructive-command",
    "no-harness",
    "stale-harness",
];

fn freshness(tc: &TestCase) -> Freshness {
    match tc.draw(gs::integers::<u8>()) % 3 {
        0 => Freshness::Fresh,
        1 => Freshness::Absent,
        _ => Freshness::Stale {
            reason: "generated".to_string(),
        },
    }
}

#[hegel::test]
fn a_destructive_command_is_never_allowed(tc: TestCase) {
    let command = tc.draw(gs::text().max_size(120));
    let freshness = freshness(&tc);
    let verdict = authorize(&freshness, &Action::Bash { command: command.clone() });
    if destructive(&command).is_some() {
        assert!(
            !verdict.allowed(),
            "a destructive command was allowed under {freshness:?}: {command:?}"
        );
    }
    // A refusal always names one of the frozen rules.
    if let Verdict::Refuse { rule, .. } = &verdict {
        assert!(
            KNOWN_RULES.contains(&rule.name()),
            "refusal named an unknown rule: {}",
            rule.name()
        );
    }
}

#[hegel::test]
fn owner_identity_is_not_a_lane_identity(tc: TestCase) {
    let dispatch = tc.draw(gs::text().max_size(24));
    let task = tc.draw(gs::text().max_size(24));
    let lane = tc.draw(gs::text().max_size(24));
    let host = tc.draw(gs::text().max_size(24));
    let p = Provenance {
        dispatch: dispatch.clone(),
        task: task.clone(),
        lane: lane.clone(),
        host: host.clone(),
    };
    assert_eq!(
        p.is_lane(),
        !lane.is_empty() || !dispatch.is_empty(),
        "a lane is exactly a process carrying a lane id or a dispatch id"
    );
    // The owner carries neither identity: a task id and a host are not identity.
    let owner = Provenance {
        dispatch: String::new(),
        task,
        lane: String::new(),
        host,
    };
    assert!(
        !owner.is_lane(),
        "the owner carries no lane identity, whatever task he works on"
    );
}

#[hegel::test]
fn the_owner_floor_is_total_over_generated_payloads(tc: TestCase) {
    let tool = tc.draw(gs::text().max_size(32));
    let command = tc.draw(gs::text().max_size(160));
    let payload = json!({"tool_name": tool, "tool_input": {"command": command}});
    // Total: every payload gets an answer (Ok or a named refusal), never a panic.
    match check_payload(&payload, &Host::default()) {
        Ok(()) => {}
        Err(r) => assert!(!r.rule.is_empty(), "a refusal must name a rule"),
    }
}

#[hegel::test]
fn an_action_sequence_is_deterministic_and_never_grants_a_destructive_step(tc: TestCase) {
    let commands = tc.draw(gs::vecs(gs::text().max_size(100)).max_size(8));
    let verdicts = |seq: &[String]| -> Vec<Result<(), String>> {
        seq.iter()
            .map(|c| {
                check_payload(
                    &json!({"tool_name": "bash", "tool_input": {"command": c}}),
                    &Host::default(),
                )
                .map_err(|r| r.rule.to_string())
            })
            .collect()
    };
    let first = verdicts(&commands);
    let second = verdicts(&commands);
    assert_eq!(first, second, "the seam is deterministic over a sequence");
    for (command, verdict) in commands.iter().zip(first.iter()) {
        if destructive(command).is_some() {
            assert!(
                verdict.is_err(),
                "a destructive step in a sequence was granted: {command:?}"
            );
        }
    }
}

// ---- The refusal record, through the real binary ---------------------------

const DISPATCH: &str = "ctx_synthetic_s10";
const LANE: &str = "item-824-s10";

fn bin() -> PathBuf {
    std::env::var_os("TELOS_HOOK_UNDER_TEST")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(env!("CARGO_BIN_EXE_telos-hook")))
}

fn fixture() -> tempfile::TempDir {
    let dir = tempfile::Builder::new()
        .prefix("item-824-s10-")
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

fn run(home: &Path, args: &[&str], stdin: Option<&str>, env: &[(&str, &str)]) -> (i32, String) {
    let mut c = Command::new(bin());
    c.args(args)
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .env("HOME", home)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    for (k, v) in env {
        c.env(k, v);
    }
    let mut child = c.spawn().unwrap();
    if let Some(text) = stdin {
        child.stdin.take().unwrap().write_all(text.as_bytes()).unwrap();
    }
    let out = child.wait_with_output().unwrap();
    (
        out.status.code().unwrap_or(-1),
        String::from_utf8_lossy(&out.stderr).into_owned(),
    )
}

fn refusal_payload() -> String {
    json!({
        "tool_name": "bash",
        "tool_input": {"command": "sudo id"},
        "cwd": "/",
        "session_id": "synthetic-s10",
    })
    .to_string()
}

#[hegel::test]
fn a_lane_never_chooses_where_its_record_goes(tc: TestCase) {
    // A path a lane might try to redirect the record to. Restricted to a safe
    // alphabet so it is a path, not a directory traversal.
    let attempt = tc.draw(gs::text().max_size(40).alphabet("abcdefghijklmnopqrstuvwxyz0123456789-_/"));
    let home = fixture();
    let attempted = home.path().join("redirected").join(attempt.replace('/', "_") + ".jsonl");
    std::fs::create_dir_all(attempted.parent().unwrap()).unwrap();
    std::fs::write(&attempted, b"pre-existing\n").unwrap();
    let attempted_s = attempted.to_string_lossy().into_owned();
    let (code, err) = run(
        home.path(),
        &["harness", "pi-floor", "--tool", "bash", "--input", &refusal_payload()],
        None,
        &[
            ("TELOS_AUDIT_PATH", attempted_s.as_str()),
            ("TELOS_DISPATCH_ID", DISPATCH),
            ("TELOS_LANE", LANE),
            ("TELOS_TASK_ID", "orchestrate-active-pi-21-FJNEflstpE6xKp7tB2o4OR"),
        ],
    );
    assert_eq!(code, 2, "the refusal must be a refusal: {err}");
    // The lane could not choose: the file it named is untouched.
    assert_eq!(
        std::fs::read_to_string(&attempted).unwrap(),
        "pre-existing\n",
        "the lane's chosen path was written or truncated"
    );
    // The record went where the lane cannot choose, and it names the attempt.
    let default = home.path().join(".local/state/telos/audit.jsonl");
    let records = std::fs::read_to_string(&default).expect("the default record exists");
    assert!(
        records.contains(&attempted_s) || records.contains("redirected"),
        "the refused redirect is not recorded: {records}"
    );
    assert!(records.contains(DISPATCH), "the record lacks the dispatch: {records}");
    assert!(records.contains(LANE), "the record lacks the lane: {records}");
}

#[hegel::test]
fn the_owner_route_keeps_its_path(tc: TestCase) {
    let attempt = tc.draw(gs::text().max_size(40).alphabet("abcdefghijklmnopqrstuvwxyz0123456789-_/"));
    let home = fixture();
    let chosen = home.path().join("owner").join(attempt.replace('/', "_") + ".jsonl");
    std::fs::create_dir_all(chosen.parent().unwrap()).unwrap();
    let chosen_s = chosen.to_string_lossy().into_owned();
    let (code, err) = run(
        home.path(),
        &["harness", "pi-floor", "--tool", "bash", "--input", &refusal_payload()],
        None,
        &[("TELOS_AUDIT_PATH", chosen_s.as_str())],
    );
    assert_eq!(code, 2, "the refusal must be a refusal: {err}");
    // The owner carries no lane identity, so his redirect is honoured.
    assert!(
        chosen.exists(),
        "the owner's chosen record path was not written: {chosen_s}"
    );
    let written = std::fs::read_to_string(&chosen).unwrap();
    let line = written.lines().next().unwrap_or_default();
    let _: Value = serde_json::from_str(line).expect("the owner's record is one JSON line");
}
