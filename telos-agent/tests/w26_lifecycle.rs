//! W26-T6 — stream lifecycle + resume, control C-O6 (kill-resume requeue
//! exactly once), and the W24 `TaskTracker::finish()` obligation.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use telos_agent::orchestrate::{reconstruct, DispatchSpec, Orchestrator};
use telos_agent::types::{ApprovalMode, EventKind, StreamKind, StreamState, Toolset};
use telos_core::clock::task::{TaskBoundary, TaskCloseReason, TaskEvent};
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
    // INTENT-W44: this suite is about the lifecycle, not about deployment authority, so
    // the fixture names a current deployment; without one the seam's authority gate
    // refuses every call before reaching what is under test. The gate's own
    // refusals are covered in `src/seam_tests.rs`.
    let (deployment, authority) = telos_agent::host::stub_deployment(7, "w26-lifecycle-fixture");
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

/// C-O6: a stream in flight at crash becomes `Orphaned` and is requeued exactly
/// once — a redelivered recovery cannot double-requeue.
#[test]
fn ctrl_w26_c_o6_kill_resume_requeues_exactly_once() {
    let dir = workdir("kill");
    let path = dir.0.join("events.jsonl");
    let mut host = host(&dir.0);
    let mut orch = Orchestrator::new("parent");
    let receipt = orch.task_start(&mut host, &spec("orphan me"), 0).unwrap();
    // no settle: simulate a crash while the child is running
    drop(orch);

    let replayed = telos_agent::eventlog::replay(&path).expect("replay");
    let mut resumed = Orchestrator::new("parent");
    let orphans = resumed.recover(&replayed.events);
    assert_eq!(orphans, vec![receipt.stream_id.clone()]);
    assert_eq!(
        resumed.stream(&receipt.stream_id).map(|s| s.state),
        Some(StreamState::Orphaned)
    );

    let requeued = resumed.requeue_orphans(&mut host).expect("requeue");
    assert_eq!(requeued, vec![receipt.stream_id.clone()]);
    // exactly one queued state event for the orphan
    let queued = host
        .events()
        .iter()
        .filter(|e| {
            matches!(&e.kind, EventKind::StreamState(s)
                if s.stream == receipt.stream_id && s.state == StreamState::Queued)
        })
        .count();
    assert_eq!(
        queued, 1,
        "the initial state was Running; exactly one requeue Queued"
    );

    // Requeue is idempotent within a recovery: a second call is a no-op, so a
    // redelivered resume cannot double-requeue the same orphan.
    assert!(resumed.requeue_orphans(&mut host).unwrap().is_empty());
    let queued_after = host
        .events()
        .iter()
        .filter(|e| {
            matches!(&e.kind, EventKind::StreamState(s)
                if s.stream == receipt.stream_id && s.state == StreamState::Queued)
        })
        .count();
    assert_eq!(queued_after, 1, "still exactly one requeue");

    // Exactly-once ACROSS PROCESSES: a fresh engine over the same durable log
    // (which now ends with the requeue `Queued`) MUST NOT orphan/requeue again.
    let replayed_again = telos_agent::eventlog::replay(&path).expect("second replay");
    let mut fresh = Orchestrator::new("parent");
    let fresh_orphans = fresh.recover(&replayed_again.events);
    assert!(
        fresh_orphans.is_empty(),
        "an already-requeued stream is pending, not an orphan: {fresh_orphans:?}"
    );
    assert_eq!(
        fresh.stream(&receipt.stream_id).map(|s| s.state),
        Some(StreamState::Queued)
    );
    assert!(fresh.requeue_orphans(&mut host).unwrap().is_empty());
    let queued_total = host
        .events()
        .iter()
        .filter(|e| {
            matches!(&e.kind, EventKind::StreamState(s)
                if s.stream == receipt.stream_id && s.state == StreamState::Queued)
        })
        .count();
    assert_eq!(queued_total, 1, "the durable log holds exactly one requeue");
}

/// A terminal stream is never orphaned; resume keeps its result.
#[test]
fn a_terminal_stream_is_not_orphaned() {
    let dir = workdir("terminal");
    let path = dir.0.join("events.jsonl");
    let mut host = host(&dir.0);
    let mut orch = Orchestrator::new("parent");
    let receipt = orch.task_start(&mut host, &spec("done soon"), 0).unwrap();
    orch.settle_stream(&mut host, &receipt.stream_id, true, "ok", None)
        .unwrap();
    let replayed = telos_agent::eventlog::replay(&path).unwrap();
    let mut resumed = Orchestrator::new("parent");
    assert!(resumed.recover(&replayed.events).is_empty());
    assert_eq!(
        resumed.stream(&receipt.stream_id).map(|s| s.state),
        Some(StreamState::Done)
    );
    assert!(resumed.task_result(&receipt.stream_id).unwrap().ok);
}

/// Every terminal state survives reconstruction. In particular a cancelled
/// stream MUST NOT be folded to `Failed` by its `stream_result(ok=false)`.
/// Mutation: letting `StreamResult` overwrite a terminal record reddens it
/// (`scripts/w26-controls.py` ctrl-w26-c-o11-reconstruct-cancelled).
#[test]
fn reconstruct_preserves_every_terminal_state() {
    // Done: settle ok=true.
    let done_dir = workdir("recon-done");
    let mut done_host = host(&done_dir.0);
    let mut done_orch = Orchestrator::new("parent");
    let done = done_orch
        .task_start(&mut done_host, &spec("done stream"), 0)
        .unwrap();
    done_orch
        .settle_stream(&mut done_host, &done.stream_id, true, "ok", None)
        .unwrap();
    let rec = reconstruct(done_host.events());
    assert_eq!(rec.len(), 1);
    assert_eq!(rec[0].state, StreamState::Done);

    // Failed: settle ok=false.
    let fail_dir = workdir("recon-failed");
    let mut fail_host = host(&fail_dir.0);
    let mut fail_orch = Orchestrator::new("parent");
    let failed = fail_orch
        .task_start(&mut fail_host, &spec("failed stream"), 0)
        .unwrap();
    fail_orch
        .settle_stream(&mut fail_host, &failed.stream_id, false, "", Some("boom"))
        .unwrap();
    let rec = reconstruct(fail_host.events());
    assert_eq!(rec.len(), 1);
    assert_eq!(rec[0].state, StreamState::Failed);
    assert_eq!(rec[0].error.as_deref(), Some("boom"));

    // Cancelled: ok=false but the terminal `stream_state` is Cancelled.
    let cancel_dir = workdir("recon-cancelled");
    let mut cancel_host = host(&cancel_dir.0);
    let mut cancel_orch = Orchestrator::new("parent");
    let cancelled = cancel_orch
        .task_start(&mut cancel_host, &spec("cancelled stream"), 0)
        .unwrap();
    cancel_orch
        .cancel_stream(&mut cancel_host, &cancelled.stream_id, "user cancel")
        .unwrap();
    let rec = reconstruct(cancel_host.events());
    assert_eq!(rec.len(), 1, "one derived stream");
    assert_eq!(
        rec[0].state,
        StreamState::Cancelled,
        "reconstruct MUST preserve Cancelled, not fold it to Failed"
    );
    // The live table agrees with the reconstruction.
    assert_eq!(
        cancel_orch
            .task_status(&cancelled.stream_id)
            .map(|s| s.state),
        Some(StreamState::Cancelled)
    );
    assert!(!cancel_orch.task_result(&cancelled.stream_id).unwrap().ok);
}

/// W24 interface obligation: at quiescence `finish_task` flushes the deferred
/// close so the last task of the session does not stay open.
#[test]
fn ctrl_w26_finish_closes_the_last_task() {
    let mut orch = Orchestrator::new("parent");
    orch.observe_task(TaskEvent::Input {
        user: true,
        turn: 0,
        mono_us: 1_000,
        wall_unix_ms: 1_000,
    });
    let terminal = orch.observe_task(TaskEvent::TurnTerminal {
        turn: 0,
        mono_us: 2_000,
        wall_unix_ms: 2_000,
    });
    assert!(
        terminal.is_empty(),
        "the close is deferred one step: {terminal:?}"
    );
    assert_eq!(orch.open_task(), Some(0), "still open before finish");
    let closed = orch.finish_task();
    assert!(
        matches!(
            closed.as_slice(),
            [TaskBoundary::Closed {
                task_id: 0,
                reason: TaskCloseReason::Completed,
                active_us: 1_000,
                ..
            }]
        ),
        "finish MUST close the last task: {closed:?}"
    );
    assert_eq!(orch.open_task(), None);
}
