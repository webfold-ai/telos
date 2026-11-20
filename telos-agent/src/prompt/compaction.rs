//! T3 — the compaction ladder, its circuit breaker and the boundary lineage
//! (`docs/ARCHITECTURE.md` §12, `docs/DIAGNOSTICS.md` §1 `compaction`).
//!
//! A compaction is the single sanctioned cache break. It walks a cheapest-first
//! ladder; a circuit breaker stops a runaway loop on a failing fixture (one
//! that cannot reduce tokens); each boundary is appended as an event whose
//! `boundary_id` chains the previous boundary, so lineage is verifiable across
//! resume/fork (W04).
//!
//! The ladder deliberately does not tokenize or choose thresholds: the caller
//! supplies `tokens_before`/`target` from a pinned instrument, and the
//! `cache_break` cause is **derived** by comparing [`telos_core::cache::PrefixShape`]
//! projections, never declared.

use telos_core::store::hash::sha256_hex;

use crate::types::{CompactionStrategy, CompactionTrigger, Event, EventKind};

/// The frozen boundary-id formula:
///
/// ```text
/// boundary_id = sha256_hex(
///     "intent.compaction.boundary.v1" || 0x00
///     || prev_boundary_id (or empty) || 0x00
///     || turn (u64 BE) || tokens_before (u64 BE) || tokens_after (u64 BE)
///     || trigger || 0x00 || strategy )
/// ```
///
/// The previous id is part of the hash, so the boundaries form a tamper-evident
/// chain that resume can re-verify without trusting the declaring path.
fn compute_boundary_id(
    prev: Option<&str>,
    turn: u64,
    trigger: CompactionTrigger,
    strategy: CompactionStrategy,
    tokens_before: u64,
    tokens_after: u64,
) -> String {
    let mut buf = Vec::new();
    buf.extend_from_slice(b"intent.compaction.boundary.v1\0");
    if let Some(prev) = prev {
        buf.extend_from_slice(prev.as_bytes());
    }
    buf.push(0);
    buf.extend_from_slice(&turn.to_be_bytes());
    buf.extend_from_slice(&tokens_before.to_be_bytes());
    buf.extend_from_slice(&tokens_after.to_be_bytes());
    buf.extend_from_slice(trigger.as_str().as_bytes());
    buf.push(0);
    buf.extend_from_slice(strategy.as_str().as_bytes());
    sha256_hex(&buf)
}

/// One compaction boundary. `boundary_id` is the chain hash; `prev_boundary_id`
/// is the previous link (`None` for the first boundary).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CompactionBoundary {
    pub turn: u64,
    pub boundary_id: String,
    pub prev_boundary_id: Option<String>,
    pub trigger: CompactionTrigger,
    pub strategy: CompactionStrategy,
    pub tokens_before: u64,
    pub tokens_after: u64,
}

impl CompactionBoundary {
    /// Build the next boundary in a chain (`prev` names the previous boundary).
    pub fn new(
        turn: u64,
        prev: Option<&CompactionBoundary>,
        trigger: CompactionTrigger,
        strategy: CompactionStrategy,
        tokens_before: u64,
        tokens_after: u64,
    ) -> Self {
        let prev_boundary_id = prev.map(|b| b.boundary_id.clone());
        let boundary_id = compute_boundary_id(
            prev_boundary_id.as_deref(),
            turn,
            trigger,
            strategy,
            tokens_before,
            tokens_after,
        );
        Self {
            turn,
            boundary_id,
            prev_boundary_id,
            trigger,
            strategy,
            tokens_before,
            tokens_after,
        }
    }

    pub fn saved(&self) -> u64 {
        self.tokens_before.saturating_sub(self.tokens_after)
    }

    /// The appendable event. `cache_break` is the caller's **derived** cause
    /// (`telos_core::cache::PrefixShape` compare), never a free-text reason.
    pub fn to_event(&self, cache_break: Option<telos_core::cache::BreakCause>) -> EventKind {
        EventKind::Compaction(crate::types::CompactionEvent {
            turn: self.turn,
            boundary_id: self.boundary_id.clone(),
            prev_boundary_id: self.prev_boundary_id.clone(),
            trigger: self.trigger,
            strategy: self.strategy,
            tokens_before: self.tokens_before,
            tokens_after: self.tokens_after,
            saved: self.saved(),
            cache_break,
        })
    }
}

/// A boundary-lineage violation. Lineage is a hash chain: a tampered id, a
/// wrong predecessor link, or a non-compaction event in the stream is refused.
#[derive(Debug, PartialEq, Eq)]
pub enum LineageError {
    /// The event's `prev_boundary_id` does not name the last boundary.
    WrongPredecessor {
        expected: Option<String>,
        found: Option<String>,
    },
    /// The event's `boundary_id` is not the hash of its content.
    BadHash { found: String },
}

impl std::fmt::Display for LineageError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::WrongPredecessor { expected, found } => write!(
                f,
                "boundary lineage break: expected predecessor {expected:?}, found {found:?}"
            ),
            Self::BadHash { found } => {
                write!(f, "boundary {found} does not hash its content")
            }
        }
    }
}

impl std::error::Error for LineageError {}

/// The ordered boundary chain of one session, rebuilt from the event stream.
#[derive(Clone, Debug, Default)]
pub struct BoundaryLineage {
    boundaries: Vec<CompactionBoundary>,
}

impl BoundaryLineage {
    pub fn new() -> Self {
        Self::default()
    }

    /// Rebuild from a replayed log (`telos_agent::eventlog::replay`). Each
    /// `compaction` event is verified against the previous link and its own
    /// hash, so lineage survives resume even if a declaring path was bypassed.
    pub fn from_events(events: &[Event]) -> Result<Self, LineageError> {
        let mut lineage = Self::new();
        for event in events {
            if let EventKind::Compaction(payload) = &event.kind {
                let boundary = CompactionBoundary {
                    turn: payload.turn,
                    boundary_id: payload.boundary_id.clone(),
                    prev_boundary_id: payload.prev_boundary_id.clone(),
                    trigger: payload.trigger,
                    strategy: payload.strategy,
                    tokens_before: payload.tokens_before,
                    tokens_after: payload.tokens_after,
                };
                lineage.push(boundary)?;
            }
        }
        Ok(lineage)
    }

    pub fn boundaries(&self) -> &[CompactionBoundary] {
        &self.boundaries
    }

    pub fn last(&self) -> Option<&CompactionBoundary> {
        self.boundaries.last()
    }

    /// Append a boundary, verifying the predecessor link and recomputing the
    /// chain hash from content.
    pub fn push(&mut self, boundary: CompactionBoundary) -> Result<(), LineageError> {
        let expected = self.last().map(|b| b.boundary_id.clone());
        if boundary.prev_boundary_id != expected {
            return Err(LineageError::WrongPredecessor {
                expected,
                found: boundary.prev_boundary_id.clone(),
            });
        }
        let recomputed = compute_boundary_id(
            boundary.prev_boundary_id.as_deref(),
            boundary.turn,
            boundary.trigger,
            boundary.strategy,
            boundary.tokens_before,
            boundary.tokens_after,
        );
        if recomputed != boundary.boundary_id {
            return Err(LineageError::BadHash {
                found: boundary.boundary_id.clone(),
            });
        }
        self.boundaries.push(boundary);
        Ok(())
    }

    /// The next boundary in this chain (computes `prev` from the last link).
    pub fn next(
        &self,
        turn: u64,
        trigger: CompactionTrigger,
        strategy: CompactionStrategy,
        tokens_before: u64,
        tokens_after: u64,
    ) -> CompactionBoundary {
        CompactionBoundary::new(
            turn,
            self.last(),
            trigger,
            strategy,
            tokens_before,
            tokens_after,
        )
    }
}

/// Why the breaker stopped the ladder.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BreakerTrip {
    /// A rung made no progress (`saved < min_saved`): the runaway-loop case.
    NoProgress,
    /// The attempt budget was exhausted without reaching the target.
    AttemptBudget,
}

/// Circuit-breaker thresholds. `min_saved` is the least useful reduction.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BreakerPolicy {
    pub max_attempts: u32,
    pub min_saved: u64,
}

impl Default for BreakerPolicy {
    fn default() -> Self {
        Self {
            max_attempts: 3,
            min_saved: 1,
        }
    }
}

/// The circuit breaker. It is the only thing that bounds a ladder whose rungs
/// stop reducing tokens; removing the no-progress trip lets an exhausted ladder
/// run on rather than stop, which is the seeded mutation of W05 control 2.
#[derive(Clone, Debug)]
pub struct CompactionBreaker {
    policy: BreakerPolicy,
    attempts: u32,
    trip: Option<BreakerTrip>,
}

impl CompactionBreaker {
    pub fn new(policy: BreakerPolicy) -> Self {
        Self {
            policy,
            attempts: 0,
            trip: None,
        }
    }

    /// Record one rung's saving. Returns `Some` exactly when this attempt
    /// tripped the breaker.
    pub fn record(&mut self, saved: u64) -> Option<BreakerTrip> {
        if self.trip.is_some() {
            return self.trip;
        }
        self.attempts += 1;
        if saved < self.policy.min_saved {
            self.trip = Some(BreakerTrip::NoProgress);
        } else if self.attempts >= self.policy.max_attempts {
            self.trip = Some(BreakerTrip::AttemptBudget);
        }
        self.trip
    }

    pub fn tripped(&self) -> bool {
        self.trip.is_some()
    }

    pub fn attempts(&self) -> u32 {
        self.attempts
    }

    pub fn trip(&self) -> Option<BreakerTrip> {
        self.trip
    }
}

/// The cheapest-first rung order.
pub fn standard_ladder() -> Vec<CompactionStrategy> {
    vec![
        CompactionStrategy::DropToolResults,
        CompactionStrategy::DigestOldest,
        CompactionStrategy::SummarizeOldest,
    ]
}

/// The ladder cursor: walks the rungs once per compaction attempt.
#[derive(Clone, Debug)]
pub struct CompactionLadder {
    rungs: Vec<CompactionStrategy>,
    cursor: usize,
}

impl CompactionLadder {
    pub fn new(rungs: Vec<CompactionStrategy>) -> Self {
        Self { rungs, cursor: 0 }
    }

    pub fn standard() -> Self {
        Self::new(standard_ladder())
    }

    pub fn next_rung(&mut self) -> Option<CompactionStrategy> {
        let rung = self.rungs.get(self.cursor).copied();
        if rung.is_some() {
            self.cursor += 1;
        }
        rung
    }

    pub fn remaining(&self) -> usize {
        self.rungs.len().saturating_sub(self.cursor)
    }
}

/// One rung's outcome: the tokens after applying it and the derived cache
/// break it caused.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StepResult {
    pub tokens_after: u64,
    pub cache_break: Option<telos_core::cache::BreakCause>,
}

/// The caller's rewrite engine. The ladder owns ordering and the breaker; the
/// actual block rewrite (and its token count) is supplied here, so W05 does
/// not invent a tokenizer (`docs/DIAGNOSTICS.md` §5).
pub trait CompactStep {
    fn apply(&mut self, strategy: CompactionStrategy) -> StepResult;
}

/// One recorded rung.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CompactionAttempt {
    pub strategy: CompactionStrategy,
    pub tokens_after: u64,
    pub saved: u64,
    pub cache_break: Option<telos_core::cache::BreakCause>,
}

/// Why the ladder stopped.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LadderStop {
    /// The prompt was already at or below the target; nothing was attempted.
    BelowThreshold,
    /// The target was reached.
    Reached,
    /// The breaker tripped.
    Breaker(BreakerTrip),
    /// The rungs ran out before reaching the target.
    Exhausted,
}

/// The ladder's result. A boundary exists iff at least one rung ran.
#[derive(Clone, Debug)]
pub struct LadderOutcome {
    pub boundary: Option<CompactionBoundary>,
    pub attempts: Vec<CompactionAttempt>,
    pub stop: LadderStop,
}

/// The ladder's inputs: what to compact and toward what target.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LadderRequest {
    pub turn: u64,
    pub trigger: CompactionTrigger,
    pub tokens_before: u64,
    pub target: u64,
}

/// Run the ladder from `request.tokens_before` toward `request.target`,
/// recording the boundary in `lineage` (with its `prev` link) when it
/// compacts. The breaker bounds the loop; on a failing fixture (a rung that
/// cannot reduce) it trips on the first no-progress attempt.
pub fn run_ladder(
    lineage: &mut BoundaryLineage,
    step: &mut impl CompactStep,
    ladder: &mut CompactionLadder,
    breaker: &mut CompactionBreaker,
    request: LadderRequest,
) -> Result<LadderOutcome, LineageError> {
    let LadderRequest {
        turn,
        trigger,
        tokens_before,
        target,
    } = request;
    if tokens_before <= target {
        return Ok(LadderOutcome {
            boundary: None,
            attempts: Vec::new(),
            stop: LadderStop::BelowThreshold,
        });
    }

    let mut now = tokens_before;
    let mut attempts = Vec::new();
    let stop;
    loop {
        if now <= target {
            stop = LadderStop::Reached;
            break;
        }
        let Some(strategy) = ladder.next_rung() else {
            stop = LadderStop::Exhausted;
            break;
        };
        let result = step.apply(strategy);
        let saved = now.saturating_sub(result.tokens_after);
        now = result.tokens_after;
        attempts.push(CompactionAttempt {
            strategy,
            tokens_after: now,
            saved,
            cache_break: result.cache_break,
        });
        if let Some(trip) = breaker.record(saved) {
            stop = LadderStop::Breaker(trip);
            break;
        }
    }

    let boundary = if attempts.is_empty() {
        None
    } else {
        let last = attempts
            .last()
            .map(|a| a.strategy)
            .unwrap_or(CompactionStrategy::SummarizeOldest);
        let boundary = lineage.next(turn, trigger, last, tokens_before, now);
        lineage.push(boundary.clone())?;
        Some(boundary)
    };

    Ok(LadderOutcome {
        boundary,
        attempts,
        stop,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use telos_core::cache::BreakCause;

    struct Failing;
    impl CompactStep for Failing {
        fn apply(&mut self, _strategy: CompactionStrategy) -> StepResult {
            StepResult {
                tokens_after: 900,
                cache_break: Some(BreakCause::Compaction),
            }
        }
    }

    struct Reducing {
        remaining_steps: u32,
    }
    impl CompactStep for Reducing {
        fn apply(&mut self, _strategy: CompactionStrategy) -> StepResult {
            self.remaining_steps -= 1;
            StepResult {
                tokens_after: if self.remaining_steps == 0 { 100 } else { 400 },
                cache_break: None,
            }
        }
    }

    fn events(boundaries: &[CompactionBoundary]) -> Vec<Event> {
        boundaries
            .iter()
            .enumerate()
            .map(|(i, b)| Event::new(i as u64, b.to_event(None)))
            .collect()
    }

    #[test]
    fn boundary_chain_survives_replay() {
        let mut lineage = BoundaryLineage::new();
        let b0 = lineage.next(
            0,
            CompactionTrigger::Auto,
            CompactionStrategy::DigestOldest,
            900,
            600,
        );
        lineage.push(b0).expect("first link");
        let b1 = lineage.next(
            1,
            CompactionTrigger::Manual,
            CompactionStrategy::SummarizeOldest,
            800,
            300,
        );
        lineage.push(b1).expect("second link");
        assert_eq!(lineage.last().map(|b| b.saved()), Some(500));

        let replayed = BoundaryLineage::from_events(&events(lineage.boundaries())).expect("replay");
        assert_eq!(replayed.boundaries(), lineage.boundaries());
        assert_eq!(
            replayed.boundaries()[1].prev_boundary_id.as_deref(),
            Some(replayed.boundaries()[0].boundary_id.as_str())
        );
    }

    #[test]
    fn tampered_boundary_is_refused() {
        let mut lineage = BoundaryLineage::new();
        let b = lineage.next(
            0,
            CompactionTrigger::Auto,
            CompactionStrategy::DigestOldest,
            900,
            600,
        );
        lineage.push(b).expect("first link");
        let mut forged = lineage.boundaries()[0].clone();
        forged.tokens_after = 1; // hash no longer matches the content
        let mut rebuilt = BoundaryLineage::new();
        assert_eq!(
            rebuilt.push(forged),
            Err(LineageError::BadHash {
                found: lineage.boundaries()[0].boundary_id.clone()
            })
        );
    }

    /// Control 2 seed: the failing fixture cannot reduce, so the breaker stops
    /// the ladder. Removing the no-progress trip makes the ladder exhaust all
    /// rungs and return `Exhausted` instead, reddening the control.
    #[test]
    fn breaker_stops_the_runaway_on_the_failing_fixture() {
        let mut lineage = BoundaryLineage::new();
        let mut ladder = CompactionLadder::standard();
        let mut breaker = CompactionBreaker::new(BreakerPolicy::default());
        let outcome = run_ladder(
            &mut lineage,
            &mut Failing,
            &mut ladder,
            &mut breaker,
            LadderRequest {
                turn: 0,
                trigger: CompactionTrigger::Auto,
                tokens_before: 900,
                target: 100,
            },
        )
        .expect("boundary records");
        assert_eq!(outcome.stop, LadderStop::Breaker(BreakerTrip::NoProgress));
        assert_eq!(
            outcome.attempts.len(),
            1,
            "trip on the first no-progress rung"
        );
        assert!(
            outcome.boundary.is_some(),
            "the attempt is still a boundary"
        );
        assert_eq!(outcome.boundary.map(|b| b.saved()), Some(0));
    }

    #[test]
    fn reducing_ladder_reaches_target_and_chains() {
        let mut lineage = BoundaryLineage::new();
        let mut ladder = CompactionLadder::standard();
        let mut breaker = CompactionBreaker::new(BreakerPolicy::default());
        let outcome = run_ladder(
            &mut lineage,
            &mut Reducing { remaining_steps: 2 },
            &mut ladder,
            &mut breaker,
            LadderRequest {
                turn: 0,
                trigger: CompactionTrigger::Checkpoint,
                tokens_before: 900,
                target: 100,
            },
        )
        .expect("boundary records");
        assert_eq!(outcome.stop, LadderStop::Reached);
        assert_eq!(outcome.attempts.len(), 2);
        assert_eq!(lineage.boundaries().len(), 1);
    }

    #[test]
    fn below_threshold_attempts_nothing() {
        let mut lineage = BoundaryLineage::new();
        let mut ladder = CompactionLadder::standard();
        let mut breaker = CompactionBreaker::new(BreakerPolicy::default());
        let outcome = run_ladder(
            &mut lineage,
            &mut Failing,
            &mut ladder,
            &mut breaker,
            LadderRequest {
                turn: 0,
                trigger: CompactionTrigger::Auto,
                tokens_before: 100,
                target: 100,
            },
        )
        .expect("no-op");
        assert_eq!(outcome.stop, LadderStop::BelowThreshold);
        assert!(outcome.boundary.is_none());
        assert!(lineage.boundaries().is_empty());
    }
}
