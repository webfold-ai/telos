//! `ModeProfile` as data (`docs/ARCHITECTURE.md` §3).
//!
//! `workspace | companion` is the only mode switch in Intent, and it is a data
//! switch: the profile selects the toolset, approval mode, sandbox, context
//! policy and surface, and the one loop reads those fields. There is no
//! `match mode` in the loop — a caller that wants different behavior changes
//! the profile, not the loop.
//!
//! Both modes open the SAME [`SessionHost`], write the SAME session records,
//! and dispatch tools through the SAME pipeline; the profile is the only
//! difference.

use std::path::Path;

use anyhow::Context;

use telos_agent::types::Toolset;
use telos_agent::SessionHost;

use crate::scheduler::{SchedulerCaps, MAX_DUE};

/// The two modes. A mode names a profile, it does not fork the loop.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Workspace,
    Companion,
}

/// The context/compaction policy a mode carries. The thresholds are data the
/// context layer consumes; the loop never reads them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ContextPolicy {
    /// Turns before the context ladder is allowed to compact.
    pub compaction_after_turns: u32,
    /// Provider prompt-cache discipline: freeze the prefix for the run.
    pub frozen_prefix: bool,
    /// Whether companion memory sources are in scope (W10 owns the sources).
    pub memory_sources: bool,
}

/// The surface a mode renders through. Surfaces are summoned views; a profile
/// never installs persistent TUI chrome (`docs/AESTHETIC.md`, calm law).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Surface {
    /// The coding TUI (workspace).
    CodingTui,
    /// A scriptable dashboard plus channels (companion). No persistent chrome.
    Dashboard,
}

/// The one mode descriptor. Every field is data; nothing here branches the
/// loop.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ModeProfile {
    pub mode: Mode,
    pub toolset: Toolset,
    pub sandbox: telos_agent::tools::sandbox::SandboxPolicy,
    pub context: ContextPolicy,
    /// `Some` only in companion mode: cron/heartbeat jobs are a mode capability,
    /// not a second loop (`docs/ARCHITECTURE.md` §3).
    pub scheduler: Option<SchedulerCaps>,
    pub surface: Surface,
}

impl ModeProfile {
    /// Workspace: a session bound to a git worktree, coding tools, no scheduler.
    pub const fn workspace() -> Self {
        Self {
            mode: Mode::Workspace,
            toolset: Toolset::Coding,
            sandbox: telos_agent::tools::sandbox::SandboxPolicy::None,
            context: ContextPolicy {
                compaction_after_turns: 24,
                frozen_prefix: true,
                memory_sources: false,
            },
            scheduler: None,
            surface: Surface::CodingTui,
        }
    }

    /// Companion: a long-lived per-host daemon with `schedule`/companion tools
    /// and a scheduler. Same loop, same records, same pipeline.
    pub const fn companion() -> Self {
        Self {
            mode: Mode::Companion,
            toolset: Toolset::Companion,
            sandbox: telos_agent::tools::sandbox::SandboxPolicy::None,
            context: ContextPolicy {
                compaction_after_turns: 48,
                frozen_prefix: true,
                memory_sources: true,
            },
            scheduler: Some(SchedulerCaps { max_due: MAX_DUE }),
            surface: Surface::Dashboard,
        }
    }

    /// The profile's mode, for surfaces and status output. The loop MUST NOT
    /// consult this; it reads the individual fields instead.
    pub const fn mode(&self) -> Mode {
        self.mode
    }

    /// Open a fresh session under this profile. Both modes take this path: the
    /// profile is the only difference, so the record and pipeline are shared.
    pub fn open(
        &self,
        named: telos_agent::approvals::NamedMode,
        log_path: &Path,
        work_dir: &Path,
        model: &str,
        session_id: &str,
    ) -> anyhow::Result<SessionHost> {
        let mut host = SessionHost::open(
            log_path,
            work_dir,
            model,
            named,
            self.toolset,
            session_id,
            None,
        )
        .context("open profile session")?;
        host.set_sandbox(self.sandbox);
        // INTENT-W43: the profile is a data switch, not an authority switch, so
        // both modes take the same production pair from the controller —
        // `DeploymentController::current`, the route
        // `run_scripted_with_sandbox` uses. Cost: one read of the running
        // executable's bytes plus one SHA-256 over them, per open
        // (O(|exe|) bytes read, one hash); `ContractIdentity::current` resolves
        // the program component, so this is not O(1) in the program size.
        let (deployment, authority) = telos_agent::host::DeploymentController::current()
            .context("derive the profile session's deployment authority")?;
        host.set_deployment(deployment, authority);
        Ok(host)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn companion_selects_companion_tools_and_a_scheduler() {
        let companion = ModeProfile::companion();
        assert_eq!(companion.mode(), Mode::Companion);
        assert_eq!(companion.toolset, Toolset::Companion);
        assert_eq!(companion.surface, Surface::Dashboard);
        assert!(companion.scheduler.is_some());
        assert!(companion.context.memory_sources);
    }

    #[test]
    fn workspace_selects_coding_tools_and_no_scheduler() {
        let workspace = ModeProfile::workspace();
        assert_eq!(workspace.mode(), Mode::Workspace);
        assert_eq!(workspace.toolset, Toolset::Coding);
        assert_eq!(workspace.surface, Surface::CodingTui);
        assert!(workspace.scheduler.is_none());
    }
}
