//! `peregrine bench revert-loop` — pi-autoresearch-style edit → measure →
//! keep/revert loop. Reuses [`iotadb::memory::git_history::bench_snapshot`] for
//! the rollback primitive; the loop itself runs in-process (no daemon
//! routing, since the change/measure commands are arbitrary user shells).
//!
//! State file at `<repo>/.ptyktos/bench/state.json` carries the last metric,
//! the commit it was measured at, and the verdict. Every run also appends a
//! `bench_loop` event to `<repo>/.ptyktos/events.kvlog` so an auditor can
//! replay the loop timeline against the same AOF the gate decisions land in.

use std::{
	fs,
	io::Write,
	path::{Path, PathBuf},
	process::Command,
};

use iotadb::memory::git_history::{self, BenchRestoreMode};
use wirefold::{
	Error,
	codec::syntax::{Atom, Surface, SyntaxTerm, render_surface},
};

use crate::store;

const DEFAULT_STATE: &str = ".ptyktos/bench/state.json";

#[derive(Debug)]
enum Verdict {
	KeptInitial,
	KeptImproved,
	KeptUnchanged,
	Reverted,
	ChangeFailed,
	ParseError(String),
}

impl Verdict {
	fn label(&self) -> &'static str {
		match self {
			Verdict::KeptInitial => "kept_initial",
			Verdict::KeptImproved => "kept_improved",
			Verdict::KeptUnchanged => "kept_unchanged",
			Verdict::Reverted => "reverted",
			Verdict::ChangeFailed => "change_failed",
			Verdict::ParseError(_) => "parse_error",
		}
	}
}

pub fn run(args: &[String]) -> Result<(), Error> {
	match args.first().map(String::as_str) {
		Some("revert-loop") => revert_loop(&args[1..]),
		Some(other) => Err(Error::new(BenchUsage(format!("unknown bench subcommand: {other}")))),
		None => Err(Error::new(BenchUsage(USAGE.into()))),
	}
}

const USAGE: &str = "usage: peregrine bench revert-loop --repo PATH --change CMD --measure CMD \
                     [--predicate lower-is-better|higher-is-better] [--state PATH]";

fn revert_loop(args: &[String]) -> Result<(), Error> {
	let parsed = parse(args)?;
	let snapshot = git_history::bench_snapshot(&parsed.repo).map_err(crate::error::wrap)?;
	let baseline = read_state(&parsed.repo, &parsed.state_path)?;
	// Run user shell commands with cwd set to the worktree. Users' change /
	// measure scripts almost always reference paths relative to the repo;
	// running them from the test harness's cwd would surprise every caller
	// except the agent who happened to invoke peregrine from inside the repo.
	let change_status = Command::new("sh")
		.arg("-c")
		.arg(&parsed.change)
		.current_dir(&parsed.repo)
		.status()
		.map_err(|e| bench_err(&format!("cannot run change: {e}")))?;
	if !change_status.success() {
		// The change failed before any measurement was possible. Restore the
		// worktree so the loop's next attempt starts from the captured
		// baseline again.
		let _ = git_history::bench_restore(&parsed.repo, &snapshot, BenchRestoreMode::Full);
		let restored_state = baseline.clone().unwrap_or_default();
		write_state(&parsed.repo, &parsed.state_path, &restored_state)?;
		let event = json_event(
			"bench_loop",
			&serde_kv(&[
				("phase", "change"),
				("verdict", Verdict::ChangeFailed.label()),
				("head", &snapshot.head),
				("change_exit", &change_status.code().unwrap_or(-1).to_string()),
			]),
		);
		append_event(&parsed.repo, "bench_loop", &event)?;
		eprintln!(
			"peregrine bench: change command exited with status {}; worktree restored",
			change_status.code().unwrap_or(-1)
		);
		return Err(bench_err("change command failed"));
	}
	let measure_out = Command::new("sh")
		.arg("-c")
		.arg(&parsed.measure)
		.current_dir(&parsed.repo)
		.output()
		.map_err(|e| bench_err(&format!("cannot run measure: {e}")))?;
	if !measure_out.status.success() {
		let _ = git_history::bench_restore(&parsed.repo, &snapshot, BenchRestoreMode::Full);
		let restored_state = baseline.clone().unwrap_or_default();
		write_state(&parsed.repo, &parsed.state_path, &restored_state)?;
		eprintln!(
			"peregrine bench: measure command exited with status {}; worktree restored",
			measure_out.status.code().unwrap_or(-1)
		);
		return Err(bench_err("measure command failed"));
	}
	let metric: f64 = String::from_utf8_lossy(&measure_out.stdout)
		.trim()
		.parse()
		.map_err(|e| bench_err(&format!("measure did not print a number: {e}")))?;

	let (verdict, baseline_metric) = match baseline.as_ref().map(|s| s.last_metric) {
		None => (Verdict::KeptInitial, None),
		Some(prev) => {
			let improved = if parsed.lower_is_better {
				metric < prev
			} else {
				metric > prev
			};
			let unchanged = metric == prev;
			if unchanged {
				(Verdict::KeptUnchanged, Some(prev))
			} else if improved {
				(Verdict::KeptImproved, Some(prev))
			} else {
				(Verdict::Reverted, Some(prev))
			}
		},
	};

	if matches!(verdict, Verdict::Reverted) {
		git_history::bench_restore(&parsed.repo, &snapshot, BenchRestoreMode::Full)
			.map_err(crate::error::wrap)?;
	}
	// Both Kept and Reverted consume the snapshot: the loop always starts
	// from a fresh capture next run, so leaving the ref around would only
	// force a "different snapshot already exists" refusal at no benefit.
	git_history::bench_drop(&parsed.repo, &snapshot).map_err(crate::error::wrap)?;

	let new_state = BenchState {
		last_metric:  metric,
		last_commit:  snapshot.head.clone(),
		last_verdict: verdict.label().to_string(),
		runs:         baseline.as_ref().map(|s| s.runs).unwrap_or(0) + 1,
	};
	write_state(&parsed.repo, &parsed.state_path, &new_state)?;

	let event = json_event(
		"bench_loop",
		&serde_kv(&[
			("phase", "measure"),
			("verdict", verdict.label()),
			("head", &snapshot.head),
			("metric", &format!("{metric:.6}")),
			(
				"baseline_metric",
				&baseline_metric
					.map(|m| format!("{m:.6}"))
					.unwrap_or_default(),
			),
			(
				"predicate",
				if parsed.lower_is_better {
					"lower-is-better"
				} else {
					"higher-is-better"
				},
			),
			("runs", &new_state.runs.to_string()),
		]),
	);
	append_event(&parsed.repo, "bench_loop", &event)?;

	// Autonomous integration: after a successful bench loop, fire the
	// destructive-action guard's auto-clean against the worktree. The
	// loop's change command may have left behind `target/`, `dist/`,
	// etc. — the walker (rayon-parallel) scores them, and anything stale
	// + safe gets a destructive verdict. Refused inside VCS checkouts,
	// so this is a safe post-step.
	if parsed.repo.join(".ptyktos").is_dir() {
		crate::cmd::sbh::run(&[
			"scan".to_string(),
			"--auto-clean".to_string(),
			parsed.repo.display().to_string(),
		])
		.ok();
	}

	let term = SyntaxTerm::Bu(vec![
		("ok".into(), SyntaxTerm::B(Atom::Str("true".into()))),
		("verdict".into(), SyntaxTerm::B(Atom::Str(verdict.label().into()))),
		("metric".into(), SyntaxTerm::B(Atom::Str(format!("{metric:.6}")))),
		(
			"baseline_metric".into(),
			SyntaxTerm::B(Atom::Str(
				baseline_metric
					.map(|m| format!("{m:.6}"))
					.unwrap_or_default(),
			)),
		),
		("head".into(), SyntaxTerm::B(Atom::Str(snapshot.head.clone()))),
		("runs".into(), SyntaxTerm::B(Atom::Num(new_state.runs.to_string()))),
	]);
	println!("{}", render_surface(&term, Surface::Json));
	Ok(())
}

#[derive(Debug, Clone)]
struct Args {
	repo:            PathBuf,
	change:          String,
	measure:         String,
	lower_is_better: bool,
	state_path:      String,
}

fn parse(args: &[String]) -> Result<Args, Error> {
	let mut repo: Option<PathBuf> = None;
	let mut change: Option<String> = None;
	let mut measure: Option<String> = None;
	let mut lower_is_better = true;
	let mut state_path = DEFAULT_STATE.to_string();
	let mut predicate = "lower-is-better".to_string();
	let mut opts = args.chunks_exact(2);
	for pair in opts.by_ref() {
		match pair[0].as_str() {
			"--repo" => repo = Some(PathBuf::from(&pair[1])),
			"--change" => change = Some(pair[1].clone()),
			"--measure" => measure = Some(pair[1].clone()),
			"--predicate" => predicate = pair[1].clone(),
			"--state" => state_path = pair[1].clone(),
			other => {
				return Err(bench_err(&format!("unknown option: {other}")));
			},
		}
	}
	let remainder = opts.remainder();
	if let Some(rem) = remainder.first() {
		if !rem.is_empty() {
			return Err(bench_err("trailing positional argument; all flags take values"));
		}
	}
	let repo = repo.ok_or_else(|| bench_err("--repo PATH is required"))?;
	let change = change.ok_or_else(|| bench_err("--change CMD is required"))?;
	let measure = measure.ok_or_else(|| bench_err("--measure CMD is required"))?;
	if change.is_empty() {
		return Err(bench_err("--change CMD must not be empty"));
	}
	if measure.is_empty() {
		return Err(bench_err("--measure CMD must not be empty"));
	}
	if change.contains('\n') || measure.contains('\n') {
		return Err(bench_err("--change and --measure must be single-line commands"));
	}
	match predicate.as_str() {
		"lower-is-better" => lower_is_better = true,
		"higher-is-better" => lower_is_better = false,
		other => return Err(bench_err(&format!("unknown predicate: {other}"))),
	}
	Ok(Args { repo, change, measure, lower_is_better, state_path })
}

#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
struct BenchState {
	last_metric:  f64,
	last_commit:  String,
	last_verdict: String,
	runs:         u64,
}

fn read_state(repo: &Path, state_path: &str) -> Result<Option<BenchState>, Error> {
	let path = resolve_state_path(repo, state_path);
	if !path.exists() {
		return Ok(None);
	}
	let raw = fs::read_to_string(&path).map_err(crate::io_err)?;
	if raw.trim().is_empty() {
		return Ok(None);
	}
	let parsed: BenchState =
		serde_json::from_str(&raw).map_err(|e| bench_err(&format!("state file unreadable: {e}")))?;
	Ok(Some(parsed))
}

fn write_state(repo: &Path, state_path: &str, state: &BenchState) -> Result<(), Error> {
	let path = resolve_state_path(repo, state_path);
	if let Some(parent) = path.parent() {
		fs::create_dir_all(parent).map_err(crate::io_err)?;
	}
	let body = serde_json::to_string_pretty(state)
		.map_err(|e| bench_err(&format!("state serialise: {e}")))?;
	fs::write(&path, body).map_err(crate::io_err)?;
	Ok(())
}

fn resolve_state_path(repo: &Path, state_path: &str) -> PathBuf {
	let p = PathBuf::from(state_path);
	if p.is_absolute() { p } else { repo.join(p) }
}

fn append_event(repo: &Path, kind: &str, body: &str) -> Result<(), Error> {
	let aof = store::events_aof(repo)?;
	let nanos = std::time::SystemTime::now()
		.duration_since(std::time::UNIX_EPOCH)
		.map(|d| d.as_nanos())
		.unwrap_or(0);
	let key = format!("evt:{nanos}");
	let line = format!("S\t{key}\t{kind}\t{body}\n");
	fs::OpenOptions::new()
		.create(true)
		.append(true)
		.open(&aof)
		.map_err(crate::io_err)?
		.write_all(line.as_bytes())
		.map_err(crate::io_err)?;
	Ok(())
}

/// Render a flat list of (key, value) pairs as a JSON object string, with
/// values escaped via serde_json so quotes/backslashes in the change/measure
/// commands cannot break the AOF line.
fn serde_kv(pairs: &[(&str, &str)]) -> String {
	let mut buf = String::from("{");
	for (i, (k, v)) in pairs.iter().enumerate() {
		if i > 0 {
			buf.push(',');
		}
		buf.push('"');
		buf.push_str(&escape(k));
		buf.push_str("\":");
		if v.is_empty() {
			buf.push_str("\"\"");
		} else if v.parse::<f64>().is_ok() {
			buf.push_str(v);
		} else if *v == "true" || *v == "false" {
			buf.push_str(v);
		} else {
			buf.push('"');
			buf.push_str(&escape(v));
			buf.push('"');
		}
	}
	buf.push('}');
	buf
}

fn escape(s: &str) -> String {
	let mut out = String::with_capacity(s.len());
	for c in s.chars() {
		match c {
			'"' => out.push_str("\\\""),
			'\\' => out.push_str("\\\\"),
			'\n' => out.push_str("\\n"),
			'\r' => out.push_str("\\r"),
			'\t' => out.push_str("\\t"),
			c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
			c => out.push(c),
		}
	}
	out
}

fn json_event(_kind: &str, body: &str) -> String {
	body.to_string()
}

fn bench_err(message: &str) -> Error {
	crate::error::bench_err(message.to_string())
}

#[derive(Debug)]
pub struct BenchUsage(pub String);
impl std::fmt::Display for BenchUsage {
	fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
		f.write_str(&self.0)
	}
}
impl std::error::Error for BenchUsage {}

#[cfg(test)]
mod tests {
	use tempfile::TempDir;

	use super::*;

	fn git(dir: &Path, args: &[&str]) {
		let status = std::process::Command::new("git")
			.arg("-C")
			.arg(dir)
			.args(args)
			.status()
			.unwrap();
		assert!(status.success(), "git {args:?} failed");
	}

	fn init_repo() -> TempDir {
		let dir = tempfile::tempdir().unwrap();
		git(dir.path(), &["init", "-q"]);
		git(dir.path(), &["config", "user.email", "bench@example.invalid"]);
		git(dir.path(), &["config", "user.name", "Bench"]);
		std::fs::write(dir.path().join("metric.txt"), "0.50\n").unwrap();
		git(dir.path(), &["add", "metric.txt"]);
		git(dir.path(), &["commit", "-qm", "base"]);
		dir
	}

	#[test]
	fn first_run_keeps_and_records_initial_metric() {
		let dir = init_repo();
		let state_path = ".ptyktos/bench/state.json".to_string();
		std::fs::write(dir.path().join("metric.txt"), "0.10\n").unwrap();
		// Simulate a "change" by overwriting metric.txt before the loop runs.
		// The loop itself will then re-snapshot to capture that state.
		let args = vec![
			"revert-loop".to_string(),
			"--repo".into(),
			dir.path().display().to_string(),
			"--change".into(),
			"true".into(),
			"--measure".into(),
			"cat metric.txt".into(),
			"--state".into(),
			state_path.clone(),
		];
		run(&args).expect("first run");
		let state = read_state(dir.path(), &state_path).unwrap().unwrap();
		assert!((state.last_metric - 0.10).abs() < 1e-9);
		assert_eq!(state.last_verdict, "kept_initial");
		assert_eq!(state.runs, 1);
	}

	#[test]
	fn regression_metric_reverts_and_better_metric_keeps() {
		let dir = init_repo();
		let state_path = ".ptyktos/bench/state.json".to_string();
		// Seed baseline metric: a previous good run measured 0.20.
		let state = BenchState {
			last_metric:  0.20,
			last_commit:  "seeded".into(),
			last_verdict: "kept_initial".into(),
			runs:         1,
		};
		write_state(dir.path(), &state_path, &state).unwrap();
		// Round 1: write the pre-loop "good" state 0.30, then have the
		// change command regress it to 0.90. The snapshot captures 0.30
		// (the pre-change state), measure sees 0.90, lower-is-better says
		// regression, restore reverts to the snapshot.
		std::fs::write(dir.path().join("metric.txt"), "0.30\n").unwrap();
		let args = vec![
			"revert-loop".to_string(),
			"--repo".into(),
			dir.path().display().to_string(),
			"--change".into(),
			"printf '0.90\\n' > metric.txt".into(),
			"--measure".into(),
			"cat metric.txt".into(),
			"--state".into(),
			state_path.clone(),
		];
		run(&args).expect("regression run");
		let after = std::fs::read_to_string(dir.path().join("metric.txt")).unwrap();
		assert_eq!(after, "0.30\n", "regression must restore the pre-loop snapshot");
		let state = read_state(dir.path(), &state_path).unwrap().unwrap();
		assert_eq!(state.last_verdict, "reverted");
		assert!((state.last_metric - 0.90).abs() < 1e-9);
		// Round 2: write the pre-loop "good" state 0.40, then improve to
		// 0.10. Snapshot captures 0.40, measure sees 0.10, improvement,
		// keep the change.
		std::fs::write(dir.path().join("metric.txt"), "0.40\n").unwrap();
		let args = vec![
			"revert-loop".to_string(),
			"--repo".into(),
			dir.path().display().to_string(),
			"--change".into(),
			"printf '0.10\\n' > metric.txt".into(),
			"--measure".into(),
			"cat metric.txt".into(),
			"--state".into(),
			state_path.clone(),
		];
		run(&args).expect("improvement run");
		let after = std::fs::read_to_string(dir.path().join("metric.txt")).unwrap();
		assert_eq!(after, "0.10\n", "improvement must keep the change");
		let state = read_state(dir.path(), &state_path).unwrap().unwrap();
		assert_eq!(state.last_verdict, "kept_improved");
		assert!((state.last_metric - 0.10).abs() < 1e-9);
		assert_eq!(state.runs, 3);
	}

	#[test]
	fn change_failure_restores_worktree() {
		let dir = init_repo();
		let state_path = ".ptyktos/bench/state.json".to_string();
		std::fs::write(dir.path().join("metric.txt"), "0.40\n").unwrap();
		let args = vec![
			"revert-loop".to_string(),
			"--repo".into(),
			dir.path().display().to_string(),
			"--change".into(),
			"false".into(),
			"--measure".into(),
			"cat metric.txt".into(),
			"--state".into(),
			state_path.clone(),
		];
		let err = run(&args).unwrap_err();
		assert!(err.to_string().contains("change command failed"));
		let after = std::fs::read_to_string(dir.path().join("metric.txt")).unwrap();
		assert_eq!(after, "0.40\n", "change failure must restore the pre-loop snapshot");
	}

	#[test]
	fn parse_rejects_unknown_predicate() {
		let dir = init_repo();
		let args = vec![
			"revert-loop".to_string(),
			"--repo".into(),
			dir.path().display().to_string(),
			"--change".into(),
			"true".into(),
			"--measure".into(),
			"cat metric.txt".into(),
			"--predicate".into(),
			"sideways".into(),
		];
		let err = run(&args).unwrap_err();
		assert!(err.to_string().contains("predicate"));
	}
}
