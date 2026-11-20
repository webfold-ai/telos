//! W26-T5 — harvest tools (`task_status`/`task_result`/`task_wait`), the child
//! event path, and control C-O5 (one-loop structural gate).

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use telos_agent::orchestrate::{
    DispatchSpec, Orchestrator, StreamBudget, WaitCtx, WaitOutcome, MAX_WAIT_FRACTION_PERCENT,
};
use telos_agent::types::{ApprovalMode, EventKind, StreamKind, StreamState, Toolset, TurnInput};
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
    // INTENT-W44: this suite is about harvest accounting, not about deployment authority, so
    // the fixture names a current deployment; without one the seam's authority gate
    // refuses every call before reaching what is under test. The gate's own
    // refusals are covered in `src/seam_tests.rs`.
    let (deployment, authority) = telos_agent::host::stub_deployment(7, "w26-harvest-fixture");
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

#[test]
fn task_status_and_task_result_track_the_lifecycle() {
    let dir = workdir("harvest");
    let mut host = host(&dir.0);
    let mut orch = Orchestrator::new("parent");
    let r = orch.task_start(&mut host, &spec("a task"), 0).unwrap();
    assert_eq!(
        orch.task_status(&r.stream_id).map(|s| s.state),
        Some(StreamState::Running)
    );
    assert!(
        orch.task_result(&r.stream_id).is_none(),
        "a running stream has no result yet"
    );

    // A child result arrives as `TurnInput::ChildEvent` at a step boundary.
    let input = TurnInput::ChildEvent {
        child: r.stream_id.clone(),
        payload: serde_json::json!({"kind": "done", "output": "the answer"}),
    };
    let encoded = serde_json::to_string(&input).unwrap();
    assert!(encoded.contains("\"kind\":\"child_event\""));
    let payload = match &input {
        TurnInput::ChildEvent { payload, .. } => payload.clone(),
        _ => unreachable!(),
    };
    let outcome = orch
        .child_event(&mut host, &r.stream_id, &payload, 5_000, true)
        .unwrap();
    let digest = outcome.digest.expect("one digest at the boundary");
    assert_eq!(digest.count, 1);

    let result = orch.task_result(&r.stream_id).expect("terminal result");
    assert!(result.ok);
    assert_eq!(result.output, "the answer");
}

#[test]
fn task_wait_is_capped_interruptible_and_charged() {
    let dir = workdir("wait");
    let mut host = host(&dir.0);
    let mut orch = Orchestrator::new("parent");
    let r = orch.task_start(&mut host, &spec("slow"), 0).unwrap();
    let ctx = WaitCtx {
        budget: StreamBudget {
            deadline_mono_us: 10_000_000,
            turn_budget_us: 1_000_000,
        },
        now_us: 0,
        waited_before_us: 0,
        pending_input: false,
    };

    // Timeout capped by the pre-registered fraction (10 % of 1 s = 100 ms).
    let out = orch
        .task_wait(&mut host, &r.stream_id, 500_000, ctx)
        .unwrap();
    assert_eq!(
        out,
        WaitOutcome::TimedOut {
            status: orch.task_status(&r.stream_id).unwrap(),
            waited_us: 100_000,
        }
    );
    let waits: Vec<i64> = host
        .events()
        .iter()
        .filter_map(|e| match &e.kind {
            EventKind::StreamWait(w) => Some(w.waited_us),
            _ => None,
        })
        .collect();
    assert_eq!(waits, vec![100_000], "the wait is charged to the deadline");

    // Interruptible: a pending main-stream input returns immediately.
    let interrupted = orch
        .task_wait(
            &mut host,
            &r.stream_id,
            500_000,
            WaitCtx {
                pending_input: true,
                ..ctx
            },
        )
        .unwrap();
    assert!(matches!(interrupted, WaitOutcome::Interrupted { .. }));

    // Beyond the fraction, no time is charged and the wait is refused.
    let refused = orch
        .task_wait(
            &mut host,
            &r.stream_id,
            500_000,
            WaitCtx {
                waited_before_us: 100_000,
                ..ctx
            },
        )
        .unwrap();
    assert!(matches!(
        refused,
        WaitOutcome::Refused {
            waited_us: 0,
            allowance_us: 100_000,
            ..
        }
    ));

    // Terminal: the wait is ready, not blocking.
    orch.settle_stream(&mut host, &r.stream_id, true, "done", None)
        .unwrap();
    let ready = orch
        .task_wait(&mut host, &r.stream_id, 500_000, ctx)
        .unwrap();
    assert!(matches!(ready, WaitOutcome::Ready { .. }));
}

/// D8: the wait is charged to the parent's deadline (`StreamBudget.
/// deadline_mono_us`) and to the pre-registered `max_wait_fraction`, and it
/// books only time the clock can reach — never past the deadline. Mutation:
/// dropping the deadline clamp reddens it (`scripts/w26-controls.py`
/// ctrl-w26-d8-wait-deadline).
#[test]
fn d8_wait_is_charged_to_the_deadline_and_the_pre_registered_fraction() {
    let dir = workdir("d8");
    let mut host = host(&dir.0);
    let mut orch = Orchestrator::new("parent");

    // The share is PRE-REGISTERED in code (docs/EVOLVER.md D8, due W26): a
    // caller cannot widen it.
    assert_eq!(
        MAX_WAIT_FRACTION_PERCENT, 10,
        "max_wait_fraction MUST be pre-registered (10% of the turn budget)"
    );

    let first = orch
        .task_start(&mut host, &spec("slow child one"), 0)
        .unwrap();
    // 10% of a 1 s turn budget = 100 ms allowance; the deadline is far away.
    let fraction_ctx = WaitCtx {
        budget: StreamBudget {
            deadline_mono_us: 10_000_000,
            turn_budget_us: 1_000_000,
        },
        now_us: 0,
        waited_before_us: 0,
        pending_input: false,
    };
    let out = orch
        .task_wait(&mut host, &first.stream_id, 5_000_000, fraction_ctx)
        .unwrap();
    assert_eq!(
        out,
        WaitOutcome::TimedOut {
            status: orch.task_status(&first.stream_id).unwrap(),
            waited_us: 100_000,
        },
        "the pre-registered fraction caps the grant"
    );

    // Only 20 ms remains before the parent deadline: the grant books 20 ms,
    // not the 100 ms the fraction would allow.
    let second = orch
        .task_start(&mut host, &spec("slow child two"), 0)
        .unwrap();
    let deadline_ctx = WaitCtx {
        budget: StreamBudget {
            deadline_mono_us: 20_000,
            turn_budget_us: 1_000_000,
        },
        now_us: 0,
        waited_before_us: 0,
        pending_input: false,
    };
    let out = orch
        .task_wait(&mut host, &second.stream_id, 5_000_000, deadline_ctx)
        .unwrap();
    assert_eq!(
        out,
        WaitOutcome::TimedOut {
            status: orch.task_status(&second.stream_id).unwrap(),
            waited_us: 20_000,
        },
        "a wait MUST NOT book time past the parent deadline"
    );

    // At or past the deadline the wait is refused and books nothing.
    let past_ctx = WaitCtx {
        budget: StreamBudget {
            deadline_mono_us: 0,
            turn_budget_us: 1_000_000,
        },
        now_us: 1,
        waited_before_us: 0,
        pending_input: false,
    };
    let out = orch
        .task_wait(&mut host, &second.stream_id, 5_000_000, past_ctx)
        .unwrap();
    assert!(
        matches!(out, WaitOutcome::Refused { waited_us: 0, .. }),
        "past the deadline nothing is booked: {out:?}"
    );
}

/// C-O5: the main-stream step function contains no await on a child — no
/// `task_wait`, no async await, no thread join/recv/park/sleep, no executor.
/// The only blocking primitive is `Orchestrator::task_wait`, called explicitly
/// by the caller.
///
/// Residual (named for W19): this is still a lexical scan over one file plus a
/// dependency-surface check, not a proof of the absence of blocking. A hidden
/// blocking call reached through a transitive crate is out of its reach; the
/// structural absence of an async runtime on the loop crate is the strongest
/// stated part. W19's static analysis owns the universal claim.
#[test]
fn ctrl_w26_c_o5_one_loop_has_no_child_await() {
    let step = include_str!("../src/model_loop.rs");
    // Expanded blocking-idiom set: an await/join/park/sleep on a child, a
    // channel/condvar/executor that could hide one, or a runtime poll.
    for forbidden in [
        "task_wait(",
        ".await",
        "async fn",
        ".join()",
        "join!",
        "select!",
        "recv(",
        "block_on(",
        "now_or_never",
        "futures::executor",
        ".poll(",
        "thread::spawn",
        "std::thread",
        "thread::sleep",
        "::park(",
        "Condvar",
    ] {
        assert!(
            !step.contains(forbidden),
            "the main-stream step function MUST NOT contain {forbidden:?}"
        );
    }
    // Structural: the loop crate declares no async runtime / executor at all,
    // so no hidden executor can block the loop on a child.
    let manifest = include_str!("../Cargo.toml");
    for runtime in ["tokio", "async-std", "smol", "futures", "async_executor"] {
        assert!(
            !manifest.contains(runtime),
            "the loop crate MUST NOT depend on async runtime {runtime:?}"
        );
    }
    // And the orchestrate engine itself never blocks: only the single
    // `task_wait` definition may exist, and no async/thread primitive.
    let engine = include_str!("../src/orchestrate/engine.rs");
    assert_eq!(engine.matches("fn task_wait").count(), 1);
    for forbidden in [
        ".await",
        "async fn",
        "recv(",
        "block_on(",
        "std::thread",
        "thread::sleep",
    ] {
        assert!(!engine.contains(forbidden), "engine contains {forbidden:?}");
    }
}
