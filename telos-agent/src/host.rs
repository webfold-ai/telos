//! The host: the [`SessionHost`] the one loop drives. It owns the approval
//! mode, the toolset, the event log and the path jail; nothing here is TUI- or
//! model-specific, so a chat surface can reuse it verbatim.
//!
//! There is exactly ONE execution stack: the model loop and the scripted
//! harness both reach tools through [`crate::seam::dispatch`], which calls
//! [`crate::types::Host::execute`] → [`SessionHost::execute_call`]. `ToolRunner`
//! appears only inside the private [`run_tool_once`] funnel below.
//!
//! The session also owns the operator channel: the verdicts a surface submits
//! for asked calls, and the grant windows those verdicts put in force. The
//! channel is an `Arc<Mutex<..>>` behind [`SessionHost::operator`], so the
//! seam borrows the host while an approver borrows the channel — the surface
//! answers between dispatches, never inside one.
//!
//! ## Child modules
//!
//! One concern is split out, and it re-exports its public items here, so every
//! path above is unchanged by the split:
//!
//! - `operator_channel` — [`OperatorVerdict`], [`OperatorApprover`] and the
//!   session accessors over the channel ([`SessionHost::operator`],
//!   [`SessionHost::submit_verdict`], [`SessionHost::submit_verdict_for_call`],
//!   [`SessionHost::grants`], [`SessionHost::pending_verdicts`],
//!   [`SessionHost::pending_request`], [`SessionHost::decisions`]), with the
//!   tests that cover them.
//! - `operator_decision` (IL4/A1) — the two decision records a surface reads:
//!   a [`PendingRequest`] (a question awaiting a human, carrying its request id,
//!   command, working directory, rule and offered scope) and a
//!   [`SettledDecision`] (an answered call's outcome and its exact `call_id`),
//!   with [`GrantAvailability`] saying whether a grant option exists at all.
//!   Two types in two homes, so a suspended approval is never read as a
//!   completed denial.
//! - `authority` (INTENT-W44) — the current deployment and its authority
//!   ([`CurrentDeployment`], [`DeploymentAuthority`], [`AuthoritySource`],
//!   [`AuthorityRefusal`], [`first_refused_axis`], [`stub_deployment`]) and
//!   [`SessionHost::set_deployment`], which installs the pair.
//! - `progress` (IL5/A3) — the PUBLISH POINT for transient provider progress:
//!   [`ProgressRoute`], [`ProgressQueue`], the bounded [`CoalescingSink`], the
//!   [`ProgressLog`] capture, and [`SessionHost::open_progress_route`]. Nothing
//!   it carries is durable: the settled record stays the only accepted answer.
//! - `roots`  — [`RootPolicy`], naming what the single `work_dir` field
//!   did at once: the current directory, the attached roots, the [`Scope`].
//!
//! The boundary is the tool funnel: `run_tool_once` and its one `ToolRunner::`
//! call site stay in this file, because the `single_dispatch` gate counts those
//! call sites and locates the funnel by path (`DISPATCH_FILE`).
mod authority;
mod operator_channel;
mod operator_decision;
pub mod progress;
mod roots;

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use agent_loop::action::{action_name, ActionResult, CodeAction, Permissions, ToolRunner};
use telos_core::clock::{ClockSource, OsClock};

use crate::tools::{self, Plan, ToolCtx};
use crate::types::ToolCall;

use operator_channel::OperatorState;
pub use operator_channel::{OperatorApprover, OperatorVerdict};
pub use operator_decision::{
    DecidedBy, GrantAvailability, Outcome, PendingRequest, SettledDecision,
};

pub use progress::{CoalescingSink, ProgressLog, ProgressQueue, ProgressRoute, ProgressStats};

pub use roots::{RootPolicy, RootRefusal, Scope};

pub use authority::{
    first_refused_axis, stub_deployment, AuthorityRefusal, AuthoritySource, ContractIdentity,
    ControllerRefusal, CurrentDeployment, DeploymentAuthority, DeploymentController, IdentityError,
};

/// The ONE place `ToolRunner` is invoked in Intent, and the only place any tool
/// executes. Every executor funnels through this private function, so the
/// `single_dispatch` gate keys on this symbol and the count of `ToolRunner::`
/// call sites instead of a file path.
///
/// Pipeline order inside the funnel (`docs/ARCHITECTURE.md` §1.3): the seam has
/// already done *validate(name)*, *authority* (INTENT-W44) and *policy*; here we
/// do *validate(args)* → *path jail* → *execute*; *record* happens in
/// `seam::dispatch`.
fn run_tool_once(
    call: &ToolCall,
    ctx: &ToolCtx,
) -> (ActionResult, Option<crate::types::EventKind>) {
    let plan = match tools::plan(call, ctx.mcp) {
        Ok(plan) => plan,
        Err(reason) => return (tools::denied(reason), None),
    };
    if let Err(reason) = tools::path_jail::check_plan(&plan, ctx.work_dir) {
        return (tools::denied(reason), None);
    }
    match plan {
        Plan::Action(action) => {
            // Sandbox transform BEFORE the executor sees the action (shell
            // spawn only); an unavailable policy is a typed refusal, never an
            // unsandboxed run.
            let action = match tools::sandbox::prepare(&action, ctx.sandbox, ctx.work_dir) {
                Ok(action) => action,
                Err(reason) => return (tools::denied(reason), None),
            };
            let action = jail_to(&action, ctx.work_dir);
            (
                ToolRunner::run_with_permissions(&action, &workspace_permissions(ctx.work_dir)),
                None,
            )
        }
        native => tools::execute_native(native, ctx),
    }
}

/// The permissions the work dir imposes: commands are the shell tool's concern
/// (TRUST #5), file paths are contained by the path jail before execution.
fn workspace_permissions(work_dir: &Path) -> Permissions {
    Permissions {
        allowed_commands: vec!["*".into()],
        allowed_paths: vec![work_dir.to_string_lossy().to_string()],
        allowed_domains: Vec::new(),
    }
}

/// Resolve one scripted [`CodeAction`] into the frozen tool-call shape the seam
/// dispatches — the inverse of `resolve_action` below. Full arguments are
/// carried, so the scripted suite is as strict as a model call: toolset
/// validation, approvals and argument validation all apply.
///
/// `CodeAction::Edit` has no anchor field (W01 froze it); the anchor the
/// validator now requires is synthesized here from the file's current content,
/// so the scripted path and the acceptance archive carry real content hashes
/// (W02 fix pass, finding 1).
pub fn action_to_call(action: &CodeAction, call_id: String, work_dir: &Path) -> ToolCall {
    let name = action_name(action).to_string();
    let args = match action {
        CodeAction::Read { paths } => serde_json::json!({"paths": paths}),
        CodeAction::Write { path, content } => {
            serde_json::json!({"path": path, "content": content})
        }
        CodeAction::Edit {
            path,
            old_string,
            new_string,
        } => {
            let mut args = serde_json::json!({
                "path": path, "old_string": old_string, "new_string": new_string
            });
            if let Some(anchor) = current_anchor(work_dir, path) {
                args["anchor"] = serde_json::Value::String(anchor);
            }
            args
        }
        CodeAction::Glob { pattern, root } => {
            serde_json::json!({"pattern": pattern, "root": root})
        }
        CodeAction::Grep {
            pattern,
            include,
            root,
        } => {
            serde_json::json!({"pattern": pattern, "include": include, "root": root})
        }
        CodeAction::Bash { command } => serde_json::json!({"command": command}),
        CodeAction::Think { thought } => serde_json::json!({"thought": thought}),
    };
    ToolCall {
        call_id,
        name,
        args,
    }
}

/// The whole-file content hash of `path` under `work_dir`, or `None` when the
/// path is outside the jail / unreadable (the edit then fails as un-anchored).
fn current_anchor(work_dir: &Path, path: &str) -> Option<String> {
    let resolved = crate::tools::path_jail::resolve_within(work_dir, path).ok()?;
    let bytes = std::fs::read(resolved).ok()?;
    Some(crate::tools::hash::content_hash(&bytes))
}

// ═══════════════════════════════════════════════
// SessionHost — the model-loop host boundary (W01 T2)
// ═══════════════════════════════════════════════

/// The MCP layer a session reads its server declarations from, relative to the
/// session work dir.
///
/// A file of its own, not a key inside `config.toml`: the strict settings loader
/// (`telos_core::settings::parse_strict`) refuses every key the typed
/// `Settings` tree does not carry, and `Settings` carries none, so
/// `[mcp_servers.*]` cannot be declared in `config.toml` without a schema
/// change first. `design/settings-design.md` §12 names that schema change
/// (`mcp.servers.*`) as design law and it is not made here; this file is the one
/// place a server is declared until then, and only
/// [`SessionHost::connect_mcp_configured_servers`] reads it.
pub const MCP_CONFIG_RELATIVE: &str = ".intent/mcp.toml";

/// The host the model loop drives: one session, one approval mode, one
/// toolset, one event log. All tool execution happens here (the single
/// dispatch seam calls [`SessionHost::execute`]); `ToolRunner` appears
/// nowhere else in Intent.
pub struct SessionHost {
    log: crate::eventlog::EventLog,
    mode: crate::types::ApprovalMode,
    toolset: crate::types::Toolset,
    specs: Vec<crate::types::ToolSpec>,
    cancel_requested: Arc<AtomicBool>,
    cancel_reason: Arc<Mutex<Option<crate::types::CensorReason>>>,
    /// the current directory, the attached roots and the exploration
    /// scope, as one value. One field, three concepts, named apart — the
    /// constructor seeds a single root and a total scope, so this is the same
    /// capability it was before the split.
    roots: RootPolicy,
    mcp: crate::tools::mcp::McpCatalog,
    lsp: std::cell::RefCell<Box<dyn crate::tools::lsp::LspTransport>>,
    sandbox: crate::tools::sandbox::SandboxPolicy,
    steer_queue: Arc<Mutex<Vec<String>>>,
    operator: Arc<Mutex<OperatorState>>,
    /// INTENT-W44: what this session runs under, and what admits it. Both `None`
    /// on every constructor, so a fresh or reopened session is fail-closed until a
    /// controller installs a pair.
    deployment: Option<CurrentDeployment>,
    authority: Option<DeploymentAuthority>,
    /// IL5/A3: where TRANSIENT provider progress is published. `None` on every
    /// constructor, so a session nobody asked to observe publishes nothing and
    /// the loop takes its no-progress path.
    progress: Option<ProgressRoute>,
    /// The id this session was opened with (or resumed from). A vent record
    /// carries it so the coordinator can tell one lane turn from another.
    session_id: String,
    /// The event log this session writes: a vent records it as the transcript.
    log_path: PathBuf,
    /// Where the vent sink lives. The keyed harness store by default; never
    /// inside a repository, and never the work product.
    vent_dir: PathBuf,
    /// The fleet task id this lane was dispatched under, from the launch
    /// environment. It is the key the coordinator's status pass reads, so the
    /// vent tool files under it; `None` falls back to the session id.
    task_id: Option<String>,
    /// Whether the shared task-binding floor applies to this session. A launch
    /// record marks a worker; it never counts as an Operately binding.
    worker_seat: bool,
}

/// The launch facts that make a session a worker seat. `TELOS_WORKER_SEAT=1`
/// is the explicit embedding route, the keyed launch record is the fleet route,
/// and `PI_SESSION_ID` covers a directly dispatched Pi runtime with no launch
/// record. This matches the Pi hook, which also judges every Pi session.
fn is_worker_seat(work_dir: &Path) -> bool {
    let explicit = std::env::var("TELOS_WORKER_SEAT").is_ok_and(|value| value == "1");
    let pi_session = std::env::var("PI_SESSION_ID").ok();
    let launched =
        telos_harness::launch::read(&telos_harness::KeyedLogStore::default_dir(), work_dir)
            .is_some();
    worker_seat_signals(explicit, pi_session.as_deref(), launched)
}

fn worker_seat_signals(explicit: bool, pi_session: Option<&str>, launched: bool) -> bool {
    explicit || pi_session.is_some_and(|value| !value.trim().is_empty()) || launched
}

/// W03b T2 — the cloneable handle on one session's steer queue.
///
/// The queue behind it was already shared; what was missing was a way to NAME it
/// from a thread that does not hold the [`SessionHost`]. A steer is typed on the
/// surface's thread while the host sits on a turn worker inside a running turn,
/// so the only two routes the surface had were a channel the worker reads between
/// turns — which is why a mid-turn steer waited for the turn to return — and no
/// route at all. This handle is the same shape and the same reason as
/// [`SessionHost::cancel_handle`]: the one loop polls one flag and one queue at
/// its step boundaries, and neither wait is a wait on the model.
///
/// Cloning it shares the one queue, so a push from a driver thread and the
/// loop's own [`SessionHost::poll_steer`] are the same queue by construction
/// rather than by agreement — there is no second place a steer could be put.
#[derive(Clone, Default)]
pub struct SteerHandle {
    queue: Arc<Mutex<Vec<String>>>,
}

impl SteerHandle {
    /// Queue one steer text for the next step boundary of the turn that is
    /// running. `&self`, like [`SessionHost::push_steer`] and for the same
    /// reason: a surface answers between steps, and the running loop polls this
    /// queue once at each boundary.
    pub fn push(&self, text: String) {
        if let Ok(mut q) = self.queue.lock() {
            q.push(text);
        }
    }

    /// Take the oldest queued steer, FIFO. `&self`, so the handle a driver
    /// thread holds and the host the loop drives read one queue.
    pub fn poll(&self) -> Option<String> {
        if let Ok(mut q) = self.queue.lock() {
            if !q.is_empty() {
                return Some(q.remove(0));
            }
        }
        None
    }

    /// Steers queued and not yet taken. Diagnostic: a non-zero length reads as a
    /// steer waiting for the loop's next boundary.
    pub fn pending(&self) -> usize {
        self.queue.lock().map(|q| q.len()).unwrap_or(0)
    }
}

impl SessionHost {
    /// Open a session: create the log, append `session_started` (and
    /// `provenance_logged` when the provider resolved a credential).
    pub fn open(
        log_path: &Path,
        work_dir: &Path,
        model: &str,
        named: crate::approvals::NamedMode,
        toolset: crate::types::Toolset,
        session_id: &str,
        provenance: Option<(String, String)>,
    ) -> anyhow::Result<Self> {
        Self::open_with_clock(
            log_path,
            work_dir,
            model,
            named,
            toolset,
            session_id,
            provenance,
            Box::new(OsClock::new()),
        )
    }

    /// Open a session carrying `title` on its `session_started`. `None` records
    /// no title and writes the same bytes [`Self::open`] writes. A separate
    /// constructor rather than a parameter on [`Self::open`]: that one has 6
    /// production callers and ~15 test sites, and the title is optional for all
    /// of them.
    #[allow(clippy::too_many_arguments)]
    pub fn open_titled(
        log_path: &Path,
        work_dir: &Path,
        model: &str,
        named: crate::approvals::NamedMode,
        toolset: crate::types::Toolset,
        session_id: &str,
        title: Option<String>,
        provenance: Option<(String, String)>,
    ) -> anyhow::Result<Self> {
        Self::open_titled_with_clock(
            log_path,
            work_dir,
            model,
            named,
            toolset,
            session_id,
            title,
            provenance,
            Box::new(OsClock::new()),
        )
    }

    /// Open a session with a caller-supplied clock source. The clock is
    /// installed BEFORE the first append, so `session_started` (and the run's
    /// `clock_anchor`) carry a deterministic triad in tests.
    #[allow(clippy::too_many_arguments)]
    pub fn open_with_clock(
        log_path: &Path,
        work_dir: &Path,
        model: &str,
        named: crate::approvals::NamedMode,
        toolset: crate::types::Toolset,
        session_id: &str,
        provenance: Option<(String, String)>,
        clock: Box<dyn ClockSource>,
    ) -> anyhow::Result<Self> {
        Self::open_titled_with_clock(
            log_path, work_dir, model, named, toolset, session_id, None, provenance, clock,
        )
    }

    /// [`Self::open_titled`] with a caller-supplied clock; the constructor every
    /// other one in this group delegates to.
    #[allow(clippy::too_many_arguments)]
    pub fn open_titled_with_clock(
        log_path: &Path,
        work_dir: &Path,
        model: &str,
        named: crate::approvals::NamedMode,
        toolset: crate::types::Toolset,
        session_id: &str,
        title: Option<String>,
        provenance: Option<(String, String)>,
        clock: Box<dyn ClockSource>,
    ) -> anyhow::Result<Self> {
        let mode =
            crate::approvals::mode_for_invocation(crate::types::ApprovalMode::default(), named);
        let mut log =
            crate::eventlog::EventLog::create(log_path).map_err(|e| anyhow::anyhow!("{e}"))?;
        log.set_clock(clock);
        log.append(crate::types::EventKind::SessionStarted(
            crate::types::SessionStarted {
                session_id: session_id.to_string(),
                model: model.to_string(),
                approval: mode,
                toolset,
                title,
            },
        ))
        .map_err(|e| anyhow::anyhow!("{e}"))?;
        if let Some((provider, source)) = provenance {
            log.append(crate::types::EventKind::ProvenanceLogged(
                crate::types::ProvenanceLogged { provider, source },
            ))
            .map_err(|e| anyhow::anyhow!("{e}"))?;
        }
        Ok(Self {
            log,
            mode,
            toolset,
            specs: default_tool_specs(toolset),
            cancel_requested: Arc::new(AtomicBool::new(false)),
            cancel_reason: Arc::new(Mutex::new(None)),
            roots: RootPolicy::new(work_dir),
            mcp: crate::tools::mcp::McpCatalog::new(),
            lsp: std::cell::RefCell::new(Box::new(crate::tools::lsp::DownTransport)),
            sandbox: crate::tools::sandbox::SandboxPolicy::None,
            steer_queue: Arc::new(Mutex::new(Vec::new())),
            // A reopened session starts with no window in force: a grant lives
            // for the session that granted it, and G2-T3 owns the persisted one.
            operator: Arc::new(Mutex::new(OperatorState::default())),
            deployment: None,
            authority: None,
            progress: None,
            session_id: session_id.to_string(),
            log_path: log_path.to_path_buf(),
            vent_dir: telos_harness::KeyedLogStore::default_dir(),
            task_id: telos_harness::key::task_from_env(),
            worker_seat: is_worker_seat(work_dir),
        })
    }

    /// Re-open an EXISTING session log for appending, without truncating it or
    /// writing a second `session_started` (W09: the companion daemon resumes its
    /// log on restart). The digest chain and claim set are rebuilt from the
    /// record; a missing or corrupt log is an error, never a silent re-create.
    pub fn reopen(
        log_path: &Path,
        work_dir: &Path,
        named: crate::approvals::NamedMode,
        toolset: crate::types::Toolset,
        clock: Box<dyn ClockSource>,
    ) -> anyhow::Result<Self> {
        let mode =
            crate::approvals::mode_for_invocation(crate::types::ApprovalMode::default(), named);
        let mut log =
            crate::eventlog::EventLog::open(log_path).map_err(|e| anyhow::anyhow!("{e}"))?;
        log.set_clock(clock);
        // The session id is in the record; a reopen continues the same lane.
        let session_id = log
            .events()
            .iter()
            .find_map(|event| match &event.kind {
                crate::types::EventKind::SessionStarted(started) => {
                    Some(started.session_id.clone())
                }
                _ => None,
            })
            .unwrap_or_default();
        let worker_seat = is_worker_seat(work_dir)
            || log
                .events()
                .iter()
                .any(|event| matches!(&event.kind, crate::types::EventKind::BindingReceipt(_)));
        Ok(Self {
            log,
            mode,
            toolset,
            specs: default_tool_specs(toolset),
            cancel_requested: Arc::new(AtomicBool::new(false)),
            cancel_reason: Arc::new(Mutex::new(None)),
            roots: RootPolicy::new(work_dir),
            mcp: crate::tools::mcp::McpCatalog::new(),
            lsp: std::cell::RefCell::new(Box::new(crate::tools::lsp::DownTransport)),
            sandbox: crate::tools::sandbox::SandboxPolicy::None,
            steer_queue: Arc::new(Mutex::new(Vec::new())),
            operator: Arc::new(Mutex::new(OperatorState::default())),
            deployment: None,
            authority: None,
            progress: None,
            session_id,
            log_path: log_path.to_path_buf(),
            vent_dir: telos_harness::KeyedLogStore::default_dir(),
            task_id: telos_harness::key::task_from_env(),
            worker_seat,
        })
    }

    /// Name the fleet task this lane vents under (the launch environment does
    /// this in production; a test or an embedding runtime sets it directly).
    pub fn set_vent_task(&mut self, task: Option<String>) {
        self.task_id = task;
    }

    /// Explicitly mark or clear the worker seat for an embedding runtime.
    /// This changes no binding state; only a successful `bind_task` receipt does.
    pub fn set_worker_seat(&mut self, worker: bool) {
        self.worker_seat = worker;
    }

    /// Point the vent sink at a store directory (a test or an embedding
    /// runtime with its own state root). The default is the keyed harness
    /// store, never a repository.
    pub fn set_vent_dir(&mut self, dir: PathBuf) {
        self.vent_dir = dir;
    }

    /// The turn the session is in: the last `turn_started` in the record, or 0
    /// before the first turn. The one-vent-per-turn bound reads this.
    fn current_turn(&self) -> u64 {
        self.log
            .events()
            .iter()
            .rev()
            .find_map(|event| match &event.kind {
                crate::types::EventKind::TurnStarted(started) => Some(started.turn),
                _ => None,
            })
            .unwrap_or(0)
    }

    /// Set the sandbox policy applied to shell spawn (before execution).
    pub fn set_sandbox(&mut self, policy: crate::tools::sandbox::SandboxPolicy) {
        self.sandbox = policy;
    }

    /// INTENT-W44: install the deployment this session runs under together with
    /// the authority that admits it, in one call so the pair can never be half
    /// installed.
    ///
    /// The authority is bound to the deployment here rather than re-checked:
    /// [`crate::seam::check_current_authority`] re-reads both on every dispatch,
    /// so an authority that stops matching the current deployment is refused from
    /// that dispatch on, without the controller having to retract it first.
    /// Installing nothing is the fail-closed default and
    /// [`Self::clear_deployment`] returns to it (W43's rollback and pause).
    pub fn set_deployment(
        &mut self,
        deployment: CurrentDeployment,
        authority: DeploymentAuthority,
    ) {
        self.deployment = Some(deployment);
        self.authority = Some(authority);
    }

    /// INTENT-W44: withdraw the current deployment and its authority. Every
    /// dispatch is refused afterwards, in every mode, until a new pair is
    /// installed.
    pub fn clear_deployment(&mut self) {
        self.deployment = None;
        self.authority = None;
    }

    /// INTENT-W44: the deployment this session currently runs under, if one is
    /// installed.
    pub fn current_deployment(&self) -> Option<CurrentDeployment> {
        self.deployment.clone()
    }

    /// Install the LSP transport the read-only diagnostics tool talks to.
    pub fn set_lsp_transport(&mut self, transport: Box<dyn crate::tools::lsp::LspTransport>) {
        self.lsp = std::cell::RefCell::new(transport);
    }

    /// Register one MCP tool into the session's single registry. The namespaced
    /// name is validated by the catalog; the wire spec list is rebuilt so the
    /// tool is offered on the very next model call.
    pub fn register_mcp_tool(
        &mut self,
        server: &str,
        tool: &str,
        description: &str,
        input_schema: serde_json::Value,
    ) -> Result<String, String> {
        let name = self.mcp.register(server, tool, description, input_schema)?;
        self.rebuild_specs();
        Ok(name)
    }

    /// The session's MCP catalog (read-only).
    pub fn mcp(&self) -> &crate::tools::mcp::McpCatalog {
        &self.mcp
    }

    /// Connect a configured stdio MCP server and register the tools it
    /// advertises, under the session's work dir as the server's working
    /// directory. The wire spec list is rebuilt, so the new tools are offered on
    /// the very next model call, and each of them executes over the live
    /// session instead of acknowledging.
    ///
    /// A server that cannot be spawned, handshaken or fully registered is
    /// refused here, and the catalog is left exactly as it was — a half-bound
    /// server would advertise tools whose calls cannot be answered.
    pub fn connect_mcp_server(
        &mut self,
        spec: &crate::tools::mcp::StdioSpec,
    ) -> Result<crate::tools::mcp::ConnectReport, String> {
        let work_dir = self.roots.cwd().to_path_buf();
        let report = self.mcp.connect_stdio(spec, &work_dir)?;
        self.rebuild_specs();
        Ok(report)
    }

    /// Connect every server the session's own MCP layer declares, read from
    /// [`MCP_CONFIG_RELATIVE`] under the session work dir.
    ///
    /// Absent file: no servers and no error — a session with no MCP layer is the
    /// ordinary case, not a failure. An unreadable file, a malformed table or a
    /// server that cannot be handshaken is a typed refusal naming the server,
    /// and it is refused here rather than discovered by a tool call later.
    ///
    /// Servers earlier in the document that already connected stay bound: each
    /// [`Self::connect_mcp_server`] is atomic per server, so what remains
    /// advertised is exactly what can answer.
    pub fn connect_mcp_configured_servers(
        &mut self,
    ) -> Result<Vec<crate::tools::mcp::ConnectReport>, String> {
        let path = self.roots.cwd().join(MCP_CONFIG_RELATIVE);
        match std::fs::read_to_string(&path) {
            Ok(document) => self.connect_mcp_document(&document),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Vec::new()),
            Err(e) => Err(format!(
                "mcp layer {}: cannot read the declared servers: {e}",
                path.display()
            )),
        }
    }

    /// The document half of [`Self::connect_mcp_configured_servers`]: connect
    /// every `[mcp_servers.<name>]` table, in key order, before the first model
    /// call, so the wire array the provider receives already carries the tools.
    ///
    /// One `rebuild_specs()` runs after the last connect — once per declaration,
    /// not once per server. A document that declares no server is not an error:
    /// the key is optional, so a document carrying only other settings
    /// connects nothing.
    pub fn connect_mcp_document(
        &mut self,
        document: &str,
    ) -> Result<Vec<crate::tools::mcp::ConnectReport>, String> {
        let specs = <crate::tools::mcp::StdioSpec as crate::tools::mcp::StdioSpecExt>::parse_document(document)?;
        if specs.is_empty() {
            return Ok(Vec::new());
        }
        let work_dir = self.roots.cwd().to_path_buf();
        let mut reports = Vec::with_capacity(specs.len());
        for spec in &specs {
            match self.mcp.connect_stdio(spec, &work_dir) {
                Ok(report) => reports.push(report),
                Err(reason) => return Err(format!("mcp server {:?}: {reason}", spec.name)),
            }
        }
        self.rebuild_specs();
        Ok(reports)
    }

    fn rebuild_specs(&mut self) {
        self.specs = crate::tools::all_specs(self.toolset, &self.mcp);
    }

    pub fn cancel_handle(&self) -> Arc<AtomicBool> {
        self.cancel_requested.clone()
    }

    pub fn request_cancel(&self) {
        self.cancel_requested.store(true, Ordering::SeqCst);
        if let Ok(mut r) = self.cancel_reason.lock() {
            if r.is_none() {
                *r = Some(crate::types::CensorReason::ManualCancel);
            }
        }
    }

    pub fn request_cancel_with_reason(&self, reason: crate::types::CensorReason) {
        self.cancel_requested.store(true, Ordering::SeqCst);
        if let Ok(mut r) = self.cancel_reason.lock() {
            *r = Some(reason);
        }
    }

    pub fn cancellation_reason(&self) -> Option<crate::types::CensorReason> {
        if let Ok(r) = self.cancel_reason.lock() {
            if let Some(reason) = *r {
                return Some(reason);
            }
        }
        if self.cancel_requested.load(Ordering::SeqCst) {
            Some(crate::types::CensorReason::ManualCancel)
        } else {
            None
        }
    }

    /// A clone of this session's steer queue (W03b T2): the route a surface
    /// thread uses to queue a steer while the host is on a turn worker inside a
    /// running turn. One queue, two holders — the loop's own poll below and
    /// whichever thread holds a clone.
    pub fn steer_handle(&self) -> SteerHandle {
        SteerHandle {
            queue: Arc::clone(&self.steer_queue),
        }
    }

    /// Queue one steer text. Delegates to the handle, so the host and every clone
    /// of the handle are one queue with one implementation.
    pub fn push_steer(&self, text: String) {
        self.steer_handle().push(text);
    }

    /// The oldest queued steer, if any. The loop's step-boundary poll; a steer
    /// that arrived mid-turn is taken here, never mid-model-call.
    pub fn poll_steer(&self) -> Option<String> {
        self.steer_handle().poll()
    }

    /// The session's current directory — the root policy's [`RootPolicy::cwd`].
    ///
    /// Kept as an accessor so the ~20 callers that join paths, canonicalize
    /// before a scrub, or read the project identity do not move: the concept is
    /// named at the type, the callers keep the vocabulary they already have.
    pub fn work_dir(&self) -> &Path {
        self.roots.cwd()
    }

    /// Write-ahead claim one inbox delivery before the loop acks it with
    /// `TurnStarted`. Idempotent by claim id, so a redelivery after a crash is
    /// safe (W04 T2).
    pub fn claim(
        &mut self,
        ordinal: u64,
        input: &crate::types::TurnInput,
    ) -> anyhow::Result<crate::eventlog::ClaimOutcome> {
        self.log
            .claim(ordinal, input)
            .map_err(|e| anyhow::anyhow!("{e}"))
    }

    /// The write-ahead claim under a caller-chosen identity — the managed
    /// session's `input_id` is the caller's own idempotency key, and the
    /// ordinal-derived id of [`SessionHost::claim`] cannot be one. Same row,
    /// same chain, same idempotence.
    pub fn claim_with_id(
        &mut self,
        claim_id: &str,
        input: &crate::types::TurnInput,
    ) -> anyhow::Result<crate::eventlog::ClaimOutcome> {
        self.log
            .claim_with_id(claim_id, input)
            .map_err(|e| anyhow::anyhow!("{e}"))
    }

    pub fn events(&self) -> &[crate::types::Event] {
        self.log.events()
    }

    /// Validate (args) + path-jail + execute one call against the work dir. This
    /// is BELOW the approval boundary (the seam has already decided); argument
    /// validation failures are typed denials, never panics.
    fn execute_call(
        &self,
        call: &crate::types::ToolCall,
    ) -> (crate::types::ToolResult, Option<crate::types::EventKind>) {
        let ctx = ToolCtx {
            work_dir: self.roots.cwd(),
            roots: &self.roots,
            mcp: &self.mcp,
            lsp: &self.lsp,
            sandbox: self.sandbox,
            // `self.mode` is already this invocation's RESOLVED mode
            // (`approvals::mode_for_invocation`), so naming it for a nested
            // session hands the child the parent's grant and never a wider one.
            named: crate::approvals::NamedMode::new(Some(self.mode)),
            // INTENT-W43: the same rule for the deployment authority. The
            // session's pair is borrowed, so a nested session installs exactly
            // what this one runs under.
            deployment: self.deployment.as_ref(),
            authority: self.authority.as_ref(),
            vent: crate::tools::VentCtx {
                dir: &self.vent_dir,
                session_id: &self.session_id,
                task_id: self.task_id.as_deref(),
                turn: self.current_turn(),
                agent: "telos-agent",
                transcript_path: &self.log_path,
            },
        };
        let (result, event) = run_tool_once(call, &ctx);
        // Record work-dir-relative text so transcripts (and goldens)
        // are deterministic and portable across machines, and so the path a
        // tool prints is the path the next tool takes ([`relativize_paths`]).
        // T3: output over the threshold goes to the spill store; the event
        // carries the preview + pointer, never the bytes. Explicit retrieval
        // of the store is the one path that returns the stored bytes.
        let output = if crate::tools::spill::is_retrieval(call, self.roots.cwd()) {
            relativize_paths(&result.data, self.roots.cwd())
        } else {
            match crate::tools::spill::maybe_spill(
                &result.data,
                self.roots.cwd(),
                crate::tools::spill::SPILL_THRESHOLD_BYTES,
            ) {
                Ok(spilled) => relativize_paths(&spilled.text, self.roots.cwd()),
                Err(reason) => {
                    return (
                        crate::types::ToolResult {
                            call_id: call.call_id.clone(),
                            ok: false,
                            output: String::new(),
                            error: Some(reason),
                        },
                        None,
                    )
                }
            }
        };
        (
            crate::types::ToolResult {
                call_id: call.call_id.clone(),
                ok: result.ok,
                output,
                error: result.error.map(|e| truncate_for_log(&e, 2000)),
            },
            event,
        )
    }

    /// W32 T6: attach a recall's break price. The `memory_use` row names the
    /// memories used; its `price` is the changed memory block at the current
    /// model's rate table, through the same `cost_write - cost_read` path a
    /// model switch prices ([`crate::model_switch::RegistryPricer::price_recall_block`]).
    /// An unknown model — no table, no rates configured, unreadable rates dir —
    /// leaves the recall unpriced (`None`), never zero.
    fn price_recall(&self, kind: crate::types::EventKind) -> crate::types::EventKind {
        let crate::types::EventKind::MemoryUse(mut payload) = kind else {
            return kind;
        };
        payload.price = self.recall_price();
        crate::types::EventKind::MemoryUse(payload)
    }

    /// The price of the recall's memory block, or `None` when it cannot be
    /// priced. The block is the canonical live block (`search` computes the
    /// same bytes), so the price and the memory `prompt_block` row name the
    /// same prefix block.
    fn recall_price(&self) -> Option<telos_core::memory::events::MemoryUsePrice> {
        // The current policy model, folded from the record (`session_started`,
        // then any admitted `model_switch`); an unknown model is unpriced.
        let model = crate::model_switch::current_model(self.log.events())?;
        let model = crate::providers::ModelRef::parse(&model).ok()?;
        let store = telos_core::memory::MemoryStore::project(self.roots.cwd());
        let records = store.load().ok()?;
        if crate::memory::live_memory_records(&records).is_empty() {
            return None;
        }
        let bytes = crate::memory::memory_block_bytes(&records);
        let tokens = crate::emission::tokenizer::count_bytes(&bytes)?;
        let pricer = crate::model_switch::RegistryPricer::from_rates_dir(None).ok()?;
        pricer.price_recall_block(&model, tokens)
    }
}

impl crate::types::Host for SessionHost {
    fn worker_seat(&self) -> bool {
        self.worker_seat || telos_harness::launch::read(&self.vent_dir, self.roots.cwd()).is_some()
    }

    fn session_id(&self) -> &str {
        &self.session_id
    }

    fn approval_mode(&self) -> crate::types::ApprovalMode {
        self.mode
    }

    fn toolset(&self) -> crate::types::Toolset {
        self.toolset
    }

    fn tool_specs(&self) -> &[crate::types::ToolSpec] {
        &self.specs
    }

    fn cancelled(&self) -> bool {
        self.cancel_requested.load(Ordering::SeqCst)
    }

    fn cancellation_reason(&self) -> Option<crate::types::CensorReason> {
        SessionHost::cancellation_reason(self)
    }

    fn poll_steer(&mut self) -> Option<String> {
        SessionHost::poll_steer(self)
    }

    fn instructions_block(&self) -> Option<Vec<u8>> {
        let home = std::env::var_os("HOME").map(PathBuf::from);
        crate::prompt::instructions::discover_instructions(self.roots.cwd(), home.as_deref())
            .map(|(_, bytes)| bytes)
    }

    /// G2-T2b: this host carries an operator, so a production route that asks
    /// ([`crate::model_loop::dispatch_call`]) hands the seam this session's
    /// channel — the same handle [`SessionHost::operator`] hands out, so a
    /// surface's verdicts are seen by the next dispatch.
    fn operator(&self) -> Option<crate::host::OperatorApprover> {
        Some(SessionHost::operator(self))
    }

    fn append(
        &mut self,
        kind: crate::types::EventKind,
    ) -> Result<crate::types::Event, crate::types::AgentError> {
        self.log.append(kind)
    }

    fn execute(&mut self, call: &crate::types::ToolCall) -> crate::types::ToolResult {
        let (mut result, event) = self.execute_call(call);
        // W31/T7: a native op that produced an event (the `notes` tool's `note`
        // row) appends it here, through the same log as every other event. A
        // failed append is surfaced on the result, never swallowed.
        if let Some(kind) = event {
            // W32 T6: a recall carries its block's break price, attached here
            // where the session model and the live memory block are known.
            let kind = self.price_recall(kind);
            if let Err(e) = self.log.append(kind) {
                result.ok = false;
                result.error = Some(format!("event not recorded: {e}"));
            }
        }
        result
    }

    /// W27: stamp the open task identity on subsequent events. `None` clears it
    /// (no task open), never task zero.
    fn set_task(&mut self, task_id: Option<crate::types::TaskId>) {
        self.log.set_task(task_id);
    }

    /// W27: the durable prefix, for seeding the task fold on resume.
    fn events(&self) -> &[crate::types::Event] {
        self.log.events()
    }

    /// W10: the canonical live memory block for this work dir, so recall enters
    /// the frozen prefix and a memory write prices through the `prompt_block`
    /// path. `None` when the store is unreadable (unknown, never empty).
    fn memory_block(&self) -> Option<Vec<u8>> {
        let store = telos_core::memory::MemoryStore::project(self.roots.cwd());
        let records = store.load().ok()?;
        if records.is_empty() {
            return None;
        }
        Some(crate::memory::memory_block_bytes(&records))
    }

    fn memory_store(&self) -> Option<telos_core::memory::MemoryStore> {
        Some(telos_core::memory::MemoryStore::project(self.roots.cwd()))
    }

    /// INTENT-W44: what this session currently runs under, and what admits it.
    /// Both `None` until a controller installs a pair, which is the fail-closed
    /// state the seam's authority gate refuses.
    fn current_deployment(&self) -> Option<CurrentDeployment> {
        SessionHost::current_deployment(self)
    }

    fn deployment_authority(&self) -> Option<&DeploymentAuthority> {
        self.authority.as_ref()
    }
}

/// The W02 coding toolset, derived from the vendored vocabulary plus Intent's
/// native tools. Params are built in a fixed key order (serde_json's map is
/// sorted) so the wire array is cache-stable by construction.
pub fn default_tool_specs(toolset: crate::types::Toolset) -> Vec<crate::types::ToolSpec> {
    crate::tools::native_specs(toolset)
}

/// Truncate for the event log on char boundaries.
pub fn truncate_for_log(s: &str, max: usize) -> String {
    if s.len() <= max {
        return s.to_string();
    }
    let mut end = max;
    while !s.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}…", &s[..end])
}

/// Resolve a validated action into the work dir. Bash is wrapped with an
/// explicit `cd` (quoted); file paths are joined onto the work dir so the
/// permission check enforces containment.
fn jail_to(action: &CodeAction, work_dir: &Path) -> CodeAction {
    let join = |p: &str| -> String {
        let path = Path::new(p);
        if path.is_absolute() {
            p.to_string()
        } else {
            work_dir.join(path).to_string_lossy().to_string()
        }
    };
    match action {
        CodeAction::Read { paths } => CodeAction::Read {
            paths: paths.iter().map(|p| join(p)).collect(),
        },
        CodeAction::Write { path, content } => CodeAction::Write {
            path: join(path),
            content: content.clone(),
        },
        CodeAction::Edit {
            path,
            old_string,
            new_string,
        } => CodeAction::Edit {
            path: join(path),
            old_string: old_string.clone(),
            new_string: new_string.clone(),
        },
        CodeAction::Glob { pattern, root } => CodeAction::Glob {
            pattern: pattern.clone(),
            root: join(root),
        },
        CodeAction::Grep {
            pattern,
            include,
            root,
        } => CodeAction::Grep {
            pattern: pattern.clone(),
            include: include.clone(),
            root: join(root),
        },
        CodeAction::Bash { command } => CodeAction::Bash {
            command: format!("cd -- {} && ({})", shell_quote(work_dir), command),
        },
        CodeAction::Think { thought } => CodeAction::Think {
            thought: thought.clone(),
        },
    }
}

fn shell_quote(p: &Path) -> String {
    let s = p.to_string_lossy();
    format!("'{}'", s.replace('\'', "'\\''"))
}

/// Bytes that cannot appear in a Unix path component. A work-dir match
/// followed by one of these, or by the end of the text, ends a path at the work
/// dir; followed by anything else, it is a longer name that merely starts there.
fn ends_component(byte: Option<u8>) -> bool {
    /// Whitespace, quotes, brackets, punctuation and shell metacharacters —
    /// everything that can delimit a path in tool output but not sit in one of
    /// its components.
    const DELIMITERS: &[u8] = b" \t\n\r\x0b\x0c\"'`()[]{}<>,;:=|&!#*?";
    byte.is_some_and(|b| !DELIMITERS.contains(&b))
}

/// Rewrite every absolute path under the work dir in tool output into the
/// work-dir-relative path, so the path a tool PRINTS is the path the next tool
/// TAKES unchanged. The convention is relative, with no root marker:
///
/// | in the tool output | in what the model sees |
/// |---|---|
/// | `<work dir>/sub/a b.txt` | `sub/a b.txt` |
/// | `<work dir>` | `.` |
/// | `/etc/passwd`, or `<work dir>-old/a.txt` | unchanged, byte for byte |
///
/// Both spellings are what [`crate::tools::path_jail::resolve_within`] accepts —
/// it joins a relative request onto the canonical root — and the same spelling
/// the spill pointer already emits (`tools::spill::SPILL_DIR`), so one rule
/// covers every path the model holds. The scan is boundary-aware: a bare
/// substring replacement would also rewrite `<work dir>-old/a.txt` into
/// `./-old/a.txt` and aim the next tool at a file that does not exist.
fn relativize_paths(text: &str, work_dir: &Path) -> String {
    // The tools print CANONICAL paths (`path_jail::resolve_within` canonicalizes
    // the root before it walks), so the root is matched in its canonical
    // spelling; the session's `work_dir` may be a symlink, and a scrub that named
    // it literally would rewrite nothing and hand the model an absolute path.
    let canonical = std::fs::canonicalize(work_dir).unwrap_or_else(|_| work_dir.to_path_buf());
    let root = canonical.to_string_lossy();
    let root: &str = &root;
    if root.is_empty() {
        return text.to_string();
    }
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(pos) = rest.find(root) {
        out.push_str(&rest[..pos]);
        let after_root = &rest[pos + root.len()..];
        match after_root.as_bytes().first().copied() {
            // `<root>/…`: drop the root and its separator, keep the component.
            Some(b'/') => rest = &after_root[1..],
            // `<root>-old/…`: a longer name that only starts like the root.
            // Copy it byte for byte; `ends_component` is the boundary test.
            after if ends_component(after) => {
                out.push_str(root);
                rest = after_root;
            }
            // A bare `<root>` at a delimiter or at end of text is `.`, the
            // spelling `resolve_within` joins.
            _ => {
                out.push('.');
                rest = after_root;
            }
        }
    }
    out.push_str(rest);
    out
}

#[cfg(test)]
mod session_tests {
    use super::*;
    use crate::types::{Host, Toolset};
    use std::sync::atomic::{AtomicU64, Ordering};
    // The store's read/write methods are the trait's.
    use telos_harness::HarnessStore as _;

    static N: AtomicU64 = AtomicU64::new(0);

    fn workdir() -> (PathBuf, impl Drop) {
        let n = N.fetch_add(1, Ordering::Relaxed);
        let p = std::env::temp_dir().join(format!("intent-host-{}-{n}", std::process::id()));
        std::fs::create_dir_all(&p).unwrap();
        struct Guard(PathBuf);
        impl Drop for Guard {
            fn drop(&mut self) {
                let _ = std::fs::remove_dir_all(&self.0);
            }
        }
        (p.clone(), Guard(p))
    }

    /// A store directory outside the session's work dir: the vent sink is
    /// harness state, never a file in the work product.
    fn vent_store() -> (PathBuf, impl Drop) {
        let n = N.fetch_add(1, Ordering::Relaxed);
        let p = std::env::temp_dir().join(format!("intent-vents-{}-{n}", std::process::id()));
        std::fs::create_dir_all(&p).unwrap();
        struct Guard(PathBuf);
        impl Drop for Guard {
            fn drop(&mut self) {
                let _ = std::fs::remove_dir_all(&self.0);
            }
        }
        (p.clone(), Guard(p))
    }

    /// The key a vent in `dir` is filed under: repo identity plus the session
    /// id, since this test session carries no task id.
    fn vent_key(dir: &Path) -> telos_harness::HarnessKey {
        telos_harness::HarnessKey::new(telos_harness::repo_identity(dir), "test")
    }

    fn host_in(dir: &Path) -> SessionHost {
        SessionHost::open(
            &dir.join("events.jsonl"),
            dir,
            "mock/recorded",
            crate::approvals::NamedMode::new(Some(crate::types::ApprovalMode::Sovereign)),
            Toolset::Coding,
            "test",
            None,
        )
        .unwrap()
    }

    fn call(name: &str, args: serde_json::Value) -> ToolCall {
        ToolCall {
            call_id: format!("call_{name}"),
            name: name.into(),
            args,
        }
    }

    /// Guarantees 1 and 6's sink half: one call appends exactly one record to
    /// the sibling vent log, and the acknowledgement is fixed - it names the id
    /// and the sink, and carries no praise and no score.
    #[test]
    fn a_vent_appends_one_record_and_is_acknowledged_without_reward() {
        let (dir, _g) = workdir();
        let (store, _s) = vent_store();
        let mut host = host_in(&dir);
        host.set_vent_dir(store.clone());

        let result = host.execute(&call(
            "vent",
            serde_json::json!({"frustrated_by": "the grep tool drops the last line"}),
        ));
        assert!(result.ok, "{:?}", result.error);
        assert!(
            result.output.contains("vent recorded:"),
            "{}",
            result.output
        );
        assert!(
            result.output.contains(&store.display().to_string()),
            "the ack names the sink: {}",
            result.output
        );
        let lowered = result.output.to_lowercase();
        for praise in ["great", "well done", "thank", "good job", "score", "reward"] {
            assert!(
                !lowered.contains(praise),
                "a vent is never praised or scored ({praise}): {}",
                result.output
            );
        }

        let key = vent_key(&dir);
        let vents = telos_harness::KeyedLogStore::new(&store)
            .vents(&key)
            .unwrap();
        assert_eq!(vents.len(), 1, "exactly one record");
        assert_eq!(vents[0].turn, 0);
        assert_eq!(vents[0].session_id, "test");
        assert_eq!(
            vents[0].payload.frustrated_by.as_deref(),
            Some("the grep tool drops the last line")
        );
        assert_eq!(
            vents[0].transcript_path.as_deref(),
            Some(dir.join("events.jsonl").display().to_string().as_str())
        );
        // Nothing in the work product.
        let leaked: Vec<_> = std::fs::read_dir(&dir)
            .unwrap()
            .flatten()
            .filter(|entry| entry.file_name().to_string_lossy().contains(".vents"))
            .collect();
        assert!(
            leaked.is_empty(),
            "the vent log is not in the work product: {:?}",
            leaked
                .iter()
                .map(|entry| entry.file_name())
                .collect::<Vec<_>>()
        );
    }

    /// Guarantee 4: the second vent in one turn is refused and appends nothing.
    #[test]
    fn a_second_vent_in_the_same_turn_is_rate_limited_and_writes_nothing() {
        let (dir, _g) = workdir();
        let (store, _s) = vent_store();
        let mut host = host_in(&dir);
        host.set_vent_dir(store.clone());

        let first = host.execute(&call(
            "vent",
            serde_json::json!({"blocked_on": "a missing permission"}),
        ));
        assert!(first.ok, "{:?}", first.error);
        let second = host.execute(&call(
            "vent",
            serde_json::json!({"blocked_on": "still stuck"}),
        ));
        assert!(!second.ok, "the second vent MUST be refused");
        let error = second.error.unwrap_or_default();
        assert!(error.contains("rate_limited"), "{error}");
        assert_eq!(
            telos_harness::KeyedLogStore::new(&store)
                .vents(&vent_key(&dir))
                .unwrap()
                .len(),
            1,
            "the refused vent appends nothing"
        );
    }

    /// The gating seam's write half: a lane dispatched under a fleet task id
    /// files its vent under that exact string, so the coordinator's pass (which
    /// looks up the fleet id) finds it. The agent's own u64 task-boundary id is
    /// never the key.
    #[test]
    fn the_vent_is_filed_under_the_fleet_task_id_the_status_pass_reads() {
        let (dir, _g) = workdir();
        let (store, _s) = vent_store();
        let lane = "orchestrate-active-pi-21-FJNEflstpE6xKp7tB2o4OR";
        let mut host = host_in(&dir);
        host.set_vent_dir(store.clone());
        host.set_vent_task(Some(lane.to_string()));

        let result = host.execute(&call(
            "vent",
            serde_json::json!({"blocked_on": "a missing permission"}),
        ));
        assert!(result.ok, "{:?}", result.error);
        let keyed = telos_harness::KeyedLogStore::new(&store);
        assert_eq!(
            keyed.vents_for_task(lane).unwrap().len(),
            1,
            "the pass looks up the fleet id, so the tool MUST file under it"
        );
        assert!(
            keyed.vents_for_task("test").unwrap().is_empty(),
            "the session id is the fallback only when no task id is exported"
        );
    }

    /// Guarantee 5's false-refusal control: a bare `?` in quoted material (a
    /// regex, a URL) is not a question, and refusing it would send the lane to
    /// `ask` about friction that has no question in it.
    #[test]
    fn a_vent_quoting_an_error_regex_or_url_is_not_refused_as_a_question() {
        let (dir, _g) = workdir();
        let (store, _s) = vent_store();
        let mut host = host_in(&dir);
        host.set_vent_dir(store.clone());
        for payload in [
            serde_json::json!({"suspected_defect": "the regex `a?` never matches"}),
            serde_json::json!({"frustrated_by": "GET /search?q=x returns 500"}),
        ] {
            // Parse is the tool's own validation; executing both would hit the
            // one-per-turn bound, which is a different guarantee.
            assert!(
                crate::tools::vent::VentRequest::parse(&payload).is_ok(),
                "{payload} MUST be a vent"
            );
        }
        // One really runs, so the path is exercised and not only the parser.
        let result = host.execute(&call(
            "vent",
            serde_json::json!({"suspected_defect": "the regex `a?` never matches"}),
        ));
        assert!(result.ok, "{:?}", result.error);
    }

    /// Guarantee 5: a vent that looks like a question is refused with the
    /// pointer to `ask`, and nothing is recorded.
    #[test]
    fn a_question_shaped_vent_is_refused_with_a_pointer_to_ask() {
        let (dir, _g) = workdir();
        let (store, _s) = vent_store();
        let mut host = host_in(&dir);
        host.set_vent_dir(store.clone());

        for payload in [
            serde_json::json!({"blocked_on": "why does the build fail?"}),
            // No question mark, but an explicit request stem: caught.
            serde_json::json!({"blocked_on": "should I retry the build after the patch"}),
        ] {
            let result = host.execute(&call("vent", payload));
            assert!(!result.ok);
            let error = result.error.unwrap_or_default();
            assert!(error.contains("not a question"), "{error}");
            assert!(error.contains("ask"), "the refusal points at ask: {error}");
        }
        assert!(telos_harness::KeyedLogStore::new(&store)
            .vents(&vent_key(&dir))
            .unwrap()
            .is_empty());
    }

    /// The false-refusal table for the ask-shape: a vent that OPENS with a
    /// negation or a quoted OS error is a report, not a question. Each of these
    /// was refused by the round-2 heuristic (a leading interrogative word), and
    /// each must be accepted now.
    #[test]
    fn a_negated_or_error_opening_vent_is_not_refused_as_a_question() {
        for text in [
            "will not compile after the patch",
            "can not open the socket after the retry",
            "is not a directory",
            "does not build on the box",
            "do not see the file the grep says exists",
            "Is a directory (os error 21)",
        ] {
            let payload = serde_json::json!({"blocked_on": text});
            assert!(
                crate::tools::vent::VentRequest::parse(&payload).is_ok(),
                "{text:?} is a friction report, not a question"
            );
        }
        // The true interrogatives are still refused.
        for text in [
            "why does the build fail?",
            "should I retry the build",
            "can you open the socket",
            "may I skip the flaky test",
        ] {
            let payload = serde_json::json!({"blocked_on": text});
            assert!(
                crate::tools::vent::VentRequest::parse(&payload).is_err(),
                "{text:?} is a question and MUST be refused"
            );
        }
    }

    /// Guarantee 6: the payload is bounded and closed.
    #[test]
    fn the_vent_payload_is_bounded_and_closed_at_the_tool() {
        let (dir, _g) = workdir();
        let (store, _s) = vent_store();
        let mut host = host_in(&dir);
        host.set_vent_dir(store.clone());
        let long = "x".repeat(telos_harness::VENT_FIELD_MAX_CHARS + 1);
        for (args, expected) in [
            (serde_json::json!({}), "at least one"),
            (serde_json::json!({"blocked_on": long}), "cap"),
            (serde_json::json!({"mood": "sad"}), "unknown field"),
            (serde_json::json!({"blocked_on": ""}), "non-empty"),
        ] {
            let result = host.execute(&call("vent", args.clone()));
            assert!(!result.ok, "{args} MUST be refused");
            let error = result.error.unwrap_or_default();
            assert!(error.contains(expected), "{args}: {error}");
        }
        assert!(telos_harness::KeyedLogStore::new(&store)
            .vents(&vent_key(&dir))
            .unwrap()
            .is_empty());
    }

    /// Guarantees 2 and 3 at the harness layer: a lane with vents and a lane
    /// without are the same harness - same folded state, same freshness, same
    /// authorization for the same action.
    #[test]
    fn vents_change_no_harness_state_or_authorization() {
        let (dir, _g) = workdir();
        let (store, _s) = vent_store();
        let key = telos_harness::HarnessKey::new(telos_harness::repo_identity(&dir), "task-a");
        let keyed = telos_harness::KeyedLogStore::new(&store);
        let harness = telos_harness::compile::generate(&key, &dir, "a task", None, 1_700_000_000);
        keyed.put_harness(&key, &harness).unwrap();
        let action = telos_harness::Action::Edit {
            path: dir.join("src/lib.rs").display().to_string(),
        };
        let state_before = keyed.state(&key).unwrap();
        let auth_before = telos_harness::authorize(&keyed, &key, &action).unwrap();
        keyed
            .append_vent(
                &key,
                telos_harness::Vent {
                    id: "vent-1".into(),
                    ts: 1_700_000_002,
                    task_id: Some("task-a".into()),
                    dispatch_id: None,
                    session_id: "test".into(),
                    agent: "telos-agent".into(),
                    turn: 1,
                    payload: telos_harness::VentPayload {
                        blocked_on: Some("a flaky test".into()),
                        ..Default::default()
                    },
                    transcript_path: None,
                },
            )
            .unwrap();
        assert_eq!(
            state_before,
            keyed.state(&key).unwrap(),
            "same folded state"
        );
        assert_eq!(
            auth_before,
            telos_harness::authorize(&keyed, &key, &action).unwrap(),
            "same authorization"
        );
        assert_eq!(keyed.vents(&key).unwrap().len(), 1);
    }

    #[test]
    fn executes_write_inside_the_work_dir() {
        let (dir, _g) = workdir();
        let mut host = host_in(&dir);
        let result = host.execute(&call(
            "write",
            serde_json::json!({"path": "greeting.txt", "content": "hello intent\n"}),
        ));
        assert!(result.ok, "{:?}", result.error);
        assert!(dir.join("greeting.txt").is_file());
    }

    #[test]
    fn argument_validation_is_a_typed_denial() {
        let (dir, _g) = workdir();
        let mut host = host_in(&dir);
        let result = host.execute(&call("write", serde_json::json!({"content": "x"})));
        assert!(!result.ok);
        assert!(result
            .error
            .unwrap_or_default()
            .contains("missing string field"));
        let result = host.execute(&call("nonsense", serde_json::json!({})));
        assert!(!result.ok);
        assert!(result.error.unwrap_or_default().contains("unknown tool"));
    }

    #[test]
    fn read_paths_accepts_the_array_form() {
        let (dir, _g) = workdir();
        let mut host = host_in(&dir);
        host.execute(&call(
            "write",
            serde_json::json!({"path": "a.txt", "content": "A"}),
        ));
        let result = host.execute(&call("read", serde_json::json!({"paths": ["a.txt"]})));
        assert!(result.ok, "{:?}", result.error);
        assert!(result.output.contains("A"));
    }

    /// **C-T2b-reopen.** A record whose own `session_started.approval` says
    /// `Sovereign` grants this invocation nothing: the reopen resolves under
    /// `Guarded`, and a mutating tool under `Guarded` is asked rather than
    /// allowed. Both halves in one case, because a resolution that lands on
    /// `Guarded` and a matrix that stops asking are independent facts and the
    /// revert under test moves only the first.
    ///
    /// The record is written by a run that NAMED `sovereign`, so it is exactly
    /// the log a pre-T2b process left behind: the widest mode, on disk, with
    /// the flag that granted it dead with its process.
    #[test]
    fn a_reopen_whose_record_says_sovereign_runs_guarded_and_asks() {
        let (dir, _g) = workdir();
        let log = dir.join("events.jsonl");
        // The past run: it named Sovereign, and the log records what it did.
        drop(
            SessionHost::open(
                &log,
                &dir,
                "mock/recorded",
                crate::approvals::NamedMode::new(Some(crate::types::ApprovalMode::Sovereign)),
                Toolset::Coding,
                "test",
                None,
            )
            .unwrap(),
        );
        // The record really does say Sovereign, or the case is vacuous.
        let recorded = std::fs::read_to_string(&log)
            .unwrap()
            .lines()
            .find(|l| l.contains("session_started"))
            .expect("the record has a session_started row")
            .to_string();
        assert!(
            recorded.contains(r#""approval":"sovereign""#),
            "premise: the recorded row is a sovereign one, got {recorded}"
        );

        // This invocation names nothing.
        let host = SessionHost::reopen(
            &log,
            &dir,
            crate::approvals::NamedMode::default(),
            Toolset::Coding,
            Box::new(OsClock::new()),
        )
        .unwrap();
        assert_eq!(
            host.approval_mode(),
            crate::types::ApprovalMode::Guarded,
            "a recorded Sovereign must grant a nameless reopen nothing"
        );
        assert!(
            matches!(
                crate::approvals::decide(host.approval_mode(), "write"),
                crate::approvals::Decision::Ask { .. }
            ),
            "a mutating tool under the resolved mode is asked, never allowed"
        );
    }

    #[test]
    fn direct_pi_and_launch_records_mark_workers_but_not_binding() {
        assert!(worker_seat_signals(false, Some("pi-direct"), false));
        assert!(worker_seat_signals(false, None, true));
        assert!(worker_seat_signals(true, None, false));
        assert!(!worker_seat_signals(false, Some("  "), false));
        assert!(!worker_seat_signals(false, None, false));
    }

    #[test]
    fn tool_specs_cover_the_coding_vocabulary() {
        let specs = default_tool_specs(Toolset::Coding);
        let names: Vec<&str> = specs.iter().map(|s| s.name.as_str()).collect();
        assert_eq!(
            names,
            vec![
                "read",
                "write",
                "edit",
                "patch",
                "glob",
                "grep",
                "lsp_diagnostics",
                "shell",
                "think",
                "spawn",
                "notes",
                "memory",
                "webfetch",
                "vent",
                "bind_task"
            ]
        );
        for spec in &specs {
            assert_eq!(spec.params["type"], "object", "{}", spec.name);
        }
    }

    /// The two boundary rules of [`relativize_paths`] that a tool output cannot
    /// show on its own. The round trip through `grep` → `read`/`edit`/`write`,
    /// and the symlinked work dir, are the differential fixtures in
    /// [`crate::tools::path_jail`], beside the resolver they must agree with.
    #[test]
    fn the_scrub_keeps_a_longer_name_and_marks_the_work_dir() {
        let dir = std::env::temp_dir().join(format!("intent-scrub-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let root = dir.to_string_lossy().to_string();
        // A name that only STARTS with the work dir is a different path.
        assert_eq!(
            relativize_paths(&format!("{root}-old/a.txt"), &dir),
            format!("{root}-old/a.txt")
        );
        // The work dir itself is `.`, the spelling the resolver joins.
        assert_eq!(relativize_paths(&root, &dir), ".");
        // A path under it is relative, with no `./` prefix.
        assert_eq!(
            relativize_paths(&format!("{root}/sub dir/a b.txt"), &dir),
            "sub dir/a b.txt"
        );
        // A path outside it is untouched.
        assert_eq!(relativize_paths("/etc/passwd", &dir), "/etc/passwd");
    }
}
