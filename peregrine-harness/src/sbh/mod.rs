//! SBH (Storage Ballast Helper) — Peregrine-native port of Dicklesworthstone's
//! `storage_ballast_helper` Go CLI, subsumed into Peregrine's own substrate.
//!
//! Surface here is the destructive-action guard, scoring, and a credential-
//! plane `.kvlog` AOF decision record. The syndesi-side daemon / TUI /
//! scheduled-clean surface is not ported (those live at the `syndesi`
//! binary, not at the agent CLI). What you get from `peregrine sbh`:
//!
//! - `peregrine sbh status`        — current disk pressure + last-N guard
//!   decisions, on a worktree-local `.ptyktos/` state dir.
//! - `peregrine sbh scan <path>`   — score the directory tree under `<path>`.
//! - `peregrine sbh clean <paths>` — run the destructive-action guard over a
//!   list of candidate paths.
//! - `peregrine sbh lease add|rm`  — mark a path as off-limits to the guard.

pub mod decision_record;
pub mod deletion;
pub mod errors;
pub mod hash;
pub mod patterns;
pub mod scoring;
pub mod walker;

pub use decision_record::{AofSink, DecisionRecordSink, MemorySink, NoopSink};
pub use deletion::{
	DataLossExposure, DeletionConfig, DeletionExecutor, DeletionOutcome, DeletionReport,
	assess_data_loss, create_snapshot_branch,
};
pub use errors::{Result, SbhError};
pub use patterns::{ArtifactCategory, classify, is_obvious_build_artifact_basename};
pub use scoring::{
	MIN_FOR_AUTO, MIN_FOR_REVIEW, ScoreFactors, Verdict, classify as classify_score,
};
pub use walker::{WalkResult, WalkerConfig, walk};
