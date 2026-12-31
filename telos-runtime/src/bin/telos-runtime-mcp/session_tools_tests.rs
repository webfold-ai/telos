//! The tests for `session_tools` (W47/T2), split out of that file for the
//! 1200-line per-file cap (`crates/intent-cli/src/tooling/gates.rs`
//! `MAX_FILE_LINES`, enforced as tooling gate failure #12) — the same
//! `#[path]` split `telos-agent/src/host/operator_channel.rs:632` and
//! `crates/intent-tui/src/agents/session.rs` take.
//!
//! **Every fixture is the landed layout.** A [`Scratch`] is a `work` directory
//! holding `sessions/<id>/` with `events.jsonl` and `session.json`, written by
//! the real [`EventLog`] — so `Session::locate`, `identified`, the cursor
//! arithmetic, the 64 KiB bound, the spend fold and every named refusal are
//! exercised on the record and the directory T1's `telos-runtime session` lays down.
//!
//! **What these cover, and what they cannot.** No test here drives a turn:
//! [`session_send`](super::session_send) dials the session's recorded model
//! through the credential resolver, and W47/T4's acceptance is the case that
//! drives a whole conversation end to end over a mock provider. The claim these
//! tests carry is the layout, the refusal and cursor arithmetic — which is
//! where the control bites — and nothing wider.

use super::*;
use telos_agent::approvals::Approver;
use telos_agent::eventlog::EventLog;
use telos_agent::types::{AssistantMessage, ToolCallRequested, ToolResultAppended};
use telos_agent::{model_loop, providers};

/// A scratch `work` directory with one session under it, removed when the test
/// ends. `tempfile` is not a dependency of this crate, and a test directory that
/// outlives a failed run is litter in `/tmp`.
struct Scratch {
    work: PathBuf,
    id: String,
}

impl Scratch {
    /// An empty `work` with no session in it — what `session_open` is given.
    fn work(label: &str) -> Self {
        let unique = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|elapsed| elapsed.as_nanos())
            .unwrap_or_default();
        let work = std::env::temp_dir().join(format!(
            "intent-mcp-session-{label}-{}-{unique}",
            std::process::id()
        ));
        std::fs::create_dir_all(&work).expect("create the scratch work directory");
        Scratch {
            work,
            id: String::new(),
        }
    }

    fn id(&self) -> &str {
        &self.id
    }

    fn work_str(&self) -> String {
        self.work.display().to_string()
    }

    /// A session under this `work`, holding a record with `session_started`
    /// naming the leaf id and `count` assistant messages, so `session_events`
    /// has rows to page over.
    fn record_with(label: &str, count: usize, width: usize) -> Self {
        let mut scratch = Self::work(label);
        scratch.id = format!("s-{}", std::process::id());
        let dir = scratch.dir();
        std::fs::create_dir_all(&dir).expect("create the session directory");
        let mut log = EventLog::create(&dir.join(RECORD_NAME)).expect("create the record");
        log.append(EventKind::SessionStarted(
            telos_agent::types::SessionStarted {
                session_id: scratch.id.clone(),
                model: "mock/recorded".into(),
                approval: ApprovalMode::Guarded,
                toolset: Toolset::Coding,
                title: Some("fixture".into()),
            },
        ))
        .expect("append session_started");
        for _ in 0..count {
            log.append(EventKind::AssistantMessage(AssistantMessage {
                turn: 0,
                content: "x".repeat(width),
                reasoning: None,
            }))
            .expect("append assistant message");
        }
        // The descriptor T1's `open` writes, read back by `Session::mock`.
        write_json(
            &dir.join(DESCRIPTOR_NAME),
            &json!({
                "id": scratch.id, "model": "mock/recorded", "mode": "guarded",
                "work": scratch.work.display().to_string(), "mock": Value::Null,
            }),
        )
        .expect("write the descriptor");
        scratch
    }

    /// A session whose record asked `call_id` and has not settled it.
    fn asked(label: &str, call_id: &str) -> Self {
        let scratch = Self::record_with(label, 0, 8);
        let mut log = EventLog::open(&scratch.dir().join(RECORD_NAME)).expect("open the record");
        log.append(EventKind::ToolCallRequested(ToolCallRequested {
            turn: 0,
            call_id: call_id.to_string(),
            name: "write".into(),
            args: json!({ "path": "secret.txt" }),
        }))
        .expect("append the asked call");
        scratch
    }

    fn dir(&self) -> PathBuf {
        self.work.join(SESSIONS_SUBDIR).join(&self.id)
    }

    /// The `session_id` / `work` pair every verb but `session_open` takes.
    fn arguments(&self, rest: Value) -> Value {
        let mut object = json!({"session_id": self.id, "work": self.work_str()});
        let map = object.as_object_mut().expect("object");
        for (key, value) in rest.as_object().expect("rest is an object") {
            map.insert(key.clone(), value.clone());
        }
        object
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.work);
    }
}

fn no_options() -> Options {
    Options {
        state: PathBuf::from("/nonexistent/fleet.toml"),
        events: PathBuf::from("/nonexistent/events.jsonl"),
        sessions: false,
        decide_server: "127.0.0.1:1".into(),
        account: None,
        allowance: telos_runtime::budget::MicroUsd::new(0),
        launch_root: PathBuf::from("/"),
    }
}

// ── the layout is `telos-runtime session`'s ──────────────────────────────────────

#[test]
fn a_session_is_five_files_under_work_sessions_id() {
    let scratch = Scratch::record_with("layout", 1, 8);
    let session = Session::locate(&scratch.work, scratch.id()).expect("locate");
    // The five paths T1's `Session` holds, one for one, under
    // `<work>/sessions/<id>/`.
    assert_eq!(
        session.dir,
        scratch.work.join("sessions").join(scratch.id()),
        "the session directory is <work>/sessions/<id>"
    );
    assert_eq!(session.events(), scratch.dir().join(RECORD_NAME));
    assert_eq!(session.descriptor(), scratch.dir().join(DESCRIPTOR_NAME));
    assert_eq!(session.answers(), scratch.dir().join(ANSWERS_NAME));
    assert_eq!(session.state(), scratch.dir().join(STATE_NAME));
    assert_eq!(session.closed(), scratch.dir().join(CLOSED_NAME));
    // The leaf id is the answer, not the path.
    assert_eq!(&session.id, scratch.id());
    assert!(!session.id.contains('/'), "the id is one directory name");
    assert!(
        session.events().is_file(),
        "the record is where the layout says"
    );
}

#[test]
fn an_id_that_is_not_one_directory_name_is_refused_by_name() {
    for id in ["", "..", ".", "-flag", "a/b", "a\\b"] {
        let refusal =
            Session::locate(Path::new("/w"), id).expect_err("an id that is not one directory name");
        assert!(
            refusal.starts_with("session_unknown_id:"),
            "the refusal is the session_unknown_id by name for {id:?}: {refusal}"
        );
    }
}

#[test]
fn a_record_naming_another_session_is_unknown_session() {
    // A directory named for one id holding a record that names another: the id
    // on disk and the id in the record must agree, or a `session_id` could
    // address somebody else's session by sitting in its directory.
    let scratch = Scratch::work("other");
    let dir = scratch.work.join(SESSIONS_SUBDIR).join("s-someone-else");
    std::fs::create_dir_all(&dir).expect("create the session directory");
    let mut log = EventLog::create(&dir.join(RECORD_NAME)).expect("create the record");
    log.append(EventKind::SessionStarted(
        telos_agent::types::SessionStarted {
            session_id: "s-somebody-else".into(),
            model: "mock/recorded".into(),
            approval: ApprovalMode::Guarded,
            toolset: Toolset::Coding,
            title: None,
        },
    ))
    .expect("append session_started");
    let session = Session::locate(&scratch.work, "s-someone-else").expect("locate");
    let refusal = session
        .identified()
        .expect_err("a record naming another id is refused");
    assert!(
        refusal.starts_with("unknown_session:"),
        "the refusal is the unknown_session by name: {refusal}"
    );
    assert!(
        refusal.contains("s-somebody-else"),
        "the refusal names the recorded id: {refusal}"
    );
}

// ── the cursor is exclusive, and never repeats an event ─────────────────

#[test]
fn after_is_exclusive_so_a_cursor_never_repeats_an_event() {
    let scratch = Scratch::record_with("cursor", 6, 8);
    let (first, _) =
        session_events(&no_options(), &scratch.arguments(json!({"after": 1}))).expect("first page");
    let seqs: Vec<u64> = first["events"]
        .as_array()
        .expect("events array")
        .iter()
        .map(|row| row["seq"].as_u64().expect("seq"))
        .collect();
    assert_eq!(
        seqs,
        vec![2, 3, 4, 5, 6, 7],
        "`after: 1` must answer index 2 onward and never index 1 again"
    );
    assert_eq!(first["event_cursor"], json!(7));
    // The cursor this call answered is itself the exclusive resume point.
    let cursor = first["event_cursor"].as_u64().expect("cursor");
    let (second, _) = session_events(&no_options(), &scratch.arguments(json!({"after": cursor})))
        .expect("second page");
    assert_eq!(
        second["events"].as_array().expect("events").len(),
        0,
        "a cursor at the record's end reads nothing twice"
    );
}

#[test]
fn a_cursor_past_the_end_answers_empty_at_the_records_own_last_index() {
    let scratch = Scratch::record_with("past", 3, 8);
    let (answer, _) = session_events(&no_options(), &scratch.arguments(json!({"after": 99})))
        .expect("page past the end");
    assert_eq!(answer["events"].as_array().expect("events").len(), 0);
    // The record holds `count + 2` events: the `clock_anchor` every run opens
    // with (`eventlog.rs:152-166`) and the `session_started` beside it.
    assert_eq!(answer["event_cursor"], json!(4));
    assert_eq!(answer["truncated"], json!(false));
}

// ── the bounded answer, and its truncation marker ───────────────────────

#[test]
fn an_oversized_record_is_truncated_at_the_bound_with_a_resume_cursor() {
    // 40 rows of 8 KiB is ~320 KiB: five times the 64 KiB bound.
    let scratch = Scratch::record_with("big", 40, 8 * 1024);
    let (first, text) = session_events(&no_options(), &scratch.arguments(json!({}))).expect("read");
    assert_eq!(first["truncated"], json!(true), "the bound must bind");
    assert!(
        first["bytes"].as_u64().expect("bytes") <= MAX_EVENTS_BYTES as u64,
        "the answer must stay inside the bound: {}",
        text
    );
    assert!(text.contains("truncated"), "the text names the truncation");
    let cursor = first["event_cursor"].as_u64().expect("cursor");
    assert!(
        cursor > 0,
        "a truncated read still names a cursor to resume"
    );
    // Resuming from that cursor continues without repeating or losing a row.
    let (second, _) = session_events(&no_options(), &scratch.arguments(json!({"after": cursor})))
        .expect("resume");
    let second_seq = second["events"][0]["seq"].as_u64().expect("seq");
    assert_eq!(
        second_seq,
        cursor + 1,
        "the resume cursor is exclusive and lands on the next row"
    );
}

// ── named refusals ─────────────────────────────────────────────────────

#[test]
fn an_unknown_session_is_refused_by_name() {
    let scratch = Scratch::work("absent");
    let refusal = session_status(
        &no_options(),
        &json!({ "session_id": "s-nothing-here", "work": scratch.work_str() }),
    )
    .expect_err("an absent session is refused");
    assert!(
        refusal.starts_with("unknown_session:"),
        "the refusal names the cause: {refusal}"
    );
}

#[test]
fn a_relative_work_is_refused_by_name() {
    let refusal = session_status(
        &no_options(),
        &json!({ "session_id": "s-123", "work": "." }),
    )
    .expect_err("a relative work is refused");
    assert!(
        refusal.contains("is not an absolute path"),
        "the refusal names the cause: {refusal}"
    );
}

#[test]
fn an_argument_outside_the_closed_set_is_refused() {
    let scratch = Scratch::record_with("closed", 1, 8);
    let refusal = session_events(&no_options(), &scratch.arguments(json!({"cursor": 0})))
        .expect_err("an unknown argument is refused");
    assert!(
        refusal.contains("does not take `cursor`"),
        "the refusal names the argument: {refusal}"
    );
}

#[test]
fn a_closed_session_is_refused_by_name_and_leaves_the_record_readable() {
    let scratch = Scratch::record_with("closed-mark", 1, 8);
    write_json(
        &scratch.dir().join(CLOSED_NAME),
        &json!({"session": scratch.id(), "closed_ms": 0}),
    )
    .expect("write the close marker");
    let refusal = session_send(&no_options(), &scratch.arguments(json!({"text": "hello"})))
        .expect_err("a closed session takes no turn");
    assert!(
        refusal.starts_with("session_closed:"),
        "the refusal is the session_closed by name: {refusal}"
    );
    // The read verbs still answer: a close ends the conversation, not the record.
    let (status, _) = session_status(&no_options(), &scratch.arguments(json!({})))
        .expect("a closed session still reads");
    assert_eq!(status["state"], json!("closed"));
    assert_eq!(status["closed"], json!(true));
}

// ── one writer per record ──────────────────────────────────────────────

#[test]
fn a_second_writer_is_refused_by_name_while_the_lock_is_held() {
    let scratch = Scratch::record_with("lock", 1, 8);
    let session = Session::locate(&scratch.work, scratch.id()).expect("locate");
    let _held = WriterLock::take(&session).expect("take the lock");
    let refusal = WriterLock::take(&session).expect_err("a second writer is refused");
    assert!(
        refusal.starts_with("session_locked:"),
        "the refusal is the session_locked by name: {refusal}"
    );
    // Released on drop, so the record is writable again afterwards.
    drop(_held);
    assert!(
        WriterLock::take(&session).is_ok(),
        "the lock is released when its holder drops it"
    );
    assert!(session
        .dir
        .join(telos_runtime::session_writer::WRITER_LOCK)
        .exists());
}

// ── `session_answer`: the binding, and the named refusals ───────────────

#[test]
fn an_answer_bound_to_another_call_is_refused_by_name() {
    // The control: binding to the wrong call id must redden this refusal.
    let scratch = Scratch::asked("mismatch", "call-asked");
    let refusal = session_answer(
        &no_options(),
        &scratch.arguments(json!({"call_id": "call-other", "decision": "allow"})),
    )
    .expect_err("a wrong call id is refused");
    assert!(
        refusal.starts_with("call_mismatch:"),
        "the refusal is the call_mismatch by name: {refusal}"
    );
    assert!(
        refusal.contains("call-asked"),
        "the refusal names the call that was asked: {refusal}"
    );
    assert!(
        !scratch.dir().join(ANSWERS_NAME).exists(),
        "a refused answer writes no row"
    );
}

#[test]
fn a_settled_call_is_refused_as_already_settled() {
    let scratch = Scratch::asked("settled", "call-asked");
    let mut log = EventLog::open(&scratch.dir().join(RECORD_NAME)).expect("open the record");
    log.append(EventKind::ToolResultAppended(ToolResultAppended {
        turn: 0,
        call_id: "call-asked".into(),
        ok: true,
        output: "wrote".into(),
        error: None,
    }))
    .expect("append the result");
    let refusal = session_answer(
        &no_options(),
        &scratch.arguments(json!({"call_id": "call-asked", "decision": "allow"})),
    )
    .expect_err("a settled call is refused");
    assert!(
        refusal.starts_with("already_settled:"),
        "the refusal is the already_settled by name: {refusal}"
    );
}

#[test]
fn an_answer_with_no_asked_call_is_refused_as_no_pending_request() {
    let scratch = Scratch::record_with("bare", 1, 8);
    let refusal = session_answer(
        &no_options(),
        &scratch.arguments(json!({"call_id": "call-anything", "decision": "deny"})),
    )
    .expect_err("nothing asked is refused");
    assert!(
        refusal.starts_with("no_pending_request:"),
        "the refusal is the no_pending_request by name: {refusal}"
    );
}

#[test]
fn a_resolved_answer_is_bound_to_its_own_call_in_the_sessions_answers() {
    // The positive path: the row written here is the row T1's `session answer`
    // writes and T1's `send --until settle` reads, field for field.
    let scratch = Scratch::asked("bound", "call-asked");
    let (answer, text) = session_answer(
        &no_options(),
        &scratch.arguments(json!({"call_id": "call-asked", "decision": "allow"})),
    )
    .expect("the answer resolves");
    assert_eq!(answer["resolved"], json!(true));
    assert!(
        text.contains("call-asked"),
        "the text names the call: {text}"
    );
    assert_eq!(
        answer["target"],
        json!("write secret.txt"),
        "the answer is bound to the asked call's own cut-in"
    );
    let rows = std::fs::read_to_string(scratch.dir().join(ANSWERS_NAME)).expect("the answers row");
    let row: Value = serde_json::from_str(rows.trim()).expect("one row");
    assert_eq!(row["call_id"], json!("call-asked"));
    assert_eq!(row["target"], json!("write secret.txt"));
    assert_eq!(row["verdict"], json!("allow"));
    assert_eq!(row["surface"], json!("intent-mcp"));
    // The seam's own ask is the other side of the binding: the verdict is
    // queued FOR this call, so an ask for a different call is refused with both
    // ids named — and the refusal is fail-closed, consuming the queue rather
    // than leaving an allow to spend on the next ask. Re-submitting for its own
    // call is what allows it.
    let session = Session::locate(&scratch.work, scratch.id()).expect("locate");
    let mut host = reopen(&session, ApprovalMode::Guarded).expect("reopen");
    let asked = pending_call(&Fold::of(host.events()))
        .expect("the record's own pending call")
        .clone();
    assert!(
        submit_answer(&mut host, &session, &asked).expect("submit"),
        "the recorded verdict is submitted for that call"
    );
    let request = |call_id: &str| telos_agent::approvals::ApprovalRequest {
        turn: 0,
        call_id: call_id.to_string(),
        name: "write".into(),
        args: json!({ "path": "secret.txt" }),
        rule: "guarded write".into(),
        requirement: telos_agent::approvals::HumanRequirement::Any,
    };
    match host.operator().verdict(&request("call-other")).verdict {
        telos_agent::approvals::Verdict::Deny(reason) => assert!(
            reason.contains("call-asked") && reason.contains("call-other"),
            "the seam names both calls: {reason}"
        ),
        other => panic!("a bound answer must not authorise another call: {other:?}"),
    }
    match host.operator().verdict(&request("call-asked")).verdict {
        telos_agent::approvals::Verdict::Deny(reason) => assert!(
            reason.contains("no operator verdict is queued"),
            "the refused ask took the queue with it, so the allow is not left to spend: {reason}"
        ),
        other => panic!("the mismatched ask must not leave a queued allow: {other:?}"),
    }
    // Submitted again for its own call, the same row allows it.
    assert!(submit_answer(&mut host, &session, &asked).expect("submit again"));
    assert_eq!(
        host.operator().verdict(&request("call-asked")).verdict,
        telos_agent::approvals::Verdict::Allow,
        "the bound answer authorises the call it was bound to"
    );
}

#[test]
fn a_zero_window_is_refused_and_a_decision_this_cannot_read_authorises_nothing() {
    let scratch = Scratch::asked("window", "call-asked");
    for arguments in [
        json!({"call_id": "call-asked", "decision": "allow", "window": 0}),
        json!({"call_id": "call-asked", "decision": "maybe"}),
    ] {
        let refusal = session_answer(&no_options(), &scratch.arguments(arguments.clone()))
            .expect_err("refused");
        assert!(
            refusal.contains("window 0") || refusal.contains("unknown decision"),
            "the refusal names the cause: {refusal}"
        );
    }
}

// ── `session_status` and `session_open` ────────────────────────────────

#[test]
fn status_folds_the_record_into_idle_with_model_and_spend() {
    let scratch = Scratch::record_with("status", 2, 8);
    let (answer, text) =
        session_status(&no_options(), &scratch.arguments(json!({}))).expect("status");
    assert_eq!(answer["state"], json!("idle"));
    assert_eq!(answer["model"], json!("mock/recorded"));
    assert_eq!(answer["title"], json!("fixture"));
    assert_eq!(answer["session_id"], json!(scratch.id()));
    // `session_started` + the `clock_anchor` every run opens with, plus the two
    // assistant messages this fixture carries.
    assert_eq!(answer["events"], json!(4));
    assert_eq!(answer["spend"]["micro_usd"], json!(0));
    assert!(
        text.starts_with("idle · mock/recorded"),
        "the text states the state and the model: {text}"
    );
}

#[test]
fn status_reports_awaiting_approval_from_the_records_own_pending_call() {
    let scratch = Scratch::asked("awaiting", "call-asked");
    let (answer, _) = session_status(&no_options(), &scratch.arguments(json!({}))).expect("status");
    assert_eq!(answer["state"], json!("awaiting_approval"));
    assert_eq!(answer["pending_call"]["call_id"], json!("call-asked"));
    assert_eq!(answer["pending_call"]["target"], json!("write secret.txt"));
}

#[test]
fn usd_to_micro_is_exact_rather_than_a_float() {
    assert_eq!(usd_to_micro("0.000420"), 420);
    assert_eq!(usd_to_micro("1"), 1_000_000);
    assert_eq!(usd_to_micro("12.5"), 12_500_000);
    assert_eq!(usd_to_micro("not a number"), 0);
    assert_eq!(micro_to_usd(420), "0.000420");
}

/// The wall clock in whole epoch seconds — the unit `mint_id` stamps into a
/// session id.
fn epoch_secs() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|elapsed| elapsed.as_secs())
        .unwrap_or(0)
}

#[test]
fn session_open_lays_out_the_directory_and_answers_the_leaf_id() {
    let scratch = Scratch::work("open");
    // The epoch window is anchored at the CALL, not at the end of it. The id is
    // minted at the start of the open (`mint_id`), but the open then connects
    // the configured MCP servers, which takes seconds on a loaded host — so a
    // window measured after the call blames the id for the connect's
    // duration. The id must carry the seconds of the call it was minted in.
    let before_secs = epoch_secs();
    let (answer, text) = session_open(
        &no_options(),
        &json!({
            "work": scratch.work_str(),
            "title": "a conversation",
            "mode": "guarded",
        }),
    )
    .expect("open a session");
    let id = answer["session_id"].as_str().expect("the leaf id");
    // T1's `mint_id`: `s-<epoch seconds>-<pid>` (`session_cmd.rs:247`).
    assert!(
        id.starts_with("s-") && !id.contains('/'),
        "the answer is a leaf id, not a path: {id}"
    );
    assert_eq!(
        id.rsplit_once('-')
            .and_then(|(_, pid)| pid.parse::<u32>().ok()),
        Some(std::process::id()),
        "the id ends in this process's pid, as T1's mint_id does"
    );
    let minted_at = id
        .trim_start_matches("s-")
        .split_once('-')
        .and_then(|(secs, _)| secs.parse::<u64>().ok());
    let now_secs = epoch_secs();
    assert!(
        minted_at.is_some_and(|secs| secs >= before_secs && secs <= now_secs),
        "the id carries the epoch seconds, as T1's mint_id does: {id:?} vs {now_secs}"
    );
    assert_eq!(answer["model"], json!(DEFAULT_MODEL));
    assert_eq!(answer["mode"], json!("guarded"));
    assert!(
        text.contains("opened"),
        "the text names the session: {text}"
    );
    // The five files, in the layout the answer names.
    let dir = scratch.work.join(SESSIONS_SUBDIR).join(id);
    assert!(dir.join(RECORD_NAME).is_file(), "the record is there");
    assert!(
        dir.join(DESCRIPTOR_NAME).is_file(),
        "the descriptor is there"
    );
    assert!(dir.join(STATE_NAME).is_file(), "the state row is there");
    assert!(
        !dir.join(ANSWERS_NAME).exists() && !dir.join(CLOSED_NAME).exists(),
        "the two files this open does not write are absent, not empty"
    );
    // The status read of the same leaf id folds the same record.
    let (status, _) = session_status(
        &no_options(),
        &json!({"session_id": id, "work": scratch.work_str()}),
    )
    .expect("status");
    assert_eq!(status["state"], json!("idle"));
    assert_eq!(status["session_id"], json!(id));
}

#[test]
fn an_unknown_mode_is_refused_by_name() {
    let scratch = Scratch::work("mode");
    let refusal = session_open(
        &no_options(),
        &json!({"work": scratch.work_str(), "mode": "yolo"}),
    )
    .expect_err("an unknown mode is refused");
    assert!(
        refusal.contains("unknown mode `yolo`"),
        "the refusal names the mode: {refusal}"
    );
}

#[test]
fn the_prompt_is_the_one_every_cli_session_is_given() {
    // The bytes are the canonical text (`crates/intent-cli/src/drive.rs:25`).
    // This cannot compare against the constant itself: `intent-cli` depends on
    // `telos-runtime`, so the import is a cycle. It checks the shape, and the
    // mirror is a standing obligation named in the module head.
    assert_eq!(
        DEFAULT_SYSTEM_PROMPT,
        concat!(
            "You are intent, a workspace coding agent. Directory roles:\n",
            "1. Working directory: the provided tools run here and the task's deliverables are written here.\n",
            "2. Agent workspace: identity, instructions (AGENTS.md/CLAUDE.md, in the working directory, else in the home directory) and memory (.intent/memory.jsonl); read them, and write no deliverables there.\n",
            "3. Intent state: .intent/ and sessions/<id>/ hold intent's own records and configuration; never write deliverables into them.\n",
            "Prefer the smallest set of tool calls that finishes the task; when the work is done, reply with a short summary of what you did and stop calling tools."
        ),
        "the mirror must not drift from intent-cli's DEFAULT_SYSTEM_PROMPT"
    );
    let config = model_loop::RunConfig {
        model: providers::ModelRef::parse(DEFAULT_MODEL).expect("the default model parses"),
        system_prompt: Some(DEFAULT_SYSTEM_PROMPT.into()),
    };
    assert!(config.system_prompt.is_some(), "no session opens with None");
}

#[test]
fn managed_claim_drives_native_loop_and_replay_never_reconnects() {
    use telos_runtime::session_endpoint::{Request, SessionEndpoint};
    let mut scratch = Scratch::work("managed-drive");
    let endpoint = SessionEndpoint::new(
        &scratch.work,
        Some("test-only".into()),
        ApprovalMode::Guarded,
    );
    let (code, created) = endpoint.respond(&Request {
        method: "POST",
        path: "/v1/sessions",
        query: "",
        body: br#"{"model":"mock/recorded"}"#,
        credential: Some("test-only"),
    });
    assert_eq!(code, 201, "{created}");
    scratch.id = created["session"]["id"].as_str().unwrap().to_string();
    let path = format!("/v1/sessions/{}/inputs", scratch.id);
    let (code, admitted) = endpoint.respond(&Request {
        method: "POST",
        path: &path,
        query: "",
        body: br#"{"input_id":"op-1","text":" hello "}"#,
        credential: Some("test-only"),
    });
    assert_eq!(code, 200, "{admitted}");
    let fixture = scratch.work.join("recorded.json");
    let sse = concat!(
        "data: {\"choices\":[{\"index\":0,\"delta\":{\"content\":\"hello back\"},\"finish_reason\":null}]}\n\n",
        "data: {\"choices\":[{\"index\":0,\"delta\":{},\"finish_reason\":\"stop\"}]}\n\n",
        "data: [DONE]\n\n"
    );
    write_json(&fixture, &json!({"steps":[{"sse":sse}]})).unwrap();
    let descriptor = scratch.dir().join(DESCRIPTOR_NAME);
    let mut row: Value = serde_json::from_slice(&std::fs::read(&descriptor).unwrap()).unwrap();
    row["mock"] = json!(fixture);
    write_json(&descriptor, &row).unwrap();
    let args = scratch.arguments(json!({"input_id":"op-1","text":" hello "}));
    let (result, _) = session_send(&no_options(), &args).expect("drive exact claim");
    assert_eq!(result["replayed"], false);
    assert_eq!(result["outcome"], "complete");
    let journal = scratch.dir().join(RECORD_NAME);
    let before = std::fs::read(&journal).unwrap();
    let record = telos_agent::eventlog::resume(&journal).unwrap();
    assert_eq!(telos_agent::eventlog::acked_claims(&record.events).len(), 1);
    assert!(telos_agent::eventlog::pending_claims(&record.events).is_empty());
    // A reconnect would fail: prove replay is from the durable journal only.
    std::fs::remove_file(&fixture).unwrap();
    let (replay, _) = session_send(&no_options(), &args).expect("read acknowledged claim");
    assert_eq!(replay["replayed"], true);
    assert_eq!(std::fs::read(&journal).unwrap(), before);
    assert!(session_send(
        &no_options(),
        &scratch.arguments(json!({"input_id":"op-1","text":"hello"}))
    )
    .is_err());
    assert!(session_send(&no_options(), &scratch.arguments(json!({"text":"hello"}))).is_err());
}
