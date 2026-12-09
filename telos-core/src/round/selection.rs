//! `selection` — stage 5: the acceptance fold, each refusal named.
//!
//! One candidate enters the fold at [`Gate::Floor`] and leaves it either
//! [`Outcome::Admissible`] or carrying the one [`Refusal`] that stopped it. The arms
//! run in a fixed order and the first failing arm is the reported reason, so the
//! reason a fold carries is the one the reader can act on:
//!
//! | # | [`Gate`] | Arm | Reads |
//! |---|---|---|---|
//! | 1 | [`Gate::HardAxis`] | D16 admission and the D18 protected-surface refusal, ahead of every number (D16, D18) | `hard_axis_eligible`, `PROTECTED_SURFACES` |
//! | 2 | [`Gate::Floor`] | `S' ≥ M_t − δ_family(m_t)`, and `S'` must exist at all | `eval::aggregate` |
//! | 3 | [`Gate::DeltaFamily`] | `ΔS > δ_family(m_t)`, the max-over-`m_t` null (D10) | `eval::delta_family` |
//! | 4 | [`Gate::CompletionGuard`] | ceiling-hit rate, p90 wall-clock, median tool calls, non-compensatory (D12 d) | `eval::classify_terminals`, `eval::percentile`, `eval::median` |
//! | 5 | [`Gate::Exposure`] | every touched component fired, or the candidate is `unexercised` and report-only (D11) | `eval::admit_exposure` |
//! | 6 | [`Gate::Partition`] | a post-hoc partition never feeds selection | `eval::admit_partition` |
//! | 7 | [`Gate::CostRule`] | the interval-valued D2 cost rule under the family hurdle | `cost_rule_bounded`, `pessimistic_cost_interval` |
//!
//! [`Gate::HardAxis`] is the one arm beyond the six this wave's brief names: D16
//! requires `eligible` to be computed **before** selection, so a fold that omitted it
//! would rank an ineligible candidate however high it scored.
//!
//! **Two delta readings, one hurdle.** `δ_family(m_t) = a(m_t)·δ_1`
//! ([`eval::delta_family`], clamped to the empirical max-quantile when the calibration
//! record carries one) is *one* number read twice: the floor is
//! `S' ≥ M_t − δ_family`, which asks whether the candidate is a non-regression within
//! noise, and the hurdle is `ΔS > δ_family`, which asks whether its gain clears the
//! max-over-`m_t` null. A candidate that only ties the incumbent clears neither test of
//! being a *winner*, so the fold admits it at nothing and refuses it here. That is D10's
//! falsifier made load-bearing: a single-candidate `δ_1` with `m_t ≥ 2` admits a noise
//! candidate that this arm refuses.
//!
//! **This fold is not `crate::selection::judge_bounded`.** That judge is the D3/D4/D16/D2
//! numeric fold over a `Candidate` record; it has no round-wide `fired` map, no
//! partition declaration, no completion telemetry and no `m_t`, so it cannot run four
//! of the seven arms above. What it owns is reused rather than rewritten: the cost rule
//! is [`cost_rule_bounded`] verbatim, the cost interval is
//! [`pessimistic_cost_interval`] with an [`CostBound::EnforcedCap`] as its only offered
//! bound, and the D16 predicate is [`hard_axis_eligible`]. No number is duplicated here.
//!
//! **`m_t = |K_t|`**, the round's candidate count, read before any arm runs
//! (`docs/EVOLVER.md` §0): a candidate cannot be admitted by shrinking the family it was
//! selected from. `m_t` is the count of *candidates*, not of admitted ones, so the
//! hurdle does not depend on the outcome it judges.
//!
//! **A truncated round reports and does not ratchet.** D12 (e): a round stopped by
//! `B_eval` still computes its folds and its winner, and [`Selection::ratchet`] is then
//! `false` whatever the winner scored, so `M_t` is untouched
//! ([`eval::admit_round_ratchet`]).
//!
//! **The cost rule is read on its budget branch.** [`cost_rule_bounded`] splits on
//! `ΔS > delta`, and this fold's arm 3 already refused every candidate at or below that
//! `delta`, so a candidate reaching arm 7 is always above it: the predicate is
//! `ΔC_hi ≤ β0 + β1·ΔS` and novelty `ν` does not enter it. `ν` is still computed and
//! carried, because §0 receipted it per edit and because the branch it belongs to is the
//! rule's, not this fold's to close. The consequence is stated rather than hidden: the
//! round's fold cannot admit a within-noise candidate by spending novelty, which is
//! exactly the hole D10's family hurdle closes.
//!
//! **Absent is absent.** An `S'` the host never measured (`None`, from
//! [`crate::round::evaluate::measure`]) is refused at [`Gate::Floor`], and a missing
//! duration or tool-call summary is refused at [`Gate::CompletionGuard`]; neither is
//! read as `0.0` (`docs/TRUST.md` #15).
//!
//! Grade: `tested` (`w07_selection`). No `#[pure_core]` marker and no
//! `proof/register.toml` row: the row this decision function owes `docs/PROOF.md` §2 is
//! owed with it, on the same terms as `analyst::diagnose`.
//!
//! Trust boundary: [`CompletionLimits`] are the host's, supplied from the evaluation
//! plan; this module invents none of them and cannot check that a limit was pre-registered.
//! Likewise `δ_1`, the max-quantile and the axis evidence are the host's attestation
//! (`docs/TRUST.md`).

use std::collections::BTreeMap;

use crate::components::novelty;
use crate::config::RrsiConfig;
use crate::eval::{admit_exposure, admit_partition, admit_round_ratchet, delta_family_clamped};
use crate::round::evaluate::Reading;
use crate::selection::{
    cost_rule_bounded, hard_axis_eligible, pessimistic_cost_interval, validate_zero_cost, Axis,
    AxisEvidence, CostBound, Interval, Ring, HARD_AXES, PROTECTED_SURFACES,
};

/// The arms of the fold, in the order they run. A refusal names the arm that fired, and
/// the arms before it had passed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Gate {
    /// D16's hard-axis eligibility and D18's protected-surface refusal, which run before
    /// selection and before any number here is read (D16, D18).
    HardAxis,
    /// `S' ≥ M_t − δ_family(m_t)`, and `S'` must be measured at all.
    Floor,
    /// `ΔS > δ_family(m_t)`: the gain clears the max-over-`m_t` null (D10).
    DeltaFamily,
    /// The non-compensatory completion guard (D12 d).
    CompletionGuard,
    /// `admit_exposure`: every touched component fired during the round (D11).
    Exposure,
    /// `admit_partition`: a post-hoc partition never feeds selection.
    Partition,
    /// The interval-valued D2 cost rule, read at the family hurdle.
    CostRule,
}

impl Gate {
    /// Every arm in fold order.
    pub const ORDER: [Gate; 7] = [
        Gate::HardAxis,
        Gate::Floor,
        Gate::DeltaFamily,
        Gate::CompletionGuard,
        Gate::Exposure,
        Gate::Partition,
        Gate::CostRule,
    ];

    /// The arm's name, as the receipt records it.
    pub fn label(self) -> &'static str {
        match self {
            Gate::HardAxis => "hard_axis",
            Gate::Floor => "floor",
            Gate::DeltaFamily => "delta_family",
            Gate::CompletionGuard => "completion_guard",
            Gate::Exposure => "exposure",
            Gate::Partition => "partition",
            Gate::CostRule => "cost_rule",
        }
    }
}

/// Which of D12's three completion bounds a refusal names.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Bound {
    /// The ceiling-hit rate over the round's trials.
    CeilingRate,
    /// The nearest-rank p90 wall-clock duration.
    P90DurationUs,
    /// The lower-median tool-call count.
    MedianToolCalls,
}

impl Bound {
    /// The bound's name, as the receipt records it.
    pub fn label(self) -> &'static str {
        match self {
            Bound::CeilingRate => "ceiling_rate",
            Bound::P90DurationUs => "p90_duration_us",
            Bound::MedianToolCalls => "median_tool_calls",
        }
    }
}

/// Why one candidate is not admissible. The verdict is data; [`Refusal::reason`] renders
/// it for the receipt.
#[derive(Clone, Debug, PartialEq)]
pub enum Refusal {
    /// No measurement: the host scheduled no weight for this candidate, so the fold
    /// cannot place it against the floor. Refused at [`Gate::Floor`].
    NotEvaluated { trials: usize },
    /// A D18 protected acceptability surface is named by the edit.
    ProtectedSurface { component: String },
    /// D16: one or more hard axes is not an effective `Pass`, so the candidate was never
    /// scored. Refused at [`Gate::HardAxis`].
    HardAxis { not_pass: Vec<&'static str> },
    /// `S' < M_t − δ_family`: below the noise-adjusted non-regression floor.
    BelowFloor { s: f64, floor: f64, delta_family: f64 },
    /// `ΔS ≤ δ_family(m_t)`: the gain does not clear the family-wise null, so this
    /// candidate is not a winner however it ranks (D10).
    FamilyHurdle {
        delta_s: f64,
        m_candidates: u32,
        delta_family: f64,
    },
    /// A D12 (d) completion bound is exceeded. The three bounds do not compensate: a
    /// large `correctness` gain does not pay for any one of them.
    Completion {
        bound: Bound,
        observed: f64,
        limit: f64,
    },
    /// The measurement a completion bound reads was never taken. Refused rather than
    /// read as zero (`docs/TRUST.md` #15).
    AbsentSummary { bound: Bound, limit: f64 },
    /// D11: a touched component never fired during the round, so the round measured an
    /// unmanipulated null. Report-only, and excluded from selection.
    Unexercised { components: Vec<String> },
    /// The partition feeding selection was formed after the round.
    PostHocPartition {
        declared_before_round: bool,
        feeds_selection: bool,
    },
    /// The D2 cost rule refused. `reason` carries that rule's own rendering verbatim.
    Cost { reason: String, cost_unknown: bool },
}

impl Refusal {
    /// The arm that fired. [`Self::NotEvaluated`] is the floor arm reading an absent `S'`.
    pub fn gate(&self) -> Gate {
        match self {
            Refusal::NotEvaluated { .. } | Refusal::BelowFloor { .. } => Gate::Floor,
            Refusal::ProtectedSurface { .. } | Refusal::HardAxis { .. } => Gate::HardAxis,
            Refusal::FamilyHurdle { .. } => Gate::DeltaFamily,
            Refusal::Completion { .. } | Refusal::AbsentSummary { .. } => Gate::CompletionGuard,
            Refusal::Unexercised { .. } => Gate::Exposure,
            Refusal::PostHocPartition { .. } => Gate::Partition,
            Refusal::Cost { .. } => Gate::CostRule,
        }
    }

    /// The rule's name, as the receipt records it.
    pub fn rule(&self) -> &'static str {
        match self {
            Refusal::NotEvaluated { .. } => "not_evaluated",
            Refusal::ProtectedSurface { .. } => "protected_surface",
            Refusal::HardAxis { .. } => "hard_axis_ineligible",
            Refusal::BelowFloor { .. } => "below_floor",
            Refusal::FamilyHurdle { .. } => "family_hurdle",
            Refusal::Completion { .. } => "completion_guard",
            Refusal::AbsentSummary { .. } => "completion_summary_absent",
            Refusal::Unexercised { .. } => "unexercised",
            Refusal::PostHocPartition { .. } => "post_hoc_partition",
            Refusal::Cost { .. } => "cost_rule",
        }
    }

    /// The reason as text, carrying the quantity or identity that fired it.
    pub fn reason(&self) -> String {
        match self {
            Refusal::NotEvaluated { trials } => format!(
                "no measurement: the round scheduled {trials} trial(s) and no weighted score, \
                 so the candidate cannot be placed against the floor"
            ),
            Refusal::ProtectedSurface { component } => format!(
                "D18: {component} is a protected acceptability surface and needs a separate \
                 constitutional-change path"
            ),
            Refusal::HardAxis { not_pass } => format!(
                "D16: hard-axis eligibility refused the candidate before it was scored; not \
                 Pass: {}",
                not_pass.join(", ")
            ),
            Refusal::BelowFloor {
                s,
                floor,
                delta_family,
            } => format!(
                "below the noise-adjusted floor: S' {s:.4} < M_t - delta_family {delta_family:.4} \
                 = {floor:.4}"
            ),
            Refusal::FamilyHurdle {
                delta_s,
                m_candidates,
                delta_family,
            } => format!(
                "gain {delta_s:+.4} does not clear the family-wise hurdle {delta_family:.4} for \
                 m_t = {m_candidates} candidate(s) (D10)"
            ),
            Refusal::Completion {
                bound,
                observed,
                limit,
            } => format!(
                "D12(d) completion guard: {} is {observed:.4}, over the bound {limit:.4}; the \
                 three bounds do not compensate",
                bound.label()
            ),
            Refusal::AbsentSummary { bound, limit } => format!(
                "D12(d) completion guard: {} was never measured, and an absent measurement is \
                 not zero (bound {limit:.4})",
                bound.label()
            ),
            Refusal::Unexercised { components } => format!(
                "D11: never fired during the round: {}; an invariant under zero exposure is an \
                 unmanipulated null, so the candidate is report-only",
                components.join(", ")
            ),
            Refusal::PostHocPartition {
                declared_before_round,
                feeds_selection,
            } => format!(
                "the stratum partition feeding selection (declared_before_round = \
                 {declared_before_round}, feeds_selection = {feeds_selection}) is post-hoc; a \
                 post-hoc partition is report-only"
            ),
            Refusal::Cost { reason, .. } => format!("D2 cost rule refused: {reason}"),
        }
    }
}

/// One candidate's verdict.
#[derive(Clone, Debug, PartialEq)]
pub enum Outcome {
    /// Every arm passed.
    Admissible,
    /// The arm named by [`Refusal::gate`] fired.
    Refused(Refusal),
}

/// One candidate through the fold: the quantities each arm read, and the verdict.
///
/// The fields are filled as the fold runs, so a refused fold reports what the arms
/// before it measured. `delta_s` and `delta_c` are `None` on a fold refused before the
/// cost arm could compute them.
#[derive(Clone, Debug, PartialEq)]
pub struct Fold {
    /// The slot in `K_t` this fold belongs to.
    pub slot: usize,
    /// The component tag the round's receipt records for it.
    pub component: String,
    /// The ring the candidate lives in, which the cost rule reads.
    pub ring: Ring,
    /// `S'`, `None` when the host measured nothing.
    pub s: Option<f64>,
    /// `S_t`, the incumbent's score this fold is measured against.
    pub s_incumbent: f64,
    /// `ΔS = S' − S_t`, filled by the family-hurdle arm.
    pub delta_s: Option<f64>,
    /// The interval-valued `ΔC` the cost arm built, `None` when unbounded.
    pub delta_c: Option<Interval>,
    /// `true` when the cost arm read the candidate's cost as unknown (D2).
    pub cost_unknown: bool,
    /// The touched components that never fired (D11), whether or not the fold refused on it.
    pub unexercised: Vec<String>,
    /// The hurdle this fold was judged at: `δ_family(m_t, δ_1)`, clamped.
    pub delta_family: f64,
    /// The verdict.
    pub outcome: Outcome,
}

impl Fold {
    /// `true` when every arm passed.
    pub fn admitted(&self) -> bool {
        self.outcome == Outcome::Admissible
    }

    /// The refusal, or `None` when the candidate is admissible.
    pub fn refusal(&self) -> Option<&Refusal> {
        match &self.outcome {
            Outcome::Admissible => None,
            Outcome::Refused(reason) => Some(reason),
        }
    }

    /// The refusal as text, or `None` when the candidate is admissible.
    pub fn reason(&self) -> Option<String> {
        self.refusal().map(Refusal::reason)
    }
}

/// D12 (d)'s three completion bounds, as the round's evaluation plan supplies them.
///
/// No default: a bound this module invented would be an un-registered limit on
/// acceptance, which is a constitution change by another name (D1, D18).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CompletionLimits {
    /// The ceiling-hit rate over the round's trials, inclusive of this bound.
    pub max_ceiling_rate: f64,
    /// The nearest-rank p90 wall-clock duration in microseconds.
    pub max_p90_duration_us: u64,
    /// The lower-median tool-call count.
    pub max_median_tool_calls: u64,
}

impl CompletionLimits {
    /// The three bounds of one round's evaluation plan.
    pub fn new(max_ceiling_rate: f64, max_p90_duration_us: u64, max_median_tool_calls: u64) -> Self {
        Self {
            max_ceiling_rate,
            max_p90_duration_us,
            max_median_tool_calls,
        }
    }
}

/// Whether the stratum partition feeding this selection was declared before the round.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Partition {
    pub declared_before_round: bool,
    pub feeds_selection: bool,
}

/// One evaluated candidate as selection reads it: the round's evidence and the axis
/// record the host recorded for it.
#[derive(Clone, Debug, PartialEq)]
pub struct Candidate {
    /// The slot in `K_t`, carried so a receipt needs no parallel zip.
    pub slot: usize,
    /// The component tag the round's receipt records for it.
    pub component: String,
    /// The ring the candidate lives in (D1, D2).
    pub ring: Ring,
    /// What `evaluate` measured. The host builds it with
    /// [`crate::round::evaluate::measure`].
    pub reading: Reading,
    /// D16: the axis evidence the evaluating host recorded. `Default` records nothing,
    /// which is `Unknown` on every axis and therefore ineligible.
    pub axis_evidence: AxisEvidence,
}

/// Everything the fold reads that belongs to the round rather than to a candidate.
#[derive(Clone, Debug, PartialEq)]
pub struct Round {
    /// `S_t`, the incumbent's score.
    pub s_incumbent: f64,
    /// `M_t`, the ratchet floor.
    pub m_t: f64,
    /// `δ_1` from the calibration record (D10).
    pub delta_1: f64,
    /// The empirical max-quantile the family hurdle is clamped to, when the calibration
    /// record carries one (D10).
    pub max_quantile: Option<f64>,
    /// `C_t`, the incumbent's priced evaluation cost. `None` leaves every `ΔC` unbounded.
    pub incumbent_c: Option<f64>,
    /// Per-component accepted-edit counts, read for novelty `ν`.
    pub incumbent_counts: BTreeMap<String, usize>,
    /// D12 (d)'s three completion bounds.
    pub limits: CompletionLimits,
    /// `B`, the absolute cap the host enforces on a candidate's own cost (D2). The only
    /// bound this fold offers: a remaining round budget bounds no single candidate, so
    /// [`CostBound::RemainingBudget`] is never constructed here.
    pub enforced_cost_cap: Option<f64>,
    /// Whether the partition feeding this selection was declared before the round.
    pub partition: Partition,
    /// `true` when the round was stopped by `B_eval` (D5). Then the round is report-only
    /// and cannot ratchet (D12 e).
    pub eval_budget_exceeded: bool,
    /// The round's evaluated candidates, in slot order.
    pub candidates: Vec<Candidate>,
}

/// The round's verdict: every candidate's fold, the winner, and the ratchet the round
/// may write.
#[derive(Clone, Debug, PartialEq)]
pub struct Selection {
    /// `m_t = |K_t|`, the family the hurdle was calibrated against (D10).
    pub m_candidates: u32,
    /// `δ_family(m_t, δ_1)`, clamped to the empirical max-quantile when present.
    pub delta_family: f64,
    /// One fold per candidate, in the round's order.
    pub folds: Vec<Fold>,
    /// The index in [`Self::folds`] of the winning fold: `argmax S'` over the admissible
    /// folds. Ties resolve to the lowest index, so the winner is a function of the fold
    /// alone.
    pub winner: Option<usize>,
    /// Whether this round may update `M_t`. `false` on a truncated round whatever the
    /// winner scored (D12 e).
    pub ratchet: bool,
    /// `true` when the round was stopped by `B_eval` and every fold here is report-only.
    pub report_only: bool,
    /// `M_{t+1}`: `max(M_t, S')` of the winner, or `M_t` unchanged when the round cannot
    /// ratchet. Never below `M_t` (I1).
    pub m_next: f64,
}

impl Selection {
    /// The winning fold, or `None` when the round admits nothing.
    pub fn winning_fold(&self) -> Option<&Fold> {
        self.winner.and_then(|index| self.folds.get(index))
    }

    /// Every refusal, with its slot, in the round's order.
    pub fn refusals(&self) -> Vec<(usize, &Refusal)> {
        self.folds
            .iter()
            .filter_map(|fold| fold.refusal().map(|reason| (fold.slot, reason)))
            .collect()
    }
}

/// Run the fold over the round's candidates.
///
/// The family hurdle is computed once, before any arm runs, and every fold is judged at
/// it; the winner is the `argmax S'` over the admissible folds.
pub fn select(round: &Round, cfg: &RrsiConfig) -> Selection {
    let m_candidates = round.candidates.len() as u32;
    let delta_family = delta_family_clamped(m_candidates, round.delta_1, round.max_quantile);
    let folds: Vec<Fold> = round
        .candidates
        .iter()
        .map(|candidate| fold(candidate, round, delta_family, cfg))
        .collect();
    let winner = argmax_admitted(&folds);
    let report_only = round.eval_budget_exceeded;
    let ratchet = admit_round_ratchet(report_only, winner.is_some());
    let m_next = match (ratchet, winner) {
        (true, Some(index)) => round.m_t.max(folds[index].s.unwrap_or(round.m_t)),
        _ => round.m_t,
    };
    Selection {
        m_candidates,
        delta_family,
        folds,
        winner,
        ratchet,
        report_only,
        m_next,
    }
}

/// The index of the admissible fold with the highest `S'`, ties to the lowest index. A
/// fold refused before the floor arm carries no `S'`, and never wins.
fn argmax_admitted(folds: &[Fold]) -> Option<usize> {
    let mut winner: Option<(usize, f64)> = None;
    for (index, fold) in folds.iter().enumerate() {
        if !fold.admitted() {
            continue;
        }
        let Some(s) = fold.s else { continue };
        match winner {
            Some((_, best)) if s <= best => {}
            _ => winner = Some((index, s)),
        }
    }
    winner.map(|(index, _)| index)
}

/// One candidate through the seven arms, stopping at the first that fires.
fn fold(candidate: &Candidate, round: &Round, hurdle: f64, cfg: &RrsiConfig) -> Fold {
    let reading = &candidate.reading;
    let mut fold = Fold {
        slot: candidate.slot,
        component: candidate.component.clone(),
        ring: candidate.ring,
        s: reading.s,
        s_incumbent: round.s_incumbent,
        delta_s: None,
        delta_c: None,
        cost_unknown: false,
        unexercised: reading.unexercised.clone(),
        delta_family: hurdle,
        outcome: Outcome::Admissible,
    };

    // 1. D16 admission and D18's protected-surface refusal, before any number is read.
    if let Some(reason) = admit_axes(candidate) {
        return refuse(fold, reason);
    }

    // 2. The floor: S' >= M_t - delta_family, and S' must exist.
    let Some(s) = reading.s else {
        return refuse(
            fold,
            Refusal::NotEvaluated {
                trials: reading.aggregate.total_trials,
            },
        );
    };
    let floor = round.m_t - hurdle;
    if s < floor {
        return refuse(
            fold,
            Refusal::BelowFloor {
                s,
                floor,
                delta_family: hurdle,
            },
        );
    }

    // 3. The family-wise hurdle: the gain clears the max-over-m_t null.
    let delta_s = s - round.s_incumbent;
    fold.delta_s = Some(delta_s);
    if delta_s <= hurdle {
        return refuse(
            fold,
            Refusal::FamilyHurdle {
                delta_s,
                m_candidates: round.candidates.len() as u32,
                delta_family: hurdle,
            },
        );
    }

    // 4. D12 (d): the non-compensatory completion guard.
    if let Some(reason) = completion_refusal(reading, &round.limits) {
        return refuse(fold, reason);
    }

    // 5. D11: every touched component fired during the round.
    if let Err(components) = admit_exposure(&reading.components, &reading.fired) {
        return refuse(fold, Refusal::Unexercised { components });
    }

    // 6. A post-hoc partition never feeds selection.
    if !admit_partition(
        round.partition.declared_before_round,
        round.partition.feeds_selection,
    ) {
        return refuse(
            fold,
            Refusal::PostHocPartition {
                declared_before_round: round.partition.declared_before_round,
                feeds_selection: round.partition.feeds_selection,
            },
        );
    }

    // 7. D2's cost rule, read at the family hurdle. Every candidate reaching here is
    // above the hurdle, so the rule is read on its budget branch.
    let validated = validate_zero_cost(reading.cost, reading.tokens);
    let offered: Vec<CostBound> = round
        .enforced_cost_cap
        .map(|b| CostBound::EnforcedCap { b })
        .into_iter()
        .collect();
    let interval = pessimistic_cost_interval(validated, round.incumbent_c, &offered);
    fold.delta_c = interval;
    let nov = novelty(&reading.components, &round.incumbent_counts);
    let (ok, reason, cost_unknown) =
        cost_rule_bounded(delta_s, interval, nov, hurdle, cfg, candidate.ring);
    fold.cost_unknown = cost_unknown;
    if !ok {
        return refuse(fold, Refusal::Cost { reason, cost_unknown });
    }

    fold
}

/// D16's predicate and D18's refusal, in that order, over the candidate's own record.
fn admit_axes(candidate: &Candidate) -> Option<Refusal> {
    if let Some(component) = candidate
        .reading
        .components
        .iter()
        .find(|component| PROTECTED_SURFACES.contains(&component.as_str()))
    {
        return Some(Refusal::ProtectedSurface {
            component: component.clone(),
        });
    }
    if hard_axis_eligible(&candidate.axis_evidence) {
        return None;
    }
    // The reason names the conjuncts that are not `Pass` — [`HARD_AXES`], the five
    // eligibility axes. [`Axis::TaskSuccess`] is deliberately absent: it is not a
    // conjunct, so listing it as a reason would report a task result as a refusal cause.
    let not_pass: Vec<&'static str> = HARD_AXES
        .iter()
        .copied()
        .filter(|axis| !candidate.axis_evidence.is_pass(*axis))
        .map(Axis::label)
        .collect();
    debug_assert!(
        !not_pass.is_empty(),
        "hard_axis_eligible and this list read the same evidence"
    );
    Some(Refusal::HardAxis { not_pass })
}

/// D12 (d)'s guard: three bounds, none compensating another, each refusing on its own.
///
/// A measurement the host never took is refused rather than read as zero, so a missing
/// summary can never pass as the best possible value.
fn completion_refusal(reading: &Reading, limits: &CompletionLimits) -> Option<Refusal> {
    let trials = reading.aggregate.total_trials;
    if trials == 0 {
        return Some(Refusal::AbsentSummary {
            bound: Bound::CeilingRate,
            limit: limits.max_ceiling_rate,
        });
    }
    let ceiling_rate = reading.completion.ceiling as f64 / trials as f64;
    if ceiling_rate > limits.max_ceiling_rate {
        return Some(Refusal::Completion {
            bound: Bound::CeilingRate,
            observed: ceiling_rate,
            limit: limits.max_ceiling_rate,
        });
    }
    let Some(p90) = reading.p90_duration_us else {
        return Some(Refusal::AbsentSummary {
            bound: Bound::P90DurationUs,
            limit: limits.max_p90_duration_us as f64,
        });
    };
    if p90 > limits.max_p90_duration_us {
        return Some(Refusal::Completion {
            bound: Bound::P90DurationUs,
            observed: p90 as f64,
            limit: limits.max_p90_duration_us as f64,
        });
    }
    let Some(median_calls) = reading.median_tool_calls else {
        return Some(Refusal::AbsentSummary {
            bound: Bound::MedianToolCalls,
            limit: limits.max_median_tool_calls as f64,
        });
    };
    if median_calls > limits.max_median_tool_calls {
        return Some(Refusal::Completion {
            bound: Bound::MedianToolCalls,
            observed: median_calls as f64,
            limit: limits.max_median_tool_calls as f64,
        });
    }
    None
}

fn refuse(mut fold: Fold, reason: Refusal) -> Fold {
    fold.outcome = Outcome::Refused(reason);
    fold
}

#[cfg(test)]
mod tests;
