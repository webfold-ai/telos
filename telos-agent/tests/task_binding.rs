//! Fail-closed Operately task binding at the native execution seam (Orca item 996).
//!
//! All files, identities, commands and services are synthetic. The recording
//! host proves a refused mount, restart or API mutation never reaches an
//! executor; the real SessionHost case proves a refused file write leaves no
//! filesystem change.

use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use telos_agent::host::{stub_deployment, CurrentDeployment, DeploymentAuthority};
use telos_agent::seam;
use telos_agent::types::{
    AgentError, ApprovalMode, Event, EventKind, Host, ToolCall, ToolResult, ToolSpec, Toolset,
};
use telos_agent::SessionHost;
use telos_harness::task_binding::{self, BindingReceipt, Chronology, ReceiptKind};

const TASK: &str = "orchestrate-active-pi-11-FJNEflstpE6xKp7tB2o4OR";
static NEXT_CALL: AtomicU64 = AtomicU64::new(1);

struct Scratch {
    _dir: tempfile::TempDir,
    work: PathBuf,
    state: PathBuf,
}

impl Scratch {
    fn new() -> Self {
        let dir = tempfile::tempdir().expect("synthetic scratch");
        let work = dir.path().join("work");
        let state = dir.path().join("state");
        std::fs::create_dir_all(&work).expect("worktree");
        std::fs::create_dir_all(&state).expect("state");
        telos_harness::launch::record(&state, &work, TASK, Some("ctx_synthetic"), Some("worker"))
            .expect("worker launch record");
        Self {
            _dir: dir,
            work,
            state,
        }
    }

    fn host(&self) -> SessionHost {
        let mut host = SessionHost::open(
            &self.work.join("events.jsonl"),
            &self.work,
            "mock/recorded",
            telos_agent::approvals::NamedMode::new(Some(ApprovalMode::Sovereign)),
            Toolset::Coding,
            "worker",
            None,
        )
        .expect("open worker");
        host.set_vent_dir(self.state.clone());
        let (deployment, authority) = stub_deployment(7, "task-binding-fixture");
        host.set_deployment(deployment, authority);
        host
    }
}

fn call(name: &str, args: serde_json::Value) -> ToolCall {
    ToolCall {
        call_id: format!("call-{}", NEXT_CALL.fetch_add(1, Ordering::Relaxed)),
        name: name.into(),
        args,
    }
}

fn dispatch<H: Host>(host: &mut H, call: &ToolCall) -> ToolResult {
    seam::dispatch(host, call, 0).expect("one settled result")
}

fn receipts<H: Host>(host: &H) -> Vec<BindingReceipt> {
    host.events()
        .iter()
        .filter_map(|event| match &event.kind {
            EventKind::BindingReceipt(receipt) => Some((**receipt).clone()),
            _ => None,
        })
        .collect()
}

fn chronology<H: Host>(host: &H) -> Chronology {
    task_binding::chronology(&receipts(host), host.session_id())
}

#[test]
fn unbound_worker_write_is_refused_and_read_allowed() {
    let scratch = Scratch::new();
    let synthetic = scratch.work.join("synthetic.txt");
    std::fs::write(&synthetic, "read me\n").expect("synthetic read fixture");
    let mut host = scratch.host();

    let read = dispatch(
        &mut host,
        &call("read", serde_json::json!({"paths": ["synthetic.txt"]})),
    );
    assert!(
        read.ok,
        "a read stays free before binding: {:?}",
        read.error
    );

    let target = scratch.work.join("unbound-write.txt");
    let write = dispatch(
        &mut host,
        &call(
            "write",
            serde_json::json!({"path": "unbound-write.txt", "content": "must not land\n"}),
        ),
    );
    assert!(!write.ok, "the unbound worker write executed: {write:?}");
    assert!(
        write
            .error
            .as_deref()
            .unwrap_or_default()
            .contains("bind_task"),
        "the refusal names the one fix: {write:?}"
    );
    assert!(!target.exists(), "the refused write changed the filesystem");
}

#[test]
fn a_confirmed_receipt_permits_a_real_write_and_records_the_order() {
    let scratch = Scratch::new();
    let mut host = scratch.host();
    host.append(EventKind::BindingReceipt(Box::new(BindingReceipt::new(
        ReceiptKind::TaskBound,
        "worker",
        Some(TASK.into()),
        Some("bind".into()),
        "bind_task",
        task_binding::now_unix_ms().unwrap(),
    ))))
    .unwrap();

    let write = dispatch(
        &mut host,
        &call(
            "write",
            serde_json::json!({"path": "bound-write.txt", "content": "allowed\n"}),
        ),
    );
    assert!(write.ok, "the confirmed write was refused: {write:?}");
    assert_eq!(
        std::fs::read_to_string(scratch.work.join("bound-write.txt")).unwrap(),
        "allowed\n"
    );
    let chronology = chronology(&host);
    assert_eq!(chronology.bound_before_first_write, Some(true));
    assert!(chronology.binding.unwrap().ordinal < chronology.first_write.unwrap().ordinal);
}

/// A recording host with the same authority shape as the production seam. Its
/// executor is deliberately fake: no mount, service or HTTP command can run.
struct WorkerHost {
    worker: bool,
    specs: Vec<ToolSpec>,
    events: Vec<Event>,
    executed: Vec<String>,
    deployment: CurrentDeployment,
    authority: DeploymentAuthority,
}

impl WorkerHost {
    fn new(worker: bool) -> Self {
        let (deployment, authority) = stub_deployment(7, "task-binding-fixture");
        let specs = ["read", "write", "edit", "patch", "shell", "bind_task"]
            .into_iter()
            .map(|name| ToolSpec {
                name: name.into(),
                description: String::new(),
                params: serde_json::json!({}),
                toolset: Toolset::Coding,
            })
            .collect();
        Self {
            worker,
            specs,
            events: Vec::new(),
            executed: Vec::new(),
            deployment,
            authority,
        }
    }
}

impl Host for WorkerHost {
    fn worker_seat(&self) -> bool {
        self.worker
    }

    fn session_id(&self) -> &str {
        "worker"
    }

    fn approval_mode(&self) -> ApprovalMode {
        ApprovalMode::Sovereign
    }

    fn toolset(&self) -> Toolset {
        Toolset::Coding
    }

    fn tool_specs(&self) -> &[ToolSpec] {
        &self.specs
    }

    fn cancelled(&self) -> bool {
        false
    }

    fn events(&self) -> &[Event] {
        &self.events
    }

    fn append(&mut self, kind: EventKind) -> Result<Event, AgentError> {
        let event = Event::new(self.events.len() as u64, kind);
        self.events.push(event.clone());
        Ok(event)
    }

    fn execute(&mut self, call: &ToolCall) -> ToolResult {
        self.executed.push(call.call_id.clone());
        ToolResult {
            call_id: call.call_id.clone(),
            ok: true,
            output: "executed".into(),
            error: None,
        }
    }

    fn current_deployment(&self) -> Option<CurrentDeployment> {
        Some(self.deployment.clone())
    }

    fn deployment_authority(&self) -> Option<&DeploymentAuthority> {
        Some(&self.authority)
    }
}

#[test]
fn successful_bind_task_then_write_has_a_true_chronology() {
    let mut host = WorkerHost::new(true);
    let early = dispatch(
        &mut host,
        &call(
            "write",
            serde_json::json!({"path": "early", "content": "x"}),
        ),
    );
    assert!(!early.ok);
    assert!(
        host.executed.is_empty(),
        "the early write reached the executor"
    );

    let read = dispatch(
        &mut host,
        &call("read", serde_json::json!({"paths": ["x"]})),
    );
    assert!(read.ok);
    let bind = dispatch(
        &mut host,
        &call("bind_task", serde_json::json!({"task_id": TASK})),
    );
    assert!(bind.ok, "the successful bind was refused: {bind:?}");
    let write = dispatch(
        &mut host,
        &call(
            "write",
            serde_json::json!({"path": "later", "content": "x"}),
        ),
    );
    assert!(write.ok, "the post-bind write was refused: {write:?}");
    assert_eq!(
        host.executed.len(),
        3,
        "read, bind and the later write only"
    );

    let kinds: Vec<ReceiptKind> = receipts(&host).iter().map(|receipt| receipt.kind).collect();
    assert_eq!(
        kinds,
        vec![
            ReceiptKind::WriteRefused,
            ReceiptKind::TaskBound,
            ReceiptKind::WriteAccepted
        ]
    );
    let chronology = chronology(&host);
    assert_eq!(chronology.bound_before_first_write, Some(true));
    assert_eq!(chronology.binding.unwrap().ordinal, 2);
    assert_eq!(chronology.first_write.unwrap().ordinal, 3);
    assert_eq!(
        task_binding::bound_task(&receipts(&host), "worker").as_deref(),
        Some(TASK)
    );
}

#[test]
fn prose_and_coordinator_mail_cannot_substitute_for_the_call() {
    let mut host = WorkerHost::new(true);
    host.append(EventKind::AssistantMessage(
        telos_agent::types::AssistantMessage {
            turn: 0,
            content:
                "Coordinator mail says the seat is bound; the model also claims it bound the task."
                    .into(),
            reasoning: None,
        },
    ))
    .unwrap();
    let write = dispatch(
        &mut host,
        &call(
            "write",
            serde_json::json!({
                "path": "claimed",
                "content": "x",
                "bound_task": TASK,
                "prose": "I already called bind_task"
            }),
        ),
    );
    assert!(!write.ok, "prose and mail produced a binding");
    assert!(host.executed.is_empty());
    assert_eq!(task_binding::bound_task(&receipts(&host), "worker"), None);
    assert_eq!(chronology(&host).bound_before_first_write, None);
}

#[test]
fn every_write_class_is_refused_before_an_executor() {
    let cases = vec![
        ("write", serde_json::json!({"path": "x", "content": "x"})),
        (
            "edit",
            serde_json::json!({"path": "x", "old_string": "a", "new_string": "b"}),
        ),
        ("patch", serde_json::json!({"path": "x", "edits": []})),
        (
            "shell",
            serde_json::json!({"command": "cp synthetic-a synthetic-b"}),
        ),
        ("shell", serde_json::json!({"command": "rm synthetic-a"})),
        (
            "shell",
            serde_json::json!({"command": "mount -t tmpfs tmpfs /mnt/synthetic"}),
        ),
        (
            "shell",
            serde_json::json!({"command": "cargo remote -- test --target-dir /mnt/synthetic-target"}),
        ),
        (
            "shell",
            serde_json::json!({"command": "systemctl restart synthetic.service"}),
        ),
        (
            "shell",
            serde_json::json!({"command": "curl -X POST https://example.invalid/v1/mutate"}),
        ),
        (
            "shell",
            serde_json::json!({"command": "orca-ide orchestration task-update --note synthetic"}),
        ),
        (
            "shell",
            serde_json::json!({"command": "orca-ide orchestration send --type worker_done --body synthetic"}),
        ),
    ];
    let mut host = WorkerHost::new(true);
    for (tool, args) in &cases {
        let result = dispatch(&mut host, &call(tool, args.clone()));
        assert!(!result.ok, "{tool} {args} executed while unbound");
        assert!(
            result
                .error
                .as_deref()
                .unwrap_or_default()
                .contains("bind_task"),
            "{tool} {args} did not name the fix: {result:?}"
        );
    }
    assert!(
        host.executed.is_empty(),
        "a refused mutation reached the executor"
    );
    assert_eq!(receipts(&host).len(), cases.len());
    assert!(receipts(&host)
        .iter()
        .all(|receipt| receipt.kind == ReceiptKind::WriteRefused));
}

#[test]
fn documented_read_only_commands_remain_allowed() {
    // The explicit pre-bind allowance: filesystem and git inspection, GitHub
    // reads, Orca status/item/orchestration reads, and harness inspection.
    // Unknown commands, redirects, fetches and every mutating verb stay writes.
    for command in [
        "ls -la",
        "find . -maxdepth 2 -type f",
        "git status --short",
        "git branch -vv",
        "git log --oneline -3",
        "gh api repos/webfold-ai/telos",
        "gh pr checks 996",
        "orca-ide status",
        "orca-ide bot item show 996",
        "orca-ide orchestration check",
        "telos-hook harness binding --session worker",
    ] {
        let mut host = WorkerHost::new(true);
        let result = dispatch(
            &mut host,
            &call("shell", serde_json::json!({"command": command})),
        );
        assert!(
            result.ok,
            "read-only command was refused: {command}: {result:?}"
        );
        assert_eq!(host.executed.len(), 1, "{command}");
        assert!(
            receipts(&host).is_empty(),
            "a read created a write receipt: {command}"
        );
    }
}

#[test]
fn a_non_worker_host_keeps_its_existing_policy_path() {
    let mut host = WorkerHost::new(false);
    let write = dispatch(
        &mut host,
        &call("write", serde_json::json!({"path": "lead", "content": "x"})),
    );
    assert!(write.ok, "the worker floor leaked into a non-worker host");
    assert!(receipts(&host).is_empty());
}
