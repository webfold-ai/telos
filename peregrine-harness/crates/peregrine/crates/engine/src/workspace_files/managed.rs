//! Host-only enrollment for the ordinary editor save RPC. No wire request can
//! select an actor, scope, ticket, root, or coordination directory.

use std::path::{Path, PathBuf};

use telos_harness::workspace::{Actor, Coordinator};

use super::WorkspaceFilesError;

/// One host-authorized live root and lease. The host authenticates the task and
/// agent and obtains the ticket from the SAME Coordinator before enrollment.
/// Identifiers are not credentials. Do not construct this from editor RPC args.
/// Multiple services may share a coordinator directory in one OS lock domain;
/// divergent worktree indexes under the same scope are not supported upstream.
#[derive(Clone)]
pub struct ManagedWorkspaceWriter {
	coordinator: Coordinator,
	actor:       Actor,
	ticket:      u64,
	root:        PathBuf,
}

impl ManagedWorkspaceWriter {
	pub fn new(
		coordinator: Coordinator,
		actor: Actor,
		ticket: u64,
		authorized_root: &Path,
	) -> Result<Self, WorkspaceFilesError> {
		if actor.task.trim().is_empty() || actor.agent.trim().is_empty() {
			return Err(WorkspaceFilesError::Authorization(
				"managed editor writes require a host-bound task and agent".into(),
			));
		}
		let root = authorized_root
			.canonicalize()
			.map_err(|error| WorkspaceFilesError::Io(error.to_string()))?;
		Ok(Self { coordinator, actor, ticket, root })
	}

	pub(super) fn write(
		&self,
		resolved_root: &Path,
		path: &str,
		old: &[u8],
		new: &[u8],
	) -> Result<(), WorkspaceFilesError> {
		if resolved_root != self.root {
			return Err(WorkspaceFilesError::Authorization(
				"managed editor lease belongs to a different checkout".into(),
			));
		}
		if !path.ends_with(".rs") {
			return Err(WorkspaceFilesError::Unsupported(
				"managed editor writes currently support exact Rust replacements only".into(),
			));
		}
		let old = std::str::from_utf8(old).map_err(|_| {
			WorkspaceFilesError::Unsupported("managed editor writes require UTF-8 source".into())
		})?;
		let new = std::str::from_utf8(new).map_err(|_| {
			WorkspaceFilesError::Unsupported("managed editor writes require UTF-8 output".into())
		})?;
		// This is the ONLY mutation. Telos holds its interprocess writer lock
		// through lease/index/digest validation, durable intent, rename and commit.
		self
			.coordinator
			.edit(&self.actor, self.ticket, &self.root, path, old, new, chrono::Utc::now().timestamp())
			.map_err(|error| {
				WorkspaceFilesError::Authorization(format!("managed editor write refused: {error}"))
			})?;
		Ok(())
	}
}
