//! W27 — loop visibility: task close at quiescence, the `SplitTag` invariant,
//! reasoning fold survival, guard/plan cut-in rows and estimate/actual pairing.
//!
//! The falsifiable controls in `scripts/w27-controls.py` name tests in this
//! file (C-L1, C-L2, C-L3, C-L4).

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use telos_agent::model_loop::{run_session, LoopLimits, RunConfig};
use telos_agent::orchestrate::tasks;
use telos_agent::orchestrate::visibility::{coverage, pair_estimate, tool_calibration};
use telos_agent::providers::mock::MockProvider;
use telos_agent::providers::retry::ProviderError;
use telos_agent::providers::{ChatProvider, ModelRef, TurnRequest, TurnResponse};
use telos_agent::types::{
    AgentError, ApprovalMode, AssistantMessage, Event, EventKind, FeedbackEvent, FeedbackSource,
    Host, OutcomeEvent, OutcomePhase, Reasoning, SplitTag, ToolCall, ToolResult, Toolset,
    TurnInput,
};
use telos_core::clock::{ClockSource, ClockTriad, FakeClock};

static N: AtomicU64 = AtomicU64::new(0);

struct Dir(PathBuf);
impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn workdir(label: &str) -> Dir {
    let n = N.fetch_add(1, Ordering::Relaxed);
    // Keep temp dirs inside the worktree target (W26 residual: no /tmp).
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../target/w27-tmp");
    let p = root.join(format!("{label}-{}-{n}", std::process::id()));
    let _ = std::fs::remove_dir_all(&p);
    std::fs::create_dir_all(&p).expect("mkdir work dir");
    Dir(p)
}

fn fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../domains/tiny/fixtures/sse")
}

fn model() -> ModelRef {
    ModelRef::parse("mock/recorded").unwrap()
}

/// A host that advances the shared fake clock before every append, so the
/// sampled `mono_us` progresses and a task has a positive measured span.
struct Ticking {
    inner: telos_agent::SessionHost,
    clock: FakeClock,
}

impl Host for Ticking {
    fn approval_mode(&self) -> ApprovalMode {
        self.inner.approval_mode()
    }
    fn toolset(&self) -> Toolset {
        self.inner.toolset()
    }
    fn tool_specs(&self) -> &[telos_agent::types::ToolSpec] {
        self.inner.tool_specs()
    }
    fn cancelled(&self) -> bool {
        self.inner.cancelled()
    }
    fn append(&mut self, kind: EventKind) -> Result<Event, AgentError> {
        self.clock.advance_mono_us(1_000);
        self.inner.append(kind)
    }
    fn execute(&mut self, call: &ToolCall) -> ToolResult {
        self.inner.execute(call)
    }
    fn set_task(&mut self, task_id: Option<telos_agent::types::TaskId>) {
        Host::set_task(&mut self.inner, task_id)
    }
    fn events(&self) -> &[Event] {
        Host::events(&self.inner)
    }
}

fn ticking(dir: &Path) -> Ticking {
    let clock = FakeClock::new(ClockTriad::new(1_000, 1_000, 1_700_000_000_000));
    let inner = telos_agent::SessionHost::open_with_clock(
        &dir.join("events.jsonl"),
        dir,
        "mock/recorded",
        telos_agent::approvals::NamedMode::new(Some(ApprovalMode::Sovereign)),
        Toolset::Coding,
        "test",
        None,
        Box::new(clock.clone()) as Box<dyn ClockSource>,
    )
    .expect("open host");
    Ticking { inner, clock }
}

/// C-L1 anchor: the quiescence `finish()` closes the last task of a session,
/// exactly once. Removing it (`scripts/w27-controls.py`) reddens this test.
#[test]
fn ctrl_w27_last_task_closes_at_quiescence() {
    let dir = workdir("close");
    let mut host = ticking(&dir.0);
    let mut provider =
        MockProvider::from_fixture(&fixtures().join("t01-two-turn.json")).expect("fixture");
    let _ = run_session(
        &mut host,
        &mut provider,
        TurnInput::User {
            text: "do the task".into(),
        },
        &RunConfig {
            model: model(),
            system_prompt: None,
        },
        &LoopLimits::default(),
    )
    .expect("run completes");

    let events: Vec<Event> = Host::events(&host).to_vec();
    let opened: Vec<Option<u64>> = events
        .iter()
        .filter(|e| matches!(e.kind, EventKind::TaskOpen(_)))
        .map(|e| e.task_id)
        .collect();
    let closed: Vec<Option<u64>> = events
        .iter()
        .filter(|e| matches!(e.kind, EventKind::TaskClose(_)))
        .map(|e| e.task_id)
        .collect();
    assert_eq!(opened.len(), 1, "one task opened: {opened:?}");
    assert_eq!(
        opened, closed,
        "every opened task MUST have a close at quiescence"
    );

    // Exactly once: a replayed fold over the same durable log flushes nothing,
    // and the close event is unique by task id.
    assert!(
        tasks::tracker_from_log(&events).finish().is_empty(),
        "an already-closed task MUST NOT close twice across a fold"
    );
    let closes: Vec<Option<u64>> = closed.clone();
    assert_eq!(closes.len(), 1, "exactly one close for the session");
}

/// C-L3 anchor: the `SplitTag` predicate. Removing the guard reddens it.
#[test]
fn ctrl_w27_split_tag_refuses_held_out_evolve() {
    assert!(
        !FeedbackEvent::split_admissible(FeedbackSource::HeldOut, SplitTag::Evolve),
        "held-out-derived feedback MUST NOT be tagged Evolve (W17 depends on this)"
    );
    let refused = FeedbackEvent::new(
        FeedbackSource::HeldOut,
        "heldout/trial",
        "s=0.9",
        "r7",
        SplitTag::Evolve,
    );
    assert!(refused.is_err(), "constructor MUST refuse the pair");
    assert!(FeedbackEvent::new(
        FeedbackSource::HeldOut,
        "heldout/trial",
        "s=0.9",
        "r7",
        SplitTag::Ood
    )
    .is_ok());
}

/// C-L3b anchor: a hand-written log line cannot smuggle the (HeldOut, Evolve)
/// pair past `Deserialize`; the decode is a typed error and replay fails closed,
/// never admitting the event. Removing the validating `TryFrom` in
/// `scripts/w27-controls.py` reddens this test.
#[test]
fn ctrl_w27_feedback_json_refuses_held_out_evolve() {
    let bad = r#"{"v":1,"seq":0,"type":"feedback","source":"held_out","subject":"heldout/trial","signal":"s=0.9","attribution":"r7","split":"evolve"}"#;
    let err = serde_json::from_str::<Event>(bad)
        .expect_err("an inadmissible feedback line MUST be a typed decode error");
    let msg = err.to_string();
    assert!(
        msg.contains("inadmissible split") || msg.contains("held-out-derived"),
        "the refusal MUST name the split violation: {msg}"
    );

    // The admissible pair still decodes and exposes its fields via accessors.
    let good = r#"{"v":1,"seq":0,"type":"feedback","source":"held_out","subject":"heldout/trial","signal":"s=0.9","attribution":"r7","split":"held_out"}"#;
    let event: Event = serde_json::from_str(good).expect("an admissible feedback line replays");
    match event.kind {
        EventKind::Feedback(f) => {
            assert_eq!(f.source(), FeedbackSource::HeldOut);
            assert_eq!(f.split(), SplitTag::HeldOut);
            assert_eq!(f.subject(), "heldout/trial");
            assert_eq!(f.signal(), "s=0.9");
            assert_eq!(f.attribution(), "r7");
        }
        other => panic!("expected feedback, got {other:?}"),
    }

    // A log whose middle line is the inadmissible pair fails replay closed.
    let dir = workdir("feedback-replay");
    let path = dir.0.join("events.jsonl");
    let log = format!(
        "{}\n{}\n{}\n",
        r#"{"v":1,"seq":0,"type":"outcome","subject":"s","phase":"started"}"#,
        bad,
        r#"{"v":1,"seq":2,"type":"outcome","subject":"s","phase":"finished"}"#,
    );
    std::fs::write(&path, log).expect("write log");
    let err = telos_agent::eventlog::replay(&path)
        .expect_err("replay MUST fail closed on an inadmissible feedback line");
    let msg = format!("{err}");
    assert!(
        msg.contains("inadmissible split") || msg.contains("held-out-derived"),
        "replay refusal MUST name the split violation: {msg}"
    );
}

/// C-L2 anchor: a dropped `Finished` is a named gap, never silent 100%.
#[test]
fn ctrl_w27_coverage_names_a_dropped_finish() {
    let events = vec![
        Event::new(
            0,
            EventKind::Outcome(OutcomeEvent {
                subject: "turn:s:0".into(),
                phase: OutcomePhase::Started,
                class: None,
                duration_us: None,
            }),
        ),
        Event::new(
            1,
            EventKind::Outcome(OutcomeEvent {
                subject: "turn:s:0".into(),
                phase: OutcomePhase::Finished,
                class: None,
                duration_us: Some(10),
            }),
        ),
        Event::new(
            2,
            EventKind::Outcome(OutcomeEvent {
                subject: "turn:s:1".into(),
                phase: OutcomePhase::Started,
                class: None,
                duration_us: None,
            }),
        ),
    ];
    let report = coverage(&events);
    assert_eq!(report.coverage(), Some(0.5));
    assert!(!report.is_complete(), "a dropped Finished MUST NOT be 100%");
    assert_eq!(report.gaps.len(), 1);
    assert_eq!(report.gaps[0].subject, "turn:s:1");
}

/// C-L4 anchor: first-class reasoning survives the resume/fork fold unchanged.
#[test]
fn ctrl_w27_reasoning_survives_the_fork_fold() {
    let dir = workdir("reasoning");
    let path = dir.0.join("events.jsonl");
    let mut host = ticking(&dir.0);
    host.append(EventKind::AssistantMessage(AssistantMessage {
        turn: 0,
        content: "the answer".into(),
        reasoning: Some(Reasoning {
            lines: 2,
            tokens: Some(40),
            body: vec!["step one".into(), "step two".into()],
        }),
    }))
    .expect("append");

    // Resume/replay keeps the first-class payload.
    let resumed = telos_agent::eventlog::resume(&path).expect("resume");
    let reasoning = resumed
        .events
        .iter()
        .find_map(|e| match &e.kind {
            EventKind::AssistantMessage(m) => m.reasoning.clone(),
            _ => None,
        })
        .expect("reasoning survives resume");
    assert_eq!(reasoning.lines, 2);
    assert_eq!(reasoning.body, vec!["step one", "step two"]);

    // Fork copies the same payload byte-for-byte into the child plan.
    let values: Vec<serde_json::Value> = resumed
        .events
        .iter()
        .map(|e| serde_json::to_value(e).expect("value"))
        .collect();
    let plan = telos_core::store::fork_plan(&values, 1, "fork-1").expect("fork");
    let forked = plan
        .events
        .iter()
        .find(|e| e.get("type").and_then(|v| v.as_str()) == Some("assistant_message"))
        .and_then(|e| e.get("reasoning"))
        .expect("fork carries the reasoning field");
    assert_eq!(forked["lines"], 2);
    assert_eq!(forked["body"][1], "step two");
}

/// T5/T6: cut-in rows and estimate/actual rows parse and pair; a missing
/// estimate is unknown, never zero.
#[test]
fn guard_rows_and_missing_estimates() {
    let events = vec![
        Event::new(
            0,
            EventKind::GuardTrip(telos_agent::types::GuardTripEvent {
                rule: "outside the work dir".into(),
                target: "write /etc/hosts".into(),
                grant_window: Some("5m".into()),
            }),
        ),
        Event::new(
            1,
            EventKind::Actual(telos_core::calibration::Actual {
                subject: "call_1".into(),
                elapsed_us: Some(1_500),
                wall_uncertain: false,
            }),
        ),
    ];
    assert_eq!(events[0].kind.tag(), "guard_trip");
    let cal = tool_calibration(&events);
    assert_eq!(cal.pairs.len(), 0);
    assert_eq!(cal.unmeasured, vec!["call_1".to_string()]);
    assert_eq!(pair_estimate(None, Some(1_500)), None);
    assert_eq!(pair_estimate(Some(0), Some(1_500)), None);
    assert!(pair_estimate(Some(1_000), Some(1_500)).is_some());
}

/// One scripted provider: a tool call carrying `expect_us`, then a final answer.
struct OneTool {
    turn: std::cell::Cell<usize>,
}

impl ChatProvider for OneTool {
    fn stream_turn(&mut self, _req: &TurnRequest) -> Result<TurnResponse, ProviderError> {
        let n = self.turn.get();
        self.turn.set(n + 1);
        if n == 0 {
            Ok(TurnResponse {
                content: String::new(),
                tool_calls: vec![ToolCall {
                    call_id: "c1".into(),
                    name: "think".into(),
                    args: serde_json::json!({"thought": "check", "expect_us": 5_000}),
                }],
                finish: "tool_calls".into(),
                ..Default::default()
            })
        } else {
            Ok(TurnResponse {
                content: "done".into(),
                finish: "stop".into(),
                ..Default::default()
            })
        }
    }
}

/// T6: the tool's `expect_us` is emitted as an `Estimate` and the measured
/// elapsed as an `Actual`; the two pair, and a missing estimate stays unknown.
#[test]
fn tool_expect_us_pairs_with_actual() {
    let dir = workdir("tool-cal");
    let mut host = ticking(&dir.0);
    let mut provider = OneTool {
        turn: std::cell::Cell::new(0),
    };
    run_session(
        &mut host,
        &mut provider,
        TurnInput::User { text: "go".into() },
        &RunConfig {
            model: model(),
            system_prompt: None,
        },
        &LoopLimits::default(),
    )
    .expect("run");

    let events: Vec<Event> = Host::events(&host).to_vec();
    let cal = tool_calibration(&events);
    assert_eq!(cal.pairs.len(), 1, "one estimate/actual pair: {cal:?}");
    let (estimate, actual) = &cal.pairs[0];
    assert_eq!(estimate.declared_us, Some(5_000));
    assert!(
        actual.elapsed_us.unwrap_or(0) > 0,
        "a measured actual: {actual:?}"
    );
    assert!(cal.unmeasured.is_empty());

    // The counting rule scores it once; nothing is unknown.
    let counts = telos_agent::orchestrate::visibility::tool_counts(&cal);
    assert_eq!(counts.scored, 1);
    assert_eq!(counts.unknown, 0);
}
