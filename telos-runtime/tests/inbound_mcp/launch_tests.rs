//! The six `intent_launch` tests: the deploy and its observation of the run over
//! the session API, the agent-name trap, the refusal of every malformed request,
//! the reservation and already-leased arms, the envelope bounds, and the
//! host-capacity refusal.
//!
//! Moved out of the root of this target by W00/T5, for the 1200-line per-file
//! cap (`scripts/gates.py` failure #12). `use super::*` is what carries this file
//! the launch fixture, the fake OpenCode and the percent-decoder; `Server` and
//! `sha256_hex` come through it from the target root.

use super::*;
/// The deploy's positive and its load-bearing control: an approved pending task
/// is deployed, the completion is observed, and the four OpenCode calls happen in
/// the order that makes the observation a completion rather than a dispatch.
///
/// **The control is the recorded request list.** A `deploy` that dropped the
/// `…/wait` call would still answer a session id and a `200` on the prompt — the
/// fire-and-forget shape — so the assertion that `POST
/// /api/experimental/session/{id}/wait` was served is what gives the positive
/// its weight. The `outcome` read back is the fake's, and `waited_ms` is
/// measured here.
#[test]
fn intent_launch_admits_a_task_and_observes_the_run_over_the_session_api() {
    let fixture = LaunchFixture::new("deploy");
    let fake = FakeOpenCode::start();
    let args = fixture.args();
    let flag_refs: Vec<&str> = args.iter().map(String::as_str).collect();
    let mut server = Server::spawn(&flag_refs, |command| {
        command.env("INTENT_OPENCODE_SERVER", &fake.address);
        command.env("INTENT_OPENCODE_PASSWORD", "fake-password");
    });

    let (result, structured) = server.call_tool(
        1,
        "intent_launch",
        json!({
            "task": "T-RUN",
            "prompt": "reply with OK",
            "directory": fixture.owned.display().to_string(),
            "owned_paths": [fixture.owned.display().to_string()],
            "agent": "general",
            "wait_timeout_ms": 5000,
        }),
    );
    assert_eq!(
        result["isError"],
        json!(false),
        "an admitted launch is not an error: {}",
        result["content"][0]["text"]
    );
    assert_eq!(
        structured["session"],
        json!("ses_fake00000000000000000000"),
        "the deploy answers the session id the server returned"
    );
    assert_eq!(
        structured["message"],
        json!("msg_fake00000000000000000000"),
        "the admitted inbox message is reported"
    );
    assert_eq!(structured["delivery"], json!("steer"));
    assert_eq!(
        structured["created"],
        json!(true),
        "a launch creates its session rather than resuming one"
    );
    // ── the completion, observed rather than assumed ─────────────────────────
    assert_eq!(
        structured["waited"],
        json!(true),
        "the deploy waited for the run rather than dispatching and returning"
    );
    assert_eq!(
        structured["outcome"],
        json!("succeeded"),
        "`Session.Info.outcome` is reported, not invented"
    );
    assert_eq!(structured["completed"], json!(true));
    assert_eq!(structured["idle"], json!(2));
    assert_eq!(structured["tokens"]["output"], json!(22));
    assert_eq!(structured["reply"], json!("OK"));
    assert!(
        structured["waited_ms"].as_u64().is_some(),
        "the wait is timed on a monotonic clock, so a wait that returned in 0 ms and a \
         wait that blocked are different numbers"
    );
    // ── the reserve-before-launch record ─────────────────────────────────────
    assert_eq!(structured["state_file_written"], json!(true));
    assert_eq!(structured["provider_reached"], json!(true));
    let reservation = &structured["reservation"][0];
    assert_eq!(
        reservation["task"],
        json!("T-RUN"),
        "the reservation is the launch's own, taken before the route"
    );
    assert_eq!(
        reservation["settled"],
        json!(false),
        "settlement belongs to integration, which is a separate act"
    );
    assert!(
        reservation["id"]
            .as_str()
            .unwrap_or_default()
            .starts_with("r-"),
        "the reservation carries its durable id: {reservation}"
    );
    assert_eq!(
        structured["ledger_record"]["taken"],
        json!(true),
        "the ledger read back after the launch names a taken row"
    );
    assert_eq!(
        structured["ledger_record"]["session"],
        json!("ses_fake00000000000000000000"),
        "the task↔session correlation is durable"
    );
    // The append arithmetic, over **this call's** slice. `rows_appended` is the
    // total the tick wrote; the by-kind counters are that same slice split by
    // kind, and the sum must be the total or one of the four is wrong. The
    // `clock_anchor` is not this tool's row — [`EventLog::append`] writes the
    // run's anchor lazily on the first append after an open
    // (`eventlog.rs:151-162`), so a fresh process that launched once appended
    // three rows, not one. This is the identity `tests/inbound_mcp_return.rs`
    // already asserts for the receipt arm.
    assert_eq!(
        structured["fleet_task_rows_appended"],
        json!(1),
        "the tick wrote its one fleet_task request row for this task"
    );
    assert_eq!(
        structured["fleet_lease_rows_appended"],
        json!(1),
        "the tick wrote its one fleet_lease taken row, recording the session taken"
    );
    assert_eq!(
        structured["clock_anchor_rows_appended"],
        json!(1),
        "pre-condition: this is the first append by a fresh process, so exactly one run marker"
    );
    assert_eq!(
        structured["rows_appended"].as_u64().unwrap(),
        structured["fleet_task_rows_appended"].as_u64().unwrap()
            + structured["fleet_lease_rows_appended"].as_u64().unwrap()
            + structured["clock_anchor_rows_appended"].as_u64().unwrap(),
        "the total must be the fleet_task row plus the fleet_lease row plus the run marker \
         EventLog::append writes lazily, or one of the four is wrong"
    );
    assert_eq!(
        structured["rows_after"].as_u64(),
        Some(
            structured["rows_before"].as_u64().unwrap()
                + structured["rows_appended"].as_u64().unwrap()
        ),
        "rows_before/rows_appended/rows_after must be the same slice counted twice"
    );
    // The cumulative count is a different statistic from the append delta and
    // is reported under its own name: on this empty ledger the log-wide total
    // happens to equal the one row this call wrote, and the field that keeps
    // them apart is asserted by name.
    assert_eq!(
        structured["fleet_task_rows_total"],
        json!(1),
        "the whole log holds one fleet_task row: the ledger started empty"
    );

    // ── the control: the wait was actually served, and after the prompt ──────
    let served = fake.paths();
    // The pre-flight is read for the directory this launch names, and it is read
    // **before** the session exists: the check that turns a misnamed agent into a
    // refusal is only worth anything if it precedes `session.create`, and the
    // recorded order is what says it did.
    let preflight = served
        .iter()
        .position(|entry| entry.starts_with("GET /api/agent?location.directory="))
        .unwrap_or_else(|| {
            panic!("the agent pre-flight was never read for a named agent: {served:?}")
        });
    let created = served
        .iter()
        .position(|entry| entry == "POST /api/session")
        .unwrap_or_else(|| panic!("the session was never created: {served:?}"));
    assert!(
        preflight < created,
        "the agent pre-flight must precede session creation: {served:?}"
    );
    let read_directory = percent_decode(
        served[preflight]
            .split("location.directory=")
            .nth(1)
            .expect("the query carries the directory"),
    );
    assert_eq!(
        read_directory,
        fixture.owned.display().to_string(),
        "the pre-flight is read for the directory the launch named, not the server's own"
    );
    assert!(
        served.iter().any(|entry| entry == "POST /api/session"),
        "the deploy must create the child session: {served:?}"
    );
    assert!(
        served
            .iter()
            .any(|entry| entry == "POST /api/session/ses_fake00000000000000000000/prompt"),
        "the deploy must prompt the session: {served:?}"
    );
    let waited = served
        .iter()
        .position(|entry| {
            entry == "POST /api/experimental/session/ses_fake00000000000000000000/wait"
        })
        .unwrap_or_else(|| panic!("the completion wait was never served: {served:?}"));
    let prompted = served
        .iter()
        .position(|entry| entry.ends_with("/prompt"))
        .expect("the prompt was served");
    assert!(
        prompted < waited,
        "the wait must follow the prompt: {served:?}"
    );
    assert!(
        fake.all_authorized(),
        "every call carries the HTTP Basic credential; the password is never echoed"
    );
    assert_eq!(server.close(), 0);
}

/// The finding, closed in both directions: an agent name the server's
/// `agent.list` does not accept is refused **by name**, before any session is
/// created, and an agent the same list does accept is deployed through the same
/// server.
///
/// Two refusal cases, because the finding has two independent causes and a
/// control that covers only one of them is a control for the other:
///
/// - `General` — the real server's **display name** for the agent it holds as
///   `general`. Measured on opencode 2.0.22, `build` runs and `Build` answers
///   `AgentNotFoundError` in 4 ms with 0 tokens, `reply: null` and no error body
///   anywhere in the API, so this is the defect's own shape and not an invented
///   string.
/// - `space-bunny` — a name this list does not hold at all (the omission case
///   the dispatch named).
///
/// The accepted call then names `general`, which this list does hold, so "the
/// pre-flight refuses every launch" is excluded by the same server answering the
/// next call. **A case-insensitive id match would pass both refusals**, which is
/// why the wrong-case case is here and not only the absent one.
///
/// **The load-bearing assertion is the served path list.** A refusal *message*
/// naming the agent proves only that a string exists; what proves the check ran
/// early is that `POST /api/session` was never served for either refused call,
/// and was served for the accepted one.
#[test]
fn intent_launch_refuses_an_agent_the_servers_list_does_not_name_and_runs_one_it_does() {
    let fixture = LaunchFixture::new("preflight");
    // The measured opencode 2.0.22 id set, less `space-bunny`: `general` is here
    // in lower case only, so the display name is refused and the id is not.
    let fake = FakeOpenCode::start_with(&["build", "general", "explore", "sol"]);
    let args = fixture.args();
    let flag_refs: Vec<&str> = args.iter().map(String::as_str).collect();
    let mut server = Server::spawn(&flag_refs, |command| {
        command.env("INTENT_OPENCODE_SERVER", &fake.address);
        command.env("INTENT_OPENCODE_PASSWORD", "fake-password");
    });
    let owned = fixture.owned.display().to_string();
    let before_digest = sha256_hex(&std::fs::read(&fixture.state).expect("fixture state"));

    let refusals: [(&str, &str); 2] = [
        ("General", "a display name, not an id"),
        ("space-bunny", "a name this list does not hold"),
    ];
    for (index, (agent, label)) in refusals.iter().enumerate() {
        let (result, _) = server.call_tool(
            i64::try_from(index + 1).expect("call id"),
            "intent_launch",
            json!({
                "task": "T-RUN",
                "prompt": "reply with OK",
                "directory": owned,
                "owned_paths": [owned],
                "agent": agent,
                "wait_timeout_ms": 5000,
            }),
        );
        assert_eq!(
            result["isError"],
            json!(true),
            "{label} (`{agent}`) is refused, not deployed: {}",
            result["content"][0]["text"]
        );
        let message = result["content"][0]["text"].as_str().unwrap_or_default();
        assert!(
            message.contains(&format!(
                "agent `{agent}` is not one this server registered"
            )),
            "{label}: the refusal must name the agent as given: {message}"
        );
        assert!(
            message.contains("case-sensitive"),
            "{label}: the refusal must say why the name was refused: {message}"
        );
        assert!(
            message.contains(
                "The ids are [build (Build), general (General), explore (Explore), sol (Sol)]"
            ),
            "{label}: the refusal must list exactly the ids this server holds, with the \
             display names it paired them with, or the caller cannot tell which spelling \
             to use: {message}"
        );
        let served = fake.paths();
        assert!(
            served.iter().all(|entry| entry != "POST /api/session"
                && !entry.ends_with("/prompt")
                && !entry.ends_with("/wait")),
            "{label}: no session, prompt or wait may be served for a refused agent name: \
             {served:?}"
        );
        assert!(
            !std::path::Path::new(&fixture.events).exists()
                || std::fs::read(&fixture.events)
                    .map(|bytes| bytes.is_empty())
                    .unwrap_or(false),
            "{label}: the pre-flight is before the ledger opens, so a refused agent appends \
             nothing"
        );
        assert_eq!(
            before_digest,
            sha256_hex(&std::fs::read(&fixture.state).expect("state")),
            "{label}: a refused agent name must leave the fleet record byte-identical"
        );
        let state = telos_runtime::fleet::FleetState::load(&fixture.state).expect("state parses");
        let task = state.task("T-RUN").expect("T-RUN survives the refusal");
        assert_eq!(
            task.state,
            telos_runtime::fleet::TaskState::Pending,
            "{label}: a refused agent name must leave the task pending"
        );
        assert_eq!(
            task.lease, 0,
            "{label}: a refused agent name must leave no lease"
        );
    }
    // The refusal rests on a read of the server's own list, once per refused
    // call and for the directory the launch named.
    let refused_paths = fake.paths();
    let preflights = refused_paths
        .iter()
        .filter(|entry| entry.starts_with("GET /api/agent?location.directory="))
        .count();
    assert_eq!(
        preflights, 2,
        "one pre-flight read per refused call, and no other route: {refused_paths:?}"
    );
    assert_eq!(
        refused_paths.len(),
        2,
        "a refused agent name costs one read and nothing else: {refused_paths:?}"
    );

    // ── direction 2: an id this same list holds, deployed ────────────────────
    let (result, structured) = server.call_tool(
        9,
        "intent_launch",
        json!({
            "task": "T-RUN",
            "prompt": "reply with OK",
            "directory": owned,
            "owned_paths": [owned],
            "agent": "general",
            "wait_timeout_ms": 5000,
        }),
    );
    assert_eq!(
        result["isError"],
        json!(false),
        "an agent the list names is deployed, so the pre-flight is a check and not a \
         blanket refusal: {}",
        result["content"][0]["text"]
    );
    assert_eq!(
        structured["session"],
        json!("ses_fake00000000000000000000"),
        "the accepted launch answers the session id the server returned"
    );
    let accepted_paths = fake.paths();
    assert!(
        accepted_paths
            .iter()
            .any(|entry| entry == "POST /api/session"),
        "the accepted launch creates its session: {accepted_paths:?}"
    );
    assert!(
        fake.all_authorized(),
        "every call carries the HTTP Basic credential"
    );
    assert_eq!(
        server.close(),
        0,
        "the refusals and the launch are one clean run"
    );
}

/// Every malformed request is refused **by name**, and none of them reaches a
/// provider or leaves a lease behind.
///
/// Each case is a distinct refusal the fleet's own vocabulary already names, and
/// the assertions are on the message rather than on `isError` alone: a check that
/// only asserted "an error came back" would pass over a tool that refused every
/// launch for one wrong reason.
///
/// The fake server is running and must see **nothing**: the admission is before
/// the reservation and before the provider, so a refusal that reached OpenCode
/// would leave a launched session no reader could account for.
#[test]
fn intent_launch_refuses_every_malformed_request_by_name_before_any_provider_call() {
    let cases: Vec<(&str, Value, &str, &str)> = vec![
        (
            "no prompt",
            json!({"task": "T-RUN"}),
            "needs `prompt`",
            "intent_launch",
        ),
        (
            "a blank prompt",
            json!({"task": "T-RUN", "prompt": "   "}),
            "prompt",
            "must not be empty",
        ),
        (
            "a non-string prompt",
            json!({"task": "T-RUN", "prompt": 42}),
            "prompt",
            "must be a string",
        ),
        ("no task", json!({"prompt": "go"}), "task", "needs `task`"),
        (
            "an unknown task",
            json!({"task": "T-NOPE", "prompt": "go"}),
            "no task `T-NOPE`",
            "no task was named, so nothing can be reserved for it",
        ),
        (
            "an unapproved task",
            json!({"task": "T-UNAPPROVED", "prompt": "go"}),
            "is not approved",
            "an unapproved task is not dispatched through this surface",
        ),
        (
            "a task that already holds a lease",
            json!({"task": "T-LEASED", "prompt": "go"}),
            "already holds a lease",
            "this tool reserves before it deploys",
        ),
        (
            "a path the task does not own",
            json!({"task": "T-RUN", "prompt": "go", "owned_paths": ["/etc/passwd"]}),
            "/etc/passwd` is not a path task `T-RUN` owns",
            "every path named must be one the task already owns",
        ),
        (
            "an absent directory",
            json!({"task": "T-RUN", "prompt": "go",
                   "directory": "/home/socol/oc-tmp/intent-launch/no-such-dir"}),
            "does not exist",
            "the agent's working directory is `session.create`'s `location.directory`",
        ),
        (
            "a relative directory",
            json!({"task": "T-RUN", "prompt": "go", "directory": "relative/dir"}),
            "not an absolute path",
            "an agent's working directory resolved against a running server's directory",
        ),
        (
            "half a model",
            json!({"task": "T-RUN", "prompt": "go", "model_provider": "openrouter"}),
            "without `model_id`",
            "`Model.Ref` requires both and one half is not a model",
        ),
        (
            "a parent that is not a session",
            json!({"task": "T-RUN", "prompt": "go", "parent_session": "not-a-session"}),
            "not a session id",
            "`session.create`'s `parentID` is `^ses…`",
        ),
        (
            "an unbounded wait",
            json!({"task": "T-RUN", "prompt": "go", "wait_timeout_ms": 0}),
            "outside (0, 570000]",
            "a completion wait with no bound is a read this tool does not authorise",
        ),
        (
            "an argument the tool does not take",
            json!({"task": "T-RUN", "prompt": "go", "agent_id": "General"}),
            "does not take `agent_id`",
            "this tool deploys agents and does not ignore arguments it was sent",
        ),
    ];
    for (label, arguments, must_name, must_say) in cases {
        let fixture = LaunchFixture::new("refuse");
        let before_digest = sha256_hex(&std::fs::read(&fixture.state).expect("fixture state"));
        let fake = FakeOpenCode::start();
        let args = fixture.args();
        let flag_refs: Vec<&str> = args.iter().map(String::as_str).collect();
        let mut server = Server::spawn(&flag_refs, |command| {
            command.env("INTENT_OPENCODE_SERVER", &fake.address);
            command.env("INTENT_OPENCODE_PASSWORD", "fake-password");
        });
        let (result, _) = server.call_tool(1, "intent_launch", arguments.clone());
        assert_eq!(
            result["isError"],
            json!(true),
            "{label} must be refused, not answered"
        );
        let message = result["content"][0]["text"].as_str().unwrap_or_default();
        assert!(
            message.contains(must_name),
            "{label}: the refusal must name `{must_name}`: {message}"
        );
        assert!(
            message.contains(must_say),
            "{label}: the refusal must explain itself: {message}"
        );
        assert_eq!(
            fake.paths(),
            Vec::<String>::new(),
            "{label}: the admission is before the provider, so nothing may reach OpenCode. \
             None of these cases names an `agent`, so the agent pre-flight must not fire \
             either — a check that reads a server before an argument was supplied is a call \
             the closed argument set does not authorise"
        );
        assert_eq!(server.close(), 0, "{label}: a refusal is a clean exit");
        // The fleet record is untouched by a refusal: no lease, no session.
        //
        // Asserted two ways, and the first is the control. **The bytes** are
        // digested before the call and again after, so a refusal that took a
        // lease, wrote a `session` or rewrote the file through a different
        // serialiser path fails on the digest whatever it did to the values.
        // **The values** are then read back through `FleetState::load` — the
        // parser the supervisor and the CLI both read this file with — rather
        // than matched as a byte substring.
        //
        // The substring form this replaces could never pass: `FleetState::to_toml`
        // writes `approved` before `state` before `lease`
        // (`fleet.rs:428-432`), and so does the `LAUNCH_STATE` fixture
        // literal, so the three-line pattern `state`, `lease`, `approved` was
        // absent from every reachable serialisation. It tested the serialiser's
        // key order, not the refusal.
        let after_digest = sha256_hex(&std::fs::read(&fixture.state).expect("state"));
        assert_eq!(
            before_digest, after_digest,
            "{label}: a refused launch must leave the state file byte-identical"
        );
        let state = telos_runtime::fleet::FleetState::load(&fixture.state).expect("state parses");
        let task = state.task("T-RUN").expect("T-RUN survives the refusal");
        assert_eq!(
            task.state,
            telos_runtime::fleet::TaskState::Pending,
            "{label}: a refused launch must leave the task pending"
        );
        assert_eq!(
            task.lease, 0,
            "{label}: a refused launch must leave no lease"
        );
        assert!(
            task.approved,
            "{label}: a refusal does not unapprove a task"
        );
        assert!(
            task.receipt.is_none(),
            "{label}: a refusal correlated no receipt"
        );
    }
}

/// A launch with no budget account is refused by name, and a second launch of a
/// task the first one leased is refused by name. The pair is the ordering: the
/// second call is refused **because** the first reserved, which is the
/// reserve-before-launch rule doing work rather than a rule restated.
#[test]
fn intent_launch_refuses_without_an_account_and_a_task_already_leased() {
    let fixture = LaunchFixture::new("ordering");
    let fake = FakeOpenCode::start();
    let state = fixture.state.display().to_string();
    let events = fixture.events.display().to_string();
    let owned = fixture.owned.display().to_string();
    let launch_root = fixture.gate_root.display().to_string();
    let flags: Vec<&str> = vec![
        "--state",
        &state,
        "--events",
        &events,
        "--launch-root",
        &launch_root,
        "--no-sessions",
    ];
    let mut server = Server::spawn(&flags, |command| {
        command.env("INTENT_OPENCODE_SERVER", &fake.address);
        command.env("INTENT_OPENCODE_PASSWORD", "fake-password");
    });
    let (result, _) = server.call_tool(
        1,
        "intent_launch",
        json!({"task": "T-RUN", "prompt": "go", "directory": owned.clone()}),
    );
    assert_eq!(
        result["isError"],
        json!(true),
        "a deployment with no reservation is refused: {}",
        result["content"][0]["text"]
    );
    let message = result["content"][0]["text"].as_str().unwrap_or_default();
    assert!(
        message.contains("no budget account") && message.contains("--account"),
        "the refusal names the flag that supplies one: {message}"
    );
    assert_eq!(
        fake.paths(),
        Vec::<String>::new(),
        "no account means the admission stops before the provider"
    );
    assert_eq!(server.close(), 0);

    // Now with the account: the launch succeeds, and the task now holds a lease.
    let args = fixture.args();
    let flag_refs: Vec<&str> = args.iter().map(String::as_str).collect();
    let mut server = Server::spawn(&flag_refs, |command| {
        command.env("INTENT_OPENCODE_SERVER", &fake.address);
        command.env("INTENT_OPENCODE_PASSWORD", "fake-password");
    });
    let (_, first) = server.call_tool(
        1,
        "intent_launch",
        json!({"task": "T-RUN", "prompt": "go", "directory": owned, "wait_timeout_ms": 5000}),
    );
    assert_eq!(first["task"], json!("T-RUN"));
    assert_eq!(first["completed"], json!(true));
    let state = std::fs::read_to_string(&fixture.state).expect("state");
    assert!(
        state.contains("state = \"running\""),
        "the launched task is running in the state file: {state}"
    );

    let (second, _) = server.call_tool(
        2,
        "intent_launch",
        json!({"task": "T-RUN", "prompt": "go again", "wait_timeout_ms": 5000}),
    );
    assert_eq!(
        second["isError"],
        json!(true),
        "a task that holds a lease is refused a second launch"
    );
    let message = second["content"][0]["text"].as_str().unwrap_or_default();
    assert!(
        message.contains("already holds a lease") && message.contains("running"),
        "the second refusal names the state the first launch left: {message}"
    );
    assert_eq!(server.close(), 0);
}

/// `--account` that is not absolute, and `--wait-ms`/`--allowance-usd` outside
/// their bounds, are usage errors at start-up — a launch tool's bounds are
/// refused before a fleet is opened, not discovered per call.
#[test]
fn intent_launch_flags_refuse_an_unbounded_or_ambiguous_envelope() {
    let fixture = LaunchFixture::new("flags");
    let state = fixture.state.display().to_string();
    let account = fixture.account.display().to_string();
    for (label, args) in [
        (
            "a relative account",
            vec![
                "--state".to_string(),
                state.clone(),
                "--account".to_string(),
                "budget.toml".to_string(),
            ],
        ),
        (
            "an allowance above the ceiling",
            vec![
                "--state".to_string(),
                state.clone(),
                "--account".to_string(),
                account.clone(),
                "--allowance-usd".to_string(),
                "100000".to_string(),
            ],
        ),
        (
            "an allowance that is not a number",
            vec![
                "--state".to_string(),
                state.clone(),
                "--account".to_string(),
                account.clone(),
                "--allowance-usd".to_string(),
                "free".to_string(),
            ],
        ),
    ] {
        let mut command = Command::new(env!("CARGO_BIN_EXE_telos-runtime-mcp"));
        let output = command
            .args(&args)
            .env_remove("INTENT_OPENCODE_PASSWORD")
            .env_remove("INTENT_OPENCODE_SERVER")
            .env_remove("HOME")
            .output()
            .expect("run telos-runtime-mcp");
        assert_eq!(
            output.status.code(),
            Some(exit::USAGE),
            "{label} is a usage error: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(
            stderr.contains("telos-runtime-mcp:"),
            "{label} names the tool in its diagnostic: {stderr}"
        );
    }
}

/// The host-capacity refusal arm, kept under test so `--launch-root` is a
/// substitution and not a removal.
///
/// A fixture root carrying a `proc/pressure/cpu` above
/// [`telos_runtime::fleet::launch_policy`]'s limit is refused with
/// `host_refused`, and — the part with weight — **no provider call is made**,
/// because the tick refuses before the first reservation
/// (`tick.rs`: "Refused before any lease"). A gate that admitted under pressure
/// would pass every other test in this file and still be a gate that does
/// nothing.
#[test]
fn intent_launch_refuses_a_launch_the_host_admission_refuses() {
    let fixture = LaunchFixture::new("hostrefused");
    let pressure = fixture.gate_root.join("proc/pressure");
    std::fs::create_dir_all(&pressure).expect("pressure directory");
    std::fs::write(
        pressure.join("cpu"),
        "some avg10=99.00 avg60=99.00 avg300=99.00 total=1\n\
         full avg10=0.00 avg60=0.00 avg300=0.00 total=0\n",
    )
    .expect("pressure fixture");
    let fake = FakeOpenCode::start();
    let args = fixture.args();
    let flag_refs: Vec<&str> = args.iter().map(String::as_str).collect();
    let mut server = Server::spawn(&flag_refs, |command| {
        command.env("INTENT_OPENCODE_SERVER", &fake.address);
        command.env("INTENT_OPENCODE_PASSWORD", "fake-password");
    });
    let (result, _) = server.call_tool(
        1,
        "intent_launch",
        json!({
            "task": "T-RUN",
            "prompt": "go",
            "directory": fixture.owned.display().to_string(),
            "wait_timeout_ms": 5000,
        }),
    );
    assert_eq!(
        result["isError"],
        json!(true),
        "a refused host admission is an error: {}",
        result["content"][0]["text"]
    );
    let message = result["content"][0]["text"].as_str().unwrap_or_default();
    assert!(
        message.contains("host_refused"),
        "the refusal names the gate's own cause: {message}"
    );
    assert_eq!(
        fake.paths(),
        Vec::<String>::new(),
        "the gate refuses before the first reservation, so nothing reaches OpenCode"
    );
    assert_eq!(server.close(), 0);
}
