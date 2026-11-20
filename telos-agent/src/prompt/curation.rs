//! T4 — the memory-curation hook designed to be invoked at compaction
//! (`docs/DIRECTION.md` 2026-09-25 owner decision: the agent curates memory as
//! part of compaction). W05 defines the interface and the skip event; W10
//! implements a `CurationPass`, and the stale-memory ratio bound is
//! pre-registered with W10.
//!
//! **Wiring status.** Both entry points have production callers:
//! `model_loop::compact_and_curate`, reached from every
//! [`run_session`](crate::model_loop::run_session) step boundary, walks
//! [`run_ladder`](crate::prompt::run_ladder) once the projected prompt exceeds
//! [`COMPACTION_THRESHOLD_TOKENS`](crate::model_loop::COMPACTION_THRESHOLD_TOKENS),
//! appends the `compaction` row for the boundary it reached, then runs
//! [`run_curation_and_record`] — with the pass when a memory store is present,
//! with `None` otherwise. A production run over the threshold therefore appends
//! `compaction` rows, and appends `memory_curation_skipped` when curation is
//! absent or over budget; at or below the threshold the walk is skipped and no
//! row is appended. Registered mutation controls over this wiring:
//! `ctrl-w05-curation-skip` and `ctrl-w10-over-budget` (seeded removals in this
//! file) and `ctrl-w10-curation-step` (the compaction call in `model_loop.rs`).
//!
//! The rule this module enforces: when the pass is absent **or** declares a
//! cost above the budget, the pass does not run and a
//! [`MemoryCurationSkipped`](crate::types::MemoryCurationSkipped) event is
//! appended. Removing that emission (or running an over-budget pass anyway)
//! reddens W05 control 4.

use crate::types::{AgentError, CurationSkipReason, EventKind, Host, MemoryCurationSkipped};

/// What a curation pass costs: operations and pinned-tokenizer tokens.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CurationCost {
    pub ops: u32,
    pub tokens: u64,
}

/// The curation budget in force at a compaction.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CurationBudget {
    pub max_ops: u32,
    pub max_tokens: u64,
}

impl CurationBudget {
    pub const fn new(max_ops: u32, max_tokens: u64) -> Self {
        Self {
            max_ops,
            max_tokens,
        }
    }

    /// Over budget when either bound is exceeded.
    pub const fn admits(&self, cost: CurationCost) -> bool {
        cost.ops <= self.max_ops && cost.tokens <= self.max_tokens
    }
}

/// One curation operation. Typed so W10's receipt is machine-readable and the
/// Knowledge surface can render it; hard deletes are forbidden (append-only +
/// tombstones, `docs/DIRECTION.md`), so there is no `Delete` variant.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CurationOp {
    /// Merge duplicate entries into one.
    Merge { from: Vec<String>, into: String },
    /// Supersede an outdated entry with a newer one.
    Supersede { old: String, new: String },
    /// Retire a stale entry whose evidence cannot be refreshed: a tombstone
    /// naming the target and the reason, recoverable, never a drop. Distinct
    /// from [`CurationOp::Tombstone`], which marks a dead entry (an empty
    /// body). Both write a tombstone; only this one withdraws knowledge, so a
    /// consumer switching on this enum is told which happened. The event's
    /// `op` string is `retire` for this and `tombstone` for the other.
    Retire { id: String, reason: String },
    /// Tombstone a dead entry (never a hard delete).
    Tombstone { id: String, reason: String },
    /// Promote a recurring fact.
    Promote { id: String },
}

/// What the pass did, for the Log and for W10's receipts.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CurationReceipt {
    pub operations: Vec<CurationOp>,
    pub spent: CurationCost,
}

/// The inputs a curation pass reads. Memory storage stays W10's; W05 passes
/// only the boundary context and candidate ids.
#[derive(Clone, Copy, Debug)]
pub struct CurationContext<'a> {
    pub turn: u64,
    pub boundary_id: &'a str,
    /// Candidate memory ids known at this compaction boundary.
    pub memory_ids: &'a [String],
}

/// A curation failure. `OverBudget` is the only variant the hook turns into a
/// skip; a backend failure is surfaced, never silently swallowed.
#[derive(Debug, PartialEq, Eq)]
pub enum CurationError {
    OverBudget,
    Backend(String),
}

impl std::fmt::Display for CurationError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::OverBudget => write!(f, "curation over budget"),
            Self::Backend(m) => write!(f, "curation backend: {m}"),
        }
    }
}

impl std::error::Error for CurationError {}

/// The hook W10 implements.
pub trait CurationPass {
    /// The declared cost, checked before running (so an over-budget pass is
    /// skipped rather than half-applied).
    fn estimate(&self) -> CurationCost;

    /// Run curation at a boundary.
    fn curate(&mut self, ctx: &CurationContext<'_>) -> Result<CurationReceipt, CurationError>;
}

/// A skip, with the quantities needed to audit the decision. `declared` is
/// `None` when there was no pass (unknown, not zero).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CurationSkip {
    pub reason: CurationSkipReason,
    pub declared: Option<CurationCost>,
    pub budget: CurationBudget,
}

/// What the hook produced.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CurationOutcome {
    Ran(CurationReceipt),
    Skipped(CurationSkip),
}

impl CurationOutcome {
    pub fn skip_reason(&self) -> Option<CurationSkipReason> {
        match self {
            Self::Skipped(skip) => Some(skip.reason),
            Self::Ran(_) => None,
        }
    }
}

/// Run the pass if it is present and admits the budget; otherwise return a
/// skip. A backend error is surfaced (not converted into a skip).
pub fn run_curation(
    pass: Option<&mut dyn CurationPass>,
    budget: &CurationBudget,
    ctx: &CurationContext<'_>,
) -> Result<CurationOutcome, CurationError> {
    let Some(pass) = pass else {
        return Ok(CurationOutcome::Skipped(CurationSkip {
            reason: CurationSkipReason::Absent,
            declared: None,
            budget: *budget,
        }));
    };
    let declared = pass.estimate();
    if !budget.admits(declared) {
        return Ok(CurationOutcome::Skipped(CurationSkip {
            reason: CurationSkipReason::OverBudget,
            declared: Some(declared),
            budget: *budget,
        }));
    }
    match pass.curate(ctx) {
        Ok(receipt) => Ok(CurationOutcome::Ran(receipt)),
        Err(CurationError::OverBudget) => Ok(CurationOutcome::Skipped(CurationSkip {
            reason: CurationSkipReason::OverBudget,
            declared: Some(declared),
            budget: *budget,
        })),
        Err(other) => Err(other),
    }
}

/// The compaction-integrated hook: run curation and, when it is skipped,
/// append `memory_curation_skipped` to the session log. Returns the outcome so
/// the caller can render a receipt.
pub fn run_curation_and_record(
    host: &mut impl Host,
    pass: Option<&mut dyn CurationPass>,
    budget: &CurationBudget,
    ctx: &CurationContext<'_>,
) -> Result<CurationOutcome, AgentError> {
    let outcome = run_curation(pass, budget, ctx)
        .map_err(|e| AgentError::Usage(format!("curation failed: {e}")))?;
    if let CurationOutcome::Skipped(skip) = &outcome {
        host.append(EventKind::MemoryCurationSkipped(MemoryCurationSkipped {
            turn: ctx.turn,
            boundary_id: ctx.boundary_id.to_string(),
            reason: skip.reason,
            declared_ops: skip.declared.map(|c| u64::from(c.ops)),
            declared_tokens: skip.declared.map(|c| c.tokens),
            budget_ops: Some(u64::from(skip.budget.max_ops)),
            budget_tokens: Some(skip.budget.max_tokens),
        }))?;
    }
    Ok(outcome)
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Fake {
        estimate: CurationCost,
        calls: u32,
    }
    impl CurationPass for Fake {
        fn estimate(&self) -> CurationCost {
            self.estimate
        }
        fn curate(&mut self, _ctx: &CurationContext<'_>) -> Result<CurationReceipt, CurationError> {
            self.calls += 1;
            Ok(CurationReceipt {
                operations: vec![CurationOp::Tombstone {
                    id: "m1".into(),
                    reason: "stale".into(),
                }],
                spent: self.estimate,
            })
        }
    }

    fn ctx<'a>(ids: &'a [String]) -> CurationContext<'a> {
        CurationContext {
            turn: 1,
            boundary_id: "b1",
            memory_ids: ids,
        }
    }

    #[test]
    fn absent_pass_is_a_skip_not_a_silent_success() {
        let budget = CurationBudget::new(4, 100);
        let outcome = run_curation(None, &budget, &ctx(&[])).expect("skip");
        assert_eq!(outcome.skip_reason(), Some(CurationSkipReason::Absent));
        match outcome {
            CurationOutcome::Skipped(skip) => assert_eq!(skip.declared, None),
            other => panic!("expected skip, got {other:?}"),
        }
    }

    #[test]
    fn over_budget_pass_is_skipped_before_running() {
        let mut pass = Fake {
            estimate: CurationCost { ops: 9, tokens: 10 },
            calls: 0,
        };
        let budget = CurationBudget::new(4, 100);
        let outcome = run_curation(Some(&mut pass), &budget, &ctx(&[])).expect("skip");
        assert_eq!(outcome.skip_reason(), Some(CurationSkipReason::OverBudget));
        assert_eq!(
            pass.calls, 0,
            "an over-budget pass MUST NOT be half-applied"
        );
    }

    #[test]
    fn admitting_pass_runs() {
        let mut pass = Fake {
            estimate: CurationCost { ops: 1, tokens: 10 },
            calls: 0,
        };
        let budget = CurationBudget::new(4, 100);
        let outcome = run_curation(Some(&mut pass), &budget, &ctx(&[])).expect("run");
        assert!(matches!(outcome, CurationOutcome::Ran(_)));
        assert_eq!(pass.calls, 1);
    }
}
