//! INTENT-P2-T3 — the child loop behind `spawn`.
//!
//! `spawn` drives `model_loop::run_session` on the child session's own log, on
//! the child's own thread, and returns before the child finishes. These cases
//! pin the receipts that shape (child ran, child failed, no runner), the depth
//! cap, and the evidence that the loop really executed: the receipt's turn and
//! model-call counts, read back from the child's own log. Each case that wants
//! the child's answer in its own turn asks for it with `wait_ms`, the bounded
//! join; the non-blocking default and the overlap are pinned in
//! `tests/subagent_native.rs`.
//!
//! The child provider factory is process-owned (`subagent::set_child_provider_factory`),
//! so every case in this binary takes one lock and installs (or clears) what it
//! needs. No case reaches the network: the child provider is the scripted one
//! below, and no case installs a real adapter.

use std::cell::Cell;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard, OnceLock};

use telos_agent::eventlog::replay;
use telos_agent::providers::retry::ProviderError;
use telos_agent::providers::{ChatProvider, ModelRef, TurnRequest, TurnResponse};
use telos_agent::seam;
use telos_agent::tools::subagent::{self, ChildProvider};
use telos_agent::types::{
    ApprovalMode, Event, EventKind, SessionFinished, SessionOutcome, ToolCall, Toolset,
};

static N: AtomicU64 = AtomicU64::new(0);

/// The bounded join each case below asks for, in milliseconds: well inside the
/// pre-registered ceiling, and long enough for a scripted child to settle.
const JOIN_MS: u64 = 10_000;

struct Dir(PathBuf);
impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn workdir(label: &str) -> Dir {
    let n = N.fetch_add(1, Ordering::Relaxed);
    let p = std::env::temp_dir().join(format!(
        "intent-childloop-{label}-{}-{n}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&p);
    std::fs::create_dir_all(&p).expect("mkdir work dir");
    Dir(p)
}

/// The one process lock for the process-owned child provider factory.
fn factory_slot() -> MutexGuard<'static, ()> {
    static SLOT: OnceLock<Mutex<()>> = OnceLock::new();
    SLOT.get_or_init(|| Mutex::new(()))
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn host(dir: &Path) -> telos_agent::SessionHost {
    let mut host = telos_agent::SessionHost::open(
        &dir.join("events.jsonl"),
        dir,
        "mock/recorded",
        telos_agent::approvals::NamedMode::new(Some(ApprovalMode::Sovereign)),
        Toolset::Coding,
        "parent",
        None,
    )
    .expect("open parent host");
    // INTENT-W44: this suite is about the child loop, not about deployment authority, so
    // the fixture names a current deployment; without one the seam's authority gate
    // refuses every call before reaching what is under test. The gate's own
    // refusals are covered in `src/seam_tests.rs`.
    let (deployment, authority) = telos_agent::host::stub_deployment(7, "subagent-loop-fixture");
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
    format!(
        "sub-{}",
        &telos_agent::tools::hash::content_hash(task.as_bytes())[..12]
    )
}

fn child_log(dir: &Path, task: &str) -> PathBuf {
    dir.join(".intent/children")
        .join(child_id(task))
        .join("events.jsonl")
}

/// One scripted child model call.
#[derive(Clone)]
enum Step {
    /// A final answer with no tool calls.
    Text(&'static str),
    /// A tool call the child runs through the same dispatch seam.
    Tool {
        call_id: &'static str,
        name: &'static str,
        args: serde_json::Value,
    },
    /// A provider failure the classifier never retries (`auth`).
    Fail,
}

/// The scripted child provider: one [`Step`] per model call, in order. It
/// records the model it was dialed with, so a case can prove the child ran on
/// its own resolved model.
struct Scripted {
    steps: Vec<Step>,
    next: Cell<usize>,
    dialed: &'static Mutex<Vec<String>>,
}

impl Scripted {
    fn new(steps: Vec<Step>, dialed: &'static Mutex<Vec<String>>) -> Self {
        Self {
            steps,
            next: Cell::new(0),
            dialed,
        }
    }
}

impl ChatProvider for Scripted {
    fn stream_turn(&mut self, req: &TurnRequest) -> Result<TurnResponse, ProviderError> {
        self.dialed
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push(format!("{}/{}", req.model.provider, req.model.model));
        let step = self
            .steps
            .get(self.next.get())
            .unwrap_or_else(|| panic!("the child asked for more model calls than scripted"));
        self.next.set(self.next.get() + 1);
        match step {
            Step::Text(content) => Ok(TurnResponse {
                content: (*content).to_string(),
                ..TurnResponse::default()
            }),
            Step::Tool {
                call_id,
                name,
                args,
            } => Ok(TurnResponse {
                content: String::new(),
                tool_calls: vec![ToolCall {
                    call_id: (*call_id).to_string(),
                    name: (*name).to_string(),
                    args: args.clone(),
                }],
                finish: "tool_calls".into(),
                ..TurnResponse::default()
            }),
            Step::Fail => Err(ProviderError::Auth {
                message: "scripted child credential failure".into(),
            }),
        }
    }
}

/// Every model a child was dialed with, in call order, across this binary's
/// process (the factory asks once per child run; the provider records each
/// model call).
static DIALED: Mutex<Vec<String>> = Mutex::new(Vec::new());

/// Install a scripted child provider for the duration of one case.
fn install(steps: Vec<Step>) {
    subagent::set_child_provider_factory(Some(Box::new(move |_model: &ModelRef, _dir: &Path| {
        Ok(ChildProvider {
            provider: Box::new(Scripted::new(steps.clone(), &DIALED)),
            provenance: Some(("mock".into(), "source=scripted".into())),
        })
    })));
}

fn dialed_models() -> Vec<String> {
    DIALED.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

fn session_finished(events: &[Event]) -> Option<&SessionFinished> {
    events.iter().find_map(|e| match &e.kind {
        EventKind::SessionFinished(f) => Some(f),
        _ => None,
    })
}

fn count(events: &[Event], tag: &str) -> usize {
    events.iter().filter(|e| e.kind.tag() == tag).count()
}

fn tool_outputs(events: &[Event]) -> Vec<String> {
    events
        .iter()
        .filter_map(|e| match &e.kind {
            EventKind::ToolResultAppended(r) => Some(format!(
                "ok={} {}",
                r.ok,
                if r.error.is_some() {
                    r.error.clone().unwrap_or_default()
                } else {
                    r.output.clone()
                }
            )),
            _ => None,
        })
        .collect()
}

/// The execution case: the child loop ran, and its answer reached the parent.
#[test]
fn the_child_loop_runs_and_its_result_is_harvested_into_the_parent_turn() {
    let _lock = factory_slot();
    DIALED.lock().unwrap_or_else(|e| e.into_inner()).clear();
    install(vec![Step::Text(
        "the child read 3 files and wrote a summary",
    )]);
    let dir = workdir("ran");
    let mut parent = host(&dir.0);
    let task = "summarize the repository";

    let result = dispatch(
        &mut parent,
        "spawn",
        serde_json::json!({"task": task, "wait_ms": JOIN_MS}),
    );
    assert!(result.ok, "{:?}", result.error);
    let output = &result.output;

    // The receipt shape is kept: the id, then the harvest.
    assert!(output.contains(&child_id(task)), "{output}");
    assert!(
        output.contains("child loop ran: turns=1 model_calls=1 outcome=complete"),
        "{output}"
    );
    // The child's answer, harvested into the parent turn.
    assert!(
        output.contains("child result:\nthe child read 3 files and wrote a summary"),
        "{output}"
    );
    // The child ran on its OWN model, resolved for the child and dialled once.
    let dialed = dialed_models();
    assert_eq!(dialed.len(), 1, "one child model call: {dialed:?}");
    let child_events = replay(&child_log(&dir.0, task)).expect("child log replays");
    let events = &child_events.events;
    // The child log carries the child's own events, not a bare record.
    assert!(count(events, "turn_started") == 1, "{:?}", tags(events));
    assert_eq!(
        count(events, "request"),
        1,
        "one model call: {:?}",
        tags(events)
    );
    assert_eq!(count(events, "assistant_message"), 1, "{:?}", tags(events));
    let assistant = events
        .iter()
        .find_map(|e| match &e.kind {
            EventKind::AssistantMessage(m) => Some(m.content.clone()),
            _ => None,
        })
        .expect("the child's own assistant message");
    assert_eq!(assistant, "the child read 3 files and wrote a summary");
    // The terminal record reports the run, not an empty session.
    let finished = session_finished(events).expect("child session_finished");
    assert!(finished.turns > 0, "child turns: {}", finished.turns);
    assert_eq!(finished.outcome, SessionOutcome::Complete);
    // The child's own model is the one it dialled, and its credential
    // provenance is on its own log.
    let started = events
        .iter()
        .find_map(|e| match &e.kind {
            EventKind::SessionStarted(s) => Some(s.clone()),
            _ => None,
        })
        .expect("child session_started");
    assert_eq!(started.session_id, child_id(task));
    assert_eq!(started.model, dialed[0], "the child dials its own model");
    assert_eq!(count(events, "provenance_logged"), 1, "{:?}", tags(events));
    // The parent's turn carries the harvest as its tool result.
    let receipts: Vec<&str> = parent
        .events()
        .iter()
        .filter_map(|e| match &e.kind {
            EventKind::ToolResultAppended(r) if r.ok => Some(r.output.as_str()),
            _ => None,
        })
        .collect();
    assert!(
        receipts
            .iter()
            .any(|r| r.contains("the child read 3 files")),
        "the parent MUST record the harvested child result"
    );
}

/// A child whose provider fails propagates the failure to the parent receipt,
/// and the child log names the failure.
#[test]
fn a_failing_child_propagates_the_failure_to_the_parent_receipt() {
    let _lock = factory_slot();
    install(vec![Step::Fail]);
    let dir = workdir("fail");
    let mut parent = host(&dir.0);
    let task = "a task the child cannot finish";

    let result = dispatch(
        &mut parent,
        "spawn",
        serde_json::json!({"task": task, "wait_ms": JOIN_MS}),
    );
    assert!(!result.ok, "a failed child must not read as a finished one");
    let error = result.error.unwrap_or_default();
    assert!(error.contains(&child_id(task)), "{error}");
    assert!(error.contains("outcome=Error"), "{error}");
    assert!(error.contains("turns=1"), "{error}");
    assert!(error.contains("child log"), "{error}");

    // The child's own log holds the failure, not a success.
    let events = &replay(&child_log(&dir.0, task))
        .expect("child log replays")
        .events;
    assert_eq!(count(events, "error_raised"), 1, "{:?}", tags(events));
    let finished = session_finished(events).expect("child session_finished");
    assert_eq!(finished.outcome, SessionOutcome::Error);
}

/// The depth cap: a child that calls `spawn` is refused inside its own loop,
/// and the parent still gets the child's report.
#[test]
fn a_child_may_not_dispatch_a_child() {
    let _lock = factory_slot();
    install(vec![
        Step::Tool {
            call_id: "child_call_1",
            name: "spawn",
            args: serde_json::json!({"task": "a grandchild"}),
        },
        Step::Text("the child refused to spawn and finished its own task"),
    ]);
    let dir = workdir("depth");
    let mut parent = host(&dir.0);
    let task = "a task that tries to nest";

    let result = dispatch(
        &mut parent,
        "spawn",
        serde_json::json!({"task": task, "wait_ms": JOIN_MS}),
    );
    assert!(result.ok, "{:?}", result.error);
    assert!(
        result
            .output
            .contains("child loop ran: turns=1 model_calls=2 outcome=complete"),
        "{}",
        result.output
    );
    assert!(
        result
            .output
            .contains("the child refused to spawn and finished its own task"),
        "{}",
        result.output
    );

    // The refusal is in the CHILD's log, on the tool result, and no grandchild
    // session was created.
    let events = &replay(&child_log(&dir.0, task))
        .expect("child log replays")
        .events;
    let denials = tool_outputs(events);
    assert_eq!(denials.len(), 1, "{denials:?}");
    assert!(denials[0].starts_with("ok=false"), "{denials:?}");
    assert!(denials[0].contains("depth cap"), "{denials:?}");
    assert!(
        !dir.0
            .join(".intent/children")
            .join(child_id("a grandchild"))
            .exists(),
        "a refused nested spawn MUST NOT create a grandchild"
    );
}

/// With no runner installed, the child is a durable record and the receipt says
/// the loop did not run — never an implied result, never a fabricated turn.
#[test]
fn without_a_runner_the_receipt_says_the_child_loop_did_not_run() {
    let _lock = factory_slot();
    subagent::set_child_provider_factory(None);
    let dir = workdir("norunner");
    let mut parent = host(&dir.0);
    let task = "a task with no runner";

    let result = dispatch(&mut parent, "spawn", serde_json::json!({"task": task}));
    assert!(result.ok, "{:?}", result.error);
    assert!(result.output.contains(&child_id(task)), "{}", result.output);
    assert!(
        result.output.contains("the child loop did NOT run"),
        "{}",
        result.output
    );
    assert!(
        result.output.contains("no child provider is installed"),
        "{}",
        result.output
    );

    let events = &replay(&child_log(&dir.0, task))
        .expect("child log replays")
        .events;
    assert_eq!(count(events, "session_started"), 1, "{:?}", tags(events));
    assert_eq!(
        count(events, "turn_started"),
        0,
        "an unrun child MUST NOT fabricate a turn: {:?}",
        tags(events)
    );
    assert!(
        session_finished(events).is_none(),
        "an unrun child has no terminal record: {:?}",
        tags(events)
    );
}

fn tags(events: &[Event]) -> Vec<&'static str> {
    events.iter().map(|e| e.kind.tag()).collect()
}
