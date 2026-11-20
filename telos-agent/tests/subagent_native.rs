//! INTENT-FLEET-1 — the native, non-blocking spawn seam.
//!
//! `spawn` drove the child loop inline: one dispatch held the caller for the
//! child's whole run, under a compiled-in 16-call / 180-second allowance. These
//! cases pin the replacement on the production path — the model-facing
//! `seam::dispatch` and the public [`subagent::launch`] a runtime caller uses:
//!
//! 1. a dispatch returns before its child settles, two children overlap, and
//!    every return is durable in the children's own logs;
//! 2. the child's allowance is the caller's installed one, not the 180-second
//!    default — a short installed wall clock censors a child the default
//!    completes;
//! 3. the model-call ceiling is the caller's installed allowance rather than a
//!    compiled-in 16: enforced at the loop's ceiling under the fail-closed
//!    default, and run past 16 under an installed allowance, with both figures
//!    read back from the child's own log;
//! 4. an allowance above the pre-registered ceilings and a wait above the
//!    pre-registered join ceiling are refused, and a refused wait creates
//!    nothing;
//! 5. the compiled-in concurrent-child cap refuses the over-subscribing spawn
//!    by name, is released when the children settle, and a second concurrent
//!    spawn of one task text is refused by id so one content-addressed record
//!    has one writer;
//! 6. an expired bounded join reports the child as running and claims no result.
//!
//! The child provider factory, the allowance authority and the concurrent-child
//! counter are process-owned (`set_child_provider_factory`,
//! `set_child_budget_authority`), so every case in this binary takes one lock
//! and clears what it installed. No case reaches the network: the child provider
//! is the scripted one below, and no case installs a real adapter.
//!
//! Holding the lock is not the same as being alone: the concurrent-child counter
//! outlives it, so every case waits, bounded by [`QUIESCE`], until its children
//! leave the cap — on the panic path too — and every non-deliberate spawn waits
//! for room read from [`subagent::pending_children`], the cap's own count.

use std::cell::Cell;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, OnceLock};
use std::time::{Duration, Instant};

use telos_agent::eventlog::replay;
use telos_agent::providers::retry::ProviderError;
use telos_agent::providers::{ChatProvider, ModelRef, TurnRequest, TurnResponse};
use telos_agent::seam;
use telos_agent::tools::subagent::{
    self, ChildBudget, ChildProvider, Joined, Launch, Launched, CHILD_DEFAULT_MODEL_CALLS,
    CHILD_DEFAULT_WALL_CLOCK, CHILD_MODEL_CALL_CEILING, MAX_CONCURRENT_CHILDREN, MAX_SPAWN_JOIN_MS,
};
use telos_agent::types::{ApprovalMode, CensorReason, Event, EventKind, ToolCall, Toolset};

static N: AtomicU64 = AtomicU64::new(0);

/// How long a parked child waits for its release before it answers on its own.
/// A case that releases in milliseconds never reaches it; a seam that drove the
/// child inline on the caller's thread reaches it, which is what turns a
/// blocking seam red instead of hung.
const PARK_WINDOW: Duration = Duration::from_secs(10);

/// The bounded join the cases use: inside [`MAX_SPAWN_JOIN_MS`] and long enough
/// for a scripted child to settle.
const JOIN: Duration = Duration::from_secs(10);

/// The bound on one quiescence wait: how long a case waits for its own children
/// to settle, and how long a spawn waits for the cap to read free. Above
/// [`PARK_WINDOW`], so even a child whose gate was never released gets there, and
/// finite, so a child that never settles fails the case by name.
const QUIESCE: Duration = Duration::from_secs(30);

/// The process lock for the process-owned child provider factory, the
/// allowance authority and the concurrent-child counter. Every case takes it,
/// so the cases serialise instead of sharing those slots.
fn process_slot() -> MutexGuard<'static, ()> {
    static SLOT: OnceLock<Mutex<()>> = OnceLock::new();
    SLOT.get_or_init(|| Mutex::new(()))
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// One child a case launched: the handle it can join on, and the log its
/// terminal record must land in. A child started through the seam's own
/// `dispatch` has no handle — the model gets a receipt, not the slot — so its
/// log is the only read of whether it has settled.
struct Child {
    label: String,
    handle: Option<Launch>,
    work: PathBuf,
    log: PathBuf,
}

impl Child {
    /// Whether this child has settled: its own handle says so, or its own log
    /// carries exactly one terminal record. An unreadable log reads as unsettled,
    /// so this never panics — it runs on the panic path too, where a second
    /// panic would abort the process before the next case ran.
    fn settled(&self) -> bool {
        match &self.handle {
            Some(launch) => !launch.is_running(),
            // A work dir already removed means the case is over and nothing is
            // observable, so the wait must not spin on a log that can no longer
            // arrive.
            None if !self.work.exists() => true,
            None => {
                let events = replay(&self.log).map(|r| r.events).unwrap_or_default();
                count(&events, "session_finished") == 1
            }
        }
    }
}

/// The process-owned state one case owns, released on drop — including on a
/// panic — so a red case leaks neither a parked child nor a widened allowance
/// into the next case.
struct Armed {
    gate: Option<Arc<Gate>>,
    children: Mutex<Vec<Child>>,
}

impl Armed {
    /// Clear whatever a previous case installed, and take this case's gate.
    fn new(gate: Option<Arc<Gate>>) -> Self {
        subagent::set_child_provider_factory(None);
        let _ = subagent::set_child_budget_authority(None);
        Self {
            gate,
            children: Mutex::new(Vec::new()),
        }
    }

    fn children(&self) -> MutexGuard<'_, Vec<Child>> {
        self.children
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// Record a child this case launched. `handle` is `None` for one the seam
    /// started on the caller's behalf.
    fn track(&self, task: &str, dir: &Path, handle: Option<Launch>) {
        self.children().push(Child {
            label: task.to_string(),
            work: dir.to_path_buf(),
            log: child_log(dir, &child_id_of(task)),
            handle,
        });
    }

    fn release(&self) {
        if let Some(gate) = &self.gate {
            gate.release();
        }
    }

    /// The children this case launched that have not settled, named.
    fn stragglers(&self) -> Vec<String> {
        self.children()
            .iter()
            .filter(|child| !child.settled())
            .map(|child| child.label.clone())
            .collect()
    }

    /// Wait — bounded by [`QUIESCE`] — until every child this case launched has
    /// settled. Called before the case drops the process slot, so the next case
    /// never inherits a live child and finds the cap already full. The bound is
    /// a failure that names the stragglers: a child that does not settle in
    /// [`QUIESCE`] after release is a bug in the seam, not a slow machine.
    fn settle_all(&self, label: &str) {
        let deadline = Instant::now() + QUIESCE;
        loop {
            let stragglers = self.stragglers();
            if stragglers.is_empty() {
                return;
            }
            assert!(
                Instant::now() < deadline,
                "{label}: children still unsettled {}s after release: {stragglers:?}",
                QUIESCE.as_secs()
            );
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    /// The same wait, bounded and silent: `drop` runs on the panic path, where a
    /// second panic would abort the process before the next case ran.
    fn settle_all_quietly(&self) {
        let deadline = Instant::now() + QUIESCE;
        while !self.stragglers().is_empty() {
            if Instant::now() >= deadline {
                return;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
    }
}

impl Drop for Armed {
    fn drop(&mut self) {
        self.release();
        self.settle_all_quietly();
        let _ = subagent::set_child_budget_authority(None);
        subagent::set_child_provider_factory(None);
    }
}

struct Dir(PathBuf);

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn workdir(label: &str) -> Dir {
    let n = N.fetch_add(1, Ordering::Relaxed);
    let p = std::env::temp_dir().join(format!("intent-native-{label}-{}-{n}", std::process::id()));
    let _ = std::fs::remove_dir_all(&p);
    std::fs::create_dir_all(&p).expect("mkdir work dir");
    Dir(p)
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
    // INTENT-W44: this suite is about the spawn seam, not deployment authority,
    // so the fixture names a current deployment; without one the seam's
    // authority gate refuses every call before reaching what is under test.
    let (deployment, authority) = stub_pair();
    host.set_deployment(deployment, authority);
    host
}

/// A fixture deployment pair, so children the spawn seam starts are not refused
/// by the W44 dispatch gate before reaching what a case tests. The gate's own
/// refusals are covered in `src/seam_tests.rs`.
fn stub_pair() -> (
    telos_agent::host::CurrentDeployment,
    telos_agent::host::DeploymentAuthority,
) {
    telos_agent::host::stub_deployment(7, "subagent-native")
}

/// Dispatch one `spawn` through the seam the model reaches. A dispatch that
/// starts a child is recorded on the case: the seam hands back a receipt, not
/// the child's slot, so that child's own log is the only read of its settling.
fn dispatch(
    armed: &Armed,
    host: &mut telos_agent::SessionHost,
    dir: &Path,
    args: serde_json::Value,
) -> telos_agent::types::ToolResult {
    let call = ToolCall {
        call_id: "call_spawn".into(),
        name: "spawn".into(),
        args,
    };
    let result = seam::dispatch(host, &call, 0).expect("dispatch");
    if result.ok {
        let task = call.args["task"].as_str().expect("a spawn carries a task");
        armed.track(task, dir, None);
    }
    result
}

/// The parent's resolved mode, handed to [`subagent::launch`] by a caller that
/// owns a session.
fn sovereign() -> telos_agent::approvals::NamedMode {
    telos_agent::approvals::NamedMode::new(Some(ApprovalMode::Sovereign))
}

fn request(task: &str, wait_ms: u64) -> subagent::SpawnRequest {
    subagent::SpawnRequest::parse(&serde_json::json!({"task": task, "wait_ms": wait_ms}))
        .expect("a valid spawn request")
}

fn install_budget(budget: ChildBudget) {
    subagent::set_child_budget_authority(Some(budget)).expect("install the allowance authority");
}

fn child_id_of(task: &str) -> String {
    format!(
        "sub-{}",
        &telos_agent::tools::hash::content_hash(task.as_bytes())[..12]
    )
}

fn child_dir(dir: &Path, child_id: &str) -> PathBuf {
    dir.join(".intent").join("children").join(child_id)
}

fn child_log(dir: &Path, child_id: &str) -> PathBuf {
    child_dir(dir, child_id).join("events.jsonl")
}

fn tags(events: &[Event]) -> Vec<&'static str> {
    events.iter().map(|e| e.kind.tag()).collect()
}

fn count(events: &[Event], tag: &str) -> usize {
    events.iter().filter(|e| e.kind.tag() == tag).count()
}

/// What one child loop does, per model call.
#[derive(Clone, Copy)]
struct Script {
    /// Model calls that end in a tool call before the child's answer. `n` tool
    /// calls cost `n + 1` model calls.
    tool_calls: usize,
    /// Milliseconds the child's FIRST model call spends before it answers: a
    /// slow model, which is where the child's wall clock is spent.
    first_call_ms: u64,
    /// Answer with a credential failure instead of an answer.
    fails: bool,
}

impl Script {
    /// One model call, answered at once.
    const ANSWER: Script = Script {
        tool_calls: 0,
        first_call_ms: 0,
        fails: false,
    };

    /// `n + 1` model calls with no delay.
    fn reads(n: usize) -> Script {
        Script {
            tool_calls: n,
            first_call_ms: 0,
            fails: false,
        }
    }

    /// Two model calls, the first of them slow.
    fn slow_pair(slow_ms: u64) -> Script {
        Script {
            tool_calls: 1,
            first_call_ms: slow_ms,
            fails: false,
        }
    }
}

/// The scripted child provider: one [`Script`] per child loop, dialled from the
/// child's own thread. Its optional [`Gate`] parks the call until the case
/// releases it, which holds a child inside a model call while the caller keeps
/// dispatching.
struct Scripted {
    script: Script,
    next: Cell<usize>,
    gate: Option<Arc<Gate>>,
    /// The file the child's tool calls read, inside the work dir.
    fixture: &'static str,
}

impl ChatProvider for Scripted {
    fn stream_turn(&mut self, req: &TurnRequest) -> Result<TurnResponse, ProviderError> {
        let index = self.next.get();
        self.next.set(index + 1);
        if index == 0 {
            if let Some(gate) = &self.gate {
                // Parked on a condvar, not a sleep: a case that fails to release
                // gets a named answer instead of a hang.
                if !gate.park() {
                    return answer("the gate was never released");
                }
            }
            if self.script.first_call_ms > 0 {
                std::thread::sleep(Duration::from_millis(self.script.first_call_ms));
            }
        }
        if self.script.fails {
            return Err(ProviderError::Auth {
                message: "scripted child credential failure".into(),
            });
        }
        if index < self.script.tool_calls {
            return Ok(TurnResponse {
                content: String::new(),
                tool_calls: vec![ToolCall {
                    call_id: format!("child_call_{index}"),
                    name: "read".into(),
                    args: serde_json::json!({"path": self.fixture}),
                }],
                finish: "tool_calls".into(),
                ..TurnResponse::default()
            });
        }
        answer(&answer_for(&task_text(req)))
    }
}

fn answer(content: &str) -> Result<TurnResponse, ProviderError> {
    Ok(TurnResponse {
        content: content.to_string(),
        ..TurnResponse::default()
    })
}

/// The child's task text, read back from the request the loop dialled with, so
/// each child is identifiable by what it was asked to do.
fn task_text(req: &TurnRequest) -> String {
    req.messages
        .iter()
        .rev()
        .find(|m| m.role == "user")
        .map(|m| m.content.clone())
        .unwrap_or_default()
}

/// The answer each child carries: keyed by its own task, so a crossed harvest
/// between two overlapping children is visible rather than plausible.
fn answer_for(task: &str) -> String {
    if task.contains("alpha") {
        "the alpha child finished".to_string()
    } else if task.contains("beta") {
        "the beta child finished".to_string()
    } else if task.contains("gamma") {
        "the gamma child finished".to_string()
    } else {
        format!("the child finished: {task}")
    }
}

/// Install the scripted child provider for the whole process; each child loop
/// gets its own provider instance, built inside its own thread.
fn install(script: Script, gate: Option<Arc<Gate>>, fixture: &'static str) {
    subagent::set_child_provider_factory(Some(Box::new(move |_model: &ModelRef, _dir: &Path| {
        Ok(ChildProvider {
            provider: Box::new(Scripted {
                script,
                next: Cell::new(0),
                gate: gate.clone(),
                fixture,
            }),
            provenance: Some(("mock".into(), "source=scripted".into())),
        })
    })));
}

/// The park a case arms: children block in their first model call until the
/// case releases them. O(1) per arrival: one lock, one condvar wait.
struct Gate {
    state: Mutex<GateState>,
    released: Condvar,
}

#[derive(Default)]
struct GateState {
    arrived: usize,
    released: bool,
    gave_up: usize,
}

impl Gate {
    fn new() -> Arc<Self> {
        Arc::new(Self {
            state: Mutex::new(GateState::default()),
            released: Condvar::new(),
        })
    }

    fn state(&self) -> MutexGuard<'_, GateState> {
        self.state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// Block the calling child until released, or until [`PARK_WINDOW`] passes.
    /// `false` means it gave up, and the give-up is counted.
    fn park(&self) -> bool {
        let deadline = Instant::now() + PARK_WINDOW;
        self.state().arrived += 1;
        self.released.notify_all();
        let mut state = self.state();
        while !state.released {
            let now = Instant::now();
            if now >= deadline {
                state.gave_up += 1;
                return false;
            }
            let (next, _timed_out) = self
                .released
                .wait_timeout(state, deadline - now)
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            state = next;
        }
        true
    }

    fn release(&self) {
        self.state().released = true;
        self.released.notify_all();
    }

    fn arrived(&self) -> usize {
        self.state().arrived
    }

    fn gave_up(&self) -> usize {
        self.state().gave_up
    }

    /// Wait until `n` children are parked in a model call, bounded by
    /// [`PARK_WINDOW`]. O(n) polls; each poll is O(1).
    fn await_arrivals(&self, n: usize) -> bool {
        let deadline = Instant::now() + PARK_WINDOW;
        while self.arrived() < n {
            if Instant::now() >= deadline {
                return false;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        true
    }
}

/// Poll [`subagent::pending_children`] until `ready` reads true, bounded by
/// [`QUIESCE`]: the count can still hold a moment after a join returns.
fn await_live_count(label: &str, ready: impl Fn(usize) -> bool) {
    let deadline = Instant::now() + QUIESCE;
    loop {
        let pending = subagent::pending_children();
        if ready(pending) {
            return;
        }
        assert!(
            Instant::now() < deadline,
            "{label}: {pending} child loops still pending the concurrent cap after {}s",
            QUIESCE.as_secs()
        );
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// Start one child; a refusal now fails by name (the wait polled the cap itself).
fn launch_once(task: &str, dir: &Path) -> Launch {
    let (deployment, authority) = stub_pair();
    match subagent::launch(
        &request(task, 0),
        dir,
        sovereign(),
        Some(&deployment),
        Some(&authority),
    ) {
        Ok(Launched::Started(started)) => started,
        Ok(Launched::Unrun(receipt)) => panic!("{task}: no runner installed: {receipt:?}"),
        Err(reason) => panic!("{task}: launch: {reason}"),
    }
}

/// Start one child through the public seam once the cap reads room for it.
fn launch_child(armed: &Armed, task: &str, dir: &Path) -> Launch {
    await_live_count(task, |pending| pending < MAX_CONCURRENT_CHILDREN as usize);
    let started = launch_once(task, dir);
    armed.track(task, dir, Some(started.clone()));
    started
}

/// Start one child once the cap reads entirely free.
fn launch_when_cap_free(task: &str, dir: &Path, label: &str) -> Launch {
    await_live_count(label, |pending| pending == 0);
    launch_once(task, dir)
}

/// Join one child, failing the case if it neither settles nor is still running
/// for a reason the case names.
fn join(started: &Launch) -> Joined {
    started.join_until(Instant::now() + JOIN)
}

/// Poll a child's own log until its terminal record is durable.
fn await_terminal(dir: &Path, child_id: &str) -> Vec<&'static str> {
    let path = child_log(dir, child_id);
    let deadline = Instant::now() + JOIN;
    loop {
        let events = replay(&path).expect("child log replays");
        if count(&events.events, "session_finished") == 1 {
            return tags(&events.events);
        }
        assert!(
            Instant::now() < deadline,
            "{child_id}: the child never settled: {:?}",
            tags(&events.events)
        );
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// The non-blocking core: a dispatch returns before its child settles, two
/// children overlap inside one session, and every return is durable in the
/// children's own logs.
///
/// The control is the gate. Each child parks for up to [`PARK_WINDOW`] inside
/// its first model call, so a dispatch that drove its child inline could not
/// return before that park resolved: `gave_up` would be at least one and the
/// second child could never enter its model call while the first was in one.
/// Both figures are asserted before the release.
#[test]
fn a_dispatch_returns_before_its_child_settles_and_two_children_overlap() {
    let _slot = process_slot();
    let gate = Gate::new();
    let dir = workdir("overlap");
    // Declared after `dir` on purpose: locals drop in reverse, so the
    // quiescence wait on drop reads the children's own logs before `Dir`
    // removes them.
    let armed = Armed::new(Some(Arc::clone(&gate)));
    let mut parent = host(&dir.0);
    install(Script::ANSWER, Some(Arc::clone(&gate)), "input.txt");

    // The runtime-facing seam: two launches, each returning before its child
    // has entered and left a model call.
    let alpha = launch_child(&armed, "the alpha task", &dir.0);
    let beta = launch_child(&armed, "the beta task", &dir.0);
    assert!(alpha.is_running() && beta.is_running());

    // The model-facing seam: a dispatch with no `wait_ms` never joins.
    let gamma = dispatch(
        &armed,
        &mut parent,
        &dir.0,
        serde_json::json!({"task": "the gamma task"}),
    );
    assert!(gamma.ok, "{:?}", gamma.error);
    assert!(
        gamma.output.contains("NOT finished"),
        "an unjoined child is never reported finished: {}",
        gamma.output
    );
    assert!(
        gamma.output.contains("no bounded join was requested"),
        "the receipt says no join was asked for: {}",
        gamma.output
    );
    assert!(
        gamma.output.contains(&child_id_of("the gamma task")),
        "the receipt names its child: {}",
        gamma.output
    );

    // All three children are inside a model call at the same time, and none of
    // them waited out its park: the caller was never blocked on a child.
    assert!(
        gate.await_arrivals(3),
        "three children must be inside a model call at once: arrived={} gave_up={}",
        gate.arrived(),
        gate.gave_up()
    );
    assert_eq!(
        gate.gave_up(),
        0,
        "no child waited out its park: a dispatch drove its child inline"
    );

    // No result exists yet, and none is claimed: no child has a terminal record.
    for task in ["the alpha task", "the beta task", "the gamma task"] {
        let id = child_id_of(task);
        let path = child_log(&dir.0, &id);
        assert!(path.is_file(), "{task}: the child log must exist: {path:?}");
        let events = &replay(&path).expect("child log replays").events;
        assert_eq!(
            count(events, "session_finished"),
            0,
            "{task}: an unfinished child MUST NOT fabricate a terminal record: {:?}",
            tags(events)
        );
    }

    // Release; each child's own answer comes back on its own handle, uncrossed.
    armed.release();
    for (started, expected) in [
        (&alpha, "the alpha child finished"),
        (&beta, "the beta child finished"),
    ] {
        match join(started) {
            Joined::Finished(Ok(run)) => {
                assert_eq!(
                    run.final_message, expected,
                    "the harvest is the child's own answer, not another's"
                );
                assert_eq!(run.model_calls, 1, "{expected}: {run:?}");
            }
            other => panic!("{expected}: {other:?}"),
        }
    }
    let gamma_id = child_id_of("the gamma task");
    let gamma_tags = await_terminal(&dir.0, &gamma_id);
    assert_eq!(
        count_tags(&gamma_tags, "session_finished"),
        1,
        "{gamma_tags:?}"
    );

    // Every return is durable in the child's own log, including the answer.
    for (id, expected) in [
        (child_id_of("the alpha task"), "the alpha child finished"),
        (child_id_of("the beta task"), "the beta child finished"),
        (gamma_id, "the gamma child finished"),
    ] {
        let events = &replay(&child_log(&dir.0, &id))
            .expect("child log replays")
            .events;
        assert_eq!(
            count(events, "session_finished"),
            1,
            "{id}: the child's terminal record must be durable: {:?}",
            tags(events)
        );
        let said = events
            .iter()
            .rev()
            .find_map(|e| match &e.kind {
                EventKind::AssistantMessage(m) => Some(m.content.clone()),
                _ => None,
            })
            .unwrap_or_default();
        assert_eq!(
            said, expected,
            "{id}: the log carries the child's own answer"
        );
    }

    // Quiesce: three children launched, none of them still counted in the
    // process-wide cap when this case drops the process slot.
    armed.settle_all("overlap");
}

fn count_tags(tags: &[&'static str], tag: &str) -> usize {
    tags.iter().filter(|t| **t == tag).count()
}

/// The child's allowance is the caller's installed one and not the former
/// 180-second default. Both arms run the same script, so the installed
/// allowance is the only difference: a 250 ms allowance censors a child whose
/// first model call takes 1.5 s, and the 180-second default completes it. A seam
/// fixed at 180 s cannot produce the first arm; a seam that ignored the
/// installed allowance cannot produce the second.
#[test]
fn the_child_runs_under_the_installed_allowance_not_the_180_second_default() {
    let _slot = process_slot();
    let dir = workdir("allowance");
    let armed = Armed::new(None);
    std::fs::write(dir.0.join("input.txt"), "a line the child reads\n").expect("fixture");
    let slow = 1_500;

    // Arm 1: no installed authority, so the fail-closed default applies.
    install(Script::slow_pair(slow), None, "input.txt");
    let task = "a task under the default allowance";
    let default = launch_child(&armed, task, &dir.0);
    assert_eq!(
        default.budget.max_model_calls, CHILD_DEFAULT_MODEL_CALLS,
        "the default allowance is the former 16 calls"
    );
    assert_eq!(
        default.budget.wall_clock, CHILD_DEFAULT_WALL_CLOCK,
        "the default allowance is the former 180 seconds"
    );
    match join(&default) {
        Joined::Finished(Ok(run)) => {
            assert_eq!(
                run.model_calls, 2,
                "the default allowance completes this child: {run:?}"
            );
            assert!(
                run.final_message.contains(answer_for(task).as_str()),
                "the default allowance harvests the child's answer: {run:?}"
            );
        }
        Joined::Finished(Err(reason)) => panic!("the default allowance censored: {reason}"),
        Joined::Running => panic!("the child did not settle inside the join"),
    }

    // Arm 2: the caller's 250 ms allowance is what the child is enforced as.
    install(Script::slow_pair(slow), None, "input.txt");
    install_budget(ChildBudget::new(
        CHILD_DEFAULT_MODEL_CALLS,
        Duration::from_millis(250),
    ));
    let censored_task = "a task under a 250 ms allowance";
    let censored = launch_child(&armed, censored_task, &dir.0);
    assert_eq!(
        censored.budget.wall_clock,
        Duration::from_millis(250),
        "the installed allowance is the child's, not the default's"
    );
    match join(&censored) {
        Joined::Finished(Err(reason)) => assert!(
            reason.contains("outcome=Cancelled") && reason.contains("model_calls=1"),
            "the installed wall clock censors the child by name: {reason}"
        ),
        Joined::Finished(Ok(run)) => {
            panic!("a 250 ms allowance did not censor this child: {run:?}")
        }
        Joined::Running => panic!("the child did not settle inside the join"),
    }
    let id = child_id_of(censored_task);
    let events = &replay(&child_log(&dir.0, &id))
        .expect("child log replays")
        .events;
    assert!(
        events.iter().any(|e| matches!(
            &e.kind,
            EventKind::Censored(c) if c.reason == CensorReason::WallClockDeadline
        )),
        "the censored slice names the wall clock: {:?}",
        tags(events)
    );
    // Both children joined, so both are settled; this is the case's quiescence
    // point before the process slot goes back.
    armed.settle_all("allowance");
}

/// The model-call ceiling is the caller's allowance, not a compiled-in 16, and
/// the allowance is enforced rather than declared. Both arms run the same
/// twenty-call script:
///
/// - with no installed authority the fail-closed default
///   ([`CHILD_DEFAULT_MODEL_CALLS`] calls) censors the child at the loop's
///   model-call ceiling, with the typed censor in the child's own log;
/// - with a caller-installed allowance inside the pre-registered ceiling the
///   same child runs all twenty calls and completes.
///
/// A seam fixed at 16 cannot produce the second arm; a seam that only declared
/// an allowance without enforcing it could not produce the first.
#[test]
fn the_call_ceiling_is_the_installed_allowance_and_it_is_enforced() {
    let _slot = process_slot();
    let dir = workdir("calls");
    let armed = Armed::new(None);
    std::fs::write(dir.0.join("input.txt"), "a line the child reads\n").expect("fixture");
    // Twenty model calls: nineteen reads, then the answer.
    let script = Script::reads(19);

    // Arm 1: the fail-closed default, enforced at the loop's call ceiling.
    install(script, None, "input.txt");
    let capped_task = "a task needing twenty model calls under the default";
    let capped = launch_child(&armed, capped_task, &dir.0);
    assert_eq!(
        capped.budget.max_model_calls, CHILD_DEFAULT_MODEL_CALLS,
        "the default allowance is the former 16 calls"
    );
    match join(&capped) {
        Joined::Finished(Err(reason)) => {
            assert!(
                reason.contains("did not complete") && reason.contains("outcome=Error"),
                "the ceiling censors the child by name: {reason}"
            );
            assert!(
                reason.contains(&format!("model_calls={CHILD_DEFAULT_MODEL_CALLS}")),
                "the refusal names the calls it issued: {reason}"
            );
        }
        Joined::Finished(Ok(run)) => {
            panic!("the default allowance did not cap this child: {run:?}")
        }
        Joined::Running => panic!("the child did not settle inside the join"),
    }
    let capped_id = child_id_of(capped_task);
    let capped_events = &replay(&child_log(&dir.0, &capped_id))
        .expect("child log replays")
        .events;
    assert_eq!(
        count(capped_events, "request"),
        CHILD_DEFAULT_MODEL_CALLS,
        "the child issued exactly its allowance's worth of requests: {:?}",
        tags(capped_events)
    );
    assert!(
        capped_events.iter().any(|e| matches!(
            &e.kind,
            EventKind::Censored(c) if c.reason == CensorReason::ModelCallCeiling
        )),
        "the censored slice names the model-call ceiling: {:?}",
        tags(capped_events)
    );

    // Arm 2: the caller's allowance, inside the pre-registered ceiling, runs
    // the same script past 16 calls.
    install(script, None, "input.txt");
    install_budget(ChildBudget::new(32, CHILD_DEFAULT_WALL_CLOCK));
    let long_task = "a task needing twenty model calls under an installed allowance";
    let long = launch_child(&armed, long_task, &dir.0);
    assert_eq!(
        long.budget.max_model_calls, 32,
        "the installed allowance is the child's ceiling"
    );
    assert!(
        long.budget.max_model_calls > CHILD_DEFAULT_MODEL_CALLS,
        "this arm is only meaningful above the former 16-call bound"
    );
    match join(&long) {
        Joined::Finished(Ok(run)) => {
            assert_eq!(
                run.model_calls, 20,
                "the installed allowance runs the whole script: {run:?}"
            );
            assert_eq!(
                run.final_message,
                answer_for(long_task),
                "the harvest is this child's own answer: {run:?}"
            );
        }
        Joined::Finished(Err(reason)) => {
            panic!("the installed allowance still capped this child: {reason}")
        }
        Joined::Running => panic!("the child did not settle inside the join"),
    }
    let long_events = &replay(&child_log(&dir.0, &child_id_of(long_task)))
        .expect("child log replays")
        .events;
    assert_eq!(
        count(long_events, "request"),
        20,
        "every model call is durable in the child's own log"
    );
    assert!(
        !long_events
            .iter()
            .any(|e| matches!(&e.kind, EventKind::Censored(_))),
        "no slice was censored under the installed allowance: {:?}",
        tags(long_events)
    );
    armed.settle_all("call ceiling");
}

/// The two pre-registered ceilings are enforced at the seam, a refused
/// allowance leaves the standing one in place, and a refused wait creates
/// nothing.
#[test]
fn an_allowance_above_the_ceilings_and_a_wait_above_the_ceiling_are_refused() {
    let _slot = process_slot();
    let dir = workdir("ceilings");
    let armed = Armed::new(None);
    let mut parent = host(&dir.0);
    install(Script::ANSWER, None, "input.txt");
    install_budget(ChildBudget::new(
        CHILD_DEFAULT_MODEL_CALLS,
        Duration::from_secs(60),
    ));

    let over_calls = subagent::set_child_budget_authority(Some(ChildBudget::new(
        CHILD_MODEL_CALL_CEILING + 1,
        Duration::from_secs(60),
    )))
    .expect_err("an allowance above the pre-registered model-call ceiling is refused");
    assert!(
        over_calls.contains("pre-registered ceiling"),
        "the refusal names the ceiling: {over_calls}"
    );
    let over_clock = subagent::set_child_budget_authority(Some(ChildBudget::new(
        CHILD_DEFAULT_MODEL_CALLS,
        CHILD_DEFAULT_WALL_CLOCK * 100,
    )))
    .expect_err("an allowance above the pre-registered wall-clock ceiling is refused");
    assert!(
        over_clock.contains("wall clock"),
        "the refusal names the wall clock: {over_clock}"
    );

    // The standing authority is the one the next child runs under: a refused
    // install widened nothing.
    let task = "a task under the standing allowance";
    assert_eq!(
        launch_child(&armed, task, &dir.0).budget.wall_clock,
        Duration::from_secs(60)
    );

    // A wait above the pre-registered join ceiling is refused at validation, and
    // creates no child.
    let over_wait = "a task with an over-long wait";
    let refused = dispatch(
        &armed,
        &mut parent,
        &dir.0,
        serde_json::json!({"task": over_wait, "wait_ms": MAX_SPAWN_JOIN_MS + 1}),
    );
    assert!(!refused.ok, "an over-long wait must be refused");
    let error = refused.error.unwrap_or_default();
    assert!(
        error.contains("pre-registered join ceiling"),
        "the refusal names the join ceiling: {error}"
    );
    assert!(
        !child_dir(&dir.0, &child_id_of(over_wait)).exists(),
        "a refused wait MUST NOT create a child"
    );
    // The one child this case launched was never joined; it is settled here, not
    // handed to the next case still counted in the cap.
    armed.settle_all("ceilings");
}

/// The compiled-in concurrent-child cap refuses the over-subscribing spawn by
/// name, and is released when the children settle: the next spawn is admitted
/// once they have.
#[test]
fn the_concurrent_child_cap_is_enforced_and_released() {
    let _slot = process_slot();
    let gate = Gate::new();
    let dir = workdir("cap");
    let armed = Armed::new(Some(Arc::clone(&gate)));
    install(Script::ANSWER, Some(Arc::clone(&gate)), "input.txt");

    let mut started = Vec::new();
    for index in 0..MAX_CONCURRENT_CHILDREN {
        let task = format!("a parked task {index}");
        let child = launch_child(&armed, &task, &dir.0);
        started.push((task, child));
    }
    assert!(
        gate.await_arrivals(MAX_CONCURRENT_CHILDREN as usize),
        "every admitted child must park inside its model call: arrived={}",
        gate.arrived()
    );
    // The cap's live count while every admitted child is parked.
    let observed = started
        .iter()
        .filter(|(_, child)| child.is_running())
        .count();
    assert_eq!(
        observed, MAX_CONCURRENT_CHILDREN as usize,
        "every parked child must still report running: {observed}"
    );
    assert_eq!(
        subagent::pending_children(),
        observed,
        "the cap's live count must be the handle-observed running count while \
         the admitted children are parked"
    );

    let over = "a task over the concurrent cap";
    let (deployment, authority) = stub_pair();
    let refusal = subagent::launch(
        &request(over, 0),
        &dir.0,
        sovereign(),
        Some(&deployment),
        Some(&authority),
    )
    .expect_err("a spawn over the compiled-in concurrent cap is refused");
    assert!(
        refusal.contains(&format!(
            "{MAX_CONCURRENT_CHILDREN} child loops already running"
        )),
        "the refusal names the live count: {refusal}"
    );
    assert!(
        refusal.contains(&format!("concurrent cap is {MAX_CONCURRENT_CHILDREN}")),
        "the refusal names the cap: {refusal}"
    );
    assert!(
        !child_dir(&dir.0, &child_id_of(over)).exists(),
        "a refused spawn over the cap MUST NOT create a child"
    );

    // Release, settle every admitted child, and the cap is free again.
    armed.release();
    for (task, child) in &started {
        match join(child) {
            Joined::Finished(Ok(run)) => assert_eq!(
                run.outcome,
                telos_agent::types::SessionOutcome::Complete,
                "{task}: {run:?}"
            ),
            other => panic!("{task}: {other:?}"),
        }
        assert!(
            child_log(&dir.0, &child.child_id).is_file(),
            "{task}: the child's own log must be durable"
        );
    }
    // The five children are settled; the next spawn waits for the cap to read
    // free rather than racing the last of their admissions.
    armed.settle_all("concurrent cap, four children");
    let after = "a task after the cap was released";
    match join(&launch_child(&armed, after, &dir.0)) {
        Joined::Finished(Ok(run)) => assert_eq!(
            run.outcome,
            telos_agent::types::SessionOutcome::Complete,
            "the cap is released once the children settled: {run:?}"
        ),
        other => panic!("{after}: {other:?}"),
    }
    armed.settle_all("concurrent cap, after the release probe");
}

/// One content-addressed record has one writer: a second spawn of a task text
/// whose child is already running is refused by id, so two concurrent children
/// can never interleave into one child log.
#[test]
fn a_concurrent_spawn_of_the_same_task_text_is_refused_by_id() {
    let _slot = process_slot();
    let gate = Gate::new();
    let dir = workdir("duplicate");
    let armed = Armed::new(Some(Arc::clone(&gate)));
    install(Script::ANSWER, Some(Arc::clone(&gate)), "input.txt");

    let task = "a task spawned twice at once";
    let first = launch_child(&armed, task, &dir.0);
    assert!(
        gate.await_arrivals(1),
        "the first child must park inside its model call: arrived={}",
        gate.arrived()
    );
    let id = child_id_of(task);
    let (deployment, authority) = stub_pair();
    let duplicate = subagent::launch(
        &request(task, 0),
        &dir.0,
        sovereign(),
        Some(&deployment),
        Some(&authority),
    )
    .expect_err("a second concurrent spawn of one task text is refused");
    assert!(
        duplicate.contains(&format!("child {id} is already running")),
        "the refusal names the record it would have shared: {duplicate}"
    );

    armed.release();
    match join(&first) {
        Joined::Finished(Ok(run)) => assert_eq!(
            run.outcome,
            telos_agent::types::SessionOutcome::Complete,
            "{run:?}"
        ),
        other => panic!("{other:?}"),
    }
    // The record claim is released with the child, so a re-spawn is admitted —
    // waited for by name, because the claim and the cap are one live set.
    let relaunch = launch_when_cap_free(
        task,
        &dir.0,
        "the record claim is released when the child settles",
    );
    armed.track(task, &dir.0, Some(relaunch));
    armed.settle_all("duplicate");
}

/// An expired bounded join reports the child as running and claims no result;
/// the child still settles, and its slot is released.
#[test]
fn an_expired_bounded_join_reports_running_and_claims_no_result() {
    let _slot = process_slot();
    let gate = Gate::new();
    let dir = workdir("expired");
    let armed = Armed::new(Some(Arc::clone(&gate)));
    let mut parent = host(&dir.0);
    install(Script::ANSWER, Some(Arc::clone(&gate)), "input.txt");

    let task = "a task whose join expires";
    let result = dispatch(
        &armed,
        &mut parent,
        &dir.0,
        serde_json::json!({"task": task, "wait_ms": 1_000}),
    );
    assert!(result.ok, "{:?}", result.error);
    assert!(
        result.output.contains("the bounded join expired"),
        "the receipt names the expired join: {}",
        result.output
    );
    assert!(
        result.output.contains("NOT finished"),
        "an expired join claims no result: {}",
        result.output
    );
    assert!(
        !result.output.contains("child result:"),
        "an expired join harvests nothing: {}",
        result.output
    );

    armed.release();
    // The child this case dispatched is settled here, after its assertions: the
    // point of the case is that it was still running when the join expired.
    let tags = await_terminal(&dir.0, &child_id_of(task));
    assert_eq!(count_tags(&tags, "session_finished"), 1, "{tags:?}");
    assert_eq!(
        gate.gave_up(),
        0,
        "the child was released by the case, not abandoned"
    );
    // The concurrent slot is released when the child settles: the next spawn
    // waits for that, by name, rather than racing the last of its admissions.
    let probe = launch_when_cap_free(
        "a task after the expired join",
        &dir.0,
        "the concurrent slot is released when the child settles",
    );
    armed.track("a task after the expired join", &dir.0, Some(probe));
    armed.settle_all("expired join");
}
