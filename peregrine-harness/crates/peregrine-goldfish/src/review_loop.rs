//! The review loop: fresh reviewers each round, retry once then `not_run`, two
//! consecutive clean rounds to converge, 5 rounds at most.
//!
//! Rules from google/elephant-goldfish-model (`egm-review-loop`,
//! `egm-synthesizer`, Apache-2.0):
//! * a review in the same context is not a goldfish review, so with no
//!   fresh-context spawn the loop refuses to start
//!   ([`LoopError::NoFreshContext`]);
//! * a reviewer that fails did not review: retried once, then recorded
//!   [`Status::NotRun`], which is never "zero findings" and makes the round not
//!   clean;
//! * a finding is settled when contested or accepted without a fix; a settled
//!   finding raised again by a later reviewer is not re-opened;
//! * a round is clean when no reviewer raised a blocker or major finding that
//!   is not settled and no reviewer is `not_run`; nits never block; cleanliness
//!   is decided before that round's fixes;
//! * converged = two consecutive clean rounds; cap = 5 rounds;
//! * churn: a finding at the scope of a fix applied earlier. The loop stops and
//!   hands it to the human instead of looping (conservative: it does not judge
//!   whether reverting the fix would resolve it).

use std::collections::BTreeSet;

use crate::{
	context::{ContextError, ReviewerContext},
	persona::REVIEWER_TOOLS,
};

pub const ROUND_CAP: usize = 5;
/// Consecutive clean rounds that end the loop.
pub const CLEAN_ROUNDS_TO_CONVERGE: usize = 2;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Severity {
	Blocker,
	Major,
	Nit,
}

impl Severity {
	pub fn as_str(self) -> &'static str {
		match self {
			Self::Blocker => "blocker",
			Self::Major => "major",
			Self::Nit => "nit",
		}
	}
}

/// What a reviewer reports, before the loop gives it an id.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RawFinding {
	pub severity: Severity,
	/// Affected scope: a section heading or a line range. Used to match settled
	/// findings and fixes.
	pub scope:    String,
	pub summary:  String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Finding {
	/// `<reviewer>-<round>-<n>`
	pub id:       String,
	pub severity: Severity,
	pub scope:    String,
	pub summary:  String,
	/// Settled when it arrived (a settled scope raised again); decided before
	/// the round's fixes.
	pub settled:  bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
	Completed,
	NotRun,
}

impl Status {
	pub fn as_str(self) -> &'static str {
		match self {
			Self::Completed => "completed",
			Self::NotRun => "not_run",
		}
	}
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SpawnError {
	/// The harness cannot start a fresh-context subagent at all. Fatal: the
	/// review stops.
	NoFreshContext,
	/// This reviewer failed, timed out or returned nothing. Retried once.
	Failed(String),
}

/// Starts a fresh-context subagent for one reviewer. The only thing it receives
/// is the context.
pub trait Spawner {
	/// Can this harness start a subagent with no conversation history?
	fn fresh_context_available(&self) -> bool;
	fn spawn(
		&mut self,
		reviewer: &str,
		round: usize,
		context: &ReviewerContext,
	) -> Result<Vec<RawFinding>, SpawnError>;
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Resolution {
	/// Ids of findings the elephant contested or accepted as a recorded risk:
	/// settled from now on.
	pub settled_ids:        Vec<String>,
	/// Scopes of the fixes applied to the draft this round.
	pub applied_fix_scopes: Vec<String>,
	/// The human (or the elephant) halts the loop.
	pub halt:               bool,
}

/// The persistent side: holds the conversation, applies approved fixes. It
/// never reviews.
pub trait Elephant {
	fn resolve(&mut self, round: &RoundRecord) -> Resolution;
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReviewerRecord {
	pub reviewer: String,
	pub instance: String,
	pub status:   Status,
	pub attempts: u8,
	/// `(role, path)` of everything the reviewer was given.
	pub inputs:   Vec<(String, String)>,
	pub findings: Vec<Finding>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RoundRecord {
	pub round:     usize,
	pub reviewers: Vec<ReviewerRecord>,
	pub clean:     bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
	Converged,
	Cap,
	Churn,
	Halted,
}

impl Outcome {
	pub fn as_str(self) -> &'static str {
		match self {
			Self::Converged => "converged",
			Self::Cap => "cap",
			Self::Churn => "churn",
			Self::Halted => "halted",
		}
	}
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LoopResult {
	pub rounds:           Vec<RoundRecord>,
	pub outcome:          Outcome,
	/// Source files the draft referenced in the last round (for the record's
	/// `draft_references`).
	pub draft_references: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LoopError {
	/// No fresh-context spawn: a review in the same context is not a goldfish
	/// review. Stop.
	NoFreshContext,
	NoReviewers,
	Context(ContextError),
}

impl std::fmt::Display for LoopError {
	fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
		match self {
			Self::NoFreshContext => f.write_str(
				"no fresh-context subagent is available; a review in the same context is not a \
				 goldfish review",
			),
			Self::NoReviewers => f.write_str("no reviewers requested"),
			Self::Context(e) => write!(f, "{e}"),
		}
	}
}

impl std::error::Error for LoopError {}

impl From<ContextError> for LoopError {
	fn from(e: ContextError) -> Self {
		Self::Context(e)
	}
}

fn blocks(f: &Finding) -> bool {
	matches!(f.severity, Severity::Blocker | Severity::Major) && !f.settled
}

/// Run the loop. `context_for(reviewer, round)` builds a fresh
/// [`ReviewerContext`] each time, so an edited draft is re-read before every
/// round.
pub fn run(
	reviewers: &[&str],
	max_rounds: usize,
	context_for: &dyn Fn(&str, usize) -> Result<ReviewerContext, ContextError>,
	spawner: &mut dyn Spawner,
	elephant: &mut dyn Elephant,
) -> Result<LoopResult, LoopError> {
	if reviewers.is_empty() {
		return Err(LoopError::NoReviewers);
	}
	if !spawner.fresh_context_available() {
		return Err(LoopError::NoFreshContext);
	}
	let max_rounds = max_rounds.clamp(1, ROUND_CAP);
	let mut rounds: Vec<RoundRecord> = Vec::new();
	let mut settled_scopes: BTreeSet<String> = BTreeSet::new();
	let mut fixed_scopes: BTreeSet<String> = BTreeSet::new();
	let mut consecutive_clean = 0usize;
	let mut references: Vec<String> = Vec::new();

	for round in 1..=max_rounds {
		let mut records: Vec<ReviewerRecord> = Vec::new();
		let mut churn = false;
		for reviewer in reviewers {
			let context = context_for(reviewer, round)?;
			references = context.references().to_vec();
			let instance = format!("{reviewer}-r{round}-a");
			let inputs: Vec<(String, String)> = context
				.inputs()
				.iter()
				.map(|i| (i.role.as_str().to_owned(), i.path.clone()))
				.collect();
			let mut attempts = 0u8;
			let mut outcome: Option<Vec<RawFinding>> = None;
			while attempts < 2 && outcome.is_none() {
				attempts += 1;
				match spawner.spawn(reviewer, round, &context) {
					Ok(found) => outcome = Some(found),
					Err(SpawnError::NoFreshContext) => return Err(LoopError::NoFreshContext),
					Err(SpawnError::Failed(_)) => {},
				}
			}
			let (status, findings) = match outcome {
				Some(raw) => {
					let findings: Vec<Finding> = raw
						.into_iter()
						.enumerate()
						.map(|(i, r)| {
							if fixed_scopes.contains(&r.scope) {
								churn = true;
							}
							Finding {
								id:       format!("{reviewer}-{round}-{}", i + 1),
								severity: r.severity,
								settled:  settled_scopes.contains(&r.scope),
								scope:    r.scope,
								summary:  r.summary,
							}
						})
						.collect();
					(Status::Completed, findings)
				},
				None => (Status::NotRun, Vec::new()),
			};
			records.push(ReviewerRecord {
				reviewer: (*reviewer).to_owned(),
				instance,
				status,
				attempts,
				inputs,
				findings,
			});
		}
		let clean = records
			.iter()
			.all(|r| r.status == Status::Completed && !r.findings.iter().any(blocks));
		let record = RoundRecord { round, reviewers: records, clean };
		consecutive_clean = if clean { consecutive_clean + 1 } else { 0 };
		rounds.push(record);

		let stop = |outcome: Outcome, rounds: Vec<RoundRecord>, references: Vec<String>| {
			Ok(LoopResult { rounds, outcome, draft_references: references })
		};
		if consecutive_clean >= CLEAN_ROUNDS_TO_CONVERGE {
			return stop(Outcome::Converged, rounds, references);
		}
		if churn {
			return stop(Outcome::Churn, rounds, references);
		}
		let resolution = match rounds.last() {
			Some(last) => elephant.resolve(last),
			None => Resolution::default(),
		};
		// Settled findings keep their scope settled for every later reviewer.
		if let Some(last) = rounds.last() {
			for f in last.reviewers.iter().flat_map(|r| r.findings.iter()) {
				if resolution.settled_ids.contains(&f.id) {
					settled_scopes.insert(f.scope.clone());
				}
			}
		}
		fixed_scopes.extend(resolution.applied_fix_scopes);
		if resolution.halt {
			return stop(Outcome::Halted, rounds, references);
		}
		if round == max_rounds {
			// A caller-chosen cap below the 5 round cap is a halt, not the EGM cap.
			let outcome = if max_rounds == ROUND_CAP {
				Outcome::Cap
			} else {
				Outcome::Halted
			};
			return stop(outcome, rounds, references);
		}
	}
	Ok(LoopResult { rounds, outcome: Outcome::Halted, draft_references: references })
}

/// The tools every reviewer gets. Re-exported so a harness adapter cannot widen
/// them by accident.
pub fn reviewer_tools() -> &'static [&'static str] {
	&REVIEWER_TOOLS
}
