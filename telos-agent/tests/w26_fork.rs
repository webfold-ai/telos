//! W26-T7 — fork under children, control C-O7 (fork-under-children fold hash).
//! Streams are derived state: fork reconstructs them, and the canonical fold
//! hash stays exactly-once over the fork.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use telos_agent::orchestrate::{reconstruct, DispatchSpec, Orchestrator};
use telos_agent::types::{
    ApprovalMode, AssistantMessage, EventKind, Host, StreamKind, StreamState, Toolset, TurnInput,
    TurnStarted,
};
use telos_core::clock::{ClockSource, ClockTriad, FakeClock};
use telos_core::store::{fork_plan, prefix_fold_hash};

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
    // INTENT-W44: this suite is about fork folding, not about deployment authority, so
    // the fixture names a current deployment; without one the seam's authority gate
    // refuses every call before reaching what is under test. The gate's own
    // refusals are covered in `src/seam_tests.rs`.
    let (deployment, authority) = telos_agent::host::stub_deployment(7, "w26-fork-fixture");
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

/// C-O7: a fork at message 1 while a child is running reconstructs exactly the
/// same derived stream state as the parent prefix, and the fold hash is
/// exactly-once (equal to the parent prefix hash).
#[test]
fn ctrl_w26_c_o7_fork_under_children_fold_hash() {
    let dir = workdir("fork");
    let path = dir.0.join("events.jsonl");
    let mut host = host(&dir.0);
    let mut orch = Orchestrator::new("parent");

    // A claimed + acked user input, then a child dispatched and still running.
    let input = TurnInput::User {
        text: "start a child".into(),
    };
    host.claim(1, &input).expect("claim");
    host.append(EventKind::TurnStarted(TurnStarted {
        turn: 0,
        input: input.clone(),
    }))
    .expect("ack");
    let receipt = orch
        .task_start(&mut host, &spec("child under fork"), 0)
        .unwrap();
    // Message 1 (the fork boundary) comes after the child is running.
    host.append(EventKind::AssistantMessage(AssistantMessage {
        turn: 0,
        content: "fork here".into(),
        reasoning: None,
    }))
    .expect("message");

    let replayed = telos_agent::eventlog::replay(&path).unwrap();
    let values: Vec<serde_json::Value> = replayed
        .events
        .iter()
        .map(|e| serde_json::to_value(e).unwrap())
        .collect();

    let plan = fork_plan(&values, 1, "child-session").expect("fork");

    // The fork is fold-identical to the parent prefix: exactly-once survives.
    assert_eq!(
        plan.fold_hash,
        prefix_fold_hash(&values, 1).unwrap(),
        "fork MUST be fold-identical to the parent prefix"
    );
    let folded = telos_core::store::fold(&plan.events).expect("fork folds");
    assert_eq!(folded.acked.len(), 1, "the claim is acked exactly once");
    assert!(folded.pending.is_empty());

    // Streams are derived state, reconstructed identically on both sides.
    let parent_streams = reconstruct(&replayed.events);
    assert_eq!(parent_streams.len(), 1, "one child reconstructed");
    assert_eq!(parent_streams[0].id, receipt.stream_id);
    assert_eq!(parent_streams[0].state, StreamState::Running);

    let fork_events: Vec<telos_agent::types::Event> = plan
        .events
        .iter()
        .map(|v| serde_json::from_value(v.clone()).expect("fork event parses"))
        .collect();
    let fork_streams = reconstruct(&fork_events);
    assert_eq!(
        fork_streams, parent_streams,
        "the fork reconstructs the same derived stream state"
    );
    assert_eq!(fork_streams.len(), 1, "exactly once, never duplicated");
}
