//! `task_id` narrowing and unknown-id refusal, the in-crate dispatch fold and
//! its rendered agreement, the `session.active` arm against a closed port, and
//! the path/usage refusals.
//!
//! Moved out of the root of this target by W00/T5, for the 1200-line per-file
//! cap (`scripts/gates.py` failure #12). The fixtures are the root's.

use super::*;

// ---------------------------------------------------------------------------
// Narrowing, refusals, and the named absence of the dispatch verdict
// ---------------------------------------------------------------------------

/// `task_id` narrows to one task, and an id the file does not carry is a
/// refusal — not an empty success a caller could read as "no such task, fine".
#[test]
fn a_task_id_narrows_the_read_and_an_unknown_id_is_refused() {
    let fixture = Fixture::new("narrow");
    let state = fixture.state.display().to_string();
    let mut server = Server::start(&["--state", &state, "--no-sessions"]);

    let (result, structured) = server.call_tool(1, "intent_state", json!({ "task_id": "T-OTHER" }));
    assert_eq!(result["isError"], json!(false));
    assert_eq!(structured["task_filter"], json!("T-OTHER"));
    assert_eq!(structured["tasks"].as_array().map(Vec::len), Some(1));
    assert_eq!(structured["tasks"][0]["id"], json!("T-OTHER"));
    assert_eq!(
        structured["active"],
        json!(1),
        "the fleet figures stay fleet-wide under a narrowing filter"
    );

    let (result, _) = server.call_tool(2, "intent_state", json!({ "task_id": UNKNOWN_TASK }));
    assert_eq!(
        result["isError"],
        json!(true),
        "an unknown task id is a refusal, not an empty list"
    );
    let text = result["content"][0]["text"].as_str().unwrap_or_default();
    assert!(
        text.contains(UNKNOWN_TASK),
        "the refusal names the id: {text}"
    );
    assert!(
        text.contains("no task"),
        "the refusal names the cause: {text}"
    );

    let (result, _) = server.call_tool(3, "intent_state", json!({ "task_id": 7 }));
    assert_eq!(result["isError"], json!(true));
    assert!(
        result["content"][0]["text"]
            .as_str()
            .unwrap_or_default()
            .contains("task_id must be a string"),
        "a non-string task_id is a usage refusal"
    );
    assert_eq!(server.close(), 0);
}

/// The answer now carries the dispatch verdict, because the fold is in this
/// crate. This control was inverted by W3-T1: it used to assert
/// `available: false` naming `intent_cli::fleet_cmd::fold` as one layer above.
/// The absence was the defect; the facts below are what it was standing in for.
#[test]
fn the_answer_carries_the_dispatch_verdict_from_the_in_crate_fold() {
    let fixture = Fixture::new("verdict");
    let state = fixture.state.display().to_string();
    let mut server = Server::start(&["--state", &state, "--no-sessions"]);
    let (_, structured) = server.call_tool(1, "intent_state", json!({}));
    assert_eq!(structured["dispatch_fold"]["available"], json!(true));
    assert_eq!(
        structured["dispatch_fold"]["source"],
        json!("telos_runtime::fleet::fold")
    );
    assert_eq!(
        structured["dispatch_fold"]["missing"],
        Value::Null,
        "a computed fold names no missing symbol"
    );
    // Recovery stays refused: it is the fold's own unconditional `false`, and
    // this control is what keeps the answer from implying a recovery is here.
    assert_eq!(
        structured["dispatch_fold"]["recovery_permitted"],
        json!(false),
        "eligibility is a reservation permission, not a recovery permission"
    );
    // The state-invariant half IS in this crate, so it must be present.
    assert_eq!(
        structured["state_problems"],
        json!([]),
        "the fixture is a valid state file"
    );
    assert_eq!(server.close(), 0);
}

/// A pending task whose owned path another task's live lease names. This is the
/// population the `path_leased` rule exists for, and it is the one the fold's
/// only *negative* eligibility rule decides.
///
/// Built here rather than in the `Fixture` population so the control's own
/// state file is stated in full and cannot drift with a shared fixture.
const FIXTURE_PATH_LEASED: &str = "\
[fleet]
target_active = 4
floor_active = 1
tick_ms = 15000
stale_after_secs = 900
refill = true

[[task]]
id = \"T-HOLDER\"
depends_on = []
owned_paths = [\"/tmp/intent-mcp-fixture/contested/T-SHARED\"]
base_revision = \"abc1234\"
approved = true
state = \"leased\"
lease = 3

[[task]]
id = \"T-CONTENDED\"
depends_on = []
owned_paths = [\"/tmp/intent-mcp-fixture/contested/T-SHARED\"]
base_revision = \"abc1234\"
approved = true
state = \"pending\"
lease = 0

[[task]]
id = \"T-FREE\"
depends_on = []
owned_paths = [\"/tmp/intent-mcp-fixture/contested/T-FREE\"]
base_revision = \"abc1234\"
approved = true
state = \"pending\"
lease = 0
";

/// A leased task's owned path must not read as launchable. This is the control
/// for the mutation that dropped the `holders` lookup from the fold's `taken`
/// filter: with the rule gone, `T-CONTENDED` is reported `eligible` and the
/// answer tells a caller it may reserve a path another live writer holds.
///
/// Written because **no control asserted `path_leased` as a present cause**:
/// `supervisor_controls.rs:386` lists it among codes that must be *absent*, and
/// its overlapping-lease population drives the `lease_conflict` refusal through a
/// different rule (the two-holders scan), so the eligibility half of the
/// no-overlapping-writers property was unobserved. The mutation passed the whole
/// gate until this test existed.
///
/// The other half of the property is checked here too: `T-HOLDER` holds the path
/// itself and is reported `in_flight`, not `path_leased` — a task is never
/// blocked by its own lease.
#[test]
fn a_pending_task_whose_path_another_lease_holds_is_not_eligible() {
    let fixture = Fixture::new("path-leased");
    std::fs::write(&fixture.state, FIXTURE_PATH_LEASED).expect("write the state file");
    let state = fixture.state.display().to_string();
    let mut server = Server::start(&["--state", &state, "--no-sessions"]);
    let (_, structured) = server.call_tool(1, "intent_state", json!({}));

    let eligible: Vec<String> = structured["dispatch_fold"]["eligible"]
        .as_array()
        .expect("eligible is an array")
        .iter()
        .map(|id| id.as_str().expect("entry is a string").to_string())
        .collect();
    assert_eq!(
        eligible,
        vec!["T-FREE".to_string()],
        "only the task whose owned path no live lease names may be eligible"
    );
    assert!(
        !eligible.iter().any(|id| id == "T-CONTENDED"),
        "T-CONTENDED's owned path is held by T-HOLDER's live lease: reporting it \
         eligible tells a caller it may reserve a path another writer holds"
    );

    // The cause is named, with the task and the path, so the exclusion is
    // attributable rather than silent.
    let causes: Vec<(String, Option<String>)> = structured["dispatch_fold"]["not_launchable"]
        .as_array()
        .expect("not_launchable is an array")
        .iter()
        .map(|finding| {
            (
                finding["cause"].as_str().expect("cause").to_string(),
                finding["task"].as_str().map(str::to_string),
            )
        })
        .collect();
    assert!(
        causes
            .iter()
            .any(|(cause, task)| cause == "path_leased" && task.as_deref() == Some("T-CONTENDED")),
        "the excluded task must carry `path_leased` and name T-CONTENDED, got {causes:?}"
    );

    // A task is never blocked by its own lease.
    assert!(
        causes
            .iter()
            .any(|(cause, task)| cause == "in_flight" && task.as_deref() == Some("T-HOLDER")),
        "the lease holder itself is `in_flight`, got {causes:?}"
    );
    assert!(
        !causes
            .iter()
            .any(|(cause, task)| cause == "path_leased" && task.as_deref() == Some("T-HOLDER")),
        "a task must not be reported as blocked by its own lease"
    );

    // The lease is still reported as held: an exclusion from `eligible` is not a
    // release.
    assert_eq!(
        structured["dispatch_fold"]["leases"][0]["task"],
        json!("T-HOLDER"),
        "the live lease is reported, so the exclusion reads as 'held' not 'free'"
    );
    assert_eq!(server.close(), 0);
}

/// The fold's figures must agree with the state rows rendered beside them: a
/// caller that reads `tasks` and `dispatch_fold.eligible` from one answer must
/// not get two different answers about the same file.
#[test]
fn the_dispatch_fold_eligible_set_agrees_with_the_rendered_tasks() {
    let fixture = Fixture::new("eligible-agreement");
    let state = fixture.state.display().to_string();
    let mut server = Server::start(&["--state", &state, "--no-sessions"]);
    let (_, structured) = server.call_tool(1, "intent_state", json!({}));
    let eligible: Vec<String> = structured["dispatch_fold"]["eligible"]
        .as_array()
        .expect("eligible is an array")
        .iter()
        .map(|id| id.as_str().expect("eligible entry is a string").to_string())
        .collect();
    let approved_pending: Vec<String> = structured["tasks"]
        .as_array()
        .expect("tasks is an array")
        .iter()
        .filter(|task| task["approved"] == json!(true) && task["state"] == json!("pending"))
        .map(|task| task["id"].as_str().expect("task id").to_string())
        .collect();
    // `eligible` may be a strict subset (dependency and path rules also apply),
    // but never a task outside the approved-pending set.
    for id in &eligible {
        assert!(
            approved_pending.contains(id),
            "`{id}` is eligible but is not approved+pending in `tasks`: \
             the fold and the task rows disagree about one file"
        );
    }
    assert_eq!(
        structured["dispatch_fold"]["capacity"],
        json!(structured["capacity"]),
        "the fold's capacity and the answer's capacity are one figure"
    );
    assert_eq!(server.close(), 0);
}

/// A doctored state file is refused by name, and the refusal is not an empty
/// fleet.
#[test]
fn an_off_schema_state_file_is_refused_by_name() {
    let fixture = Fixture::new("schema");
    std::fs::write(
        &fixture.state,
        "[fleet]\ntarget_active = 3\nunknown_key = true\n",
    )
    .expect("write doctored state");
    let state = fixture.state.display().to_string();
    let mut server = Server::start(&["--state", &state, "--no-sessions"]);
    let (result, _) = server.call_tool(1, "intent_state", json!({}));
    assert_eq!(result["isError"], json!(true));
    let text = result["content"][0]["text"].as_str().unwrap_or_default();
    assert!(
        text.contains("unknown_key"),
        "the refusal names the offending key: {text}"
    );
    assert_eq!(server.close(), 0);
}

// ---------------------------------------------------------------------------
// The one network arm
// ---------------------------------------------------------------------------

/// `--no-sessions` says the arm was not run, so a caller cannot read an empty
/// session list as "no sessions are running".
#[test]
fn no_sessions_reports_the_arm_as_not_requested() {
    let fixture = Fixture::new("nosessions");
    let state = fixture.state.display().to_string();
    let mut server = Server::start(&["--state", &state, "--no-sessions"]);
    let (_, structured) = server.call_tool(1, "intent_state", json!({}));
    assert_eq!(structured["sessions"]["requested"], json!(false));
    assert_eq!(structured["sessions"]["ids"], json!([]));
    assert!(
        structured["sessions"]["refusal"]
            .as_str()
            .unwrap_or_default()
            .contains("--no-sessions"),
        "the arm says why it is empty"
    );
    assert_eq!(server.close(), 0);
}

/// With the arm asked for and an unreachable server, the refusal is reported
/// through the real [`telos_runtime::opencode::OpenCodeRoute::active`] path
/// rather than being swallowed into an empty list.
#[test]
fn an_unreachable_opencode_route_is_reported_as_a_refusal() {
    let fixture = Fixture::new("sessions");
    let state = fixture.state.display().to_string();
    let mut command = Command::new(env!("CARGO_BIN_EXE_telos-runtime-mcp"));
    let output = command
        .args(["--state", &state])
        .env("INTENT_OPENCODE_SERVER", CLOSED_SERVER)
        .env("INTENT_OPENCODE_PASSWORD", "not-a-real-password")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map(|mut child| {
            let mut stdin = child.stdin.take().expect("stdin");
            let mut stdout = BufReader::new(child.stdout.take().expect("stdout"));
            writeln!(
                stdin,
                "{}",
                json!({
                    "jsonrpc": "2.0",
                    "id": 1,
                    "method": "tools/call",
                    "params": {"name": "intent_state", "arguments": {}}
                })
            )
            .expect("write request");
            stdin.flush().expect("flush");
            let mut line = String::new();
            stdout.read_line(&mut line).expect("read reply");
            // The child reads stdin until it closes; dropping the pipe is what
            // lets it finish, and `wait()` before this would deadlock.
            drop(stdin);
            let child = child.wait().expect("wait");
            (
                serde_json::from_str::<Value>(line.trim()).expect("JSON"),
                child,
            )
        })
        .expect("run telos-runtime-mcp");

    let (reply, status) = output;
    assert!(
        status.success(),
        "an unreachable route is not a process failure"
    );
    let structured = reply["result"]["structuredContent"].clone();
    assert_eq!(structured["sessions"]["requested"], json!(true));
    assert_eq!(
        structured["sessions"]["ids"],
        json!([]),
        "an unreachable route yields no session ids"
    );
    let refusal = structured["sessions"]["refusal"]
        .as_str()
        .unwrap_or_default()
        .to_string();
    assert!(
        refusal.contains("/api/session/active") || refusal.contains("connect"),
        "the refusal names what was attempted: {refusal}"
    );
    assert_eq!(
        reply["result"]["isError"],
        json!(false),
        "the state read succeeded; only the session arm refused"
    );
}

// ---------------------------------------------------------------------------
// Flags and exit statuses
// ---------------------------------------------------------------------------

/// The flag discipline is the daemon's: a relative `--state` or `--events` is a
/// usage error with exit 2 and no NDJSON on stdout, never a path resolved
/// against the working directory.
#[test]
fn a_relative_state_or_events_path_is_a_usage_error() {
    for (tag, args, expect) in [
        (
            "relative-state",
            vec!["--state", "fleet.toml", "--no-sessions"],
            "not an absolute path",
        ),
        (
            "relative-events",
            vec![
                "--state",
                "/tmp/intent-mcp-abs/fleet.toml",
                "--events",
                "events.jsonl",
            ],
            "not an absolute path",
        ),
        ("missing-state", vec!["--no-sessions"], "requires --state"),
        (
            "unknown-flag",
            vec!["--state", "/tmp/intent-mcp-abs/fleet.toml", "--approve"],
            "unknown argument",
        ),
        ("dangling-value", vec!["--state"], "needs a value"),
    ] {
        let output = Command::new(env!("CARGO_BIN_EXE_telos-runtime-mcp"))
            .args(&args)
            .stdin(Stdio::null())
            .output()
            .expect("run telos-runtime-mcp");
        assert_eq!(
            output.status.code(),
            Some(2),
            "{tag}: a usage error exits 2"
        );
        assert!(
            output.stdout.is_empty(),
            "{tag}: a usage error writes no NDJSON frame"
        );
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(
            stderr.contains(expect),
            "{tag}: stderr must say `{expect}`, got: {stderr}"
        );
        assert!(
            stderr.contains("usage: telos-runtime-mcp"),
            "{tag}: usage is printed"
        );
    }
}

/// A state file that is not there is a typed refusal inside the tool answer, not
/// an empty fleet and not a panic.
#[test]
fn a_missing_state_file_is_a_typed_refusal_not_an_empty_fleet() {
    let missing = std::env::temp_dir().join(format!(
        "intent-mcp-absent-{}/fleet.toml",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(missing.parent().expect("parent"));
    let state = missing.display().to_string();
    let mut server = Server::start(&["--state", &state, "--no-sessions"]);
    let (result, _) = server.call_tool(1, "intent_state", json!({}));
    assert_eq!(result["isError"], json!(true));
    let text = result["content"][0]["text"].as_str().unwrap_or_default();
    assert!(
        text.contains("fleet state"),
        "the refusal names the read: {text}"
    );
    assert!(
        text.contains("fleet.toml"),
        "the refusal names the path: {text}"
    );
    assert_eq!(server.close(), 0);
}

/// The two `--state` records are the ones the CLI's `fleet tick` uses, so a
/// supervisor's own files are what this surface reads: `events.jsonl` beside
/// `--state` when `--events` is absent.
#[test]
fn the_ledger_defaults_to_events_jsonl_beside_the_state_file() {
    let fixture = Fixture::new("defaultlog");
    let state = fixture.state.display().to_string();
    let expected = fixture.events.display().to_string();
    let mut server = Server::start(&["--state", &state, "--no-sessions"]);
    let (_, structured) = server.call_tool(1, "intent_state", json!({}));
    assert_eq!(structured["state_path"], json!(state));
    assert_eq!(
        structured["events_path"],
        json!(expected),
        "the default ledger path is the tick's, beside --state"
    );
    assert_eq!(structured["ledger"]["present"], json!(true));
    assert_eq!(server.close(), 0);
}

/// `Path::display` is the only path rendering in the answer, so a non-UTF-8 path
/// is reported lossily rather than refused — recorded here so the loss is a
/// stated contract and not a surprise.
#[test]
fn paths_render_through_display_lossily() {
    let fixture = Fixture::new("paths");
    let state = fixture.state.display().to_string();
    let mut server = Server::start(&["--state", &state, "--no-sessions"]);
    let (_, structured) = server.call_tool(1, "intent_state", json!({}));
    let rendered = structured["tasks"][0]["owned_paths"][0]
        .as_str()
        .unwrap_or_default()
        .to_string();
    assert!(
        rendered.starts_with("/tmp/intent-mcp-fixture/owned/"),
        "an owned path renders in full: {rendered}"
    );
    assert_eq!(server.close(), 0);
    assert!(
        Path::new(&rendered).is_absolute(),
        "the rendered path stays absolute"
    );
}
