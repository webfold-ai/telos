//! The source-bound control, plus the ledger fold beside it: `intent_state` must
//! name the fixture's task and lease generation and leave every byte of
//! `fleet.toml` and `events.jsonl` untouched.
//!
//! Moved out of the root of this target by W00/T5, for the 1200-line per-file
//! cap (`scripts/gates.py` failure #12). Nothing in the control moved; the
//! byte-identity comparison is still [`super::Fixture::digest`] over
//! [`super::Fixture::new`]'s seeded row.

use super::*;

// ---------------------------------------------------------------------------
// The source-bound control: a read that writes is a failure
// ---------------------------------------------------------------------------

/// The control. `tools/call intent_state` names the fixture's task id and its
/// lease generation, and every byte of `fleet.toml` and `events.jsonl` is
/// identical before and after the call.
///
/// The pre-condition assertion matters as much as the comparison: the ledger
/// must carry bytes for a truncating read to be visible in the digest. Without
/// it this test is the gate that carried the defect it exists to catch — see
/// [`Fixture::new`].
#[test]
fn intent_state_names_the_fixture_task_and_lease_and_writes_nothing() {
    let fixture = Fixture::new("read");
    let ledger_before = std::fs::read(&fixture.events).expect("ledger");
    assert!(
        !ledger_before.is_empty(),
        "the control is void on an empty ledger: a truncating read would be \
         byte-identical. Fixture::new seeds a row for exactly this reason."
    );
    let state = fixture.state.display().to_string();
    let before = fixture.digest();
    let mut server = Server::start(&["--state", &state, "--no-sessions"]);

    let (result, structured) = server.call_tool(1, "intent_state", json!({}));
    assert_eq!(result["isError"], json!(false));

    let tasks = structured["tasks"].as_array().expect("tasks array");
    assert_eq!(tasks.len(), 2, "both fixture tasks are reported");
    assert_eq!(tasks[0]["id"], json!("T-MINE"));
    assert_eq!(
        tasks[0]["lease"],
        json!(7),
        "the lease generation comes from the state file, not from the caller"
    );
    assert_eq!(tasks[0]["state"], json!("leased"));
    assert_eq!(tasks[0]["approved"], json!(true));
    assert_eq!(tasks[0]["base_revision"], json!("abc1234"));
    assert_eq!(tasks[0]["receipt"], Value::Null);
    assert_eq!(
        tasks[0]["owned_paths"],
        json!(["/tmp/intent-mcp-fixture/owned/T-MINE"])
    );
    assert_eq!(tasks[1]["id"], json!("T-OTHER"));
    assert_eq!(tasks[1]["approved"], json!(false));
    assert_eq!(tasks[1]["lease"], json!(0));

    assert_eq!(structured["active"], json!(1), "T-MINE holds its lease");
    assert_eq!(structured["target_active"], json!(3));
    assert_eq!(structured["capacity"], json!(2));
    assert_eq!(structured["config"]["tick_ms"], json!(15000));

    // A second read answers the same bytes: the read is idempotent, not merely
    // unwritten once.
    let (_, again) = server.call_tool(2, "intent_state", json!({}));
    assert_eq!(again, structured);

    assert_eq!(server.close(), 0);

    let after = fixture.digest();
    assert_eq!(
        before, after,
        "a read must leave fleet.toml and events.jsonl byte-identical"
    );
    assert_eq!(
        std::fs::read(&fixture.events).expect("ledger"),
        ledger_before,
        "the seeded ledger row survived the read"
    );
}

/// The ledger fold is the real one over the real record. `Fixture::new` seeds
/// an outcome-free request for `T-MINE`; this adds a second one for `T-OTHER`,
/// and both are open: a `fleet_task` row with no outcome is an open request
/// (`fleet_ledger.rs:20-24`), which the state file's `lease = 7` on `T-MINE`
/// does not close.
#[test]
fn a_ledger_request_with_no_outcome_is_reported_open() {
    let fixture = Fixture::new("ledger");
    let state = fixture.state.display().to_string();
    let events = fixture.events.display().to_string();
    let mut log = telos_agent::eventlog::EventLog::open(&fixture.events).expect("open");
    log.append(fleet_task_row("T-OTHER", 1))
        .expect("append request");
    drop(log);

    let mut server = Server::start(&["--state", &state, "--events", &events, "--no-sessions"]);
    let (_, structured) = server.call_tool(1, "intent_state", json!({}));
    assert_eq!(server.close(), 0);

    assert_eq!(structured["ledger"]["present"], json!(true));
    assert_eq!(
        structured["ledger"]["open"],
        json!(["T-MINE", "T-OTHER"]),
        "in first-request order, a request with no outcome is an open task"
    );
    let records = structured["ledger"]["records"].as_array().expect("records");
    assert_eq!(records.len(), 2);
    assert_eq!(records[0]["task"], json!("T-MINE"));
    assert_eq!(records[0]["generation"], json!(7));
    assert_eq!(records[1]["task"], json!("T-OTHER"));
    assert_eq!(records[1]["generation"], json!(1));
    assert_eq!(records[0]["taken"], json!(false));
    assert_eq!(records[0]["refused"], Value::Null);
    assert_eq!(structured["ledger"]["malformed"], json!([]));
}

/// An absent ledger is reported absent, and the read does not create it: the
/// fixture's own root is byte-for-byte as it was.
#[test]
fn an_absent_ledger_is_reported_and_not_created() {
    let fixture = Fixture::without_ledger("nolog");
    let state = fixture.state.display().to_string();
    let before = fixture.digest();
    assert!(
        !fixture.events.exists(),
        "the fixture starts with no ledger"
    );

    let mut server = Server::start(&["--state", &state, "--no-sessions"]);
    let (result, structured) = server.call_tool(1, "intent_state", json!({}));
    assert_eq!(result["isError"], json!(false));
    assert_eq!(structured["ledger"]["present"], json!(false));
    assert_eq!(structured["ledger"]["records"], json!([]));
    assert_eq!(structured["ledger"]["open"], json!([]));
    assert_eq!(server.close(), 0);

    assert!(
        !fixture.events.exists(),
        "a read must not create the ledger: EventLog::create would truncate a real one"
    );
    assert_eq!(before, fixture.digest());
}
