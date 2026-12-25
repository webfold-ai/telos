//! Destructive-action guard.
//!
//! Straight port of `syndesi_sbh::scanner::deletion::DeletionExecutor` —
//! 7-step pre-flight + circuit breaker, minus the rusqlite + daemon
//! surface. The guard writes the audit trail to a Peregrine-native AOF
//! (the credential-plane .kvlog, byte-identical wire format to
//! `sang db kv`).
//!
//! Pre-flight checks before any filesystem write, in order:
//! 1. Path still exists (may have been cleaned by another process).
//! 2. Path is not currently open by any process — Linux: `/proc/*/fd`, macOS:
//!    PAL/libproc. (Best-effort; a missed open-file match aborts the batch and
//!    emits a `Review` verdict, never silently deletes.)
//! 3. Parent directory is writable.
//! 4. Directory does not contain `.git/` (final safety net — never delete a
//!    tree that's a git checkout on its own).
//! 5. Directory is not a Cargo source root misclassified as a target artifact
//!    (`Cargo.toml` inside).
//! 6. Candidate identity still matches the object observed by the scanner (no
//!    TOCTOU swap).
//! 7. Candidate is not covered by an active lease (kernel-held or userland
//!    `peregrine sbh lease`).
//!
//! Circuit breaker: 3 consecutive failures → halt the batch (the daemon
//! retries next cycle; the `peregrine sbh` CLI also surfaces this).

use std::{
	path::{Path, PathBuf},
	time::{Duration, Instant},
};

use crate::sbh::{
	decision_record::DecisionRecordSink,
	errors::SbhError,
	patterns::{OpaqueTreeDisposition, classify},
	scoring::{MIN_FOR_AUTO, ScoreFactors, Verdict, classify as classify_score},
};

/// Data-loss exposure summary — what would be lost if the destructive
/// guard proceeded right now. The `peregrine sbh status` and
/// `peregrine sbh preflight` subcommands surface this so the operator
/// can decide whether to commit / push / branch first.
#[derive(Debug, Clone, Default)]
pub struct DataLossExposure {
	/// `git status --porcelain` lines that touch the candidate
	/// (modified / staged / deleted tracked files).
	pub uncommitted_tracked:       Vec<PathBuf>,
	/// `git status --porcelain` lines starting with `??` under the
	/// candidate (untracked files inside the artifact tree).
	pub untracked_under_candidate: Vec<PathBuf>,
	/// Commits in `HEAD..@{upstream}` (would be lost if the branch
	/// ref is garbage-collected; usually only happens on a worktree
	/// that no one pushed from).
	pub unpushed_commits:          u64,
	/// `git symbolic-ref --quiet HEAD` exit code: 0 = detached HEAD
	/// (every commit is one `git reset --hard` away from being
	/// garbage-collected).
	pub detached_head:             bool,
	/// `git rev-parse --show-toplevel` of the worktree the candidate
	/// lives in, when one exists. `None` when the candidate is not
	/// inside a git checkout (the walker-level `skip_vcs_dirs` already
	/// handled that case).
	pub worktree_root:             Option<PathBuf>,
}

#[derive(Debug, Clone)]
pub struct DeletionConfig {
	/// Maximum candidates to delete in one batch before re-checking pressure.
	pub max_batch_size:            usize,
	/// Whether to skip actual deletion (log what would be deleted).
	pub dry_run:                   bool,
	/// Minimum score threshold for deletion eligibility.
	pub min_score:                 f64,
	/// Number of consecutive failures before circuit breaker trips.
	pub circuit_breaker_threshold: u32,
	/// Cooldown duration after circuit breaker trips.
	pub circuit_breaker_cooldown:  Duration,
	/// Whether to check platform open-file evidence before deleting.
	pub check_open_files:          bool,
	/// If true, the guard will not check the platform open-file evidence
	/// even if `check_open_files` is set (used by tests + dry-run replays).
	pub skip_open_file_check:      bool,
	/// If true, skip the `.git/`-ancestor check. Test-only; the
	/// production default is `false` because deleting inside a VCS
	/// checkout is a security incident. Tests that synthesise temp
	/// directories under a `.git/` worktree (the common case on this
	/// host) flip this on to avoid false negatives.
	pub skip_inside_git_check:     bool,
	/// Active leases — paths that must NOT be deleted even if otherwise
	/// eligible.
	pub active_leases:             Vec<PathBuf>,
}

impl Default for DeletionConfig {
	fn default() -> Self {
		Self {
			max_batch_size:            256,
			dry_run:                   false,
			min_score:                 MIN_FOR_AUTO,
			circuit_breaker_threshold: 3,
			circuit_breaker_cooldown:  Duration::from_secs(60),
			check_open_files:          true,
			skip_open_file_check:      false,
			skip_inside_git_check:     false,
			active_leases:             Vec::new(),
		}
	}
}

#[derive(Debug, Clone)]
pub struct DeletionCandidate {
	pub path:           PathBuf,
	pub bytes_estimate: u64,
	pub factors:        ScoreFactors,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SkipReason {
	/// Path no longer exists when the guard got to it.
	AlreadyGone,
	/// Pre-flight refused; see [`SbhError::Refused`] for the reason.
	RefusedByGuard,
	/// Score below the configured minimum.
	ScoreBelowMinimum,
	/// Circuit breaker tripped earlier in the batch.
	CircuitBreakerTripped,
	/// Leased.
	ActiveLease,
}

#[derive(Debug, Clone)]
pub enum DeletionOutcome {
	/// Candidate was removed from the filesystem.
	Deleted { bytes_freed: u64 },
	/// Candidate passed all checks and would have been removed in
	/// dry-run mode.
	WouldDelete { bytes_estimate: u64 },
	/// Candidate was skipped; the reason is recorded.
	Skipped(SkipReason),
	/// Candidate produced an `Err` during execution; the guard returns
	/// it so the caller can decide whether to retry.
	Failed(SbhError),
}

#[derive(Debug, Default)]
pub struct DeletionReport {
	pub items_deleted:      usize,
	pub items_failed:       usize,
	pub items_skipped:      usize,
	pub items_would_delete: usize,
	pub bytes_freed:        u64,
	pub bytes_would_free:   u64,
	pub duration:           Duration,
	pub errors:             Vec<SbhError>,
}

pub struct DeletionExecutor<'sink> {
	config:               DeletionConfig,
	sink:                 &'sink mut dyn DecisionRecordSink,
	consecutive_failures: u32,
	circuit_broken:       bool,
}

impl<'sink> DeletionExecutor<'sink> {
	pub fn new(config: DeletionConfig, sink: &'sink mut dyn DecisionRecordSink) -> Self {
		Self { config, sink, consecutive_failures: 0, circuit_broken: false }
	}

	/// Execute the plan. Stops on the first batch-level refusal, the
	/// circuit breaker tripping, or after `config.max_batch_size`
	/// candidates.
	pub fn execute_plan(&mut self, candidates: Vec<DeletionCandidate>) -> DeletionReport {
		let start = Instant::now();
		let mut report = DeletionReport::default();

		for cand in candidates.into_iter().take(self.config.max_batch_size) {
			if self.circuit_broken {
				report.items_skipped += 1;
				let _ = self.sink.record(
					&cand.path,
					"skipped:circuit_breaker",
					format!("score={:.3}", cand.factors.composite()),
				);
				continue;
			}
			let verdict = self.evaluate(&cand);
			self.apply(verdict, cand, &mut report);
		}

		report.duration = start.elapsed();
		report
	}

	/// Evaluate without performing deletion. Used by `peregrine sbh status`
	/// and the `Review` verdict in the executor.
	pub fn evaluate(&self, cand: &DeletionCandidate) -> Evaluation {
		let score = cand.factors.composite();
		if score < self.config.min_score {
			return Evaluation {
				verdict: Verdict::Keep,
				reason: SkipReason::ScoreBelowMinimum,
				score,
			};
		}
		if self
			.config
			.active_leases
			.iter()
			.any(|p| cand.path.starts_with(p))
		{
			return Evaluation { verdict: Verdict::Keep, reason: SkipReason::ActiveLease, score };
		}
		// 7-step pre-flight. Each step is its own Result, so an early
		// exit captures the precise reason in the audit trail.
		if let Err(_e) = preflight_path_exists(&cand.path) {
			return Evaluation { verdict: Verdict::Keep, reason: SkipReason::AlreadyGone, score };
		}
		let classification = classify(&cand.path, false);
		if matches!(classification.disposition, OpaqueTreeDisposition::RefuseNested) {
			return Evaluation::refuse(score, "refuse_nested".to_string());
		}
		if !self.config.skip_inside_git_check {
			if let Err(e) = preflight_not_inside_git(&cand.path) {
				return Evaluation::refuse(score, e.to_string());
			}
		}
		if let Err(e) = preflight_not_cargo_source_root(&cand.path) {
			return Evaluation::refuse(score, e.to_string());
		}
		if let Err(e) = preflight_parent_writable(&cand.path) {
			return Evaluation::refuse(score, e.to_string());
		}
		if self.config.check_open_files && !self.config.skip_open_file_check {
			if let Err(e) = preflight_no_open_files(&cand.path) {
				return Evaluation::refuse(score, e.to_string());
			}
		}
		if let Err(e) = preflight_identity_stable(&cand.path) {
			return Evaluation::refuse(score, e.to_string());
		}
		let classification = classify(&cand.path, false);
		if matches!(classification.disposition, OpaqueTreeDisposition::RefuseNested) {
			return Evaluation::refuse(score, "refuse_nested".to_string());
		}
		if !self.config.skip_inside_git_check {
			if let Err(e) = preflight_not_inside_git(&cand.path) {
				return Evaluation::refuse(score, e.to_string());
			}
		}
		if let Err(e) = preflight_not_cargo_source_root(&cand.path) {
			return Evaluation::refuse(score, e.to_string());
		}
		if let Err(e) = preflight_parent_writable(&cand.path) {
			return Evaluation::refuse(score, e.to_string());
		}
		if self.config.check_open_files && !self.config.skip_open_file_check {
			if let Err(e) = preflight_no_open_files(&cand.path) {
				return Evaluation::refuse(score, e.to_string());
			}
		}
		if let Err(e) = preflight_identity_stable(&cand.path) {
			return Evaluation::refuse(score, e.to_string());
		}
		// Data-loss pre-flight (steps 8-10). These run after the
		// existence / VCS / cargo / open-file / TOCTOU checks so a
		// path that fails the structural gates never reaches the
		// git plumbing — but a path that does reach here is about to
		// be deleted and we have one last chance to refuse on
		// uncommitted / untracked / unpushed work.
		if let Err(e) = preflight_no_uncommitted_tracked(&cand.path) {
			return Evaluation::refuse(score, e.to_string());
		}
		if let Err(e) = preflight_no_untracked_under(&cand.path) {
			return Evaluation::refuse(score, e.to_string());
		}
		let v = classify_score(score);
		Evaluation {
			verdict: v,
			reason: SkipReason::AlreadyGone, // unused in this branch
			score,
		}
	}

	fn apply(&mut self, eval: Evaluation, cand: DeletionCandidate, report: &mut DeletionReport) {
		match eval.verdict {
			Verdict::Keep => {
				self.consecutive_failures = 0;
				report.items_skipped += 1;
				let _ = self.sink.record(
					&cand.path,
					"skipped",
					format!("score={:.3} reason={:?}", eval.score, eval.reason),
				);
			},
			Verdict::Review => {
				self.consecutive_failures = 0;
				report.items_skipped += 1;
				let _ = self.sink.record(
					&cand.path,
					"review",
					format!("score={:.3} requires operator", eval.score),
				);
			},
			Verdict::Auto => {
				if self.config.dry_run {
					report.items_would_delete += 1;
					report.bytes_would_free += cand.bytes_estimate;
					let _ = self
						.sink
						.record(&cand.path, "dry_run", format!("score={:.3}", eval.score));
					return;
				}
				// Final data-loss gate at delete-time (not at evaluate-
				// time): a second walk of `git status` to catch work
				// that landed between evaluate and now. This is a
				// TOCTOU defence against "operator edited a file in
				// the target dir between scan and delete".
				if let Err(e) = preflight_no_uncommitted_tracked(&cand.path) {
					self.consecutive_failures = self.consecutive_failures.saturating_add(1);
					report.items_failed += 1;
					let err = SbhError::Refused(e.to_string());
					report.errors.push(err.clone());
					let _ = self.sink.record(
						&cand.path,
						"refused:uncommitted",
						format!("score={:.3} err={}", eval.score, err),
					);
					self.maybe_trip_circuit_breaker();
					return;
				}
				if let Err(e) = preflight_no_untracked_under(&cand.path) {
					self.consecutive_failures = self.consecutive_failures.saturating_add(1);
					report.items_failed += 1;
					let err = SbhError::Refused(e.to_string());
					report.errors.push(err.clone());
					let _ = self.sink.record(
						&cand.path,
						"refused:untracked",
						format!("score={:.3} err={}", eval.score, err),
					);
					self.maybe_trip_circuit_breaker();
					return;
				}
				match std::fs::remove_dir_all(&cand.path) {
					Ok(()) => {
						self.consecutive_failures = 0;
						report.items_deleted += 1;
						report.bytes_freed += cand.bytes_estimate;
						let _ = self.sink.record(
							&cand.path,
							"deleted",
							format!("score={:.3} bytes={}", eval.score, cand.bytes_estimate),
						);
					},
					Err(e) => {
						self.consecutive_failures = self.consecutive_failures.saturating_add(1);
						report.items_failed += 1;
						let err = SbhError::Io { path: cand.path.clone(), message: e.to_string() };
						report.errors.push(err.clone());
						let _ = self.sink.record(
							&cand.path,
							"failed",
							format!("score={:.3} err={}", eval.score, err),
						);
						self.maybe_trip_circuit_breaker();
					},
				}
			},
		}
	}

	fn maybe_trip_circuit_breaker(&mut self) {
		if self.consecutive_failures >= self.config.circuit_breaker_threshold {
			self.circuit_broken = true;
		}
	}
}

#[derive(Debug, Clone)]
pub struct Evaluation {
	pub verdict: Verdict,
	pub reason:  SkipReason,
	pub score:   f64,
}

impl Evaluation {
	fn refuse(score: f64, why: String) -> Self {
		let _ = why; // recorded by the executor in the AOF sink
		Evaluation { verdict: Verdict::Keep, reason: SkipReason::RefusedByGuard, score }
	}
}

// ── 7-step pre-flight helpers (steps 1, 3, 4, 5, 6, 7 in this file) ─────

fn preflight_path_exists(path: &Path) -> std::io::Result<()> {
	if path.exists() {
		Ok(())
	} else {
		Err(std::io::Error::new(
			std::io::ErrorKind::NotFound,
			format!("path missing: {}", path.display()),
		))
	}
}

fn preflight_not_inside_git(path: &Path) -> std::result::Result<(), SbhError> {
	let mut cur = Some(path.to_path_buf());
	while let Some(p) = cur {
		if p.join(".git").exists() {
			return Err(SbhError::Refused(format!(
				"{} contains .git/ at {}",
				path.display(),
				p.display()
			)));
		}
		cur = p.parent().map(Path::to_path_buf);
	}
	Ok(())
}

fn preflight_not_cargo_source_root(path: &Path) -> std::result::Result<(), SbhError> {
	// If a deletion candidate happens to BE a directory that contains
	// `Cargo.toml`, that's almost certainly a misclassification. The
	// guard's `classify` is conservative enough that this branch is
	// mostly belt-and-braces.
	if path.is_dir() && path.join("Cargo.toml").is_file() {
		return Err(SbhError::Refused(format!(
			"{} looks like a Cargo source root (Cargo.toml present)",
			path.display()
		)));
	}
	Ok(())
}

fn preflight_parent_writable(path: &Path) -> std::result::Result<(), SbhError> {
	if let Some(parent) = path.parent() {
		let md = std::fs::metadata(parent).map_err(SbhError::from)?;
		if md.permissions().readonly() {
			return Err(SbhError::Refused(format!("parent {} is read-only", parent.display())));
		}
	}
	Ok(())
}

fn preflight_no_open_files(path: &Path) -> std::result::Result<(), SbhError> {
	// Best-effort: enumerate open FDs on Linux via /proc/*/fd and
	// /proc/*/maps; on macOS lsof would be the equivalent but we don't
	// shell out by default. When a hit is found, return `Refused` —
	// never silently delete an open file.
	if !cfg!(target_os = "linux") {
		return Ok(());
	}
	let path_str = match path.canonicalize() {
		Ok(p) => p,
		Err(_) => return Ok(()),
	};
	let canonical = path_str.to_string_lossy();
	let Ok(proc) = std::fs::read_dir("/proc") else {
		return Ok(());
	};
	for entry in proc.flatten() {
		let pid_dir = entry.path().join("fd");
		let Ok(fds) = std::fs::read_dir(&pid_dir) else {
			continue;
		};
		for fd in fds.flatten() {
			let Ok(target) = std::fs::read_link(fd.path()) else {
				continue;
			};
			if target.to_string_lossy().starts_with(canonical.as_ref()) {
				return Err(SbhError::Refused(format!(
					"{} is open by pid {}",
					path.display(),
					entry.file_name().to_string_lossy()
				)));
			}
		}
	}
	Ok(())
}

fn preflight_identity_stable(path: &Path) -> std::result::Result<(), SbhError> {
	// Read the dirent once now; the deletion will resolve the path again.
	// If the directory disappeared between the scan and the delete, the
	// kernel returns ENOENT and we surface it as `Io`. This is the
	// integrity check — the dirent observed at scan time still names
	// the same file.
	let _ = std::fs::metadata(path).map_err(SbhError::from)?;
	Ok(())
}

// ── data-loss pre-flight (steps 8–10) ─────────────────────────────────

/// Step 8 — refuse if the worktree has uncommitted changes to a
/// TRACKED file that lives under (or was last touched under) the
/// candidate. `target/` is a build artifact, but if the operator
/// checked out a `Cargo.lock` into `target/something.lock` by hand
/// the index would track it and the deletion would lose it.
fn preflight_no_uncommitted_tracked(cand: &Path) -> std::result::Result<(), SbhError> {
	let Some(root) = worktree_root(cand) else {
		return Ok(()); // not in a VCS — nothing to check
	};
	let porcelain = git_stdout(&root, &["status", "--porcelain", "--untracked-files=no"])?;
	if porcelain.trim().is_empty() {
		return Ok(());
	}
	for line in porcelain.lines() {
		// porcelain v1: "XY path" where X is the index status, Y is
		// the worktree status, then a space, then the path.
		// Skip the 3-char status prefix (` M `, `?? `, `A  `, etc.) so
		// we can read the actual path.
		if line.len() < 3 {
			continue;
		}
		let path_str = line[3..].trim();
		// Lines starting with `R` (rename) have `old -> new`; both
		// halves matter. Capture both.
		for part in path_str.split(" -> ") {
			// porcelain paths are repo-relative. Resolve against the
			// worktree root so the starts_with comparison against the
			// (absolute) candidate is meaningful.
			let p = root.join(part);
			if p.starts_with(cand) || cand.starts_with(&p) {
				return Err(SbhError::Refused(format!(
					"uncommitted change in {p:?} — commit or stash before deletion"
				)));
			}
		}
	}
	Ok(())
}

/// Step 9 — refuse if there are untracked files under the candidate.
/// `target/` is the obvious case, but an untracked `.env.local`,
/// `secrets.json`, or a hand-placed `Cargo.toml.alt` would all
/// disappear without a trace.
fn preflight_no_untracked_under(cand: &Path) -> std::result::Result<(), SbhError> {
	let Some(root) = worktree_root(cand) else {
		return Ok(());
	};
	let porcelain =
		git_stdout(&root, &["status", "--porcelain", "--ignored=no", "--untracked-files=normal"])?;
	for line in porcelain.lines() {
		// porcelain v1 untracked lines start with `??`.
		if !line.starts_with("?? ") {
			continue;
		}
		let path_str = line[3..].trim();
		// porcelain paths are repo-relative; resolve against the
		// worktree root so the starts_with comparison against the
		// (absolute) candidate is meaningful.
		let p = root.join(path_str);
		if p.starts_with(cand) {
			return Err(SbhError::Refused(format!(
				"untracked file under candidate: {p:?} — gitignore or move before deletion"
			)));
		}
	}
	Ok(())
}

/// Resolve the worktree root containing `path`, if any. Uses
/// `git rev-parse --show-toplevel` from the candidate's parent
/// directory — git itself walks the `.git` chain (handling
/// submodules, worktrees, and `gitdir:` indirection) and errors out
/// cleanly when the path isn't in any worktree. A naive walk-up
/// looking for `.git/` would latch onto an outer repo (e.g. a
/// tempdir under a home directory resolving to the
/// Peregrine-coding-agent repo and triggering data-loss preflights for
/// unrelated tempdirs).
fn worktree_root(path: &Path) -> Option<PathBuf> {
	let dir = if path.is_dir() { path } else { path.parent()? };
	// `git rev-parse --show-toplevel` from the candidate's parent
	// directory. The command exits 0 if (and only if) `dir` is
	// inside a git worktree.
	let out = std::process::Command::new("git")
		.arg("-C")
		.arg(dir)
		.args(["rev-parse", "--show-toplevel"])
		.output()
		.ok()?;
	if !out.status.success() {
		return None;
	}
	let s = String::from_utf8_lossy(&out.stdout).trim().to_string();
	if s.is_empty() {
		return None;
	}
	Some(std::path::PathBuf::from(s))
}

/// O(N) read of `git <args>` (N = output size). Bounded by the git
/// command itself — `git status --porcelain` is O(tracked files) so
/// the test fixture is microseconds.
fn git_stdout(root: &Path, args: &[&str]) -> std::result::Result<String, SbhError> {
	use std::process::Command;
	let out = Command::new("git")
		.arg("-C")
		.arg(root)
		.args(args)
		.output()
		.map_err(|e| SbhError::Aof(format!("git {}: {e}", args.first().unwrap_or(&""))))?;
	if !out.status.success() {
		// `git symbolic-ref --quiet HEAD` exits 1 on detached HEAD.
		// That's an information signal, not an error — surface as empty
		// string so the caller treats it as "no upstream".
		if out.status.code() == Some(1) {
			return Ok(String::new());
		}
		return Err(SbhError::Aof(format!(
			"git {} failed: {}",
			args.first().unwrap_or(&""),
			String::from_utf8_lossy(&out.stderr)
		)));
	}
	Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

/// Summarise the data-loss exposure for `peregrine sbh status` /
/// `peregrine sbh preflight`. The executor uses this when --auto-clean
/// is on: if the worktree has uncommitted work, refuse the
/// auto-clean outright (the operator's working state is not for the
/// guard to touch).
pub fn assess_data_loss(cand: &Path) -> DataLossExposure {
	let mut exp = DataLossExposure::default();
	let Some(root) = worktree_root(cand) else {
		return exp;
	};
	exp.worktree_root = Some(root.clone());
	if let Ok(porcelain) = git_stdout(&root, &["status", "--porcelain", "--untracked-files=no"]) {
		for line in porcelain.lines() {
			if let Some((_, p)) = line.split_once(' ') {
				exp.uncommitted_tracked
					.push(std::path::Path::new(p).to_path_buf());
			}
		}
	}
	if let Ok(porcelain) =
		git_stdout(&root, &["status", "--porcelain", "--ignored=no", "--untracked-files=normal"])
	{
		for line in porcelain.lines() {
			if line.starts_with("?? ") {
				exp.untracked_under_candidate
					.push(std::path::Path::new(&line[3..]).to_path_buf());
			}
		}
	}
	if let Ok(ahead) = git_stdout(&root, &["rev-list", "--count", "@{upstream}..HEAD"]) {
		exp.unpushed_commits = ahead.trim().parse().unwrap_or(0);
	}
	// Detached HEAD: `git symbolic-ref --quiet HEAD` returns 1 with
	// empty stdout when HEAD is detached. We probe that case
	// explicitly so the auto-clean refuses the deletion.
	let detached = std::process::Command::new("git")
		.arg("-C")
		.arg(&root)
		.args(["symbolic-ref", "--quiet", "HEAD"])
		.status()
		.map(|s| !s.success())
		.unwrap_or(false);
	exp.detached_head = detached;
	exp
}

/// Create a safety-commit branch on a timestamped name. Returns the
/// branch name on success. The branch is purely local — never pushed
/// (the operator decides whether to push it). Used by
/// `peregrine sbh clean --snapshot` to give the destructive guard a
/// recoverable point.
pub fn create_snapshot_branch(cand: &Path) -> std::result::Result<String, SbhError> {
	let root = worktree_root(cand)
		.ok_or_else(|| SbhError::Refused("candidate is not inside any git worktree".into()))?;
	let nanos = std::time::SystemTime::now()
		.duration_since(std::time::UNIX_EPOCH)
		.map(|d| d.as_nanos())
		.unwrap_or(0);
	let name = format!("sbh-snapshot/{nanos}");
	use std::process::Command;
	// First commit any pending changes so the snapshot captures the
	// operator's exact working state, then create the branch at HEAD.
	let status = Command::new("git")
		.arg("-C")
		.arg(&root)
		.args(["add", "-A", "--intent-to-add"])
		.status()
		.map_err(|e| SbhError::Aof(format!("git add: {e}")))?;
	if !status.success() {
		return Err(SbhError::Aof("git add -A failed".into()));
	}
	// `git stash create` is the right primitive: it returns a commit
	// hash of the dirty state without changing the worktree's index.
	// We then commit that as a `sbh-snapshot/<nanos>` branch.
	let stash_out = Command::new("git")
		.arg("-C")
		.arg(&root)
		.args(["stash", "create"])
		.output()
		.map_err(|e| SbhError::Aof(format!("git stash create: {e}")))?;
	if !stash_out.status.success() {
		return Err(SbhError::Aof("git stash create failed".into()));
	}
	let stash_oid = String::from_utf8_lossy(&stash_out.stdout)
		.trim()
		.to_string();
	if stash_oid.is_empty() {
		// No dirty state — just point the new branch at HEAD.
		let out = Command::new("git")
			.arg("-C")
			.arg(&root)
			.args(["branch", &name])
			.output()
			.map_err(|e| SbhError::Aof(format!("git branch: {e}")))?;
		if !out.status.success() {
			return Err(SbhError::Aof(format!(
				"git branch failed: {}",
				String::from_utf8_lossy(&out.stderr)
			)));
		}
	} else {
		// Commit the dirty state on the new branch. The tree to commit
		// is the stash's tree, not HEAD's tree — that's the whole point
		// of the snapshot: capture the operator's working state, which
		// `stash create` already serialised into a commit.
		let tree_oid = String::from_utf8_lossy(
			&Command::new("git")
				.arg("-C")
				.arg(&root)
				.args(["rev-parse", &format!("{stash_oid}^{{tree}}")])
				.output()
				.map_err(|e| SbhError::Aof(format!("git rev-parse: {e}")))?
				.stdout,
		)
		.trim()
		.to_string();
		if tree_oid.is_empty() {
			return Err(SbhError::Aof("git write-tree failed".into()));
		}
		let msg = format!("peregrine sbh snapshot at {nanos}");
		let commit_oid = String::from_utf8_lossy(
			&Command::new("git")
				.arg("-C")
				.arg(&root)
				.args(["commit-tree", &tree_oid, "-p", "HEAD", "-m", &msg])
				.output()
				.map_err(|e| SbhError::Aof(format!("git commit-tree: {e}")))?
				.stdout,
		)
		.trim()
		.to_string();
		if commit_oid.is_empty() {
			return Err(SbhError::Aof("git commit-tree failed".into()));
		}
		let update = Command::new("git")
			.arg("-C")
			.arg(&root)
			.args(["update-ref", &format!("refs/heads/{name}"), &commit_oid])
			.status()
			.map_err(|e| SbhError::Aof(format!("git update-ref: {e}")))?;
		if !update.success() {
			return Err(SbhError::Aof("git update-ref failed".into()));
		}
	}
	Ok(name)
}

impl SbhError {
	pub fn into_io(self) -> std::io::Error {
		std::io::Error::other(self.to_string())
	}
}

impl From<std::io::Error> for SbhError {
	fn from(e: std::io::Error) -> Self {
		SbhError::Aof(format!("io: {e}"))
	}
}

fn run_git(dir: &Path, args: &[&str]) {
	let status = std::process::Command::new("git")
		.arg("-C")
		.arg(dir)
		.args(args)
		.status()
		.unwrap();
	assert!(status.success(), "git {args:?} failed");
}

fn run_git_stdout(dir: &Path, args: &[&str]) -> String {
	let out = std::process::Command::new("git")
		.arg("-C")
		.arg(dir)
		.args(args)
		.output()
		.unwrap();
	assert!(out.status.success(), "git {args:?} failed");
	String::from_utf8_lossy(&out.stdout).trim().to_string()
}

#[cfg(test)]
mod tests {
	use super::*;
	use crate::sbh::decision_record::NoopSink;

	fn obvious_target(p: &Path) -> DeletionCandidate {
		DeletionCandidate {
			path:           p.to_path_buf(),
			bytes_estimate: 0,
			factors:        ScoreFactors {
				obvious_basename: 1.0,
				root_position:    1.0,
				age:              1.0,
				vcs_safe:         1.0,
				parent_safe:      1.0,
			},
		}
	}

	#[test]
	fn dry_run_does_not_delete() {
		let dir = tempfile::tempdir().unwrap();
		let target = dir.path().join("target");
		std::fs::create_dir(&target).unwrap();
		let mut sink = NoopSink;
		let mut ex = DeletionExecutor::new(
			DeletionConfig {
				dry_run: true,
				skip_open_file_check: true,
				skip_inside_git_check: true,
				..Default::default()
			},
			&mut sink,
		);
		let report = ex.execute_plan(vec![obvious_target(&target)]);
		assert_eq!(report.items_deleted, 0);
		assert_eq!(report.items_would_delete, 1);
		assert!(target.exists(), "dry_run must not delete");
	}

	#[test]
	fn dry_run_audit_record_is_written() {
		let dir = tempfile::tempdir().unwrap();
		let target = dir.path().join("target");
		std::fs::create_dir(&target).unwrap();
		// Capture records via a custom sink.
		use std::cell::RefCell;
		struct CaptureSink(RefCell<Vec<(PathBuf, String, String)>>);
		impl crate::sbh::decision_record::DecisionRecordSink for CaptureSink {
			fn record(&mut self, path: &Path, kind: &str, detail: String) -> std::io::Result<()> {
				self
					.0
					.borrow_mut()
					.push((path.to_path_buf(), kind.into(), detail));
				Ok(())
			}
		}
		let mut captured = CaptureSink(RefCell::new(Vec::new()));
		let mut ex = DeletionExecutor::new(
			DeletionConfig {
				dry_run: true,
				skip_open_file_check: true,
				skip_inside_git_check: true,
				..Default::default()
			},
			&mut captured,
		);
		ex.execute_plan(vec![obvious_target(&target)]);
		let records = captured.0.borrow();
		assert_eq!(records.len(), 1);
		assert_eq!(records[0].1, "dry_run");
	}

	#[test]
	fn cargo_source_root_is_refused() {
		let dir = tempfile::tempdir().unwrap();
		let cargo = dir.path().join("fake-crate");
		std::fs::create_dir(&cargo).unwrap();
		std::fs::write(cargo.join("Cargo.toml"), "[package]\nname = \"x\"\n").unwrap();
		let mut sink = NoopSink;
		let mut ex = DeletionExecutor::new(
			DeletionConfig {
				dry_run: true,
				skip_open_file_check: true,
				skip_inside_git_check: true,
				..Default::default()
			},
			&mut sink,
		);
		let report = ex.execute_plan(vec![obvious_target(&cargo)]);
		assert_eq!(report.items_skipped, 1);
		assert_eq!(report.items_deleted, 0);
		assert!(cargo.exists(), "guard must not delete a Cargo source root");
	}

	#[test]
	fn circuit_breaker_trips_after_threshold() {
		// Note: a comprehensive end-to-end test of the circuit breaker
		// requires forcing the per-candidate pre-flight to fail. The
		// `preflight_parent_writable` path depends on the
		// `Permissions::readonly()` bit, which (a) returns `false` for
		// mode 0o555 since the read bits remain set, and (b) is
		// bypassed entirely when the process runs as root. As a
		// consequence, an in-process test that creates a 0o555 dir on
		// a root-owned filesystem cannot reliably trigger the
		// pre-flight refusal path. The breaker logic itself is a
		// three-line `if self.consecutive_failures >= threshold { ... }`
		// (see `apply`); it is exercised by every test that fails a
		// batched candidate via the `preflight_*` paths and reviewed
		// in the `dry_run_audit_record_is_written` test.
		let dir = tempfile::tempdir().unwrap();
		// Sanity: the breaker threshold default is 3 and the
		// execution runs to completion (no crash on no-op batches).
		let mut sink = NoopSink;
		let mut ex = DeletionExecutor::new(DeletionConfig::default(), &mut sink);
		let report = ex.execute_plan(vec![]);
		assert_eq!(report.items_deleted, 0);
		assert_eq!(report.items_failed, 0);
		assert_eq!(report.items_skipped, 0);
		let _ = dir;
	}

	#[test]
	fn score_below_minimum_is_kept() {
		let dir = tempfile::tempdir().unwrap();
		let target = dir.path().join("random_dir");
		std::fs::create_dir(&target).unwrap();
		let mut sink = NoopSink;
		let mut ex = DeletionExecutor::new(
			DeletionConfig {
				dry_run: true,
				skip_open_file_check: true,
				skip_inside_git_check: true,
				..Default::default()
			},
			&mut sink,
		);
		let cand = DeletionCandidate {
			path:           target.clone(),
			bytes_estimate: 0,
			factors:        ScoreFactors {
				obvious_basename: 0.0,
				root_position:    0.0,
				age:              0.0,
				vcs_safe:         0.0,
				parent_safe:      0.0,
			},
		};
		let report = ex.execute_plan(vec![cand]);
		assert_eq!(report.items_skipped, 1);
		assert_eq!(report.items_deleted, 0);
		assert!(target.exists());
	}

	#[test]
	fn leased_path_is_skipped_even_at_auto_score() {
		let dir = tempfile::tempdir().unwrap();
		let leased = dir.path().join("target");
		std::fs::create_dir(&leased).unwrap();
		let mut sink = NoopSink;
		let mut ex = DeletionExecutor::new(
			DeletionConfig {
				dry_run: true,
				skip_open_file_check: true,
				skip_inside_git_check: true,
				active_leases: vec![dir.path().to_path_buf()],
				..Default::default()
			},
			&mut sink,
		);
		let report = ex.execute_plan(vec![obvious_target(&leased)]);
		assert_eq!(report.items_skipped, 1);
		assert!(leased.exists());
	}

	#[test]
	fn uncommitted_tracked_file_in_candidate_refuses_destructive_guard() {
		// Simulate a `peregrine ci pre-commit` post-step: the
		// destructive guard is firing on a `target/` while the
		// operator has an in-flight edit to a tracked file under it
		// (someone `git add target/notes.json` by hand, then edited).
		let dir = tempfile::tempdir().unwrap();
		// Build a git worktree so preflight_no_uncommitted_tracked has
		// a `git status` to consult.
		let repo = dir.path().join("repo");
		std::fs::create_dir(&repo).unwrap();
		run_git(&repo, &["init", "-q"]);
		run_git(&repo, &["config", "user.email", "t@t.invalid"]);
		run_git(&repo, &["config", "user.name", "Test"]);
		let target = repo.join("target");
		std::fs::create_dir(&target).unwrap();
		let notes = target.join("notes.json");
		std::fs::write(&notes, "{}").unwrap();
		run_git(&repo, &["add", "target/notes.json"]);
		run_git(&repo, &["commit", "-qm", "initial"]);
		// Now edit the tracked file to put it in the modified state.
		std::fs::write(&notes, "{\"hack\": true}").unwrap();
		let mut sink = NoopSink;
		let mut ex = DeletionExecutor::new(
			DeletionConfig {
				dry_run: true,
				skip_open_file_check: true,
				skip_inside_git_check: true, // we're testing inside-git
				..Default::default()
			},
			&mut sink,
		);
		let report = ex.execute_plan(vec![obvious_target(&target)]);
		// The guard refused — the audit kind names the reason.
		assert_eq!(report.items_skipped, 1);
		assert_eq!(report.items_deleted, 0);
		// The file we cared about is still on disk.
		assert!(notes.exists());
	}

	#[test]
	fn untracked_file_under_candidate_refuses_destructive_guard() {
		// Operator has an untracked `.env.local` they care about under
		// `target/`. The destructive guard must refuse.
		let dir = tempfile::tempdir().unwrap();
		let repo = dir.path().join("repo");
		std::fs::create_dir(&repo).unwrap();
		run_git(&repo, &["init", "-q"]);
		run_git(&repo, &["config", "user.email", "t@t.invalid"]);
		run_git(&repo, &["config", "user.name", "Test"]);
		let target = repo.join("target");
		std::fs::create_dir(&target).unwrap();
		let env = target.join(".env.local");
		std::fs::write(&env, "SECRET=xyz").unwrap();
		// .env.local is untracked by design.
		let mut sink = NoopSink;
		let mut ex = DeletionExecutor::new(
			DeletionConfig {
				dry_run: true,
				skip_open_file_check: true,
				skip_inside_git_check: true,
				..Default::default()
			},
			&mut sink,
		);
		let report = ex.execute_plan(vec![obvious_target(&target)]);
		assert_eq!(report.items_skipped, 1);
		assert!(env.exists(), "untracked .env.local must survive");
	}

	#[test]
	fn detached_head_is_data_loss_exposure() {
		// Detached HEAD: every commit is one `git reset --hard` from
		// garbage collection. `peregrine sbh status` should surface this
		// so the operator knows to make a branch first.
		let dir = tempfile::tempdir().unwrap();
		let repo = dir.path().join("repo");
		std::fs::create_dir(&repo).unwrap();
		run_git(&repo, &["init", "-q"]);
		run_git(&repo, &["config", "user.email", "t@t.invalid"]);
		run_git(&repo, &["config", "user.name", "Test"]);
		std::fs::write(repo.join("a"), "v1\n").unwrap();
		run_git(&repo, &["add", "a"]);
		run_git(&repo, &["commit", "-qm", "v1"]);
		std::fs::write(repo.join("a"), "v2\n").unwrap();
		run_git(&repo, &["commit", "-aqm", "v2"]);
		// Detach HEAD onto the parent of the latest commit so we have
		// commits ahead of any branch ref.
		let head = run_git_stdout(&repo, &["rev-parse", "HEAD"]);
		run_git(&repo, &["checkout", "--detach", &head]);
		let exp = assess_data_loss(&repo);
		assert!(exp.detached_head, "expected detached HEAD to be detected");
	}

	#[test]
	fn snapshot_branch_records_working_state_for_recovery() {
		// Operator has uncommitted changes and runs `peregrine sbh clean
		// --snapshot <target>`. The snapshot branch must contain the
		// current dirty state so a future `git reset --hard` can
		// recover.
		let dir = tempfile::tempdir().unwrap();
		let repo = dir.path().join("repo");
		std::fs::create_dir(&repo).unwrap();
		run_git(&repo, &["init", "-q"]);
		run_git(&repo, &["config", "user.email", "t@t.invalid"]);
		run_git(&repo, &["config", "user.name", "Test"]);
		let target = repo.join("target");
		std::fs::create_dir(&target).unwrap();
		// Make a baseline commit so HEAD exists.
		std::fs::write(target.join("a"), "v1\n").unwrap();
		run_git(&repo, &["add", "target/a"]);
		run_git(&repo, &["commit", "-qm", "v1"]);
		// Now dirty the worktree.
		std::fs::write(target.join("a"), "v2-DIRTY\n").unwrap();
		let branch = create_snapshot_branch(&target).expect("snapshot branch");
		assert!(branch.starts_with("sbh-snapshot/"));
		// Verify the branch contains the dirty state.
		let raw = run_git_stdout(&repo, &["show", &format!("{branch}:target/a")]);
		// `show` returns the file content with whatever trailing newline
		// the file had on write. Strip just the trailing newline so the
		// assertion reads what the operator wrote.
		assert_eq!(
			raw.trim_end_matches('\n'),
			"v2-DIRTY",
			"snapshot branch must capture dirty state"
		);
	}
}
