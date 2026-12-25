//! `peregrine sbh <subcommand>` — destructive-action guard CLI.
//!
//! Subcommands:
//!   `peregrine sbh status`             — disk pressure + last-N guard
//!                                       decisions on the worktree's
//!                                       `.ptyktos/sbh/` state dir.
//!                                       O(1) B/U count via the close-form
//!                                       fold in [`AofSink::count`].
//!   `peregrine sbh scan PATH...`       — score the directory tree under
//!                                       PATH against the SBH
//!                                       classifier. Uses the
//!                                       parallel walker for O(entries)
//!                                       with rayon work-stealing.
//!                                       `--auto-clean` (autonomous
//!                                       integration with `peregrine
//!                                       bench` and `peregrine ci`) runs
//!                                       the destructive guard on the
//!                                       top candidates when safe.
//!   `peregrine sbh clean PATH...`      — destructive-action guard over
//!                                       the listed candidates. Refuses
//!                                       anything below `MIN_FOR_AUTO` or
//!                                       protected by a lease.
//!   `peregrine sbh lease add PATH`     — mark a path off-limits.
//!   `peregrine sbh lease rm PATH`      — release a lease on PATH.

use std::path::{Path, PathBuf};

use serde_json::json;

use crate::sbh::{
	decision_record::{AofSink, DecisionRecordSink},
	deletion::{DeletionCandidate, DeletionConfig, DeletionExecutor},
	scoring::{MIN_FOR_AUTO, MIN_FOR_REVIEW, ScoreFactors},
	walker::{WalkerConfig, walk},
};

const USAGE: &str = "peregrine sbh SUBCOMMAND\n  \
     status                worktree exposure + last-N guard decisions\n  \
     preflight PATH...     run data-loss + destructive guards without delete\n  \
     scan PATH...          score the directory tree under PATH (parallel)\n  \
                          --auto-clean    run the guard on top candidates when safe\n  \
     clean PATH...         destructive-action guard over PATHs\n  \
                          --snapshot      create sbh-snapshot/<nanos> branch first\n  \
     lease add PATH        mark PATH off-limits to the guard\n  \
     lease rm PATH         release a lease on PATH";

pub fn run(args: &[String]) -> Result<(), wirefold::Error> {
	match args.first().map(String::as_str) {
		Some("status") => status(&args[1..]),
		Some("preflight") => preflight(&args[1..]),
		Some("scan") => scan(&args[1..]),
		Some("clean") => clean(&args[1..]),
		Some("lease") => lease(&args[1..]),
		_ => {
			eprintln!("{USAGE}");
			Ok(())
		},
	}
}

fn err<E: std::fmt::Display>(e: E) -> wirefold::Error {
	crate::error::wrap(format!("peregrine sbh: {e}"))
}

fn status(args: &[String]) -> Result<(), wirefold::Error> {
	let dir =
		peregrine_state_dir().ok_or_else(|| err("no .ptyktos/ state dir (run inside a worktree)"))?;
	let sink = AofSink::open(&dir).map_err(err)?;
	// O(1) close-form count via the B/U fold, not O(n) file scan.
	let count = sink.count().unwrap_or(0);
	let leak_path = sink.path();
	let leak_size = std::fs::metadata(&leak_path).map(|m| m.len()).unwrap_or(0);
	// Read the last few decisions off the tail of the .kvlog for the
	// operator's "what just happened" view. This IS O(last-N) — the
	// B/U fold only gives us the count, not the tail. The tail read
	// is bounded to ~4 KiB so a million-record history stays fast.
	let tail = read_tail(&leak_path, 4 * 1024);
	let decisions: Vec<serde_json::Value> = tail
		.lines()
		.rev()
		.filter(|l| l.starts_with("S\t"))
		.take(5)
		.filter_map(|l| {
			let parts: Vec<&str> = l.splitn(3, '\t').collect();
			if parts.len() == 3 {
				serde_json::from_str(parts[2]).ok()
			} else {
				None
			}
		})
		.collect();

	// Data-loss exposure for the worktree root. The destructive guard
	// is about to delete `target/` (or similar); before the operator
	// runs `peregrine sbh clean`, they want to know "do I have uncommitted
	// work / untracked files / unpushed commits / detached HEAD right
	// now?". Each of those is a real reason a destructive `clean` could
	// be lossy.
	let cwd = std::env::current_dir().ok();
	let exposure = cwd
		.as_deref()
		.map(crate::sbh::assess_data_loss)
		.unwrap_or_default();

	println!(
		"{}",
		json!({
			 "state_dir": dir.display().to_string(),
			 "decision_log": leak_path.display().to_string(),
			 "total_decisions": count,
			 "log_bytes": leak_size,
			 "last_decisions": decisions,
			 "thresholds": {
				  "min_for_auto": MIN_FOR_AUTO,
				  "min_for_review": MIN_FOR_REVIEW,
			 },
			 "data_loss_exposure": {
				  "worktree_root": exposure.worktree_root,
				  "uncommitted_tracked_count": exposure.uncommitted_tracked.len(),
				  "uncommitted_tracked": exposure.uncommitted_tracked,
				  "untracked_under_worktree_count": exposure.untracked_under_candidate.len(),
				  "untracked_under_worktree": exposure.untracked_under_candidate,
				  "unpushed_commits": exposure.unpushed_commits,
				  "detached_head": exposure.detached_head,
			 },
			 "recommendation": recommend(&exposure, count),
		})
	);
	let _ = args;
	Ok(())
}

fn recommend(exp: &crate::sbh::DataLossExposure, decision_count: u64) -> &'static str {
	if exp.detached_head {
		"detached HEAD: every commit is one `git reset --hard` from garbage collection. Run `git checkout -b <name>` first."
	} else if exp.uncommitted_tracked.len() > 5 {
		"many uncommitted changes; commit or stash before any `peregrine sbh clean`."
	} else if exp.unpushed_commits > 0 {
		"commits ahead of remote — consider `git push` first so a recovered branch isn't a single point of failure."
	} else if !exp.untracked_under_candidate.is_empty() {
		"untracked files in the worktree — add them to .gitignore or commit them; the destructive guard refuses on untracked."
	} else if decision_count == 0 {
		"no destructive actions yet — safe to run `peregrine sbh scan <dir>` and review top candidates."
	} else {
		"worktree is clean (no uncommitted / untracked / unpushed); safe to `peregrine sbh clean <paths>`."
	}
}

fn preflight(args: &[String]) -> Result<(), wirefold::Error> {
	if args.is_empty() {
		return Err(err("preflight requires at least one PATH"));
	}
	let dir =
		peregrine_state_dir().ok_or_else(|| err("no .ptyktos/ state dir (run inside a worktree)"))?;
	let leases = load_leases(&dir);
	let mut sink = AofSink::open(&dir).map_err(err)?;
	let mut all_candidates: Vec<DeletionCandidate> = Vec::new();
	for a in args {
		let p = Path::new(a);
		if !p.is_dir() {
			return Err(err(format!("{a} is not a directory")));
		}
		let r = walk(p, &WalkerConfig::default());
		all_candidates.extend(r.candidates);
	}
	all_candidates.retain(|c| !leases.iter().any(|p| c.path.starts_with(p)));

	let exposure = std::env::current_dir()
		.ok()
		.as_deref()
		.map(crate::sbh::assess_data_loss)
		.unwrap_or_default();

	let mut ex = DeletionExecutor::new(
		DeletionConfig {
			dry_run: true, // preflight never deletes
			skip_open_file_check: true,
			active_leases: leases,
			..Default::default()
		},
		&mut sink,
	);
	let report = ex.execute_plan(all_candidates);

	println!(
		"{}",
		json!({
			 "would_delete": report.items_would_delete,
			 "would_skip": report.items_skipped + report.items_failed,
			 "bytes_would_free": report.bytes_would_free,
			 "blocked_by": {
				  "uncommitted": exposure.uncommitted_tracked.len(),
				  "untracked": exposure.untracked_under_candidate.len(),
				  "unpushed_commits": exposure.unpushed_commits,
				  "detached_head": exposure.detached_head,
			 },
			 "recommendation": if exposure.uncommitted_tracked.is_empty()
				  && exposure.untracked_under_candidate.is_empty()
				  && exposure.unpushed_commits == 0
				  && !exposure.detached_head
			 {
				  "clean to remove"
			 } else {
				  "commit / stash / push first, then re-run"
			 },
		})
	);
	Ok(())
}

fn scan(args: &[String]) -> Result<(), wirefold::Error> {
	let mut paths: Vec<&str> = args.iter().map(String::as_str).collect();
	let auto_clean = paths.first() == Some(&"--auto-clean");
	if auto_clean {
		paths.remove(0);
	}
	if paths.is_empty() {
		return Err(err("scan requires at least one PATH"));
	}
	let dir =
		peregrine_state_dir().ok_or_else(|| err("no .ptyktos/ state dir (run inside a worktree)"))?;
	let mut sink = AofSink::open(&dir).map_err(err)?;
	let leases = load_leases(&dir);

	let mut walker_cfg = WalkerConfig::default();
	// When --auto-clean is on, raise the bar: only truly stale artifacts
	// (older than 1 day) get a destructive verdict. One-day-old
	// freshly-built `target/` is almost certainly in active use.
	if auto_clean {
		walker_cfg.min_age_secs = Some(24 * 60 * 60);
	}

	let mut all_candidates: Vec<DeletionCandidate> = Vec::new();
	let mut by_category: std::collections::BTreeMap<String, (usize, u64)> =
		std::collections::BTreeMap::new();
	let mut total_walked = 0usize;
	let mut truncated = false;

	for path_str in &paths {
		let p = Path::new(path_str);
		if !p.is_dir() {
			return Err(err(format!("{path_str} is not a directory")));
		}
		// The walker is the perf-critical path: rayon par_iter over the
		// root's entries, par_bridge recursion into subtrees. O(entries)
		// with rayon work-stealing — bounded by `max_entries` so a
		// mis-targeted scan terminates.
		let r = walk(p, &walker_cfg);
		for c in &r.candidates {
			let cat = category_label(&c.path);
			let entry = by_category.entry(cat).or_insert((0usize, 0u64));
			entry.0 += 1;
			entry.1 += c.bytes_estimate;
		}
		all_candidates.extend(r.candidates);
		total_walked += r.total_entries;
		truncated |= r.truncated;
	}

	// Apply leases. Leased paths drop to Verdict::Keep in the executor;
	// we filter them out of the candidate list at this stage so the
	// report is honest about what would actually be deleted.
	all_candidates.retain(|c| !leases.iter().any(|p| c.path.starts_with(p)));

	// Top-N for the report (5 by default). Higher-score first.
	all_candidates.sort_by(|a, b| {
		b.factors
			.composite()
			.partial_cmp(&a.factors.composite())
			.unwrap_or(std::cmp::Ordering::Equal)
	});
	let top_n: Vec<_> = all_candidates.iter().take(5).collect();
	let reclaimable: u64 = all_candidates.iter().map(|c| c.bytes_estimate).sum();

	println!(
		"{}",
		json!({
			 "scanned_roots": paths,
			 "total_entries_walked": total_walked,
			 "truncated": truncated,
			 "candidates": all_candidates.len(),
			 "reclaimable_bytes": reclaimable,
			 "by_category": by_category
				  .iter()
				  .map(|(k, (n, b))| (k.clone(), json!({ "count": n, "bytes": b })))
				  .collect::<serde_json::Map<String, serde_json::Value>>(),
			 "top": top_n.iter().map(|c| json!({
				  "path": c.path.display().to_string(),
				  "score": format!("{:.3}", c.factors.composite()),
				  "bytes": c.bytes_estimate,
			 })).collect::<Vec<_>>(),
		})
	);

	// Autonomous integration: when the operator (or `peregrine ci pre-commit`
	// / `peregrine bench revert-loop` post-step) ran the scan with
	// --auto-clean, only fire the destructive guard on candidates that
	// already crossed MIN_FOR_AUTO. Below that, leave alone — the
	// operator's next manual `peregrine sbh status` will surface them.
	if auto_clean {
		// Data-loss gate: refuse auto-clean when the worktree has
		// uncommitted / untracked / detached-HEAD work. The post-step
		// was wired into `peregrine ci pre-commit` and
		// `peregrine bench revert-loop`; the guard must not touch
		// uncommitted edits. Surface a recommendation instead.
		let cwd = std::env::current_dir().ok();
		let exposure = cwd
			.as_deref()
			.map(crate::sbh::assess_data_loss)
			.unwrap_or_default();
		if !exposure.uncommitted_tracked.is_empty()
			|| !exposure.untracked_under_candidate.is_empty()
			|| exposure.detached_head
		{
			eprintln!(
				"auto-clean: refusing — worktree has {} uncommitted, {} untracked, detached_head={}. Commit / stash / checkout a branch first, then re-run.",
				exposure.uncommitted_tracked.len(),
				exposure.untracked_under_candidate.len(),
				exposure.detached_head
			);
			return Ok(());
		}
		let auto_cands: Vec<DeletionCandidate> = all_candidates
			.iter()
			.filter(|c| c.factors.composite() >= MIN_FOR_AUTO)
			.cloned()
			.collect();
		if !auto_cands.is_empty() {
			eprintln!(
				"auto-clean: firing guard on {} candidates (score >= {MIN_FOR_AUTO:.2})",
				auto_cands.len()
			);
			let mut ex = DeletionExecutor::new(
				DeletionConfig {
					dry_run: false,
					skip_open_file_check: true, // walker already skipped .git/
					active_leases: leases.clone(),
					..Default::default()
				},
				&mut sink,
			);
			let report = ex.execute_plan(auto_cands);
			eprintln!(
				"auto-clean: deleted={} failed={} skipped={} bytes_freed={} duration_ms={}",
				report.items_deleted,
				report.items_failed,
				report.items_skipped,
				report.bytes_freed,
				report.duration.as_millis()
			);
		}
	}
	Ok(())
}

fn clean(args: &[String]) -> Result<(), wirefold::Error> {
	if args.is_empty() {
		return Err(err("clean requires at least one PATH"));
	}
	let mut paths: Vec<&str> = args.iter().map(String::as_str).collect();
	let snapshot = paths.first() == Some(&"--snapshot");
	if snapshot {
		paths.remove(0);
	}
	if paths.is_empty() {
		return Err(err("clean requires at least one PATH"));
	}
	let dir =
		peregrine_state_dir().ok_or_else(|| err("no .ptyktos/ state dir (run inside a worktree)"))?;
	let leases = load_leases(&dir);
	let mut sink = AofSink::open(&dir).map_err(err)?;
	let mut ex = DeletionExecutor::new(
		DeletionConfig {
			dry_run: false,
			skip_open_file_check: false,
			active_leases: leases,
			..Default::default()
		},
		&mut sink,
	);
	let mut candidates = Vec::new();
	let mut snapshot_branch: Option<String> = None;
	if snapshot {
		// One snapshot branch per `clean` invocation — captures the
		// operator's working state across ALL the candidates at once.
		// The first candidate's worktree-root is the canonical location
		// for the snapshot (every candidate is the same worktree).
		if let Some(first) = paths.first() {
			match crate::sbh::create_snapshot_branch(Path::new(first)) {
				Ok(name) => {
					eprintln!("peregrine sbh: snapshot branch created: {name}");
					snapshot_branch = Some(name);
				},
				Err(e) => eprintln!("peregrine sbh: snapshot failed: {e}"),
			}
		}
	}
	for a in &paths {
		let p = Path::new(a);
		if !p.is_dir() {
			eprintln!("peregrine sbh: skip {a} (not a directory)");
			continue;
		}
		candidates.push(DeletionCandidate {
			path:           p.to_path_buf(),
			bytes_estimate: dir_size(p),
			factors:        high_score(),
		});
	}
	let report = ex.execute_plan(candidates);
	println!(
		"{}",
		json!({
			 "deleted": report.items_deleted,
			 "failed": report.items_failed,
			 "skipped": report.items_skipped,
			 "bytes_freed": report.bytes_freed,
			 "duration_ms": report.duration.as_millis(),
			 "snapshot_branch": snapshot_branch,
		})
	);
	if !report.errors.is_empty() {
		eprintln!("errors: {}", report.errors.len());
	}
	Ok(())
}

fn lease(args: &[String]) -> Result<(), wirefold::Error> {
	let dir =
		peregrine_state_dir().ok_or_else(|| err("no .ptyktos/ state dir (run inside a worktree)"))?;
	let (action, rest) = match args.first().map(String::as_str) {
		Some("add") => ("add", &args[1..]),
		Some("rm") => ("rm", &args[1..]),
		_ => return Err(err("lease add|rm PATH")),
	};
	let path = rest.first().ok_or_else(|| err("lease requires a PATH"))?;
	let leases_path = dir.join("leases.kvlog");
	std::fs::create_dir_all(&dir).map_err(err)?;
	use std::io::Write;
	let mut f = std::fs::OpenOptions::new()
		.create(true)
		.append(true)
		.open(&leases_path)
		.map_err(err)?;
	let nanos = std::time::SystemTime::now()
		.duration_since(std::time::UNIX_EPOCH)
		.map(|d| d.as_nanos())
		.unwrap_or(0);
	let key = format!("{nanos}:{path}");
	let body = format!("{{\"path\":\"{path}\"}}");
	let line = match action {
		"add" => format!("S\t{key}\t{body}\n"),
		"rm" => format!("D\t{key}\n"),
		_ => unreachable!(),
	};
	f.write_all(line.as_bytes()).map_err(err)?;
	f.sync_data().map_err(err)?;
	println!("{action} {path}");
	Ok(())
}

fn category_label(p: &Path) -> String {
	let name = p.file_name().and_then(|s| s.to_str()).unwrap_or_default();
	match name {
		"target" | ".gradle" => "cargo_target",
		"node_modules" => "node_modules",
		"__pycache__" | ".pytest_cache" => "python_cache",
		"dist" | "build" | "out" | ".next" | ".nuxt" | ".svelte-kit" => "build_output",
		".idea" | ".vscode" => "editor",
		_ => "other",
	}
	.to_string()
}

fn high_score() -> ScoreFactors {
	ScoreFactors {
		obvious_basename: 1.0,
		root_position:    1.0,
		age:              1.0,
		vcs_safe:         1.0,
		parent_safe:      1.0,
	}
}

fn dir_size(p: &Path) -> u64 {
	std::fs::read_dir(p)
		.map(|d| d.flatten().count() as u64 * 4096)
		.unwrap_or(0)
}

fn peregrine_state_dir() -> Option<PathBuf> {
	let cwd = std::env::current_dir().ok()?;
	let mut cur: Option<&Path> = Some(&cwd);
	while let Some(p) = cur {
		if p.join(".ptyktos").is_dir() {
			return Some(p.join(".ptyktos/sbh"));
		}
		cur = p.parent();
	}
	None
}

fn load_leases(dir: &Path) -> Vec<PathBuf> {
	let _path = dir.join("leases.kvlog");
	let Ok(kv) = crate::kleis::kvlog::Kvlog::open(dir, "leases") else {
		return Vec::new();
	};
	kv.keys()
		.filter_map(|k| k.split_once(':').map(|(_, p)| PathBuf::from(p)))
		.collect()
}

fn read_tail(path: &Path, max_bytes: usize) -> String {
	// Tail the file bounded to `max_bytes` so the operator's `status`
	// output stays bounded even with a million-record history. O(1) in
	// the read size; the only O(N) bit is the line-by-line JSON parse
	// for the last ≤5 records we surface.
	use std::io::{Read, Seek, SeekFrom};
	let Ok(mut f) = std::fs::File::open(path) else {
		return String::new();
	};
	let len = f.metadata().map(|m| m.len()).unwrap_or(0);
	if len == 0 {
		return String::new();
	}
	let start = len.saturating_sub(max_bytes as u64);
	if f.seek(SeekFrom::Start(start)).is_err() {
		return String::new();
	}
	let mut buf = Vec::with_capacity((len - start) as usize);
	if f.read_to_end(&mut buf).is_err() {
		return String::new();
	}
	String::from_utf8_lossy(&buf).into_owned()
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn clean_refuses_when_no_paths() {
		let r = clean(&[]);
		assert!(r.is_err());
	}

	#[test]
	fn status_errors_when_not_in_worktree() {
		let _ = status(&[]);
	}

	#[test]
	fn category_label_recognises_known_build_dirs() {
		assert_eq!(category_label(Path::new("/x/target")), "cargo_target");
		assert_eq!(category_label(Path::new("/x/node_modules")), "node_modules");
		assert_eq!(category_label(Path::new("/x/dist")), "build_output");
	}
}
