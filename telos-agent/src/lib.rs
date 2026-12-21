//! The evolvable harness: a headless agent loop over `agent-loop`'s action
//! vocabulary, with a pluggable policy (scripted for tests/M0, HTTP model later).
//!
//! Everything the search may edit lives in this crate and `prompts/`.

mod agent_error;
pub mod approvals;
pub mod atif_v2;
pub mod conversation;
pub mod cost;
pub mod emission;
pub mod eventlog;
mod eventlog_record;
pub mod host;
pub mod jobs;
pub mod memory;
pub mod model_loop;
pub mod model_switch;
pub mod orchestrate;
pub use telos_core::payloads;
pub mod policy;
pub mod prompt;
pub mod providers;
pub mod resume_context;
pub mod seam;
pub mod tools;
pub mod transcript;
pub mod types;

pub use eventlog::EventLog;
pub use host::SessionHost;
pub use model_switch::{
    active_eval_holder, is_process_alive, BreakPrice, BreakPricer, EvalClosedEvent, EvalGuard,
    EvalHolder, EvalJob, EvalMarkerEvent, EvalReclaimEvent, LocalPricer, ModelSwitchEvent,
    PriceError, SwitchCtx, SwitchError,
};
pub use policy::Policy;
pub use types::{
    AgentError, ApprovalMode, Event, EventKind, Host as HostBoundary, ToolCall, ToolResult,
    ToolSpec, Toolset, TurnInput, EVENT_SCHEMA_VERSION,
};

use std::path::Path;

use anyhow::Context;

/// Run one task to completion under a scripted policy, writing `events.jsonl`
/// in the versioned `eventlog` v0 format (the same format the model loop
/// writes) so every trial archive is replayable by [`eventlog::replay`]. The
/// scripted harness reaches tools through the one dispatch seam, so the
/// approval boundary and the `single_dispatch` gate hold on both paths.
/// Returns the number of tool calls made.
///
/// `seed` is kept for signature stability: the scripted policy is fully
/// deterministic and does not use it (the W01 policy has no RNG).
/// The mode is a per-invocation choice, not a constant of this function: a
/// caller that wants [`ApprovalMode::Sovereign`] names it
/// ([`approvals::NamedMode::new`]), and a caller that names nothing runs under
/// [`ApprovalMode::default`] = `Guarded`. The resolution is the same
/// [`approvals::mode_for_invocation`] the host constructors use, so a scripted
/// session and a model session resolve alike.
#[allow(clippy::too_many_arguments)]
pub fn run_scripted(
    work_dir: &Path,
    events_path: &Path,
    task_id: &str,
    seed: u64,
    actions: Vec<agent_loop::action::CodeAction>,
    max_tool_calls: usize,
    named: approvals::NamedMode,
) -> anyhow::Result<usize> {
    run_scripted_with_mode(
        work_dir,
        events_path,
        task_id,
        seed,
        actions,
        max_tool_calls,
        approvals::mode_for_invocation(ApprovalMode::default(), named),
    )
}

/// [`run_scripted`] with an explicit approval mode, so a scripted evaluation
/// can be bounded the same way a model session is (used by the boundary test).
pub fn run_scripted_with_mode(
    work_dir: &Path,
    events_path: &Path,
    task_id: &str,
    seed: u64,
    actions: Vec<agent_loop::action::CodeAction>,
    max_tool_calls: usize,
    mode: ApprovalMode,
) -> anyhow::Result<usize> {
    run_scripted_with_sandbox(
        work_dir,
        events_path,
        task_id,
        seed,
        actions,
        max_tool_calls,
        mode,
        tools::sandbox::SandboxPolicy::None,
    )
}

/// The scripted policy uses the same host and dispatch funnel, with an explicit
/// shell policy for evaluation trials.
#[allow(clippy::too_many_arguments)]
pub fn run_scripted_with_sandbox(
    work_dir: &Path,
    events_path: &Path,
    task_id: &str,
    _seed: u64,
    actions: Vec<agent_loop::action::CodeAction>,
    max_tool_calls: usize,
    mode: ApprovalMode,
    sandbox: tools::sandbox::SandboxPolicy,
) -> anyhow::Result<usize> {
    use types::{
        EventKind, SessionFinished, SessionOutcome, Toolset, TurnFinish, TurnFinished, TurnInput,
        TurnStarted,
    };

    std::fs::create_dir_all(work_dir).context("create work dir")?;
    // Absolute work dir: the session jails relative paths under it and wraps
    // bash with `cd`, so the process cwd is never touched.
    let work_dir = std::fs::canonicalize(work_dir).context("canonicalize work dir")?;
    let mut host = SessionHost::open(
        events_path,
        &work_dir,
        "script/recorded",
        approvals::NamedMode::new(Some(mode)),
        Toolset::Coding,
        task_id,
        None,
    )
    .context("open scripted session")?;
    host.set_sandbox(sandbox);
    // INTENT-W43: the scripted harness names the contract it runs under, derived
    // by the controller from the running process's own identity. Without a
    // current deployment the W44 seam refuses every dispatch, so a scripted
    // session would execute nothing.
    let (deployment, authority) = host::DeploymentController::current()
        .context("derive the scripted session's deployment authority")?;
    host.set_deployment(deployment, authority);
    host.append(EventKind::TurnStarted(TurnStarted {
        turn: 0,
        input: TurnInput::Scheduled {
            job: task_id.to_string(),
        },
    }))
    .map_err(|e| anyhow::anyhow!("{e}"))?;

    let mut calls = 0usize;
    let mut capped = false;
    for action in actions {
        if calls >= max_tool_calls {
            capped = true;
            break;
        }
        let call = host::action_to_call(&action, format!("call_{}", calls + 1), &work_dir);
        seam::dispatch(&mut host, &call, 0)?;
        calls += 1;
    }
    host.append(EventKind::TurnFinished(TurnFinished {
        turn: 0,
        reason: if capped {
            TurnFinish::Cap
        } else {
            TurnFinish::Complete
        },
    }))
    .map_err(|e| anyhow::anyhow!("{e}"))?;
    host.append(EventKind::SessionFinished(SessionFinished {
        turns: 1,
        outcome: if capped {
            SessionOutcome::Error
        } else {
            SessionOutcome::Complete
        },
    }))
    .map_err(|e| anyhow::anyhow!("{e}"))?;
    Ok(calls)
}
