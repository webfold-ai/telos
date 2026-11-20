//! W26-T3 — accepted-then-settled cancel, control C-O3 (never-orphan under
//! cancel). Mutation: dropping the pending-call settlement reddens it
//! (`scripts/w26-controls.py`).

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use telos_agent::orchestrate::{DispatchSpec, Orchestrator, StreamCaps};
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

fn host(dir: &Path) -> telos_agent::SessionHost {
    let clock = FakeClock::new(ClockTriad::new(0, 0, 1_700_000_000_000));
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
    // INTENT-W44: this suite is about cancel settlement, not about deployment authority, so
    // the fixture names a current deployment; without one the seam's authority gate
    // refuses every call before reaching what is under test. The gate's own
    // refusals are covered in `src/seam_tests.rs`.
    let (deployment, authority) = telos_agent::host::stub_deployment(7, "w26-cancel-fixture");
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
        expect_us: None,
        worktree: None,
    }
}

fn call(id: &str) -> ToolCall {
    ToolCall {
        call_id: id.into(),
        name: "write".into(),
        args: serde_json::json!({"path": "child.txt", "content": "x"}),
    }
}

/// C-O3: cancelling a stream with a mid-flight child tool call settles it with
/// exactly one result per `tool_use` and exactly one terminal result.
#[test]
fn ctrl_w26_c_o3_never_orphan_under_cancel() {
    let dir = workdir("mid-tool");
    let mut host = host(&dir.0);
    let mut orch = Orchestrator::new("parent");
    let receipt = orch.task_start(&mut host, &spec("mid tool"), 0).unwrap();
    orch.child_request(&mut host, &receipt.stream_id, call("child_call_1"), 0)
        .unwrap();
    orch.child_request(&mut host, &receipt.stream_id, call("child_call_2"), 0)
        .unwrap();

    let state = orch
        .cancel_stream(&mut host, &receipt.stream_id, "user cancel")
        .expect("cancel accepted");
    assert_eq!(state, StreamState::Cancelled);

    let count = |evs: &[telos_agent::types::Event], tag: &str| {
        evs.iter().filter(|e| e.kind.tag() == tag).count()
    };
    assert_eq!(
        count(host.events(), "stream_cancel"),
        1,
        "the cancel is typed and accepted"
    );
    let requested: Vec<String> = host
        .events()
        .iter()
        .filter_map(|e| match &e.kind {
            EventKind::ToolCallRequested(c) if c.call_id.starts_with("child_call") => {
                Some(c.call_id.clone())
            }
            _ => None,
        })
        .collect();
    let results: Vec<String> = host
        .events()
        .iter()
        .filter_map(|e| match &e.kind {
            EventKind::ToolResultAppended(r) if r.call_id.starts_with("child_call") => {
                Some(r.call_id.clone())
            }
            _ => None,
        })
        .collect();
    assert_eq!(requested.len(), 2, "two child tool_use requests");
    assert_eq!(results.len(), 2, "exactly one result per tool_use");
    for r in &requested {
        assert!(results.contains(r), "orphaned tool_use {r}");
    }
    let terminals = host
        .events()
        .iter()
        .filter(|e| matches!(&e.kind, EventKind::StreamState(s) if s.state.is_terminal()))
        .count();
    let stream_results = count(host.events(), "stream_result");
    assert_eq!(terminals, 1, "exactly one terminal stream state");
    assert_eq!(stream_results, 1, "exactly one stream result");
    // and cancelling again cannot add a second terminal
    assert!(orch
        .cancel_stream(&mut host, &receipt.stream_id, "again")
        .is_err());
    assert_eq!(count(host.events(), "stream_result"), 1);
}

/// Never-orphan on a normal completion too: a stream that settles `Done` while
/// a child tool call is still on the wire MUST drain that call with exactly one
/// result (`engine::terminate` is the single drain site). Mutation: removing the
/// drain reddens it (`scripts/w26-controls.py` ctrl-w26-c-o8-terminal-drain).
#[test]
fn settling_with_a_pending_call_never_orphans() {
    let dir = workdir("drain");
    let mut host = host(&dir.0);
    let mut orch = Orchestrator::new("parent");
    let receipt = orch.task_start(&mut host, &spec("drain me"), 0).unwrap();
    orch.child_request(&mut host, &receipt.stream_id, call("child_call_drain"), 0)
        .unwrap();

    // A normal completion (not a cancel) while the tool call is mid-flight.
    orch.settle_stream(&mut host, &receipt.stream_id, true, "child done", None)
        .expect("settle");

    let count = |tag: &str| {
        host.events()
            .iter()
            .filter(|e| match (&e.kind, tag) {
                (EventKind::ToolCallRequested(c), "tool_call_requested")
                    if c.call_id == "child_call_drain" =>
                {
                    true
                }
                (EventKind::ToolResultAppended(r), "tool_result_appended")
                    if r.call_id == "child_call_drain" =>
                {
                    true
                }
                _ => false,
            })
            .count()
    };
    assert_eq!(
        count("tool_call_requested"),
        1,
        "one child request on the wire"
    );
    assert_eq!(
        count("tool_result_appended"),
        1,
        "the terminal drain MUST settle the pending tool_use exactly once"
    );

    // The stream is terminal, so cancel refuses and no second terminal appears.
    assert!(orch
        .cancel_stream(&mut host, &receipt.stream_id, "too late")
        .is_err());
    let stream_results = host
        .events()
        .iter()
        .filter(|e| matches!(&e.kind, EventKind::StreamResult(r) if r.stream == receipt.stream_id))
        .count();
    assert_eq!(stream_results, 1, "exactly one terminal stream result");
}

/// A queued stream cancels to `Cancelled` with one terminal result.
#[test]
fn a_queued_stream_cancels_to_cancelled_exactly_once() {
    let dir = workdir("queued");
    let mut host = host(&dir.0);
    let mut orch = Orchestrator::with_caps("parent", StreamCaps::new(1, 4));
    let running = orch.task_start(&mut host, &spec("running"), 0).unwrap();
    let queued = orch.task_start(&mut host, &spec("queued"), 0).unwrap();
    assert_eq!(running.state, StreamState::Running);
    assert_eq!(queued.state, StreamState::Queued);

    let state = orch
        .cancel_stream(&mut host, &queued.stream_id, "no longer needed")
        .unwrap();
    assert_eq!(state, StreamState::Cancelled);
    assert_eq!(
        orch.stream(&queued.stream_id).map(|s| s.state),
        Some(StreamState::Cancelled)
    );
    let results = host
        .events()
        .iter()
        .filter(|e| matches!(&e.kind, EventKind::StreamResult(r) if r.stream == queued.stream_id))
        .count();
    assert_eq!(results, 1);
}
