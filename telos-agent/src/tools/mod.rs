//! Intent's tool registry and native tool implementations.
//!
//! Every tool — native, MCP, skill, subagent — is executed through the single
//! funnel `host::run_tool_once`, which is the only place
//! `ToolRunner::run_with_permissions` appears (`docs/TRUST.md` #1). This module
//! owns *what* a tool is and *how* it runs; `host.rs` owns *when* it runs and
//! the path jail the work dir imposes.
//!
//! Layout:
//! - [`registry`] — the tool specs offered to the model and the `(name, args)`
//!   → [`Plan`] validator (the pipeline's *validate* stage).
//! - [`path_jail`] — byte-path containment before any file tool executes.
//! - [`grep`] — regex grep (invalid patterns are typed errors, never panics).
//! - [`patch`] — multi-hunk patching with content-hash anchors (T2).
//! - [`webfetch`] — one bounded HTTP GET; a non-2xx is a typed error carrying
//!   its status, never an empty success.

pub mod bind_task;
pub mod edit;
pub mod grep;
pub mod hash;
pub mod lsp;
pub mod mcp;
pub mod memory;
pub mod notes;
pub mod patch;
pub mod path_jail;
pub mod read;
pub mod registry;
pub mod sandbox;
pub mod schedule;
pub mod spill;
pub mod subagent;
pub mod vent;
pub mod webfetch;

use std::cell::RefCell;
use std::path::Path;

use agent_loop::action::{ActionResult, CodeAction};

use crate::types::ToolCall;

pub(crate) use registry::{canonical_name, native_specs};

/// The services a native tool needs. Kept narrow on purpose; widened only when
/// a tool genuinely requires it (spill store, MCP catalog, subagent log).
#[derive(Clone, Copy)]
pub struct ToolCtx<'a> {
    /// The session's current directory. Every native tool that takes a byte path
    /// resolves it against this, and `resolve_within` canonicalizes it before
    /// the containment compare. Unchanged by the root-policy land.
    pub work_dir: &'a Path,
    /// the whole root policy — current directory, attached roots and
    /// exploration scope as one value. Borrowed, not copied, so a tool can ask
    /// the policy for a resolution ([`RootPolicy::resolve`]) instead of
    /// re-deriving one from `work_dir`, and cannot end up with a scope the
    /// session does not hold. No `execute_native` arm reads it on this land.
    pub roots: &'a crate::host::RootPolicy,
    pub mcp: &'a mcp::McpCatalog,
    /// The LSP transport, interior-mutable because a request borrows it mutably
    /// while tool execution itself only has `&ToolCtx`.
    pub lsp: &'a RefCell<Box<dyn lsp::LspTransport>>,
    /// The sandbox policy applied to shell spawn before execution.
    pub sandbox: sandbox::SandboxPolicy,
    /// The approval mode this session resolved to, carried as a name so a tool
    /// that opens a nested session ([`Plan::Spawn`]) inherits the parent's
    /// authority instead of minting its own. A child can therefore never be
    /// wider than the session that spawned it.
    pub named: crate::approvals::NamedMode,
    /// INTENT-W43: the deployment this session runs under, borrowed from the
    /// session, and the authority that admits it. A tool that opens a nested
    /// session ([`Plan::Spawn`]) installs exactly this pair, so a child runs
    /// under the parent's deployment authority — never a wider one, and, when
    /// the parent has none, never one the parent did not have.
    pub deployment: Option<&'a crate::host::CurrentDeployment>,
    pub authority: Option<&'a crate::host::DeploymentAuthority>,
    /// The lane identity a vent records and the store it appends to. Only the
    /// `vent` tool reads it; every other tool ignores it.
    pub vent: VentCtx<'a>,
}

/// The lane facts a vent record carries, borrowed from the session so the
/// record names the same identity the event log does.
#[derive(Clone, Copy)]
pub struct VentCtx<'a> {
    /// The harness store directory (`$TELOS_HARNESS_DIR` by default).
    pub dir: &'a Path,
    pub session_id: &'a str,
    /// The fleet task id the lane was dispatched under, from the launch
    /// environment (`TELOS_TASK_ID` / `OPERATELY_TASK_ID`) when it exported
    /// one. The launch record the worker spawn writes is read first; this is
    /// the fallback. It is the string the coordinator's status pass looks a
    /// vent up by, so it is the key.
    pub task_id: Option<&'a str>,
    pub turn: u64,
    pub agent: &'a str,
    /// The session's event log, recorded so a coordinator can reach the
    /// transcript a vent came from.
    pub transcript_path: &'a Path,
}

/// A validated tool call: an `agent_loop` action executed by [`ToolRunner`], or
/// a native op Intent implements itself. Both travel the same funnel.
///
/// [`ToolRunner`]: agent_loop::action::ToolRunner
#[derive(Debug)]
pub enum Plan {
    Action(CodeAction),
    BindTask(bind_task::BindTaskRequest),
    Read(read::ReadRequest),
    Edit(edit::EditRequest),
    Grep(grep::GrepRequest),
    Patch(patch::PatchRequest),
    Mcp(mcp::McpCall),
    Lsp(lsp::LspRequest),
    Spawn(subagent::SpawnRequest),
    Note(notes::NotesRequest),
    Schedule(schedule::ScheduleRequest),
    Memory(memory::MemoryRequest),
    Vent(vent::VentRequest),
    WebFetch(webfetch::FetchRequest),
}

impl Plan {
    /// The paths a plan will touch, for the path-jail check. Shell commands are
    /// covered by TRUST #5 (spawn), not by the path jail; MCP arguments are the
    /// server's contract, not a byte path this process resolves.
    pub fn paths(&self) -> Vec<String> {
        match self {
            Plan::Action(action) => action_paths(action),
            Plan::Read(req) => req.paths.clone(),
            Plan::Edit(req) => vec![req.path.clone()],
            Plan::Grep(req) => vec![req.root.clone()],
            Plan::Patch(req) => vec![req.path.clone()],
            Plan::Lsp(req) => vec![req.path.clone()],
            Plan::Note(req) => vec![req.doc.clone()],
            // A fetch resolves a URL, not a byte path in the work dir, so the
            // path jail has nothing to contain.
            Plan::Mcp(_)
            | Plan::BindTask(_)
            | Plan::Spawn(_)
            | Plan::Schedule(_)
            | Plan::Memory(_)
            | Plan::Vent(_)
            | Plan::WebFetch(_) => Vec::new(),
        }
    }
}

fn action_paths(action: &CodeAction) -> Vec<String> {
    match action {
        CodeAction::Read { paths } => paths.clone(),
        CodeAction::Write { path, .. } => vec![path.clone()],
        CodeAction::Edit { path, .. } => vec![path.clone()],
        CodeAction::Glob { root, .. } => vec![root.clone()],
        CodeAction::Grep { root, .. } => vec![root.clone()],
        CodeAction::Bash { .. } | CodeAction::Think { .. } => Vec::new(),
    }
}

/// Validate `(name, args)` into a [`Plan`]. Failures are typed strings that the
/// funnel turns into a denial — never a panic (no `unwrap` on library paths).
/// The MCP catalog is consulted only after the native names, so a registered
/// `server_tool` can never shadow a native tool.
pub(crate) fn plan(call: &ToolCall, mcp: &mcp::McpCatalog) -> Result<Plan, String> {
    registry::plan(call, mcp)
}

/// The one toolset: native specs plus the MCP catalog's, in a fixed order
/// (`docs/ARCHITECTURE.md` §12). A namespacing bug that produced a duplicate
/// name would be visible here; `specs_are_unique` guards it in tests.
pub(crate) fn all_specs(
    toolset: crate::types::Toolset,
    mcp: &mcp::McpCatalog,
) -> Vec<crate::types::ToolSpec> {
    let mut specs = native_specs(toolset);
    specs.extend(mcp.specs(toolset));
    specs
}

/// Run a validated native op. Actions are executed by the caller
/// ([`crate::host::run_tool_once`]) so the one `ToolRunner` site stays there.
///
/// Returns the tool result plus an optional event the funnel appends (the
/// `notes` tool's `note` event). A native op that emits nothing returns `None`.
pub(crate) fn execute_native(
    op: Plan,
    ctx: &ToolCtx,
) -> (ActionResult, Option<crate::types::EventKind>) {
    let result = match op {
        Plan::BindTask(req) => bind_task::run(&req),
        Plan::Read(req) => read::run(&req, ctx.work_dir),
        Plan::Edit(req) => edit::run(&req, ctx.work_dir),
        Plan::Grep(req) => grep::run(&req, ctx.work_dir),
        Plan::Patch(req) => patch::run(&req, ctx.work_dir),
        Plan::Lsp(req) => {
            let mut transport = ctx.lsp.borrow_mut();
            lsp::run(&req, ctx.work_dir, &mut **transport)
        }
        Plan::Mcp(call) => mcp::execute(&call),
        Plan::Spawn(req) => {
            subagent::run(&req, ctx.work_dir, ctx.named, ctx.deployment, ctx.authority)
        }
        Plan::Note(req) => return notes::run(&req, ctx.work_dir),
        Plan::Schedule(req) => return schedule::run(&req),
        Plan::Memory(req) => return memory::run(&req, ctx.work_dir),
        Plan::Vent(req) => return vent::run(&req, ctx),
        Plan::WebFetch(req) => webfetch::run(&req),
        Plan::Action(_) => ActionResult {
            ok: false,
            data: String::new(),
            error: Some("internal: action plans are executed by the funnel".into()),
        },
    };
    (result, None)
}

/// The canonical failure result for a denied tool call.
pub(crate) fn denied(reason: String) -> ActionResult {
    ActionResult {
        ok: false,
        data: String::new(),
        error: Some(reason),
    }
}

/// The canonical shell tool name; `bash` is its W01 alias and MUST NOT enter
/// the wire array (`docs/ARCHITECTURE.md` §12).
pub(crate) const SHELL_TOOL: &str = "shell";

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::Toolset;

    #[test]
    fn specs_are_unique_across_native_and_mcp() {
        let mut catalog = mcp::McpCatalog::new();
        let schema = serde_json::json!({"type": "object", "properties": {}});
        catalog
            .register("mock", "read", "d", schema.clone())
            .expect("namespaced registration");
        catalog
            .register("mock", "ping", "d", schema)
            .expect("namespaced registration");
        let specs = all_specs(Toolset::Coding, &catalog);
        let total = specs.len();
        let mut names: Vec<&str> = specs.iter().map(|s| s.name.as_str()).collect();
        names.sort_unstable();
        names.dedup();
        assert_eq!(
            names.len(),
            total,
            "the one wire array MUST NOT advertise a duplicate tool name"
        );
    }
}
