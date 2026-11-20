//! W02-T6 — subagent spawn stub.
//!
//! A spawn creates a real child session record and returns a receipt
//! immediately; the parent continues. The control `ctrl-w02-spawn-seam`
//! installs a spawn path outside `run_tool_once` and requires the
//! `single_dispatch` gate to redden (see `scripts/w02-controls.py`).

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use telos_agent::seam;
use telos_agent::types::{ApprovalMode, ToolCall, Toolset};

static N: AtomicU64 = AtomicU64::new(0);

struct Dir(PathBuf);
impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn workdir(label: &str) -> Dir {
    let n = N.fetch_add(1, Ordering::Relaxed);
    let p = std::env::temp_dir().join(format!("intent-spawn-{label}-{}-{n}", std::process::id()));
    let _ = std::fs::remove_dir_all(&p);
    std::fs::create_dir_all(&p).expect("mkdir work dir");
    Dir(p)
}

fn host(dir: &Path, mode: ApprovalMode) -> telos_agent::SessionHost {
    let mut host = telos_agent::SessionHost::open(
        &dir.join("events.jsonl"),
        dir,
        "mock/recorded",
        telos_agent::approvals::NamedMode::new(Some(mode)),
        Toolset::Coding,
        "parent",
        None,
    )
    .expect("open host");
    // INTENT-W44: this suite is about the spawn receipt, not about deployment authority, so
    // the fixture names a current deployment; without one the seam's authority gate
    // refuses every call before reaching what is under test. The gate's own
    // refusals are covered in `src/seam_tests.rs`.
    let (deployment, authority) = telos_agent::host::stub_deployment(7, "subagent-spawn-fixture");
    host.set_deployment(deployment, authority);
    host
}

fn dispatch(
    host: &mut telos_agent::SessionHost,
    name: &str,
    args: serde_json::Value,
) -> telos_agent::types::ToolResult {
    let call = ToolCall {
        call_id: format!("call_{name}"),
        name: name.into(),
        args,
    };
    seam::dispatch(host, &call, 0).expect("dispatch")
}

fn child_id(task: &str) -> String {
    let hash = telos_agent::tools::hash::content_hash(task.as_bytes());
    format!("sub-{}", &hash[..12])
}

#[test]
fn spawn_creates_a_child_session_and_returns_a_receipt() {
    let dir = workdir("ok");
    let mut host = host(&dir.0, ApprovalMode::Sovereign);
    let task = "summarize the repository";
    let result = dispatch(&mut host, "spawn", serde_json::json!({"task": task}));
    assert!(result.ok, "{:?}", result.error);
    let id = child_id(task);
    assert!(result.output.contains(&id), "{}", result.output);

    // the child session record exists and replays: the child ran its own loop
    let child_log = dir
        .0
        .join(".intent/children")
        .join(&id)
        .join("events.jsonl");
    assert!(child_log.is_file(), "child session log missing");
    let replay = telos_agent::eventlog::replay(&child_log).expect("child replays");
    let tags: Vec<&str> = replay.events.iter().map(|e| e.kind.tag()).collect();
    // No child provider is installed in this test binary, so the child session
    // is a durable record: it has no turn and no fabricated terminal event.
    // The child LOOP is covered by `tests/subagent_loop.rs`.
    assert_eq!(tags, vec!["clock_anchor", "session_started"], "{tags:?}");
    match &replay.events[0].kind {
        telos_agent::types::EventKind::ClockAnchor(_) => {}
        other => panic!("expected clock_anchor first, got {other:?}"),
    }
    match &replay.events[1].kind {
        telos_agent::types::EventKind::SessionStarted(s) => assert_eq!(s.session_id, id),
        other => panic!("expected session_started, got {other:?}"),
    }

    // the receipt is recorded on the parent (the tool result event)
    let receipts: Vec<String> = host
        .events()
        .iter()
        .filter_map(|e| match &e.kind {
            telos_agent::types::EventKind::ToolResultAppended(r) if r.ok => Some(r.output.clone()),
            _ => None,
        })
        .collect();
    assert!(
        receipts.iter().any(|r| r.contains(&id)),
        "the parent MUST record the spawn receipt"
    );
}

#[test]
fn the_parent_continues_after_a_spawn() {
    let dir = workdir("continue");
    let mut host = host(&dir.0, ApprovalMode::Sovereign);
    dispatch(&mut host, "spawn", serde_json::json!({"task": "a"}));
    // the parent's next tool call is independent of the child
    let result = dispatch(
        &mut host,
        "write",
        serde_json::json!({"path": "after.txt", "content": "x"}),
    );
    assert!(result.ok, "{:?}", result.error);
    assert!(dir.0.join("after.txt").is_file());
}

#[test]
fn spawn_is_mutating_and_denied_under_guarded() {
    let dir = workdir("guarded");
    let mut host = host(&dir.0, ApprovalMode::Guarded);
    let result = dispatch(&mut host, "spawn", serde_json::json!({"task": "a"}));
    assert!(!result.ok, "spawn mutates session state and must be denied");
    assert!(
        !dir.0.join(".intent/children").exists(),
        "a denied spawn MUST NOT create a child"
    );
}

#[test]
fn missing_task_is_a_typed_denial() {
    let dir = workdir("notask");
    let mut host = host(&dir.0, ApprovalMode::Sovereign);
    let result = dispatch(&mut host, "spawn", serde_json::json!({}));
    assert!(!result.ok);
    assert!(
        result
            .error
            .clone()
            .unwrap_or_default()
            .contains("missing string field"),
        "{:?}",
        result.error
    );
}
