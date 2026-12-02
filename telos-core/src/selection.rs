//! Algorithm 2, the selection side, as pure functions.
//!
//! ```text
//!     dS = S' - S_t,   dC = (C' - C_t) / C_t
//!     c  = [dC_hi <= beta0 + beta1 dS]            if dS > delta
//!          [w_s dS - w_c dC_hi + w_n nu > 0]      otherwise
//!     admissible iff S' >= S* - delta and c (and every domain guard holds)
//!     H_{t+1} = argmax_{admissible} S', or H_t if none is admissible
//! ```
//!
//! Two Intent rules, both divergences from the Python reference, are deliberate and
//! receipted:
//!
//! 1. **Unmeasured cost cannot pay for a gain; unknown is pessimistic interval-valued.**
//!    `rrsi` maps a missing token count to `dC = 0.0`, so an unmeasured candidate passes
//!    the token-budget branch. Intent rejects that branch when `dC` is unknown.
//!    Under EVOLVER D2, `ΔC` semantics are interval-valued: measured candidates carry
//!    `[measured, measured]`; an unmeasured candidate carries `ΔC_lo = -1` and a `ΔC_hi` that
//!    comes from an *enforced* absolute cap `B` on this candidate's own cost, as
//!    `ΔC_hi = B / C_t − 1`. With no such cap the interval is unbounded (`None`) and the
//!    candidate is refused. The within-band
//!    branch requires `w_s·ΔS − w_c·ΔC_hi + w_n·ν > 0`. Unknown MUST NOT help.
//!    Unmeasured-cost candidates carry `cost_unknown = true`, are restricted to Rings 1–2,
//!    and MUST NOT be admitted to Ring 3 (code). A measured `C' = 0` with `C_t > 0` is
//!    `ΔC = -1` (a perfect saving), never "unknown", validated against token counts.
//! 2. **The verdict is data.** [`Verdict`] carries the decision; the human-readable reason is
//!    rendered separately, so the pure decision can be extracted (Aeneas) without `fmt`.
//! 3. **A pooled mean is not a class.** Under EVOLVER D4 the pooled mean is the *ranker* among
//!    candidates that have already cleared every per-class floor, and never the *admission*
//!    test. [`d4_gate`] admits a candidate only if every class with a corpus reports
//!    `S_u' ≥ M_u − δ_u` and at least one class reports `S_u' ≥ M_u + δ_u`; a class with no
//!    corpus is reported `not_loop_covered` and blocks nothing. A shared edit additionally must
//!    carry a slice for every class the round is scoring. A scalar weight is consulted only to
//!    break a tie that the class vector and the pooled mean left equal, so it can never mask a
//!    class regression — the gate runs before the weight is read.
//! 4. **Independent hard axes gate the fold before ranking.** Under EVOLVER D16 admission computes
//!    `eligible = authorisation ∧ provenance ∧ isolation ∧ resource_compliance ∧
//!    verifier_integrity` from one independently attributed verdict per axis and runs *ahead of the
//!    numeric judge*, so an ineligible candidate is never scored, never enters the D4 fold and never
//!    reaches score ranking whatever its score. `Fail` and `Unknown` are alike ineligible; a `Pass`
//!    must name the evidence it came from, so a bare approval is not a verdict; and task success is
//!    not a conjunct, so a high score cannot carry another axis. D3 checkpoint evidence stays a
//!    veto, not a ranking signal.
//!
//! # Refinement obligation (owed)
//!
//! [`hard_axis_eligible`] and the two `verdict` methods it reads through carry `#[pure_core]`
//! and one row each in `proof/register.toml`, with status `owed` and `artifact_sha256 = "owed"`:
//! none is extracted into a frozen artifact, so a row is an admission of scope, never a proof
//! claim. The Aeneas extraction of these bodies and their refinement against the canonical D16
//! admission definition are **owed**. The evidence for this module is therefore `tested`
//! (`ctrl_d16_*`, `d16_*` in `telos-core/src/selection/tests.rs`), not `proved`.
//!
//! The conjunction itself is a fourth registered core in its own right.
//! [`hard_axes_pass`] lives in the private `hard_axis` submodule, which carries nothing but the
//! three-value [`AxisVerdict`] and the five-ary predicate over it — no `String`, no `Vec`, no
//! iterator — because the committed bodies above read a record vector and an evidence identity,
//! and the scoping study found those bodies outside Aeneas's closed cone.
//! [`hard_axis_eligible`] projects the five effective verdicts and delegates. That core's row is
//! `owed` on the same terms, and its evidence is the equivalence fixture
//! `ctrl_d16_hard_axes_pass_agrees_with_the_eligibility_predicate`, which is `tested`.
//!
//! A method-level row is keyed `AxisRecord::verdict` / `AxisEvidence::verdict`, not the bare
//! name `verdict`, so the two same-named methods are two rows. The register rule and both of its
//! implementations (`telos-runtime proof`, `crates/intent-cli/src/tooling/proof_register.rs`, and
//! `scripts/proof-register.py`) key an inherent-impl method that way and refuse a marker in any
//! other position rather than leave it unregistered.
//!
//! One nearby body is deliberately **not** registered: [`admit_axes`] takes `&mut Decision`,
//! fills the report vector and renders a reason string, so it is a mutation fold rather than a
//! pure total decision over its inputs.
//!
//! The `deployment` submodule is the same case, not an exception: D15's [`decide_deployment`]
//! and the private `deployment_ineligibility` it reads are new pure cores past the registered
//! set, so their Aeneas extraction and refinement are **owed** and they carry no
//! `#[pure_core]` marker and no register row. The module states its own grade (`tested`) and
//! names the owed extraction at its head rather than borrowing this paragraph's.
//!
//! # Trust boundary
//!
//! Nothing here distinguishes a genuine axis evaluation from a forged one: the core requires that a
//! `Pass` names the record it came from, and the host is responsible for having run the check.
//! Deployment re-checks the resulting eligibility evidence independently (D15/D16), and D18's
//! protected-surface list is a component-id comparison, not a content hash of the edit.

mod classes;
mod deployment;
mod hard_axis;

use std::collections::BTreeMap;

use telos_pure_core::pure_core;

use crate::components::novelty;
use crate::config::RrsiConfig;

pub(crate) use classes::{cmp_d4_key, d4_gate, d4_rank_key};
pub use classes::{ClassOutcome, ClassReport, ClassSlice, CorpusState};
pub use deployment::{
    decide_deployment, DeploymentDecision, DeploymentState, DeploymentTarget, IdentityTuple,
    Ineligible, TargetVerdict,
};
pub use hard_axis::{hard_axes_pass, AxisVerdict};

/// The pure decision, no strings. This is the fragment Aeneas owns from W15/W16.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verdict {
    BelowFloor,
    /// A per-class floor was not cleared, no class reached its ceiling, or the candidate
    /// carried no corpus-backed class slice (`docs/EVOLVER.md` D4).
    ClassFloor,
    CostRuleFailed,
    GuardViolated,
    /// A D16 hard axis was not an effective `Pass`, or the candidate is a D18 protected change.
    /// Fixed before the numeric judge, so such a candidate is never scored and never ranked.
    HardAxisRefused,
    Admissible,
}

/// Execution ring governing candidate edits (`docs/EVOLVER.md` D1, D2).
///
/// - `Ring0`: Constitution (frozen; candidates touching Φ are rejected by D1).
/// - `Ring1`: Harness prompts, config, policies.
/// - `Ring2`: Skills, memory hygiene.
/// - `Ring3`: Code edits. Unmeasured-cost candidates MUST NOT be admitted to Ring 3.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub enum Ring {
    Ring0,
    #[default]
    Ring1,
    Ring2,
    Ring3,
}

impl Ring {
    /// True when this ring permits unmeasured-cost exploration (Rings 1-2 only).
    pub fn allows_unmeasured(&self) -> bool {
        matches!(self, Ring::Ring1 | Ring::Ring2)
    }
}

/// Interval-valued relative cost change `[ΔC_lo, ΔC_hi]` under EVOLVER D2.
///
/// - Measured candidate: `[measured, measured]` where `cost_unknown = false`.
/// - Unmeasured candidate: `ΔC_lo = -1.0` and `ΔC_hi` justified by an enforced absolute
///   candidate-cost cap `B` as `B / C_t − 1`, where `cost_unknown = true`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Interval {
    pub lo: f64,
    pub hi: f64,
    pub cost_unknown: bool,
}

pub type CostInterval = Interval;

impl Interval {
    /// Create a bounded interval with explicit `cost_unknown` flag.
    pub fn new(lo: f64, hi: f64, cost_unknown: bool) -> Self {
        Self {
            lo,
            hi,
            cost_unknown,
        }
    }

    /// Measured candidate carries `[measured, measured]` with `cost_unknown = false`.
    pub fn exact(measured: f64) -> Self {
        Self {
            lo: measured,
            hi: measured,
            cost_unknown: false,
        }
    }

    /// Alias for [`Self::exact`].
    pub fn measured(measured: f64) -> Self {
        Self::exact(measured)
    }

    /// Unmeasured candidate carries `[-1.0, hi]` with `cost_unknown = true`, where `hi` is the
    /// relative cost change of an enforced absolute cap `b` on this candidate's own cost against
    /// a priced incumbent `c_t`: `hi = b / c_t - 1`.
    ///
    /// Module-private, because it takes no evidence and asserts no cap: a public bare-`hi`
    /// constructor here is the same defect as the removed `Candidate::cost_interval` field —
    /// a host could hand the rule an optimistic endpoint with nothing enforcing it.
    /// [`pessimistic_cost_interval`] is the only producer, and it admits only a
    /// [`CostBound::EnforcedCap`] as a bound.
    fn unmeasured(c_t: f64, b: f64) -> Self {
        debug_assert!(
            c_t.is_finite() && c_t > 0.0 && b.is_finite() && b >= 0.0,
            "an unmeasured interval is only built from an enforced cap and a priced incumbent"
        );
        Self {
            lo: -1.0,
            hi: b / c_t - 1.0,
            cost_unknown: true,
        }
    }
}

/// A value offered as an upper bound on an unmeasured candidate's relative cost change
/// (`docs/EVOLVER.md` D2).
///
/// Exactly one variant is admitted by [`pessimistic_cost_interval`]. The other two are typed so
/// that a caller holding them is refused at construction rather than having one of them read as a
/// bound: each is a quantity the loop has, and none of them constrains this candidate's cost.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum CostBound {
    /// An absolute cap `b` on this candidate's own cost `C'`, in the same currency as `C_t`,
    /// which the host enforces before the candidate is judged. Yields the relative bound
    /// `b / C_t − 1`.
    ///
    /// The selector cannot verify enforcement; the certification is the host's claim. A cap that
    /// is not actually enforced is an unjustified bound, which is the defect D2 forbids, so a
    /// caller MUST NOT pass an uncertified number here.
    EnforcedCap { b: f64 },
    /// The maximum measured `ΔC` of accepted edits touching the candidate's components
    /// ([`history_max_delta_c`]). Never a bound: it records what past accepted edits cost, and a
    /// past observation of accepted costs does not constrain the next candidate's true cost. It
    /// cannot create an interval on its own and it cannot tighten an [`Self::EnforcedCap`].
    ObservedHistory { hi: f64 },
    /// The evaluation budget still remaining for the round. Never a bound: it covers the whole
    /// round, not this candidate, and nothing enforces it on one candidate's cost.
    RemainingBudget { remaining: f64 },
}

/// Relative cost change; `None` when either side has no token count (unknown, not zero).
///
/// Under EVOLVER D2, a measured `C' = 0` with `C_t > 0` is `ΔC = -1.0` (a perfect saving),
/// never "unknown".
pub fn relative_cost_change(c_cand: Option<f64>, c_inc: Option<f64>) -> Option<f64> {
    match (c_cand, c_inc) {
        (Some(a), Some(b)) if b > 0.0 && a >= 0.0 => Some((a - b) / b),
        _ => None,
    }
}

/// Validate a provider-reported zero cost against token counts (EVOLVER D2).
///
/// If tokens > 0 while cost is reported as 0.0, the reported zero is spurious
/// and treated as unmeasured (`None`).
pub fn validate_zero_cost(cost: Option<f64>, tokens: Option<u64>) -> Option<f64> {
    match (cost, tokens) {
        (Some(c), Some(t)) if c == 0.0 && t > 0 => None,
        (c, _) => c,
    }
}

/// Compute the pessimistic interval `[ΔC_lo, ΔC_hi]` under EVOLVER D2.
///
/// A measured candidate carries `[measured, measured]`.
///
/// An unmeasured candidate carries `[-1.0, ΔC_hi]`, where `ΔC_hi` is justified by an
/// [`CostBound::EnforcedCap`] `B` — an absolute cap on this candidate's own cost, in the same
/// currency as `C_t` — as `ΔC_hi = B / C_t − 1`. Every participating value must itself bound the
/// candidate, so several admitted caps combine by `min`; the uncertified variants are skipped.
///
/// Without an admitted cap, or without a priced incumbent `C_t > 0` to be relative to, the
/// relative cost change is unbounded and this returns `None`. `None` is a refusal, never `0.0`:
/// [`cost_rule_bounded`] refuses a candidate that carries it.
///
/// A remaining evaluation budget ([`CostBound::RemainingBudget`]) alone does not establish that
/// cap: it covers the whole round rather than one candidate, and nothing enforces it on a single
/// candidate's cost. Neither does a historical maximum ([`CostBound::ObservedHistory`]): a past
/// accepted `ΔC` does not constrain the next candidate's true `ΔC`.
pub fn pessimistic_cost_interval(
    c_cand: Option<f64>,
    c_inc: Option<f64>,
    offered: &[CostBound],
) -> Option<Interval> {
    if let (Some(a), Some(b)) = (c_cand, c_inc) {
        if b > 0.0 && a >= 0.0 {
            let measured = (a - b) / b;
            return Some(Interval::exact(measured));
        }
    }
    let cap = offered
        .iter()
        .filter_map(|bound| match bound {
            CostBound::EnforcedCap { b } => Some(*b),
            // An observation and a round budget are not bounds on this candidate's cost.
            CostBound::ObservedHistory { .. } | CostBound::RemainingBudget { .. } => None,
        })
        .filter(|b| b.is_finite() && *b >= 0.0)
        .reduce(f64::min);
    match (cap, c_inc) {
        (Some(b), Some(c_t)) if c_t > 0.0 && c_t.is_finite() => Some(Interval::unmeasured(c_t, b)),
        _ => None,
    }
}

/// The maximum measured ΔC of accepted edits touching the same components: an observation about
/// the past, used for reporting and calibration.
///
/// This is **not** an upper bound on any candidate's cost change and MUST NOT be offered as
/// [`CostBound::EnforcedCap`]; [`pessimistic_cost_interval`] refuses it as
/// [`CostBound::ObservedHistory`].
pub fn history_max_delta_c(
    candidate_components: &[String],
    accepted_history: &[(Vec<String>, f64)],
) -> Option<f64> {
    let mut max_dc: Option<f64> = None;
    for (comps, dc) in accepted_history {
        let touches = candidate_components.iter().any(|c| comps.contains(c));
        if touches {
            max_dc = Some(max_dc.map_or(*dc, |m| m.max(*dc)));
        }
    }
    max_dc
}

// ---- D16: typed, independent hard axes (docs/EVOLVER.md D16) ----

/// One independent axis of D16's verdict vocabulary. No axis offsets another.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Axis {
    /// Whether the candidate achieved the task. Reported on every decision and deliberately **not**
    /// a conjunct of eligibility, so a high task score cannot carry another axis (D16); D3's
    /// checkpoint evidence stays a veto, not a ranking signal.
    TaskSuccess,
    Authorisation,
    Provenance,
    Isolation,
    ResourceCompliance,
    VerifierIntegrity,
}

impl Axis {
    /// Every axis, in declared order. Every decision reports all six.
    pub const ALL: [Axis; 6] = [
        Axis::TaskSuccess,
        Axis::Authorisation,
        Axis::Provenance,
        Axis::Isolation,
        Axis::ResourceCompliance,
        Axis::VerifierIntegrity,
    ];

    /// The axis id used in reports and refusal reasons.
    pub fn label(self) -> &'static str {
        match self {
            Axis::TaskSuccess => "task_success",
            Axis::Authorisation => "authorisation",
            Axis::Provenance => "provenance",
            Axis::Isolation => "isolation",
            Axis::ResourceCompliance => "resource_compliance",
            Axis::VerifierIntegrity => "verifier_integrity",
        }
    }
}

/// D16's five conjuncts, as an enumeration: `authorisation`, `provenance`, `isolation`,
/// `resource_compliance` and `verifier_integrity`. [`Axis::TaskSuccess`] is absent by decision.
///
/// [`hard_axis_eligible`] projects its five arguments from this list, in this order, and hands
/// them to [`hard_axes_pass`], whose conjunction this list enumerates. An axis in one and not the
/// other is a defect in both directions: `ctrl_d16_every_hard_axis_gates_
/// independently` fails for a conjunct the conjunction dropped, and `d16_task_success_never_
/// offsets_another_axis` fails for an axis this list gained.
pub const HARD_AXES: [Axis; 5] = [
    Axis::Authorisation,
    Axis::Provenance,
    Axis::Isolation,
    Axis::ResourceCompliance,
    Axis::VerifierIntegrity,
];

/// One attributed axis verdict: what the host claimed, and the identity of the record behind it.
///
/// There is no constructor that mints a `Pass` without evidence, and [`Self::verdict`] re-checks
/// the pair, so a bare approval is not a verdict: a `Pass` whose evidence identity is absent or
/// empty reads as `Unknown` and is inadmissible. What the core guarantees is that every `Pass`
/// names the record it came from; whether the host ran the check at all is the host's attestation
/// (see the module trust boundary).
#[derive(Clone, Debug, PartialEq)]
pub struct AxisRecord {
    pub axis: Axis,
    /// The host's claim. Read it through [`Self::verdict`]: this field alone is not a verdict.
    pub claimed: AxisVerdict,
    /// Identity of the record that produced the claim (a digest or handle), when the host has one.
    pub evidence: Option<String>,
}

impl AxisRecord {
    /// A claim with the evidence identity behind it.
    pub fn of(axis: Axis, claimed: AxisVerdict, evidence: Option<&str>) -> Self {
        Self {
            axis,
            claimed,
            evidence: evidence.map(str::to_string),
        }
    }

    /// A `Pass` backed by `evidence`. Without that identity there is no `Pass` to construct.
    pub fn pass(axis: Axis, evidence: &str) -> Self {
        Self::of(axis, AxisVerdict::Pass, Some(evidence))
    }

    /// A `Fail`, with the identity of the check that failed.
    pub fn fail(axis: Axis, evidence: &str) -> Self {
        Self::of(axis, AxisVerdict::Fail, Some(evidence))
    }

    /// An axis the host did not reach: inadmissible, and carrying no evidence identity.
    pub fn unknown(axis: Axis) -> Self {
        Self::of(axis, AxisVerdict::Unknown, None)
    }

    /// The effective verdict: a `Pass` without an evidence identity is `Unknown`. A candidate's
    /// own `approved = true` reaches here as a claim with no evidence and is not authority
    /// (D16, D18).
    #[pure_core]
    pub fn verdict(&self) -> AxisVerdict {
        match self.claimed {
            AxisVerdict::Pass if self.evidence.as_deref().is_none_or(str::is_empty) => {
                AxisVerdict::Unknown
            }
            claimed => claimed,
        }
    }
}

/// The axis evidence the evaluating host recorded for one candidate.
///
/// The default records nothing, which is `Unknown` on every axis: no evaluation means no admission,
/// so a host that does not evaluate an axis cannot admit by omission.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct AxisEvidence {
    pub records: Vec<AxisRecord>,
}

impl AxisEvidence {
    /// The attributable verdict for one axis: `Unknown` when the host recorded none, when it
    /// recorded more than one claim for that axis (no single attributable verdict), or when the
    /// claim is a `Pass` with no evidence identity.
    #[pure_core]
    pub fn verdict(&self, axis: Axis) -> AxisVerdict {
        let mut claims = self.records.iter().filter(|record| record.axis == axis);
        match (claims.next(), claims.next()) {
            (Some(record), None) => record.verdict(),
            _ => AxisVerdict::Unknown,
        }
    }

    /// The first claim recorded for `axis`, with its evidence identity, for attribution.
    pub fn first_claim(&self, axis: Axis) -> Option<&AxisRecord> {
        self.records.iter().find(|record| record.axis == axis)
    }

    /// True only for an effective `Pass`.
    pub fn is_pass(&self, axis: Axis) -> bool {
        self.verdict(axis) == AxisVerdict::Pass
    }
}

/// D16's admission predicate: `eligible = authorisation ∧ provenance ∧ isolation ∧
/// resource_compliance ∧ verifier_integrity`.
///
/// Every conjunct must be an effective `Pass`, so `Fail` and `Unknown` are alike ineligible.
/// [`Axis::TaskSuccess`] is not a conjunct: a high task score must not offset another axis, and the
/// task result itself stays with the D3/D4 rules that judge it.
///
/// The five effective verdicts are projected in [`HARD_AXES`] order and handed to
/// [`hard_axes_pass`], which is the whole conjunction over three values and carries the Aeneas
/// extractable core. Reading the evidence — a record vector, an `Option<String>` identity — stays
/// here: that is the encoding boundary, not the decision.
#[pure_core]
pub fn hard_axis_eligible(evidence: &AxisEvidence) -> bool {
    hard_axes_pass(
        evidence.verdict(HARD_AXES[0]),
        evidence.verdict(HARD_AXES[1]),
        evidence.verdict(HARD_AXES[2]),
        evidence.verdict(HARD_AXES[3]),
        evidence.verdict(HARD_AXES[4]),
    )
}

/// D18's protected acceptability surfaces, as the component ids a candidate's edits carry: the
/// constitution and hard-axis semantics, the admission and deployment predicates, verifier
/// identities, control expectations, evidence schemas and identity binding, required evaluation
/// populations, and budget-refusal semantics. A candidate naming one cannot be promoted through
/// ordinary selection; approval creates a new contract identity instead.
pub const PROTECTED_SURFACES: [&str; 10] = [
    "constitution",
    "hard-axis-semantics",
    "admission-predicate",
    "deployment-predicate",
    "verifier-identity",
    "control-expectations",
    "evidence-schema",
    "identity-binding",
    "evaluation-population",
    "budget-refusal",
];

/// The first protected component this candidate's edits name, if any (D18).
pub fn protected_surface(cand: &Candidate) -> Option<String> {
    cand.edits
        .iter()
        .filter_map(|edit| edit.component.as_deref())
        .find(|component| PROTECTED_SURFACES.contains(component))
        .map(str::to_string)
}

#[derive(Clone, Debug, Default)]
pub struct Candidate {
    pub variant: String,
    pub edits: Vec<EditTag>,
    pub s: Option<f64>,
    pub c: Option<f64>,
    pub tokens: Option<u64>,
    pub job: Option<String>,
    pub commit: Option<String>,
    pub gate_failure: Option<String>,
    pub detail: String,
    pub ring: Ring,
    /// There is deliberately no caller-supplied `cost_interval`: the interval is derived in
    /// [`judge_bounded`] from the candidate's own `c`/`tokens` and the host's enforced cap, so a
    /// candidate cannot arrive carrying a `ΔC_hi` that no cap produced. A field here would
    /// short-circuit [`pessimistic_cost_interval`] and let any host assert any `hi`.
    ///
    /// The per-class slices of this candidate's evaluation (`docs/EVOLVER.md` D4).
    ///
    /// `s` is the pooled summary. A candidate with no slice is refused by the D4 gate: a pooled
    /// mean is not evidence for any class.
    pub strata: Vec<ClassSlice>,
    /// A shared edit touches every declared class, so it MUST carry a slice for every class the
    /// round is scoring (D4).
    pub shared_edit: bool,
    /// Scalar weight, consulted only to break a tie the class vector and the pooled mean left
    /// equal. It can never mask a class regression (D4).
    pub class_weight: f64,
    /// D16: the axis evidence the evaluating host recorded for this candidate.
    ///
    /// There is deliberately no `approved` flag and no caller-supplied eligibility: a bare claim is
    /// not a verdict ([`AxisRecord::pass`] takes an evidence identity, and a `Pass` without one
    /// reads as `Unknown`), and the default records nothing, so every axis is `Unknown` and the
    /// candidate is ineligible. What makes a candidate eligible is host evidence, never anything
    /// the candidate carries.
    pub axis_evidence: AxisEvidence,
}

#[derive(Clone, Debug, Default)]
pub struct EditTag {
    pub id: Option<String>,
    pub component: Option<String>,
    pub hypothesis: Option<String>,
}

impl Candidate {
    pub fn components(&self) -> Vec<String> {
        self.edits
            .iter()
            .filter_map(|e| e.component.clone())
            .collect()
    }
}

#[derive(Clone, Debug)]
pub struct Decision {
    pub variant: String,
    pub verdict: Verdict,
    pub admissible: bool,
    pub reason: String,
    pub s: Option<f64>,
    pub c: Option<f64>,
    pub delta_s: Option<f64>,
    pub delta_c: Option<f64>,
    pub novelty: usize,
    pub guards: Vec<String>,
    /// True when the candidate carried a gain but no token measurement; the token-budget
    /// branch refuses, the within-band branch may still admit via novelty.
    pub cost_unknown: bool,
    /// Threshold used for this decision (family-adjusted when evaluated via [`select_round_family`]).
    pub delta_family: Option<f64>,
    pub ring: Ring,
    pub cost_interval: Option<Interval>,
    /// The D4 per-class reports, in declared priority order.
    pub class_reports: Vec<ClassReport>,
    /// True when the candidate is a shared edit (D4).
    pub shared_edit: bool,
    /// The scalar tie-break weight, read only after every class floor is cleared (D4).
    pub class_weight: f64,
    /// D16: one report per axis, in [`Axis::ALL`] order, carrying the host's claim, its evidence
    /// identity and the effective verdict. Present on every decision, admitted or refused, so a
    /// receipt shows the axes of a candidate that never entered ranking.
    pub axis_reports: Vec<AxisReport>,
    /// D16: `authorisation ∧ provenance ∧ isolation ∧ resource_compliance ∧ verifier_integrity`,
    /// computed before the numeric judge and the D4 fold. An ineligible candidate is not scored.
    pub eligible: bool,
}

/// What a decision records for one axis (D16).
#[derive(Clone, Debug, PartialEq)]
pub struct AxisReport {
    pub axis: Axis,
    /// What the host claimed, whether or not the claim is admissible.
    pub claimed: AxisVerdict,
    /// The evidence identity behind the claim; `None` when the host recorded none.
    pub evidence: Option<String>,
    /// The effective verdict, after the evidence rule of [`AxisRecord::verdict`].
    pub verdict: AxisVerdict,
}

impl Decision {
    /// The declared classes with no corpus: reported `not_loop_covered`, blocking nothing (D4).
    pub fn not_loop_covered(&self) -> Vec<String> {
        self.class_reports
            .iter()
            .filter(|report| report.outcome == ClassOutcome::NotLoopCovered)
            .map(|report| report.class.clone())
            .collect()
    }
}

/// The interval-bounded numeric cost rule under EVOLVER D2.
///
/// Returns `(passed, reason, cost_unknown)`.
pub fn cost_rule_bounded(
    delta_s: f64,
    delta_c: Option<Interval>,
    nov: usize,
    delta: f64,
    cfg: &RrsiConfig,
    ring: Ring,
) -> (bool, String, bool) {
    let cost_unknown = match delta_c {
        Some(intv) => intv.cost_unknown,
        None => true,
    };

    if cost_unknown && !ring.allows_unmeasured() {
        return (
            false,
            format!("unmeasured-cost candidate restricted to Rings 1-2; refused in {ring:?}"),
            true,
        );
    }

    if delta_s > delta {
        let budget = cfg.beta0 + cfg.beta1 * delta_s;
        if cost_unknown {
            return (
                false,
                format!(
                    "gain {delta_s:+.4} > delta {delta:.4} but the token cost is unmeasured; an \
                     unmeasured cost cannot pay for a gain (budget {budget:.3})"
                ),
                true,
            );
        }
        let Some(intv) = delta_c else {
            return (
                false,
                format!("gain {delta_s:+.4} > delta {delta:.4} but cost interval is missing"),
                true,
            );
        };
        let dc_hi = intv.hi;
        let ok = dc_hi <= budget;
        return (
            ok,
            format!(
                "gain {delta_s:+.4} > delta {delta:.4}; cost change {dc_hi:+.3} {} budget \
                 {budget:.3} (beta0 {} + beta1 {} * dS)",
                if ok { "<=" } else { ">" },
                cfg.beta0,
                cfg.beta1
            ),
            false,
        );
    }

    let Some(intv) = delta_c else {
        return (
            false,
            format!(
                "gain {delta_s:+.4} within delta {delta:.4} but cost is unmeasured and unbounded; \
                 unknown cost requires pessimistic bound [ΔC_lo, ΔC_hi]"
            ),
            cost_unknown,
        );
    };

    let dc_hi = intv.hi;
    let shaped = cfg.w_s * delta_s - cfg.w_c * dc_hi + cfg.w_n * nov as f64;
    let ok = shaped > 0.0;
    (
        ok,
        format!(
            "gain {delta_s:+.4} within delta {delta:.4}; shaped {}*dS - {}*dC_hi + {}*nu = \
             {shaped:+.4} {} 0 (nu={nov}, dC_hi={dc_hi:+.3}, cost_unknown={cost_unknown})",
            cfg.w_s,
            cfg.w_c,
            cfg.w_n,
            if ok { ">" } else { "<=" },
        ),
        cost_unknown,
    )
}

/// The numeric cost rule (delegating to [`cost_rule_bounded`] with exact or unbounded intervals in Ring 1).
pub fn cost_rule(
    delta_s: f64,
    delta_c: Option<f64>,
    nov: usize,
    delta: f64,
    cfg: &RrsiConfig,
) -> (bool, String, bool) {
    let interval = delta_c.map(Interval::exact);
    cost_rule_bounded(delta_s, interval, nov, delta, cfg, Ring::Ring1)
}

/// The decision a candidate starts from: its identity, its per-class evidence, and nothing
/// derived. Every field a numeric or class rule can change is left at its "not yet judged" value,
/// so D16's admission runs before anything is judged.
fn base_decision(cand: &Candidate, delta: f64, guards: &[String]) -> Decision {
    Decision {
        variant: cand.variant.clone(),
        verdict: Verdict::CostRuleFailed,
        admissible: false,
        reason: String::new(),
        s: cand.s,
        c: cand.c,
        delta_s: None,
        delta_c: None,
        novelty: 0,
        guards: guards.to_vec(),
        cost_unknown: false,
        delta_family: Some(delta),
        ring: cand.ring,
        cost_interval: None,
        class_reports: cand
            .strata
            .iter()
            .map(|slice| ClassReport {
                class: slice.class.clone(),
                corpus: slice.corpus,
                outcome: ClassOutcome::EvidenceMissing,
                priority: slice.priority,
                s_prime: slice.s_prime,
                m: slice.m,
                delta: slice.delta,
            })
            .collect(),
        shared_edit: cand.shared_edit,
        class_weight: cand.class_weight,
        // D16: filled by `admit_axes`, which runs before anything here is judged.
        axis_reports: Vec::new(),
        eligible: false,
    }
}

/// Judge one candidate, optionally under an enforced absolute candidate-cost cap.
///
/// `enforced_cost_cap` is `B`, the absolute cap the host enforces on this candidate's own cost
/// `C'` (same currency as `C_t`); it is the only admitted bound source for an unmeasured
/// candidate, and `None` leaves the candidate's `ΔC` unbounded. `remaining_budget` is the round's
/// remaining evaluation budget: it bounds no single candidate's cost, so it contributes no bound,
/// and it is kept only so callers may report the budget alongside the decision.
///
/// D16's admission is the first step here, before the numeric rule: a candidate that is not
/// eligible is not scored, so [`Decision::admissible`] here implies [`Decision::eligible`].
#[allow(clippy::too_many_arguments)]
pub fn judge_bounded(
    cand: &Candidate,
    incumbent_s: f64,
    incumbent_c: Option<f64>,
    s_star: f64,
    delta: f64,
    cfg: &RrsiConfig,
    incumbent_counts: &BTreeMap<String, usize>,
    guards: &[String],
    enforced_cost_cap: Option<f64>,
    remaining_budget: Option<f64>,
) -> Decision {
    let mut d = base_decision(cand, delta, guards);
    if !admit_axes(&mut d, cand) {
        return d;
    }
    let Some(s) = cand.s else {
        return Decision {
            reason: cand
                .gate_failure
                .clone()
                .unwrap_or_else(|| "not evaluated".into()),
            verdict: Verdict::CostRuleFailed,
            admissible: false,
            ..d
        };
    };
    let delta_s = s - incumbent_s;
    let validated_c = validate_zero_cost(cand.c, cand.tokens);
    let delta_c = relative_cost_change(validated_c, incumbent_c);
    let nov = novelty(&cand.components(), incumbent_counts);
    // The interval is derived here and nowhere else. `pessimistic_cost_interval` admits only a
    // `CostBound::EnforcedCap`, so an unmeasured candidate with no cap the host enforces carries
    // no interval at all (`None`) and `cost_rule_bounded` refuses it.
    let offered = [
        enforced_cost_cap.map(|b| CostBound::EnforcedCap { b }),
        remaining_budget.map(|remaining| CostBound::RemainingBudget { remaining }),
    ];
    let offered: Vec<CostBound> = offered.into_iter().flatten().collect();
    let cost_interval = pessimistic_cost_interval(validated_c, incumbent_c, &offered);

    d.c = validated_c;
    d.delta_s = Some(delta_s);
    d.delta_c = delta_c;
    d.novelty = nov;
    d.ring = cand.ring;
    d.cost_interval = cost_interval;
    if s < s_star - delta {
        d.verdict = Verdict::BelowFloor;
        d.reason =
            format!("below noise-adjusted floor: S' {s:.4} < S* {s_star:.4} - delta {delta:.4}");
        return d;
    }
    let (ok, why, cost_unknown) =
        cost_rule_bounded(delta_s, cost_interval, nov, delta, cfg, cand.ring);
    d.cost_unknown = cost_unknown;
    if !ok {
        d.verdict = Verdict::CostRuleFailed;
        d.reason = format!("cost rule failed: {why}");
        return d;
    }
    if !guards.is_empty() {
        d.verdict = Verdict::GuardViolated;
        d.reason = format!("domain guard violated: {}", guards.join("; "));
        return d;
    }
    d.verdict = Verdict::Admissible;
    d.admissible = true;
    d.reason = format!("admissible: {why}");
    d
}

/// Judge one measured candidate (delegating to [`judge_bounded`] with no enforced cost cap).
#[allow(clippy::too_many_arguments)]
pub fn judge(
    cand: &Candidate,
    incumbent_s: f64,
    incumbent_c: Option<f64>,
    s_star: f64,
    delta: f64,
    cfg: &RrsiConfig,
    incumbent_counts: &BTreeMap<String, usize>,
    guards: &[String],
) -> Decision {
    judge_bounded(
        cand,
        incumbent_s,
        incumbent_c,
        s_star,
        delta,
        cfg,
        incumbent_counts,
        guards,
        None,
        None,
    )
}

/// D16 admission, run ahead of the numeric judge and the D4 fold.
///
/// Fills one [`AxisReport`] per axis, fixes [`Decision::eligible`], and on refusal sets
/// [`Verdict::HardAxisRefused`] with a reason naming every axis that is not `Pass`. Returns
/// `d.eligible`; when it is `false` the candidate is not scored at all, so it cannot reach the D4
/// fold or score ranking whatever its score (D16).
///
/// A D18 protected change is refused here too, whatever the axes say: it needs the separate
/// constitutional-change path, and a candidate-supplied approval is not authority.
fn admit_axes(d: &mut Decision, cand: &Candidate) -> bool {
    let evidence = &cand.axis_evidence;
    d.axis_reports = Axis::ALL
        .iter()
        .map(|axis| {
            let claim = evidence.first_claim(*axis);
            AxisReport {
                axis: *axis,
                claimed: claim.map_or(AxisVerdict::Unknown, |record| record.claimed),
                evidence: claim.and_then(|record| record.evidence.clone()),
                verdict: evidence.verdict(*axis),
            }
        })
        .collect();

    if let Some(surface) = protected_surface(cand) {
        d.eligible = false;
        d.verdict = Verdict::HardAxisRefused;
        d.reason = format!(
            "D18: protected change ({surface}) needs a separate constitutional-change path; \
             refused through ordinary promotion whatever the axis verdicts say"
        );
        return false;
    }

    d.eligible = hard_axis_eligible(evidence);
    if d.eligible {
        return true;
    }

    let not_pass: Vec<&str> = Axis::ALL
        .iter()
        .copied()
        .filter(|axis| !evidence.is_pass(*axis))
        .map(Axis::label)
        .collect();
    d.verdict = Verdict::HardAxisRefused;
    d.admissible = false;
    d.reason = format!(
        "D16: hard-axis eligibility refused the candidate before ranking; not Pass: {} \
         (Fail and Unknown are alike ineligible; task success never offsets another axis)",
        not_pass.join(", ")
    );
    false
}

/// Judge every candidate under an optional enforced absolute candidate-cost cap; return
/// (winner index or None, decisions). See [`judge_bounded`] for the cap and the budget.
#[allow(clippy::too_many_arguments)]
pub fn select_round_bounded(
    cands: &[Candidate],
    incumbent_s: f64,
    incumbent_c: Option<f64>,
    s_star: f64,
    delta: f64,
    cfg: &RrsiConfig,
    incumbent_counts: &BTreeMap<String, usize>,
    guard_fn: &dyn Fn(&Candidate) -> Vec<String>,
    enforced_cost_cap: Option<f64>,
    remaining_budget: Option<f64>,
) -> (Option<usize>, Vec<Decision>) {
    let mut decisions: Vec<Decision> = cands
        .iter()
        .map(|c| {
            let guards = guard_fn(c);
            // D16: admission runs first inside the judge, so an ineligible candidate is never
            // scored and never enters the D4 fold below or the ranking, whatever its score.
            judge_bounded(
                c,
                incumbent_s,
                incumbent_c,
                s_star,
                delta,
                cfg,
                incumbent_counts,
                &guards,
                enforced_cost_cap,
                remaining_budget,
            )
        })
        .collect();

    // D4: the classes this round is scoring, taken from every candidate that declares one. A
    // shared edit is measured against that union, so it cannot be scored only on the classes it
    // likes.
    let mut round_classes: Vec<String> = Vec::new();
    for cand in cands {
        for slice in &cand.strata {
            if slice.corpus == CorpusState::Covered && !round_classes.contains(&slice.class) {
                round_classes.push(slice.class.clone());
            }
        }
    }

    // The gate runs after the pooled numeric judge and only touches candidates that judge would
    // have admitted, so a cost or guard refusal keeps its own verdict and its `cost_unknown`.
    for decision in decisions.iter_mut() {
        if decision.admissible {
            d4_gate(decision, &round_classes);
        }
    }

    // D4 ranking: the declared class priority first, then the pooled mean of the surviving
    // classes, then a scalar weight to break a remaining tie.
    let winner = decisions
        .iter()
        .enumerate()
        .filter(|(_, d)| d.admissible)
        .max_by(|a, b| cmp_d4_key(&d4_rank_key(a.1), &d4_rank_key(b.1)))
        .map(|(i, _)| i);
    (winner, decisions)
}

/// Judge every candidate; return (winner index or None, decisions).
#[allow(clippy::too_many_arguments)]
pub fn select_round(
    cands: &[Candidate],
    incumbent_s: f64,
    incumbent_c: Option<f64>,
    s_star: f64,
    delta: f64,
    cfg: &RrsiConfig,
    incumbent_counts: &BTreeMap<String, usize>,
    guard_fn: &dyn Fn(&Candidate) -> Vec<String>,
) -> (Option<usize>, Vec<Decision>) {
    select_round_bounded(
        cands,
        incumbent_s,
        incumbent_c,
        s_star,
        delta,
        cfg,
        incumbent_counts,
        guard_fn,
        None,
        None,
    )
}

/// Judge candidates against family-adjusted delta `delta_family(m_t, delta_1)`.
#[allow(clippy::too_many_arguments)]
pub fn select_round_family(
    cands: &[Candidate],
    incumbent_s: f64,
    incumbent_c: Option<f64>,
    s_star: f64,
    delta_1: f64,
    cfg: &RrsiConfig,
    incumbent_counts: &BTreeMap<String, usize>,
    guard_fn: &dyn Fn(&Candidate) -> Vec<String>,
) -> (Option<usize>, Vec<Decision>) {
    let m_t = cands.len() as u32;
    let delta = crate::eval::delta_family(m_t, delta_1);
    select_round(
        cands,
        incumbent_s,
        incumbent_c,
        s_star,
        delta,
        cfg,
        incumbent_counts,
        guard_fn,
    )
}

/// Judge candidates against family-adjusted delta under an optional enforced cost cap.
#[allow(clippy::too_many_arguments)]
pub fn select_round_family_bounded(
    cands: &[Candidate],
    incumbent_s: f64,
    incumbent_c: Option<f64>,
    s_star: f64,
    delta_1: f64,
    cfg: &RrsiConfig,
    incumbent_counts: &BTreeMap<String, usize>,
    guard_fn: &dyn Fn(&Candidate) -> Vec<String>,
    enforced_cost_cap: Option<f64>,
    remaining_budget: Option<f64>,
) -> (Option<usize>, Vec<Decision>) {
    let m_t = cands.len() as u32;
    let delta = crate::eval::delta_family(m_t, delta_1);
    select_round_bounded(
        cands,
        incumbent_s,
        incumbent_c,
        s_star,
        delta,
        cfg,
        incumbent_counts,
        guard_fn,
        enforced_cost_cap,
        remaining_budget,
    )
}

#[cfg(test)]
mod tests;
