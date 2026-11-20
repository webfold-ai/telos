//! W26-T1 — `DispatchSpec` + `task_start`, control C-O1 (non-blocking dispatch
//! ordering). `task_start` returns the receipt before the child finishes; the
//! mutation used for the control is recorded in `scripts/w26-controls.py`.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use telos_agent::orchestrate::{reconstruct, DispatchSpec, Orchestrator, StreamCaps};
use telos_agent::seam;
use telos_agent::types::{ApprovalMode, EventKind, StreamKind, StreamState, ToolCall, Toolset};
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
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../target/w26-tmp");
    let p = root.join(format!("{label}-{}-{n}", std::process::id()));
    let _ = std::fs::remove_dir_all(&p);
    std::fs::create_dir_all(&p).expect("mkdir work dir");
    Dir(p)
}

fn host(dir: &Path, clock: FakeClock) -> telos_agent::SessionHost {
    let mut host = telos_agent::SessionHost::open_with_clock(
        &dir.join("events.jsonl"),
        dir,
        "mock/recorded",
        telos_agent::approvals::NamedMode::new(Some(ApprovalMode::Sovereign)),
        Toolset::Coding,
        "parent",
        None,
        Box::new(clock) as Box<dyn ClockSource>,
    )
    .expect("open host");
    // INTENT-W44: this suite is about dispatch admission, not about deployment authority, so
    // the fixture names a current deployment; without one the seam's authority gate
    // refuses every call before reaching what is under test. The gate's own
    // refusals are covered in `src/seam_tests.rs`.
    let (deployment, authority) = telos_agent::host::stub_deployment(7, "w26-dispatch-fixture");
    host.set_deployment(deployment, authority);
    host
}

fn spec(prompt: &str) -> DispatchSpec {
    DispatchSpec {
        kind: StreamKind::Subagent,
        prompt: prompt.into(),
        model: "mock/recorded".into(),
        tools: vec![],
        budget: None,
        expect_us: Some(5_000),
        worktree: None,
    }
}

/// C-O1: the dispatch receipt is returned while the child is still running; the
/// parent's next work lands before the child's terminal event.
#[test]
fn ctrl_w26_c_o1_dispatch_returns_before_the_child_finishes() {
    let dir = workdir("dispatch");
    let clock = FakeClock::new(ClockTriad::new(1_000, 1_000, 1_700_000_000_000));
    let mut host = host(&dir.0, clock.clone());
    let mut orch = Orchestrator::new("parent");

    let receipt = orch
        .task_start(&mut host, &spec("summarize the repository"), 0)
        .expect("dispatch");
    assert_eq!(
        receipt.state,
        StreamState::Running,
        "the receipt MUST report the child admitted, not finished"
    );
    assert!(
        receipt.receipt.contains("spawned"),
        "the seam recorded a spawn receipt: {}",
        receipt.receipt
    );
    assert!(
        !host
            .events()
            .iter()
            .any(|e| e.kind.tag() == "stream_result"),
        "no terminal stream event may exist at dispatch time"
    );

    // The parent keeps working while the child runs — it does not await it.
    clock.advance_mono_us(100);
    let parent = seam::dispatch(
        &mut host,
        &ToolCall {
            call_id: "call_parent".into(),
            name: "write".into(),
            args: serde_json::json!({"path": "parent.txt", "content": "x"}),
        },
        0,
    )
    .expect("parent dispatch");
    assert!(parent.ok, "{:?}", parent.error);

    // The child finishes later.
    clock.advance_mono_us(1_000_000);
    orch.settle_stream(&mut host, &receipt.stream_id, true, "child done", None)
        .expect("settle");

    let seq_of = |tag: &str| -> u64 {
        host.events()
            .iter()
            .find(|e| e.kind.tag() == tag && e.seq > 0)
            .map(|e| e.seq)
            .unwrap_or_else(|| panic!("no {tag} event"))
    };
    let parent_seq = host
        .events()
        .iter()
        .find(|e| matches!(&e.kind, EventKind::ToolCallRequested(c) if c.call_id == "call_parent"))
        .map(|e| e.seq)
        .expect("parent tool call recorded");
    let child_terminal_seq = seq_of("stream_result");
    assert!(
        parent_seq < child_terminal_seq,
        "the parent's work MUST be recorded before the child terminates \
         (parent seq {parent_seq} < child seq {child_terminal_seq})"
    );

    // Exactly one terminal state + one result for the stream.
    let terminals = host
        .events()
        .iter()
        .filter(|e| {
            matches!(&e.kind, EventKind::StreamState(s) if s.stream == receipt.stream_id && s.state.is_terminal())
        })
        .count();
    let results = host
        .events()
        .iter()
        .filter(|e| matches!(&e.kind, EventKind::StreamResult(r) if r.stream == receipt.stream_id))
        .count();
    assert_eq!(terminals, 1, "exactly one terminal state");
    assert_eq!(results, 1, "exactly one result");
}

/// W33/R2 — the dispatch event names the CHILD's own session, distinct from the
/// dispatching one, and it is the id the spawn seam minted for that task.
///
/// Mutation that MUST redden it: in `orchestrate::engine::task_start`, write
/// `session: self.session.clone()` (the owning session) into `child_session`
/// instead of `tools::subagent::child_session_id(&spec.prompt)` — the pre-R2
/// state, where the child had no addressable session at all. Every assertion
/// below then fails on the value.
#[test]
fn ctrl_w33_dispatch_names_the_childs_own_session() {
    let dir = workdir("child-address");
    let clock = FakeClock::new(ClockTriad::new(1_000, 1_000, 1_700_000_000_000));
    let mut host = host(&dir.0, clock);
    // Two children of one parent: distinct tasks, so distinct child sessions.
    let mut orch = Orchestrator::new("ses_parent");
    let first = orch
        .task_start(&mut host, &spec("inspect the tree"), 0)
        .expect("first dispatch");
    let second = orch
        .task_start(&mut host, &spec("summarize the repository"), 0)
        .expect("second dispatch");

    let dispatch = |stream: &str| {
        host.events()
            .iter()
            .find_map(|event| match &event.kind {
                EventKind::StreamDispatch(d) if d.stream == stream => Some(d.clone()),
                _ => None,
            })
            .unwrap_or_else(|| panic!("a stream_dispatch for {stream}"))
    };
    let a = dispatch(&first.stream_id);
    let b = dispatch(&second.stream_id);

    for (stream, spec_prompt) in [(&a, "inspect the tree"), (&b, "summarize the repository")] {
        let child = stream
            .child_session
            .clone()
            .expect("the dispatch MUST name the child's own session");
        assert_eq!(
            child,
            telos_agent::tools::subagent::child_session_id(spec_prompt),
            "the address is the id the spawn seam minted for this task"
        );
        assert_eq!(stream.session, "ses_parent", "the owner is unchanged");
        assert_ne!(
            child, stream.session,
            "the child's address MUST NOT be the dispatching session"
        );
        assert_ne!(child, stream.parent, "nor the parent stream id");
    }
    assert_ne!(
        a.child_session, b.child_session,
        "two children of one parent are two distinct sessions"
    );

    // The seam's own receipt names the same id, so the event and the child's
    // record cannot drift: `spawned <child_session_id> (task ...)`.
    let child_a = a.child_session.clone().expect("the child's session");
    let receipt = host
        .events()
        .iter()
        .filter_map(|event| match &event.kind {
            EventKind::ToolResultAppended(r) => Some(r.output.clone()),
            _ => None,
        })
        .find(|output| output.contains(&child_a))
        .unwrap_or_else(|| panic!("the spawn receipt names {child_a}"));
    assert!(
        receipt.contains(&child_a),
        "the seam's receipt names the child's own session: {receipt}"
    );
}

/// The dispatch is deterministic: the same spec names the same stream, and a
/// duplicate in-flight dispatch is refused rather than spawned twice.
#[test]
fn dispatch_is_content_addressed_and_not_duplicated_in_flight() {
    let dir = workdir("dedup");
    let clock = FakeClock::new(ClockTriad::new(0, 0, 1_700_000_000_000));
    let mut host = host(&dir.0, clock);
    let mut orch = Orchestrator::new("parent");
    let first = orch.task_start(&mut host, &spec("same task"), 0).unwrap();
    let second = orch.task_start(&mut host, &spec("same task"), 0);
    assert!(second.is_err(), "a duplicate in-flight stream is refused");
    assert_eq!(orch.streams().len(), 1);
    assert_eq!(orch.streams()[0].id, first.stream_id);
}

/// One lifecycle per content-addressed id: a settled stream cannot be
/// re-dispatched. Mutation: relaxing the guard to non-terminal ids only lets the
/// second lifecycle in and reddens this test (`scripts/w26-controls.py`
/// ctrl-w26-c-o9-redispatch).
#[test]
fn a_settled_stream_id_cannot_be_redispatched() {
    use telos_agent::orchestrate::DispatchError;
    let dir = workdir("singular");
    let clock = FakeClock::new(ClockTriad::new(0, 0, 1_700_000_000_000));
    let mut host = host(&dir.0, clock);
    let mut orch = Orchestrator::new("parent");

    let first = orch.task_start(&mut host, &spec("run once"), 0).unwrap();
    orch.settle_stream(&mut host, &first.stream_id, true, "ok", None)
        .unwrap();

    let again = orch.task_start(&mut host, &spec("run once"), 0);
    assert!(
        matches!(again, Err(DispatchError::Duplicate(_))),
        "a terminal id MUST be refused, got {again:?}"
    );
    // Exactly one record, one terminal, one result — no stale second record.
    assert_eq!(orch.streams().len(), 1, "one lifecycle per id");
    assert_eq!(
        orch.task_status(&first.stream_id).map(|s| s.state),
        Some(StreamState::Done)
    );
    assert!(orch.task_result(&first.stream_id).unwrap().ok);
    let reconstructed = reconstruct(host.events());
    assert_eq!(reconstructed.len(), 1, "one derived stream for one id");
    assert_eq!(
        reconstructed[0].state,
        StreamState::Done,
        "reconstruct MUST fold the settled lifecycle, not [Running, Queued]"
    );
}

/// C-O2 (engine wiring): with one run slot and no queue room, the next dispatch
/// is a typed `QueueFull` — spawn is bounded by the pure core.
#[test]
fn a_full_queue_refuses_the_next_dispatch() {
    use telos_agent::orchestrate::DispatchError;
    let dir = workdir("full");
    let clock = FakeClock::new(ClockTriad::new(0, 0, 1_700_000_000_000));
    let mut host = host(&dir.0, clock);
    let mut orch = Orchestrator::with_caps("parent", StreamCaps::new(1, 0));
    let first = orch.task_start(&mut host, &spec("first task"), 0).unwrap();
    assert_eq!(first.state, StreamState::Running);
    let refused = orch.task_start(&mut host, &spec("second task"), 0);
    assert!(
        matches!(refused, Err(DispatchError::QueueFull { .. })),
        "expected QueueFull, got {refused:?}"
    );
}

/// A queued stream does not starve: when a run slot frees (a running stream
/// terminates), the highest-priority queued stream is promoted to `Running`.
/// Mutation: dropping the promotion reddens it (`scripts/w26-controls.py`
/// ctrl-w26-c-o10-promotion).
#[test]
fn a_queued_stream_is_promoted_when_a_slot_frees() {
    let dir = workdir("promote");
    let clock = FakeClock::new(ClockTriad::new(0, 0, 1_700_000_000_000));
    let mut host = host(&dir.0, clock);
    let mut orch = Orchestrator::with_caps("parent", StreamCaps::new(1, 4));

    let running = orch.task_start(&mut host, &spec("runs now"), 0).unwrap();
    let queued = orch
        .task_start(&mut host, &spec("waits for a slot"), 0)
        .unwrap();
    assert_eq!(running.state, StreamState::Running);
    assert_eq!(queued.state, StreamState::Queued);

    // Free the only run slot.
    orch.settle_stream(&mut host, &running.stream_id, true, "ok", None)
        .unwrap();

    assert_eq!(
        orch.stream(&queued.stream_id).map(|s| s.state),
        Some(StreamState::Running),
        "a queued stream MUST be promoted when a run slot frees"
    );
    let promotions = host
        .events()
        .iter()
        .filter(|e| {
            matches!(&e.kind, EventKind::StreamState(s)
                if s.stream == queued.stream_id && s.state == StreamState::Running)
        })
        .count();
    assert_eq!(promotions, 1, "exactly one promotion Running event");
    assert_eq!(orch.running_count(), 1);
    assert_eq!(orch.queued_count(), 0);
}

/// The `spawn` call is the tool through the single seam: `stream_dispatch`
/// records the spec and the model, and the spawn receipt is on the parent log.
#[test]
fn stream_dispatch_records_the_spec_and_parent() {
    let dir = workdir("record");
    let clock = FakeClock::new(ClockTriad::new(0, 0, 1_700_000_000_000));
    let mut host = host(&dir.0, clock);
    let mut orch = Orchestrator::new("parent");
    let r = orch.task_start(&mut host, &spec("a task"), 0).unwrap();
    let dispatch = host
        .events()
        .iter()
        .find_map(|e| match &e.kind {
            EventKind::StreamDispatch(d) => Some(d.clone()),
            _ => None,
        })
        .expect("stream_dispatch recorded");
    assert_eq!(dispatch.stream, r.stream_id);
    assert_eq!(dispatch.parent, "parent");
    assert_eq!(dispatch.session, "parent");
    assert_eq!(dispatch.model, "mock/recorded");
    assert_eq!(dispatch.expect_us, Some(5_000));
}
