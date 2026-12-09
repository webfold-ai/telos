//! W09 acceptance: one loop, durable inbox, scheduler, wake-on-event, restart
//! safety and both-mode record parity. Every control in
//! `scripts/w09-controls.py` names one test here (or one `--lib` test) and
//! requires it red on the seeded removal.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use telos_agent::model_loop::{run_session, LoopLimits, RunConfig};
use telos_agent::providers::mock::{MockProvider, MockStep};
use telos_agent::providers::ModelRef;
use telos_agent::types::{
    Event, EventKind, Host, JobEvent, JobOp, StreamDispatch, StreamKind, ToolCall, Toolset,
    TurnInput,
};
use telos_core::clock::{ClockSource, ClockTriad, FakeClock};
use telos_runtime::{Daemon, JobClass, JobState, ModeProfile, RealSleeper, WakeReason};

static N: AtomicU64 = AtomicU64::new(0);

struct Dir(PathBuf);
impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn dir(label: &str) -> Dir {
    let n = N.fetch_add(1, Ordering::Relaxed);
    let p = std::env::temp_dir().join(format!("intent-w09-{label}-{}-{n}", std::process::id()));
    std::fs::create_dir_all(&p).expect("create temp dir");
    Dir(p)
}

fn model() -> ModelRef {
    ModelRef {
        provider: "mock".into(),
        model: "recorded".into(),
    }
}

fn clock(mono: i64) -> Box<dyn ClockSource> {
    Box::new(FakeClock::new(ClockTriad::new(
        mono,
        mono,
        1_700_000_000_000,
    )))
}

fn reply(text: &str) -> MockStep {
    MockStep {
        sse: format!(
            "data: {{\"choices\":[{{\"delta\":{{\"content\":\"{text}\"}}}}]}}\n\n\
             data: {{\"choices\":[{{\"delta\":{{}},\"finish_reason\":\"stop\"}}]}}\n\n\
             data: [DONE]\n\n"
        ),
        fail_after_bytes: None,
        fail_code: None,
    }
}

fn open_companion(log: &Path, work: &Path, clock: Box<dyn ClockSource>) -> Daemon {
    Daemon::open_with_clock(
        ModeProfile::companion(),
        telos_agent::approvals::NamedMode::default(),
        log,
        work,
        model(),
        "ses_daemon",
        clock,
    )
    .expect("open daemon")
}

fn requeue_count(events: &[Event]) -> usize {
    events
        .iter()
        .filter(|e| matches!(&e.kind, EventKind::Job(p) if p.op == JobOp::Requeue))
        .count()
}

/// T2 acceptance: a scheduled job runs and its result is folded into the
/// companion session log.
#[test]
fn scheduled_job_runs_and_folds_into_the_companion_log() {
    let d = dir("scheduled");
    let log = d.0.join("events.jsonl");
    let mut daemon = open_companion(&log, &d.0, clock(0));
    let id = daemon
        .submit_job(JobClass::OneShot, "sync the notes", "@at 0")
        .expect("submit");
    let mut provider = MockProvider::new(vec![reply("job done")]);
    let outcome = daemon.tick(&mut provider, 0).expect("tick");
    assert_eq!(outcome.admitted, vec![id.clone()]);
    assert_eq!(outcome.completed, vec![(id.clone(), true)]);

    let tags: Vec<&str> = daemon.events().iter().map(|e| e.kind.tag()).collect();
    assert!(tags.contains(&"job"), "job rows are recorded: {tags:?}");
    assert!(
        daemon.events().iter().any(
            |e| matches!(&e.kind, EventKind::AssistantMessage(m) if m.content.contains("job done"))
        ),
        "the scheduled turn's result is in the log: {tags:?}"
    );
    assert_eq!(daemon.job_state(&id), Some(JobState::Done));
}

/// T4 acceptance: an inbox claim (an external event or a child completion)
/// wakes a bounded wait deterministically — the sleeper performs the delivery,
/// and the next poll sees it.
#[test]
fn an_inbox_claim_wakes_the_scheduler() {
    let d = dir("wake-inbox");
    let log = d.0.join("events.jsonl");
    let daemon = std::rc::Rc::new(std::cell::RefCell::new(open_companion(
        &log,
        &d.0,
        clock(0),
    )));

    struct DeliverOnSleep(std::rc::Rc<std::cell::RefCell<Daemon>>);
    impl telos_runtime::Sleeper for DeliverOnSleep {
        fn sleep_ms(&mut self, _ms: u64) {
            let mut daemon = self.0.borrow_mut();
            let _ = daemon.deliver(&TurnInput::User {
                text: "channel message".into(),
            });
        }
    }

    let mut sleeper = DeliverOnSleep(daemon.clone());
    let reason = telos_runtime::wake::wait_bounded(&mut sleeper, 200, || {
        !telos_agent::eventlog::pending_claims(daemon.borrow().events()).is_empty()
    });
    assert_eq!(reason, WakeReason::Event);
    assert_eq!(
        telos_agent::eventlog::pending_claims(daemon.borrow().events())[0].input,
        TurnInput::User {
            text: "channel message".into()
        }
    );
}

/// T1 acceptance: both modes write the same record kinds through the same loop
/// and the same pipeline; only the profile's data differs.
#[test]
fn both_modes_write_the_same_record_kinds() {
    let d = dir("modes");
    let mut tags_by_mode = Vec::new();
    let mut toolset_by_mode = Vec::new();
    for (label, profile) in [
        ("workspace", ModeProfile::workspace()),
        ("companion", ModeProfile::companion()),
    ] {
        let work = d.0.join(label);
        std::fs::create_dir_all(&work).expect("work");
        let log = work.join("events.jsonl");
        let mut host = profile
            .open(
                telos_agent::approvals::NamedMode::new(Some(
                    telos_agent::types::ApprovalMode::Sovereign,
                )),
                &log,
                &work,
                "mock/recorded",
                "ses_mode",
            )
            .expect("open");
        let mut provider = MockProvider::new(vec![reply("hello")]);
        let config = RunConfig {
            model: model(),
            system_prompt: None,
        };
        run_session(
            &mut host,
            &mut provider,
            TurnInput::User { text: "hi".into() },
            &config,
            &LoopLimits::default(),
        )
        .expect("run");
        tags_by_mode.push(
            host.events()
                .iter()
                .map(|e| e.kind.tag())
                .collect::<Vec<&str>>(),
        );
        toolset_by_mode.push(
            host.events()
                .iter()
                .find_map(|e| match &e.kind {
                    EventKind::SessionStarted(s) => Some(s.toolset),
                    _ => None,
                })
                .expect("session_started"),
        );
    }
    assert_eq!(
        tags_by_mode[0], tags_by_mode[1],
        "both modes MUST write the same record kinds"
    );
    assert_eq!(toolset_by_mode, vec![Toolset::Coding, Toolset::Companion]);
}

/// T2 control (`ctrl-w09-second-loop`): the runtime MUST NOT spawn a second
/// loop, thread or async runtime. This is a static structural check over the
/// crate sources; seeding `std::thread::spawn` in `daemon.rs` turns it red.
#[test]
fn runtime_has_no_second_loop_or_thread() {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut run_session_sites = 0usize;
    for entry in std::fs::read_dir(&src).expect("read src") {
        let path = entry.expect("entry").path();
        if path.extension().and_then(|e| e.to_str()) != Some("rs") {
            continue;
        }
        let text = std::fs::read_to_string(&path).expect("read source");
        for needle in ["thread::spawn", "tokio", "async fn", "Runtime::new"] {
            assert!(
                !text.contains(needle),
                "{} MUST NOT contain a second runtime token {needle:?}",
                path.display()
            );
        }
        run_session_sites += text.matches("run_session(").count();
    }
    assert_eq!(
        run_session_sites, 1,
        "exactly one loop invocation site is allowed"
    );
}

/// T2 acceptance: a child completion is consumed at a step boundary through the
/// orchestrator (never awaited), and the turn completes in the same log.
#[test]
fn child_event_is_consumed_at_the_boundary() {
    let d = dir("child");
    let log = d.0.join("events.jsonl");
    let mut host = ModeProfile::workspace()
        .open(
            telos_agent::approvals::NamedMode::new(Some(
                telos_agent::types::ApprovalMode::Sovereign,
            )),
            &log,
            &d.0,
            "mock/recorded",
            "ses_child",
        )
        .expect("open");
    let child = "st-test";
    host.append(EventKind::StreamDispatch(Box::new(StreamDispatch {
        stream: child.into(),
        kind: StreamKind::Subagent,
        parent: "ses_child".into(),
        session: "ses_child".into(),
        // W33/R2: the dispatched stream's own session, distinct from the
        // owning session the daemon reads.
        child_session: Some("sub-child-work".into()),
        prompt: "work".into(),
        model: "mock/recorded".into(),
        tools: vec![],
        budget: None,
        expect_us: None,
        worktree: None,
    })))
    .expect("dispatch");

    let mut provider = MockProvider::new(vec![reply("child noted")]);
    let config = RunConfig {
        model: model(),
        system_prompt: None,
    };
    run_session(
        &mut host,
        &mut provider,
        TurnInput::ChildEvent {
            child: child.into(),
            payload: serde_json::json!({"kind": "done", "output": "ok"}),
        },
        &config,
        &LoopLimits::default(),
    )
    .expect("run child event");
    assert!(
        host.events()
            .iter()
            .any(|e| matches!(&e.kind, EventKind::StreamResult(r) if r.stream == child && r.ok)),
        "the child's single terminal result is recorded"
    );
}

/// T3 acceptance: the `schedule` tool adds and removes jobs through the single
/// dispatch seam, and every call is an event.
#[test]
fn schedule_tool_adds_and_removes_through_the_dispatch_seam() {
    let d = dir("tool");
    let log = d.0.join("events.jsonl");
    // The schedule tool mutates state, so this case NAMES `sovereign` for the
    // session it opens: an explicit, per-invocation choice, stated here because
    // the tool under test is a mutator. It is not a default and the profile no
    // longer carries one — `ModeProfile::approval` is deleted, so naming nothing
    // resolves `Guarded` and `schedule` would be asked rather than executed.
    let mut host = ModeProfile::companion()
        .open(
            telos_agent::approvals::NamedMode::new(Some(
                telos_agent::types::ApprovalMode::Sovereign,
            )),
            &log,
            &d.0,
            "mock/recorded",
            "ses_tool",
        )
        .expect("open");
    let add = ToolCall {
        call_id: "call_sched_1".into(),
        name: "schedule".into(),
        args: serde_json::json!({
            "op": "add",
            "class": "heartbeat",
            "prompt": "check the inbox",
            "schedule": "@every 60",
            "session": "ses_tool",
        }),
    };
    let result = telos_agent::seam::dispatch(&mut host, &add, 0).expect("dispatch");
    assert!(result.ok, "{:?}", result.error);
    let jobs = telos_agent::jobs::project(host.events());
    assert_eq!(jobs.len(), 1);
    assert_eq!(jobs[0].state, JobState::Pending);
    let id = jobs[0].id.clone();

    let remove = ToolCall {
        call_id: "call_sched_2".into(),
        name: "schedule".into(),
        args: serde_json::json!({"op": "remove", "job": id, "session": "ses_tool"}),
    };
    let result = telos_agent::seam::dispatch(&mut host, &remove, 0).expect("dispatch");
    assert!(result.ok, "{:?}", result.error);
    assert_eq!(
        telos_agent::jobs::project(host.events())[0].state,
        JobState::Removed
    );
    // Every call is an event: request + result, plus one `job` row each.
    let job_rows = host
        .events()
        .iter()
        .filter(|e| matches!(e.kind, EventKind::Job(_)))
        .count();
    assert_eq!(job_rows, 2);
}

/// T4 acceptance: a file change and a timeout both wake a bounded wait
/// deterministically, and no timeout longer than requested.
#[test]
fn wake_on_event_and_timeout_are_deterministic() {
    let d = dir("wake");
    let file = d.0.join("watched.txt");
    std::fs::write(&file, b"a").expect("write");
    let mut watch = telos_runtime::FileChange::new(&file);
    let mut sleeper = RealSleeper;
    // A bounded wait that cannot see the change times out at the deadline.
    let reason = telos_runtime::wake::wait_bounded(&mut sleeper, 120, || watch.poll());
    assert_eq!(reason, WakeReason::Timeout);

    // A changed file fires on the next poll.
    std::fs::write(&file, b"b").expect("write");
    let reason = telos_runtime::wake::wait_bounded(&mut sleeper, 120, || watch.poll());
    assert_eq!(reason, WakeReason::Event);
}

/// T2 acceptance: a claimed-but-unacked delivery is resumed from the durable
/// inbox by the next tick, exactly once.
#[test]
fn a_pending_inbox_claim_is_resumed_by_the_next_tick() {
    let d = dir("inbox");
    let log = d.0.join("events.jsonl");
    let mut daemon = open_companion(&log, &d.0, clock(0));
    let id = daemon
        .submit_job(JobClass::OneShot, "resume me", "@at 0")
        .expect("submit");
    // A delivery written before a crash: the claim is durable, the ack is not.
    daemon
        .deliver(&TurnInput::Scheduled { job: id.clone() })
        .expect("deliver");
    let mut provider = MockProvider::new(vec![reply("resumed")]);
    let outcome = daemon.tick(&mut provider, 0).expect("tick");
    assert_eq!(outcome.completed, vec![(id.clone(), true)]);
    assert!(telos_agent::eventlog::pending_claims(daemon.events()).is_empty());
    assert!(daemon.events().iter().any(
        |e| matches!(&e.kind, EventKind::AssistantMessage(m) if m.content.contains("resumed"))
    ));
}

/// T5 acceptance (`ctrl-w09-lost-job`, `ctrl-w09-double-requeue`): a job left
/// Running by a crash is re-queued exactly once from the log, and a redelivered
/// recovery does not duplicate it. Both directions are seeded.
#[test]
fn restart_requeues_running_job_exactly_once() {
    let d = dir("restart");
    let log = d.0.join("events.jsonl");
    let mut first = open_companion(&log, &d.0, clock(0));
    let id = first
        .submit_job(JobClass::OneShot, "sync", "@at 0")
        .expect("submit");
    // Crash mid-job: the start is durable, the finish is not.
    first.claim_job(&id).expect("claim");
    drop(first);

    let second = open_companion(&log, &d.0, clock(1_000));
    for e in second.events() {
        if let EventKind::Job(p) = &e.kind {
            println!(
                "[w09-evidence] seq={} op={:?} job={} reason={:?}",
                e.seq, p.op, p.job, p.reason
            );
        }
    }
    println!("[w09-evidence] requeued_on_restart={:?}", second.requeued());
    assert_eq!(
        second.requeued(),
        std::slice::from_ref(&id),
        "a Running job MUST be re-queued on restart"
    );
    assert_eq!(requeue_count(second.events()), 1);
    assert_eq!(second.job_state(&id), Some(JobState::Pending));
    drop(second);

    // Redelivered recovery over the same record: no second requeue.
    let third = open_companion(&log, &d.0, clock(2_000));
    println!(
        "[w09-evidence] requeued_on_second_restart={:?} total_requeue_rows={}",
        third.requeued(),
        requeue_count(third.events())
    );
    assert!(
        third.requeued().is_empty(),
        "a requeued job MUST NOT be re-queued again"
    );
    assert_eq!(requeue_count(third.events()), 1);
}

/// T5 direction seed helper: a job that finished normally is never re-queued.
#[test]
fn a_finished_job_is_never_requeued() {
    let d = dir("finished");
    let log = d.0.join("events.jsonl");
    let mut first = open_companion(&log, &d.0, clock(0));
    let id = first
        .submit_job(JobClass::OneShot, "sync", "@at 0")
        .expect("submit");
    let mut provider = MockProvider::new(vec![reply("done")]);
    first.tick(&mut provider, 0).expect("tick");
    assert_eq!(first.job_state(&id), Some(JobState::Done));
    drop(first);
    let second = open_companion(&log, &d.0, clock(1_000));
    assert!(second.requeued().is_empty());
    assert_eq!(requeue_count(second.events()), 0);
}

/// T3/T2 control helper: `JobEvent` rows are additive on schema v1 — an old log
/// with no `job` row replays unchanged, and a v1 line carrying one round-trips.
#[test]
fn job_rows_are_additive_on_schema_v1() {
    let legacy = r#"{"v":1,"seq":0,"type":"assistant_message","turn":0,"content":"x"}"#;
    let parsed: Event = serde_json::from_str(legacy).expect("legacy v1 replay");
    assert_eq!(parsed.kind.tag(), "assistant_message");

    let row = Event::new(1, EventKind::Job(Box::new(JobEvent::start("job-1", None))));
    let line = serde_json::to_string(&row).expect("serialize");
    assert!(line.contains("\"type\":\"job\""), "{line}");
    let back: Event = serde_json::from_str(&line).expect("round-trip");
    assert_eq!(back.kind.tag(), "job");
}
