//! Subagent spawn: a bounded child loop on its own thread, collected by an
//! explicit bounded join.
//!
//! A `spawn` is a real child session, not a receipt stub. The child opens its
//! own event log under `.intent/children/<id>/events.jsonl`, resolves the
//! child's own model, builds the child's own provider through the caller's
//! [`set_child_provider_factory`], and drives
//! [`crate::model_loop::run_session`] over the child's task text — **on a
//! worker thread of its own**. The dispatch does not wait for that child:
//! [`run`] returns as soon as the child thread has started, so a session can
//! hold several native workers at once and the caller's turn continues.
//!
//! The only blocking primitive in this module is the join a caller may request
//! with `SpawnRequest::wait_ms`, and it is bounded by the pre-registered
//! [`MAX_SPAWN_JOIN_MS`]. A join waits for a terminal record; it never drives
//! the child and never extends its allowance.
//!
//! The contract has four receipts, and each names which one happened:
//!
//! 1. **the child is running and was not collected** — `ok`, with the child id,
//!    the authorised allowance, and the child's log path: the durable return.
//!    No result is claimed;
//! 2. **the child ran and completed** — `ok`, with the harvested final message,
//!    the turn count, the model-call count and the child log path;
//! 3. **the child ran and did not complete** (`Error`, `Cancelled`, capped) —
//!    a typed failure on the parent naming the child id, the outcome, the turn
//!    and model-call counts and the log, so a failed child can never be read
//!    as a finished one;
//! 4. **no child runtime is installed** — the child session record exists (a
//!    durable session, the W26 shape, awaiting a runner) and the receipt states
//!    that the loop did NOT run, with the typed reason. The dispatch itself
//!    succeeded, so the tool call is `ok`: a missing runner is a named state,
//!    never an implied result.
//!
//! A `spawn` from *inside* a child is refused before any record is created: a
//! child must not dispatch children ([`crate::orchestrate::MAX_DEPTH`]). Each
//! child carries its own depth on its own thread, so a parent's depth is never
//! raised by an in-flight child and siblings are admitted by the concurrent cap
//! ([`MAX_CONCURRENT_CHILDREN`]) instead.
//!
//! Bounds, all named constants here and none of them caller-supplied at the
//! dispatch: the child's allowance is [`CHILD_DEFAULT_MODEL_CALLS`] model calls
//! and [`CHILD_DEFAULT_WALL_CLOCK`] of wall clock unless a caller installed a
//! [`ChildBudget`] through [`set_child_budget_authority`], which may widen the
//! allowance up to the pre-registered [`CHILD_MODEL_CALL_CEILING`] and
//! [`CHILD_WALL_CLOCK_CEILING`] and is refused above it. The model's own
//! arguments can widen nothing. [`HARVEST_MAX_CHARS`] bounds harvested text
//! (the rest stays in the child log) and [`MAX_CONCURRENT_CHILDREN`] bounds the
//! child loops one process runs at once.
//!
//! The agent crate never dials a provider on its own: the caller owns provider
//! construction (the same rule the CLI's `drive_session` follows), so a child
//! loop runs only while a caller-installed [`set_child_provider_factory`]
//! supplies one. That keeps every test offline and turns the missing runner
//! into a named state instead of a silent success.
//!
//! The child id is content-addressed from the task text, so a spawn is
//! deterministic and replayable: a second `spawn` of the same text re-opens
//! (truncating) the same child log and re-runs the task.

use std::cell::Cell;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, RwLock};
use std::thread;
use std::time::{Duration, Instant};

use agent_loop::action::ActionResult;
use serde_json::Value;

use crate::host::SessionHost;
use crate::model_loop::{LoopLimits, RunConfig};
use crate::orchestrate::MAX_DEPTH;
use crate::providers::{self, ChatProvider, ModelRef, TurnRequest, TurnResponse};
use crate::types::{EventKind, SessionOutcome, Toolset, TurnInput};

use super::hash::content_hash;

/// Model calls one child run may issue when the caller installed no allowance
/// authority. This is the fail-closed default the loop below still enforces, not
/// the seam's ceiling: an installed [`ChildBudget`] may widen it, up to
/// [`CHILD_MODEL_CALL_CEILING`].
pub const CHILD_DEFAULT_MODEL_CALLS: usize = 16;

/// Wall clock one child run may take when the caller installed no allowance
/// authority, measured from the spawn that started it. The fail-closed
/// default, not the seam's ceiling.
pub const CHILD_DEFAULT_WALL_CLOCK: Duration = Duration::from_secs(180);

/// Retries the single classifier may order within one child run.
pub const CHILD_MAX_RETRIES: u64 = 1;

/// Pre-registered ceiling on an installed allowance's model calls. A caller may
/// widen [`CHILD_DEFAULT_MODEL_CALLS`] up to this number and is refused above
/// it, so no authority can unbound the seam.
pub const CHILD_MODEL_CALL_CEILING: usize = 512;

/// Pre-registered ceiling on an installed allowance's wall clock, for the same
/// reason as [`CHILD_MODEL_CALL_CEILING`].
pub const CHILD_WALL_CLOCK_CEILING: Duration = Duration::from_secs(1800);

/// Pre-registered ceiling on one dispatch's bounded join, in milliseconds. A
/// model asking for more is refused at validation, and the ceiling is below
/// [`CHILD_DEFAULT_WALL_CLOCK`] so a join can never outlive a child's default
/// allowance.
pub const MAX_SPAWN_JOIN_MS: u64 = 30_000;

/// Child loops this process runs at once. The orchestrator's compiled-in cap
/// (`orchestrate::MAX_RUNNING`), not a second number: one session's fan-out and
/// the orchestrator's running streams share the pre-registered bound.
pub const MAX_CONCURRENT_CHILDREN: u32 = crate::orchestrate::MAX_RUNNING;

/// Child depth. A `spawn` inside a child loop is refused at this depth; the
/// value is the orchestrator's compiled-in cap, not a second number.
pub const CHILD_DEPTH_CAP: u32 = MAX_DEPTH;

/// Harvested child text carried into the parent turn, in characters. The full
/// final message always stays in the child log.
pub const HARVEST_MAX_CHARS: usize = 4_000;

/// The child's own system prompt: a bounded worker completing one task.
const CHILD_SYSTEM_PROMPT: &str = concat!(
    "You are an intent subagent. Complete exactly the task you were given, in ",
    "the working directory you were given, then reply with a short report of ",
    "what you did. You cannot spawn further subagents."
);

/// Named when no caller installed a child provider factory, so the receipt
/// states the missing runner instead of implying a result.
const NO_RUNNER: &str = "no child provider is installed in this process (the caller owns provider \
     construction, so a child loop needs an installed child provider factory)";

/// One child run's authorised allowance: model calls and wall clock. Installed
/// by the caller, never read from the model's arguments, and bounded by the
/// pre-registered ceilings.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ChildBudget {
    pub max_model_calls: usize,
    pub wall_clock: Duration,
}

impl ChildBudget {
    pub const fn new(max_model_calls: usize, wall_clock: Duration) -> Self {
        Self {
            max_model_calls,
            wall_clock,
        }
    }

    /// The allowance a child runs under when no authority is installed: the
    /// former 16-call / 180-second constants, still enforced by the loop.
    pub const fn default_allowance() -> Self {
        Self::new(CHILD_DEFAULT_MODEL_CALLS, CHILD_DEFAULT_WALL_CLOCK)
    }

    /// Whether this allowance is inside the pre-registered ceilings. A zero or
    /// over-ceiling allowance is a refusal, not a clamped one: a caller that
    /// asks for an unbounded child is named, not quietly corrected.
    pub fn within_ceilings(&self) -> Result<(), String> {
        if self.max_model_calls == 0 {
            return Err(
                "child allowance refused: 0 model calls would let no child run; the floor is 1"
                    .to_string(),
            );
        }
        if self.max_model_calls > CHILD_MODEL_CALL_CEILING {
            return Err(format!(
                "child allowance refused: {} model calls exceeds the pre-registered \
                 ceiling {CHILD_MODEL_CALL_CEILING}",
                self.max_model_calls
            ));
        }
        if self.wall_clock > CHILD_WALL_CLOCK_CEILING {
            return Err(format!(
                "child allowance refused: wall clock {} ms exceeds the pre-registered \
                 ceiling {} ms",
                self.wall_clock.as_millis(),
                CHILD_WALL_CLOCK_CEILING.as_millis()
            ));
        }
        Ok(())
    }

    /// The loop limits this allowance is enforced as.
    fn loop_limits(&self) -> LoopLimits {
        LoopLimits {
            max_model_calls: self.max_model_calls,
            max_retries: CHILD_MAX_RETRIES,
            wall_clock_deadline: Some(Instant::now() + self.wall_clock),
        }
    }
}

/// The process-owned child allowance authority. `None` (the default) means no
/// caller installed one here, so every child runs under
/// [`ChildBudget::default_allowance`].
static CHILD_BUDGET: RwLock<Option<ChildBudget>> = RwLock::new(None);

/// Install (or clear, with `None`) the process-owned child allowance authority.
///
/// A caller that owns the deployment (the CLI, the daemon, the fleet, a test)
/// installs the allowance every later child loop in this process runs under.
/// An allowance outside the pre-registered ceilings is refused and the previous
/// authority is left in place, so a bad install cannot widen or empty the
/// seam's bounds.
pub fn set_child_budget_authority(budget: Option<ChildBudget>) -> Result<(), String> {
    if let Some(budget) = budget {
        budget.within_ceilings()?;
    }
    match CHILD_BUDGET.write() {
        Ok(mut slot) => {
            *slot = budget;
            Ok(())
        }
        Err(poisoned) => {
            *poisoned.into_inner() = budget;
            Ok(())
        }
    }
}

/// The allowance one child loop runs under: the installed authority, else the
/// fail-closed default. A poisoned lock still holds the last installed
/// authority: a spawn must not fail because an unrelated thread panicked on
/// the slot.
fn child_budget() -> ChildBudget {
    match CHILD_BUDGET.read() {
        Ok(slot) => slot.unwrap_or_else(ChildBudget::default_allowance),
        Err(poisoned) => poisoned
            .into_inner()
            .unwrap_or_else(ChildBudget::default_allowance),
    }
}

/// Validated `spawn` arguments.
#[derive(Debug)]
pub struct SpawnRequest {
    pub task: String,
    /// Milliseconds this dispatch may spend joining its child. `0` — the
    /// default — returns as soon as the child thread has started.
    pub wait_ms: u64,
}

impl SpawnRequest {
    pub fn parse(args: &Value) -> Result<Self, String> {
        let task = args
            .get("task")
            .and_then(Value::as_str)
            .ok_or_else(|| {
                "invalid arguments for spawn: missing string field \"task\"".to_string()
            })?
            .trim()
            .to_string();
        if task.is_empty() {
            return Err("invalid arguments for spawn: \"task\" is empty".into());
        }
        let wait_ms = match args.get("wait_ms") {
            None | Some(Value::Null) => 0,
            Some(value) => value.as_u64().ok_or_else(|| {
                format!("invalid arguments for spawn: \"wait_ms\" must be a non-negative integer of milliseconds, got {value}")
            })?,
        };
        if wait_ms > MAX_SPAWN_JOIN_MS {
            return Err(format!(
                "invalid arguments for spawn: wait_ms={wait_ms} exceeds the pre-registered \
                 join ceiling {MAX_SPAWN_JOIN_MS} ms"
            ));
        }
        Ok(Self { task, wait_ms })
    }
}

/// A recorded child spawn that has no runner: its id, its log, and the typed
/// reason the loop did not run. The terminal record a running child produces
/// lives on its [`Launch`] instead, so a caller never has to infer a silent
/// skip from an absent field.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Receipt {
    pub child_id: String,
    pub path: PathBuf,
    /// Why the loop did not run. Never empty: a durable record names its reason.
    pub not_run: String,
}

/// The harvested terminal record of one child loop.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChildRun {
    pub outcome: SessionOutcome,
    pub turns: u64,
    /// Model calls the child actually issued, counted from its own log's
    /// `request` rows (one per call, retries included).
    pub model_calls: usize,
    pub final_message: String,
}

/// What a child loop dials: the provider plus the credential provenance line
/// the child log records (`provider=X source=Y`), when the builder resolved one.
pub struct ChildProvider {
    pub provider: Box<dyn ChatProvider>,
    pub provenance: Option<(String, String)>,
}

/// Builds the provider one child run dials, for a resolved child `model` in
/// `work_dir`. The caller owns the credential and the adapter, exactly as it
/// owns the parent session's provider. It is called on the child's own thread,
/// so the `Box<dyn ChatProvider>` it returns never crosses a thread boundary.
pub type ChildProviderFactory =
    Box<dyn Fn(&ModelRef, &Path) -> Result<ChildProvider, String> + Send + Sync>;

/// The process-owned child provider factory, shared so every `spawn` in the
/// process drives a child through the same closure. `None` (the default) means
/// no caller installed a child runner here.
static CHILD_PROVIDER: RwLock<Option<Arc<ChildProviderFactory>>> = RwLock::new(None);

/// Install (or clear, with `None`) the process-owned child provider factory.
///
/// A caller that owns a provider (the CLI, the daemon, a test) installs a
/// factory here once; every later `spawn` in the process drives its child loop
/// through it. Passing `None` restores the record-only behaviour.
pub fn set_child_provider_factory(factory: Option<ChildProviderFactory>) {
    let shared = factory.map(Arc::new);
    match CHILD_PROVIDER.write() {
        Ok(mut slot) => *slot = shared,
        Err(poisoned) => *poisoned.into_inner() = shared,
    }
}

/// The loop drives a provider it borrows mutably and a factory returns a box,
/// so the box forwards the trait's methods.
///
/// IL5/B: `stream_turn_with_progress` is forwarded too. A box that carried only
/// `stream_turn` would take the trait's DEFAULT progress path — report nothing,
/// call `stream_turn` — so every child loop driven through this box would be
/// silent exactly where a surface is watching, and the wrapper would swallow the
/// deltas the inner adapter already had.
impl ChatProvider for Box<dyn ChatProvider> {
    fn stream_turn(
        &mut self,
        req: &TurnRequest,
    ) -> Result<TurnResponse, providers::retry::ProviderError> {
        (**self).stream_turn(req)
    }

    fn stream_turn_with_progress(
        &mut self,
        req: &TurnRequest,
        scope: &providers::ProgressScope,
        sink: &mut dyn providers::ProgressSink,
    ) -> Result<TurnResponse, providers::retry::ProviderError> {
        (**self).stream_turn_with_progress(req, scope, sink)
    }
}

thread_local! {
    /// The depth of the loop this thread is inside. A child loop runs on its own
    /// thread, so this is that thread's exact nesting count: a parent is at 0,
    /// each child at 1, and a child that calls `spawn` again sees its own depth.
    static DEPTH: Cell<u32> = const { Cell::new(0) };
}

/// The depth one child loop runs at, or a typed refusal. Checked before any
/// filesystem work, so a refused spawn creates nothing. A parent's depth is not
/// raised for an in-flight child: siblings are admitted by
/// [`MAX_CONCURRENT_CHILDREN`] instead, which is what makes concurrent native
/// workers reachable from one session.
fn child_depth() -> Result<u32, String> {
    DEPTH.with(|depth| {
        if depth.get() >= CHILD_DEPTH_CAP {
            return Err(format!(
                "spawn refused: child depth cap {CHILD_DEPTH_CAP} reached — \
                 a child must not dispatch children"
            ));
        }
        Ok(depth.get() + 1)
    })
}

/// The child loops currently running in this process, by child id. A child holds
/// one entry from the dispatch that launched it until its loop settles, so the
/// live set is both the concurrent cap's count and the record-ownership claim:
/// a task's content-addressed record has exactly one writer.
static LIVE_CHILDREN: RwLock<Vec<String>> = RwLock::new(Vec::new());

/// The admitted child, released on drop (including on a panic or an early
/// return), so a settled child never leaks capacity or a record claim.
struct ChildAdmission {
    child_id: String,
}

impl Drop for ChildAdmission {
    fn drop(&mut self) {
        let mut live = match LIVE_CHILDREN.write() {
            Ok(live) => live,
            Err(poisoned) => poisoned.into_inner(),
        };
        live.retain(|id| id != &self.child_id);
    }
}

/// Admit one child loop: the compiled-in concurrent cap, and one writer per
/// content-addressed record. Both refusals name the live count and, for the
/// duplicate, the id, so a caller over-subscribing or double-spawning sees the
/// figure rather than a silent corruption of one child log.
fn admit_child(child_id: &str) -> Result<ChildAdmission, String> {
    let mut live = match LIVE_CHILDREN.write() {
        Ok(live) => live,
        Err(poisoned) => poisoned.into_inner(),
    };
    if live.iter().any(|id| id == child_id) {
        return Err(format!(
            "spawn refused: child {child_id} is already running for this task text — \
             one content-addressed record has one writer"
        ));
    }
    if live.len() as u32 >= MAX_CONCURRENT_CHILDREN {
        return Err(format!(
            "spawn refused: {} child loops already running, the compiled-in \
             concurrent cap is {MAX_CONCURRENT_CHILDREN}",
            live.len()
        ));
    }
    live.push(child_id.to_string());
    Ok(ChildAdmission {
        child_id: child_id.to_string(),
    })
}

/// The child loops currently running in this process: the count
/// [`admit_child`] derives [`MAX_CONCURRENT_CHILDREN`] from, read directly
/// rather than inferred from a refusal. A caller that waits for the cap to read
/// free polls this instead of retrying a refused spawn; a child thread drops its
/// admission only after its record is durable, which is one instruction window
/// after its slot publishes the terminal state, so the count can be non-zero a
/// moment after a join returned.
pub fn pending_children() -> usize {
    match LIVE_CHILDREN.read() {
        Ok(live) => live.len(),
        Err(poisoned) => poisoned.into_inner().len(),
    }
}

/// A child's completion slot: `Running` until its thread settles it, then the
/// terminal record or the typed reason there is none. The condvar is what the
/// bounded join waits on; it is woken once, by the settling child.
#[derive(Debug)]
enum ChildState {
    Running,
    Finished(Result<ChildRun, String>),
}

#[derive(Debug)]
struct ChildSlot {
    state: Mutex<ChildState>,
    settled: Condvar,
}

impl ChildSlot {
    fn new() -> Arc<Self> {
        Arc::new(Self {
            state: Mutex::new(ChildState::Running),
            settled: Condvar::new(),
        })
    }

    fn state(&self) -> MutexGuard<'_, ChildState> {
        self.state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

/// A launched child: its id, its log, the allowance its loop is enforced as, and
/// the handle a caller joins. Handed back before the child finishes.
#[derive(Clone, Debug)]
pub struct Launch {
    pub child_id: String,
    pub path: PathBuf,
    pub budget: ChildBudget,
    slot: Arc<ChildSlot>,
}

/// What a join observed. Every arm returns when the deadline expires or the
/// child settles; none of them extends the child's allowance or drives it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Joined {
    /// The child has not settled yet: no result exists and none is claimed.
    Running,
    Finished(Result<ChildRun, String>),
}

impl Launch {
    /// Whether the child's loop is still running. A finished child is `false`
    /// whether it completed or not.
    pub fn is_running(&self) -> bool {
        matches!(*self.slot.state(), ChildState::Running)
    }

    /// Join the child until `deadline`, then report what the log says. A child
    /// that settles first wakes the wait; a child that does not is reported as
    /// [`Joined::Running`] rather than waited on further.
    pub fn join_until(&self, deadline: Instant) -> Joined {
        let mut state = self.slot.state();
        loop {
            match &*state {
                ChildState::Finished(outcome) => {
                    return Joined::Finished(outcome.clone());
                }
                ChildState::Running => {}
            }
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                return Joined::Running;
            }
            let (next, _timed_out) = self
                .slot
                .settled
                .wait_timeout(state, remaining)
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            state = next;
        }
    }
}

/// What one `spawn` produced: a child loop running on its own thread, or a
/// durable record with no runner.
#[derive(Clone, Debug)]
pub enum Launched {
    /// The child loop is (or was) running on its own worker thread.
    Started(Launch),
    /// No child provider factory is installed: the child is a durable session
    /// record and no loop ran.
    Unrun(Receipt),
}

/// The settling guard for one child thread. Dropping it — on a panic, or on any
/// early return — settles an unsettled slot with a named reason, so a child that
/// died can never read as one still running.
struct ChildSettling {
    slot: Arc<ChildSlot>,
}

impl ChildSettling {
    fn settle(self, outcome: Result<ChildRun, String>) {
        self.publish(outcome);
    }

    fn publish(&self, outcome: Result<ChildRun, String>) {
        let mut state = self.slot.state();
        if matches!(*state, ChildState::Running) {
            *state = ChildState::Finished(outcome);
        }
        drop(state);
        self.slot.settled.notify_all();
    }
}

impl Drop for ChildSettling {
    fn drop(&mut self) {
        let unsettled = matches!(*self.slot.state(), ChildState::Running);
        if unsettled {
            self.publish(Err(
                "child loop aborted before a terminal record (the child thread ended early)".into(),
            ));
        } else {
            self.slot.settled.notify_all();
        }
    }
}

pub(crate) fn run(
    req: &SpawnRequest,
    work_dir: &Path,
    named: crate::approvals::NamedMode,
    deployment: Option<&crate::host::CurrentDeployment>,
    authority: Option<&crate::host::DeploymentAuthority>,
) -> ActionResult {
    match launch(req, work_dir, named, deployment, authority) {
        Err(reason) => ActionResult {
            ok: false,
            data: String::new(),
            error: Some(reason),
        },
        Ok(Launched::Unrun(receipt)) => ActionResult {
            ok: true,
            data: record_receipt(&receipt, req),
            error: None,
        },
        Ok(Launched::Started(launched)) => {
            if req.wait_ms == 0 {
                return ActionResult {
                    ok: true,
                    data: running_receipt(&launched, req, false),
                    error: None,
                };
            }
            let deadline = Instant::now() + Duration::from_millis(req.wait_ms);
            match launched.join_until(deadline) {
                Joined::Finished(Ok(run)) => ActionResult {
                    ok: true,
                    data: harvest_receipt(&launched, req, &run),
                    error: None,
                },
                Joined::Finished(Err(reason)) => ActionResult {
                    ok: false,
                    data: String::new(),
                    error: Some(reason),
                },
                Joined::Running => ActionResult {
                    ok: true,
                    data: running_receipt(&launched, req, true),
                    error: None,
                },
            }
        }
    }
}

/// Start one child: its durable record, and — when a caller installed a runner
/// its loop on a worker thread of its own. The returned [`Launched`] carries
/// the child's terminal record slot, not the record itself, so this call does
/// not wait for the child.
pub fn launch(
    req: &SpawnRequest,
    work_dir: &Path,
    named: crate::approvals::NamedMode,
    deployment: Option<&crate::host::CurrentDeployment>,
    authority: Option<&crate::host::DeploymentAuthority>,
) -> Result<Launched, String> {
    // Depth and concurrency BEFORE any filesystem work: a refused spawn creates
    // nothing and holds no slot.
    let depth = child_depth()?;
    // The child's own model, resolved before the record exists, so an
    // unusable runtime is settled before any child state is created.
    let model = child_model(work_dir)?;
    let child_id = child_session_id(&req.task);
    if installed_factory().is_none() {
        // No runner: a durable child record, written here and now, with no
        // thread and no loop.
        let (log_path, _host) = open_record(
            work_dir, &model, None, named, &child_id, deployment, authority,
        )?;
        return Ok(Launched::Unrun(Receipt {
            child_id,
            path: log_path,
            not_run: NO_RUNNER.to_string(),
        }));
    }
    let admission = admit_child(&child_id)?;
    let dir = child_dir(work_dir, &child_id);
    // The directory is durable before the dispatch returns, so the receipt's log
    // path names a place that exists even if the thread is slow to start.
    std::fs::create_dir_all(&dir)
        .map_err(|e| format!("spawn failed: could not create {}: {e}", dir.display()))?;
    let log_path = dir.join("events.jsonl");
    let budget = child_budget();
    let slot = ChildSlot::new();
    start_child_thread(ChildThread {
        task: req.task.clone(),
        work_dir: work_dir.to_path_buf(),
        model,
        named,
        child_id: child_id.clone(),
        log_path: log_path.clone(),
        depth,
        budget,
        slot: Arc::clone(&slot),
        admission,
        deployment: deployment.cloned(),
        authority: authority.cloned(),
    })?;
    Ok(Launched::Started(Launch {
        child_id,
        path: log_path,
        budget,
        slot,
    }))
}

/// Everything one child thread owns. Every field is owned and `Send`, so the
/// thread boundary carries no borrow and the child's own `SessionHost` and
/// provider — neither of which is `Send` — are built inside the thread.
struct ChildThread {
    task: String,
    work_dir: PathBuf,
    model: ModelRef,
    named: crate::approvals::NamedMode,
    child_id: String,
    log_path: PathBuf,
    depth: u32,
    budget: ChildBudget,
    slot: Arc<ChildSlot>,
    admission: ChildAdmission,
    /// INTENT-W43/W44: the parent's deployment pair, owned so it crosses the
    /// thread boundary; the child installs exactly this pair, or none.
    deployment: Option<crate::host::CurrentDeployment>,
    authority: Option<crate::host::DeploymentAuthority>,
}

/// Start the child's worker thread. A thread the host refuses to create is a
/// typed failure on the parent, and the slot and the concurrency admission are
/// released with the closure, so a refused start leaks no capacity.
fn start_child_thread(child: ChildThread) -> Result<(), String> {
    let name = format!("intent-child-{}", child.child_id);
    thread::Builder::new()
        .name(name)
        .spawn(move || {
            DEPTH.with(|depth| depth.set(child.depth));
            let settling = ChildSettling {
                slot: Arc::clone(&child.slot),
            };
            let outcome = drive_child(&child);
            settling.settle(outcome);
            // The concurrency slot is released last, after the record is durable.
            drop(child.admission);
        })
        .map(|_| ())
        .map_err(|e| format!("spawn failed: could not start the child loop thread: {e}"))
}

/// Drive one child loop on the child's own thread: open its session record,
/// build its provider through the installed factory, run the loop under the
/// authorised allowance, and harvest its terminal record from its own log.
///
/// A child that ran and did not complete is a typed failure here, so the parent
/// (and the parent's model, through the tool-result wire) sees the failure
/// instead of an empty answer.
fn drive_child(child: &ChildThread) -> Result<ChildRun, String> {
    let factory = installed_factory().ok_or_else(|| NO_RUNNER.to_string())?;
    let built = factory(&child.model, &child.work_dir)?;
    let provenance = built.provenance.clone();
    let ChildProvider { mut provider, .. } = built;
    let (_log_path, mut host) = open_record(
        &child.work_dir,
        &child.model,
        provenance,
        child.named,
        &child.child_id,
        child.deployment.as_ref(),
        child.authority.as_ref(),
    )?;
    let config = RunConfig {
        model: child.model.clone(),
        system_prompt: Some(CHILD_SYSTEM_PROMPT.to_string()),
    };
    let result = crate::model_loop::run_session(
        &mut host,
        &mut provider,
        TurnInput::User {
            text: child.task.clone(),
        },
        &config,
        &child.budget.loop_limits(),
    )
    .map_err(|e| format!("child loop: {e}"))?;
    let run = ChildRun {
        outcome: result.outcome,
        turns: result.turns,
        model_calls: model_calls(&host),
        final_message: result.final_message,
    };
    if run.outcome != SessionOutcome::Complete {
        return Err(format!(
            "child {} did not complete: outcome={:?} turns={} model_calls={} \
             (child log {})",
            child.child_id,
            run.outcome,
            run.turns,
            run.model_calls,
            child.log_path.display()
        ));
    }
    Ok(run)
}

/// The child's own model: `INTENT_SUBAGENT_MODEL` when the operator set one,
/// else the effective config's `policy` role for this work dir, resolved
/// through the same loader the CLI uses. A per-agent role registry is a
/// separate task; until it lands, the child's model is the session's own.
fn child_model(work_dir: &Path) -> Result<ModelRef, String> {
    if let Some(raw) = std::env::var_os("INTENT_SUBAGENT_MODEL") {
        let raw = raw.to_string_lossy().trim().to_string();
        if !raw.is_empty() {
            return ModelRef::parse(&raw)
                .map_err(|e| format!("child model: INTENT_SUBAGENT_MODEL={raw:?}: {e}"));
        }
    }
    let home = std::env::var_os("HOME").map_or_else(|| PathBuf::from("."), PathBuf::from);
    let effective = telos_core::settings::load_layers(&telos_core::settings::LoadOptions {
        workdir: work_dir.to_path_buf(),
        home,
        sets: Vec::new(),
    })
    .map_err(|e| format!("child model: {e}"))?;
    let role = telos_core::settings::resolve_role(&effective, telos_core::settings::POLICY_ROLE)
        .map_err(|e| format!("child model: {e}"))?;
    ModelRef::parse(&role).map_err(|e| format!("child model: role {role:?}: {e}"))
}

/// The installed child provider factory, shared with every later `spawn` in
/// this process. A poisoned lock still holds the last installed factory: a
/// spawn must not fail because an unrelated thread panicked on the slot.
fn installed_factory() -> Option<Arc<ChildProviderFactory>> {
    match CHILD_PROVIDER.read() {
        Ok(slot) => slot.clone(),
        Err(poisoned) => poisoned.into_inner().clone(),
    }
}

/// Model calls the child actually issued: one `request` row per call in the
/// child's own log, so the count is the record's, not a running total.
fn model_calls(host: &SessionHost) -> usize {
    host.events()
        .iter()
        .filter(|e| matches!(e.kind, EventKind::Request(_)))
        .count()
}

/// The child's own session id: the id `spawn` opens the child's session record
/// under (`session_started.session_id`, the child's own log). It is
/// content-addressed, so a spawn is deterministic and a second spawn of the
/// same text names the same child.
///
/// This is the ONE naming rule for a child session. The dispatcher reads it
/// rather than re-deriving the hash, so the id a `stream_dispatch` event names
/// is the id the seam created — never the dispatching session's, which is a
/// different session (`orchestrate::engine::task_start` records it as
/// `stream_dispatch.child_session`).
pub fn child_session_id(task: &str) -> String {
    format!("sub-{}", &content_hash(task.as_bytes())[..12])
}

/// The child's own directory under the work dir.
fn child_dir(work_dir: &Path, child_id: &str) -> PathBuf {
    work_dir.join(".intent").join("children").join(child_id)
}

/// Create the child session record: the child id, its directory, and its own
/// `session_started` (plus `provenance_logged` when a credential was resolved)
/// through the same host the parent drives. Idempotent for the same child id:
/// the log is re-opened, so a re-spawn re-runs the task from a fresh record.
/// `named` is the PARENT's resolved mode, handed down by [`ToolCtx`] and
/// resolved again inside [`SessionHost::open`]. A child session therefore runs
/// under exactly the authority its parent resolved to — never a wider one, and
/// never a mode of its own: the spawn path holds no standing grant, and the
/// child's mode is read from the parent, never from a record.
fn open_record(
    work_dir: &Path,
    model: &ModelRef,
    provenance: Option<(String, String)>,
    named: crate::approvals::NamedMode,
    child_id: &str,
    deployment: Option<&crate::host::CurrentDeployment>,
    authority: Option<&crate::host::DeploymentAuthority>,
) -> Result<(PathBuf, SessionHost), String> {
    let dir = child_dir(work_dir, child_id);
    std::fs::create_dir_all(&dir)
        .map_err(|e| format!("spawn failed: could not create {}: {e}", dir.display()))?;
    let log_path = dir.join("events.jsonl");
    let mut host = SessionHost::open(
        &log_path,
        work_dir,
        &format!("{}/{}", model.provider, model.model),
        named,
        Toolset::Coding,
        child_id,
        provenance,
    )
    .map_err(|e| format!("spawn failed: child session: {e:#}"))?;
    // INTENT-W43: install the parent's deployment pair, both together — a
    // parent with neither leaves the child fail-closed, which is what the W44
    // seam refuses. `set_deployment` cannot take a half pair.
    if let (Some(deployment), Some(authority)) = (deployment, authority) {
        host.set_deployment(deployment.clone(), authority.clone());
    }
    Ok((log_path, host))
}

/// The parent's receipt for one spawn with no runner: the id and the typed
/// reason the loop did not run. The line never leaves the reader guessing
/// whether a result exists.
fn record_receipt(receipt: &Receipt, req: &SpawnRequest) -> String {
    format!(
        "{} — child session created; the child loop did NOT run: {}. \
         The child is a durable session record awaiting a runner; child log {}",
        spawn_head(&receipt.child_id, req),
        receipt.not_run,
        receipt.path.display()
    )
}

/// The parent's receipt for a child whose loop is still running: the id, the
/// allowance its loop is enforced as, and the child's log as the durable
/// return. No result is claimed. `waited` says the dispatch spent its bounded
/// join and the child had still not settled.
fn running_receipt(launched: &Launch, req: &SpawnRequest, waited: bool) -> String {
    let head = spawn_head(&launched.child_id, req);
    let waited_line = if waited {
        "the bounded join expired with the child still running"
    } else {
        "no bounded join was requested"
    };
    format!(
        "{head} — child loop started on its own thread: allowance model_calls<={} \
         wall_clock<={} ms; NOT finished ({waited_line}), so no result is harvested; \
         the child's terminal record is its log {log}. A caller holding this launch \
         may join it; a dispatch may request wait_ms<={MAX_SPAWN_JOIN_MS} to collect \
         the child's answer here.",
        launched.budget.max_model_calls,
        launched.budget.wall_clock.as_millis(),
        log = launched.path.display(),
    )
}

/// The parent's receipt for a child that ran to completion: the id, then the
/// harvest.
fn harvest_receipt(launched: &Launch, req: &SpawnRequest, run: &ChildRun) -> String {
    let head = spawn_head(&launched.child_id, req);
    let log = launched.path.display();
    format!(
        "{head} — child loop ran: turns={} model_calls={} outcome=complete; child log {log}\n\
         child result:\n{}",
        run.turns,
        run.model_calls,
        harvest(&run.final_message)
    )
}

fn spawn_head(child_id: &str, req: &SpawnRequest) -> String {
    format!("spawned {child_id} (task {:?})", short(&req.task))
}

/// The harvested child text, bounded: [`HARVEST_MAX_CHARS`] on a char
/// boundary, with the overflow named so a truncated answer is never read as
/// the whole one.
fn harvest(text: &str) -> String {
    if text.len() <= HARVEST_MAX_CHARS {
        return text.to_string();
    }
    let mut end = HARVEST_MAX_CHARS;
    while end > 0 && !text.is_char_boundary(end) {
        end -= 1;
    }
    format!(
        "{}… [truncated at {HARVEST_MAX_CHARS} chars; the full text is in the child log]",
        &text[..end]
    )
}

fn short(task: &str) -> String {
    if task.len() <= 60 {
        return task.to_string();
    }
    let mut end = 60;
    while end > 0 && !task.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}…", &task[..end])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_child_id_is_content_addressed_and_the_record_opens() {
        let dir = std::env::temp_dir().join(format!("intent-subagent-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let task = "summarize the file".to_string();
        let id = child_session_id(&task);
        let model = ModelRef::parse("mock/recorded").unwrap();
        let named = crate::approvals::NamedMode::default();
        let (a_path, _a) =
            open_record(&dir, &model, None, named, &id, None, None).expect("open child record");
        let (b_path, _b) =
            open_record(&dir, &model, None, named, &id, None, None).expect("re-open child record");
        assert_eq!(
            a_path, b_path,
            "the child record path is the content-addressed one"
        );
        assert!(a_path.is_file(), "{}", a_path.display());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn task_is_required_and_non_empty() {
        assert!(SpawnRequest::parse(&serde_json::json!({})).is_err());
        assert!(SpawnRequest::parse(&serde_json::json!({"task": "  "})).is_err());
    }

    #[test]
    fn a_dispatch_without_wait_ms_never_joins() {
        let req = SpawnRequest::parse(&serde_json::json!({"task": "t"})).expect("task only");
        assert_eq!(
            req.wait_ms, 0,
            "no wait argument is the non-blocking default"
        );
    }

    #[test]
    fn the_join_ceiling_refuses_a_longer_wait() {
        let refusal = SpawnRequest::parse(&serde_json::json!({
            "task": "t",
            "wait_ms": MAX_SPAWN_JOIN_MS + 1
        }))
        .expect_err("a wait above the pre-registered ceiling is refused");
        assert!(refusal.contains("pre-registered join ceiling"), "{refusal}");
        assert!(SpawnRequest::parse(&serde_json::json!({
            "task": "t",
            "wait_ms": MAX_SPAWN_JOIN_MS
        }))
        .is_ok());
        assert!(
            SpawnRequest::parse(&serde_json::json!({"task": "t", "wait_ms": -1})).is_err(),
            "a negative wait is a typed refusal, not a zero"
        );
    }

    #[test]
    fn an_installed_allowance_is_bounded_by_the_pre_registered_ceilings() {
        // The ordering of the pre-registered figures is itself an invariant: a
        // default above its own ceiling, or a join ceiling above the default
        // allowance, would make the default unreachable or unbounded.
        const {
            assert!(CHILD_DEFAULT_MODEL_CALLS < CHILD_MODEL_CALL_CEILING);
            assert!(CHILD_DEFAULT_WALL_CLOCK.as_secs() < CHILD_WALL_CLOCK_CEILING.as_secs());
        }
        assert!(
            MAX_SPAWN_JOIN_MS < CHILD_DEFAULT_WALL_CLOCK.as_millis() as u64,
            "a bounded join can never outlive the default child allowance"
        );
        assert!(ChildBudget::default_allowance().within_ceilings().is_ok());
        assert!(
            ChildBudget::new(0, CHILD_DEFAULT_WALL_CLOCK)
                .within_ceilings()
                .unwrap_err()
                .contains("model calls"),
            "an allowance of no model calls is refused"
        );
        assert!(
            ChildBudget::new(CHILD_MODEL_CALL_CEILING + 1, CHILD_DEFAULT_WALL_CLOCK)
                .within_ceilings()
                .unwrap_err()
                .contains("model calls")
        );
        assert!(ChildBudget::new(
            CHILD_DEFAULT_MODEL_CALLS,
            CHILD_WALL_CLOCK_CEILING + Duration::from_secs(1)
        )
        .within_ceilings()
        .unwrap_err()
        .contains("wall clock"));
    }

    #[test]
    fn the_depth_cap_refuses_a_child_that_spawns() {
        assert_eq!(CHILD_DEPTH_CAP, MAX_DEPTH);
        // A parent is at depth 0, so its first child is admitted at depth 1.
        DEPTH.with(|depth| depth.set(0));
        assert_eq!(child_depth().expect("the parent's first child"), 1);
        // A child thread carries its own depth, and its own `spawn` is refused.
        DEPTH.with(|depth| depth.set(CHILD_DEPTH_CAP));
        let refusal = child_depth().expect_err("a child must not spawn a child");
        assert!(refusal.contains("depth cap"), "{refusal}");
        DEPTH.with(|depth| depth.set(0));
        assert_eq!(child_depth().expect("the parent's depth is restored"), 1);
    }

    #[test]
    fn a_long_child_answer_is_harvested_bounded_and_named() {
        let long = "x".repeat(HARVEST_MAX_CHARS + 500);
        let text = harvest(&long);
        assert!(text.contains("truncated"), "{text}");
        assert!(text.len() < long.len());
        assert_eq!(harvest("short"), "short");
    }

    /// IL5/B: the box a child-provider factory returns FORWARDS live progress.
    ///
    /// The loop drives a child through `Box<dyn ChatProvider>`, and a box that
    /// carried only `stream_turn` takes
    /// [`ChatProvider::stream_turn_with_progress`]'s default — report nothing — so
    /// every child loop would be silent exactly where a surface is watching, and
    /// the wrapper would swallow the deltas the inner adapter already had.
    ///
    /// Falsifier: delete the box's `stream_turn_with_progress` arm and the sink's
    /// event list reds: the default calls `stream_turn`, which reports nothing.
    #[test]
    fn the_child_provider_box_forwards_live_progress() {
        use crate::providers::retry::ProviderError;
        use crate::providers::{ProgressBody, ProgressSink, ProviderProgress};

        /// The adapter the factory would have returned: reports one delta.
        struct Adapter;

        impl ChatProvider for Adapter {
            fn stream_turn(
                &mut self,
                _req: &TurnRequest,
            ) -> Result<TurnResponse, providers::retry::ProviderError> {
                unreachable!("the box must forward stream_turn_with_progress")
            }

            fn stream_turn_with_progress(
                &mut self,
                _req: &TurnRequest,
                scope: &providers::ProgressScope,
                sink: &mut dyn ProgressSink,
            ) -> Result<TurnResponse, ProviderError> {
                sink.on_progress(ProviderProgress::new(
                    scope,
                    ProgressBody::TextDelta {
                        text: "child answer".into(),
                    },
                ));
                Ok(TurnResponse {
                    content: "child answer".into(),
                    finish: "stop".into(),
                    ..TurnResponse::default()
                })
            }
        }

        let mut boxed: Box<dyn ChatProvider> = Box::new(Adapter);
        let mut observed = crate::host::progress::ProgressLog::default();
        let scope = providers::ProgressScope::new(0, 1, "t0c1a1");
        let req = TurnRequest {
            model: ModelRef::parse("mock/recorded").expect("model"),
            messages: Vec::new(),
            tools: Vec::new(),
            bound: crate::model_loop::LOOP_REQUEST_BOUND,
        };
        let response = boxed
            .stream_turn_with_progress(&req, &scope, &mut observed)
            .expect("the box forwards");
        assert_eq!(response.content, "child answer");
        assert_eq!(
            observed.text_of((0, 1, "t0c1a1")),
            "child answer",
            "a child loop's deltas MUST reach the route its surface drains"
        );
    }
}
