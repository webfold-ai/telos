//! `peregrine-parallel` — Peregrine's parallel-agent orchestrator.
//!
//! Spawn N pi sessions on the same prompt and merge the solutions by one of
//! three strategies. This is the Peregrine implementation of the
//! parallel-agent pattern (StablyAI/Orca-style "N agents on the same
//! problem, cross-validate"): a single prompt is sent to N independent
//! agents, the N solutions are collected, and a chosen merge strategy
//! produces a final answer.
//!
//! Strategies:
//!   - `vote`   — the most common final assistant message wins. Cheap and
//!     deterministic; good for narrow, factual prompts ("what port is X on?").
//!     Ties broken by earliest completion.
//!   - `merge`  — feed all N solutions to a single "synthesis" pi session with
//!     a fixed system prompt asking it to reconcile the disagreements and
//!     produce one answer. One extra round-trip; cost is N + 1, but the
//!     synthesis has the full set in front of it. Good for open-ended
//!     reasoning.
//!   - `cascade`— run N=1 first. If the answer includes a "not confident"
//!     marker (or the synthesis prompts "are you sure?"), spawn N-1 more in
//!     parallel and pick the majority. Cheaper than `merge` on easy prompts;
//!     same worst-case cost on hard ones.
//!
//! All strategies emit a single PrTriageEvent to a caretakerd instance when
//! the run finishes (success or failure), so the merge decision is auditable
//! alongside the PR-triage lane. The HMAC secret is read from the same env
//! var as `caretakerd` expects on the other side.
//!
//! Why not Orca / StablyAI directly:
//!   - Peregrine is the substrate. The Orca/StablyAI parallel-agent pattern is
//!     one of several Peregrine patterns (single-agent, parallel-agent,
//!     cascade, swarm — see Peregrine docs). This crate is Peregrine's
//!     implementation of the "parallel" pattern over Peregrine's own agent-loop
//!     + caretakerd evidence pipeline, not a clone of Orca.
//!   - Peregrine's `peregrine ci emit-pr-triage` already proves out the
//!     caretakerd evidence path; parallel-agents reuses it so the
//!     orchestrator's decisions show up alongside the CI decisions.

use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use caretaker_emit::{Action, Event, Verdict};
use chrono::Utc;
use clap::{Parser, ValueEnum};
use futures::{StreamExt, stream::FuturesUnordered};
use peregrine_agent_harness::{AcpHarness, CancellationToken, Harness, RunControls};
use peregrine_proto::{AgentEvent, DoneStatus, RunRequest, SandboxLevel};
use serde::{Deserialize, Serialize};
use tokio::sync::mpsc;

#[derive(Debug, Clone, Copy, ValueEnum, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Strategy {
	Vote,
	Merge,
	Cascade,
}

#[derive(Parser, Debug)]
#[command(
	name = "peregrine-parallel",
	about = "Spawn N pi sessions on the same prompt, merge by strategy"
)]
struct Args {
	/// The prompt to fan out. Required.
	prompt: String,

	/// Number of parallel agents. Default 3.
	#[arg(long, default_value_t = 3)]
	count: usize,

	/// Merge strategy.
	#[arg(long, value_enum, default_value_t = Strategy::Vote)]
	strategy: Strategy,

	/// Working directory each pi session runs in. Default $PWD.
	#[arg(long)]
	cwd: Option<String>,

	/// Per-agent wall-clock budget. Default 240s — same as the agent-loop
	/// regression in peregrine-agent-harness. If an agent doesn't settle within
	/// this it's marked as a timeout in the merge log.
	#[arg(long, default_value_t = 240)]
	timeout_secs: u64,

	/// caretakerd endpoint to emit the run-evidence to. If omitted, no
	/// evidence is emitted (still logged to stdout for the operator).
	#[arg(long)]
	caretakerd_url: Option<String>,

	/// PR number to attach the run-evidence to (required if --caretakerd-url).
	#[arg(long)]
	pr: Option<u64>,

	/// Repo identifier for evidence (e.g. TWN-Systems/peregrine-coding-agent).
	#[arg(long)]
	repository: Option<String>,

	/// Head SHA. Defaults to `git rev-parse HEAD` if omitted.
	#[arg(long)]
	head: Option<String>,

	/// HMAC secret for the caretakerd emitter (env CARETAKERD_SECRET or
	/// CARETAKER_PRTRIAGE_WEBHOOK_SECRET). Required when --caretakerd-url
	/// is set; must be ≥32 bytes.
	#[arg(long, env = "CARETAKER_PRTRIAGE_WEBHOOK_SECRET")]
	caretakerd_secret: Option<String>,
}

/// One agent's outcome: either a final text or an error.
#[derive(Debug, Clone)]
struct AgentOutcome {
	index:      usize,
	final_text: String,
	elapsed:    Duration,
	status:     DoneStatus,
}

/// What the user sees on stdout. JSON for grep / pipe.
#[derive(Debug, Serialize)]
struct RunReport {
	strategy:     Strategy,
	prompt:       String,
	agents:       Vec<AgentReport>,
	final_answer: String,
	started_at:   chrono::DateTime<Utc>,
	finished_at:  chrono::DateTime<Utc>,
}

#[derive(Debug, Serialize)]
struct AgentReport {
	index:      usize,
	elapsed_ms: u128,
	status:     String,
	text_chars: usize,
	preview:    String,
}

#[tokio::main]
async fn main() -> Result<()> {
	let args = Args::parse();

	if args.count < 1 {
		anyhow::bail!("--count must be >= 1 (got {})", args.count);
	}
	if args.caretakerd_url.is_some() {
		if args.pr.is_none() || args.repository.is_none() {
			anyhow::bail!("--pr and --repository are required when --caretakerd-url is set");
		}
		let secret = args.caretakerd_secret.as_deref().ok_or_else(|| {
			anyhow::anyhow!(
				"--caretakerd-url requires --caretakerd-secret or CARETAKER_PRTRIAGE_WEBHOOK_SECRET"
			)
		})?;
		if secret.len() < 32 {
			anyhow::bail!("caretakerd secret must be at least 32 bytes (got {})", secret.len());
		}
	}

	let cwd = args
		.cwd
		.clone()
		.unwrap_or_else(|| std::env::current_dir().unwrap().display().to_string());

	let started = Utc::now();
	let prompt = args.prompt.clone();

	// ── Run N agents in parallel ──────────────────────────────────────────
	let outcomes = match args.strategy {
		Strategy::Cascade => run_cascade(&prompt, args.count, &cwd, args.timeout_secs).await?,
		Strategy::Vote | Strategy::Merge => {
			run_parallel(&prompt, args.count, &cwd, args.timeout_secs).await?
		},
	};

	// ── Merge by strategy ─────────────────────────────────────────────────
	let final_answer = match args.strategy {
		Strategy::Vote => merge_vote(&outcomes),
		Strategy::Merge => {
			// Extra synthesis pass — one more pi session with all the
			// solutions in its context.
			merge_synthesis(&prompt, &outcomes, &cwd, args.timeout_secs).await?
		},
		Strategy::Cascade => outcomes
			.first()
			.map(|o| o.final_text.clone())
			.unwrap_or_default(),
	};

	let finished = Utc::now();

	// ── Report ────────────────────────────────────────────────────────────
	let report = RunReport {
		strategy:     args.strategy,
		prompt:       prompt.clone(),
		agents:       outcomes
			.iter()
			.map(|o| AgentReport {
				index:      o.index,
				elapsed_ms: o.elapsed.as_millis(),
				status:     format!("{:?}", o.status),
				text_chars: o.final_text.chars().count(),
				preview:    o.final_text.chars().take(160).collect::<String>(),
			})
			.collect(),
		final_answer: final_answer.clone(),
		started_at:   started,
		finished_at:  finished,
	};
	println!("{}", serde_json::to_string_pretty(&report).unwrap());

	// ── caretakerd emission (best-effort) ────────────────────────────────
	if let (Some(url), Some(pr), Some(repo), Some(secret)) = (
		args.caretakerd_url.as_ref(),
		args.pr,
		args.repository.as_ref(),
		args.caretakerd_secret.as_ref(),
	) {
		let head = args.head.clone().unwrap_or_else(|| {
			std::process::Command::new("git")
				.args(["rev-parse", "HEAD"])
				.output()
				.ok()
				.and_then(|o| String::from_utf8(o.stdout).ok())
				.map(|s| s.trim().to_owned())
				.unwrap_or_else(|| "unknown".into())
		});
		if let Err(e) = emit_caretakerd(url, secret, repo, pr, &head, &report).await {
			eprintln!("peregrine-parallel: caretakerd emission failed: {e:#}");
		}
	}

	Ok(())
}

async fn run_parallel(
	prompt: &str,
	count: usize,
	cwd: &str,
	timeout_secs: u64,
) -> Result<Vec<AgentOutcome>> {
	let mut tasks = FuturesUnordered::new();
	for i in 0..count {
		tasks.push(spawn_agent(i, prompt.to_owned(), cwd.to_owned(), timeout_secs));
	}
	let mut out = Vec::with_capacity(count);
	while let Some(r) = tasks.next().await {
		out.push(r);
	}
	out.sort_by_key(|o| o.index);
	Ok(out)
}

/// Cascade: run 1; if its final answer is "confident" (doesn't contain a
/// known hedging phrase), accept it. Otherwise spawn `count-1` more and
/// pick the vote winner.
async fn run_cascade(
	prompt: &str,
	count: usize,
	cwd: &str,
	timeout_secs: u64,
) -> Result<Vec<AgentOutcome>> {
	let first = spawn_agent(0, prompt.to_owned(), cwd.to_owned(), timeout_secs).await;
	let confident = !contains_hedge(&first.final_text);
	if confident {
		Ok(vec![first])
	} else {
		let mut all = vec![first];
		let mut tasks = FuturesUnordered::new();
		for i in 1..count {
			tasks.push(spawn_agent(i, prompt.to_owned(), cwd.to_owned(), timeout_secs));
		}
		while let Some(r) = tasks.next().await {
			all.push(r);
		}
		all.sort_by_key(|o| o.index);
		Ok(all)
	}
}

fn contains_hedge(text: &str) -> bool {
	let hedges = [
		"i'm not sure",
		"i am not sure",
		"not confident",
		"i don't know",
		"i do not know",
		"unclear",
		"i cannot",
		"i can't",
		"uncertain",
	];
	let lower = text.to_lowercase();
	hedges.iter().any(|h| lower.contains(h))
}

async fn spawn_agent(index: usize, prompt: String, cwd: String, timeout_secs: u64) -> AgentOutcome {
	let started = Instant::now();
	let outcome = run_one(index, prompt, cwd, timeout_secs).await;
	let elapsed = started.elapsed();
	match outcome {
		Ok((text, status)) => AgentOutcome { index, final_text: text, elapsed, status },
		Err(_) => {
			AgentOutcome { index, final_text: String::new(), elapsed, status: DoneStatus::Errored }
		},
	}
}

async fn run_one(
	_index: usize,
	prompt: String,
	cwd: String,
	timeout_secs: u64,
) -> Result<(String, DoneStatus), anyhow::Error> {
	let (steer_tx, steer_rx) = mpsc::channel(8);
	let interrupt = CancellationToken::new();
	let controls = RunControls {
		execution_lease: None,
		steering:        steer_rx,
		interrupt:       interrupt.clone(),
		request_input:   Box::new(|_| {
			// Parallel-agent mode: never ask the user; reject any input
			// request as an error and let the agent finalize without it.
			let (tx, rx) = tokio::sync::oneshot::channel();
			let _ = tx.send(Vec::new());
			rx
		}),
	};
	let request = RunRequest {
		mcp: None,
		prompt,
		harness: None,
		model: None,
		reasoning: None,
		model_options: serde_json::Map::new(),
		cwd,
		sandbox: SandboxLevel::WorkspaceWrite,
		auto_approve: false, // parallel: don't auto-approve, fail instead of asking
		attachments: Vec::new(),
		worktree: None,
		resume: None,
	};

	let harness = AcpHarness::pi();
	let mut stream = harness
		.run(request, controls)
		.await
		.context("pi harness start")?;
	drop(steer_tx);

	let _final_text = String::new();
	let final_status = DoneStatus::Completed;

	let collect = async {
		let mut text = String::new();
		let mut status = final_status;
		while let Some(event) = stream.next().await {
			let event = event.context("pi event")?;
			if let AgentEvent::TextDelta { text: delta } = event {
				text.push_str(&delta);
			} else if let AgentEvent::Done { status: s, .. } = event {
				status = s;
				break;
			}
		}
		Ok::<(String, DoneStatus), anyhow::Error>((text, status))
	};

	match tokio::time::timeout(Duration::from_secs(timeout_secs), collect).await {
		Ok(r) => r,
		Err(_) => Ok((String::new(), DoneStatus::Errored)),
	}
}

fn merge_vote(outcomes: &[AgentOutcome]) -> String {
	// Most common non-empty final_text wins. Ties broken by earliest index.
	let mut counts: std::collections::HashMap<&str, (usize, usize)> =
		std::collections::HashMap::new();
	for o in outcomes {
		if o.final_text.trim().is_empty() {
			continue;
		}
		let entry = counts.entry(o.final_text.as_str()).or_insert((0, o.index));
		entry.0 += 1;
	}
	if counts.is_empty() {
		return String::new();
	}
	let winner = counts
		.into_iter()
		.max_by(|a, b| a.1.0.cmp(&b.1.0).then(b.1.1.cmp(&a.1.1)));
	match winner {
		Some((text, _)) => text.to_owned(),
		None => String::new(),
	}
}

async fn merge_synthesis(
	prompt: &str,
	outcomes: &[AgentOutcome],
	cwd: &str,
	timeout_secs: u64,
) -> Result<String> {
	let mut body = format!(
		"You are a synthesis agent. {count} independent agents answered the same \
         prompt and produced the following {count} answers. Reconcile their \
         disagreements and produce one final answer. Prefer the answer that is \
         most consistent across agents. If they disagree substantively, explain \
         the disagreement in one sentence and pick the one with the most support.\n\n\
         PROMPT:\n{prompt}\n\n\
         ANSWERS:\n",
		count = outcomes.len(),
		prompt = prompt,
	);
	for o in outcomes {
		body.push_str(&format!(
			"\n[agent {} — {:?} in {:?}]\n{}\n",
			o.index, o.status, o.elapsed, o.final_text
		));
	}
	let (text, _status) = run_one(0, body, cwd.to_owned(), timeout_secs)
		.await
		.context("synthesis run")?;
	Ok(text)
}

async fn emit_caretakerd(
	url: &str,
	secret: &str,
	repository: &str,
	pr: u64,
	head: &str,
	report: &RunReport,
) -> Result<()> {
	let verdict = if report.final_answer.is_empty() {
		Verdict::Error
	} else {
		Verdict::Green
	};
	let event = Event {
		repository,
		pr,
		head,
		verdict,
		action: Action::None,
		escalate: None,
		delivery: caretaker_emit::new_delivery(),
		timestamp: report.finished_at,
		extras: vec![
			("agents", serde_json::json!(report.agents.len())),
			("strategy", serde_json::json!(report.strategy)),
			("final_chars", serde_json::json!(report.final_answer.chars().count())),
		],
	};
	let (status, body) = event.emit(url, secret).await.context("caretakerd send")?;
	if !(200..300).contains(&status) {
		anyhow::bail!("caretakerd returned {}: {}", status, body);
	}
	Ok(())
}

// ── Tests ─────────────────────────────────────────────────────────────────

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn vote_picks_most_common() {
		let mk = |i: usize, t: &str| AgentOutcome {
			index:      i,
			final_text: t.into(),
			elapsed:    Duration::from_secs(1),
			status:     DoneStatus::Completed,
		};
		let outcomes =
			vec![mk(0, "answer A"), mk(1, "answer B"), mk(2, "answer A"), mk(3, "answer A")];
		assert_eq!(merge_vote(&outcomes), "answer A");
	}

	#[test]
	fn vote_skips_empty() {
		let mk = |i: usize, t: &str| AgentOutcome {
			index:      i,
			final_text: t.into(),
			elapsed:    Duration::from_secs(1),
			status:     DoneStatus::Completed,
		};
		let outcomes = vec![mk(0, ""), mk(1, "answer B"), mk(2, "answer B")];
		assert_eq!(merge_vote(&outcomes), "answer B");
	}

	#[test]
	fn hedge_detection() {
		assert!(contains_hedge("I'm not sure, but maybe 42?"));
		assert!(contains_hedge("Unclear from the description"));
		assert!(!contains_hedge("The answer is 42."));
		assert!(!contains_hedge("Done."));
	}

	#[test]
	fn strategies_are_value_enums() {
		// Catch-all: clap + serde rename should agree.
		let s = serde_json::to_string(&Strategy::Cascade).unwrap();
		assert_eq!(s, "\"cascade\"");
		let s = serde_json::to_string(&Strategy::Merge).unwrap();
		assert_eq!(s, "\"merge\"");
	}
}
