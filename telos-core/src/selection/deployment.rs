//! D15 — current-contract deployment authority, as pure functions over one identity tuple.
//!
//! ```text
//!     eligible(t) iff t.evidence == current  ∧  now_us < t.expires_at_us
//!     state      = Active(first eligible target) if any, else Paused
//! ```
//!
//! D15 ([`docs/EVOLVER.md`](../docs/EVOLVER.md) D15, ROADMAP W43) requires the incumbent
//! and every eligible rollback target to be revalidated against the **current** identity
//! tuple, at controller initialisation, before an activation or a rollback, on any identity
//! change or evidence expiry, and before further work after an invalidation. Eligibility
//! comes from the current tuple alone, never from history: a receipt validated under any
//! other tuple is evidence about a different contract, so a stale incumbent and a rollback
//! target carrying an old passing receipt are alike ineligible and **the receipt is no
//! exception**. With no eligible target the state is [`DeploymentState::Paused`], never a
//! fallback to the incumbent.
//!
//! This module is the decision half and nothing else: no clock, no store, no host. The
//! controller that consults it before every dispatch is
//! [`telos_runtime::daemon::DeploymentGate`] (W43), and the per-dispatch authority gate
//! above it is [`telos_agent::seam::check_current_authority`] (W44).
//!
//! # Relation to the seam's identity (W44)
//!
//! [`identity::ContractIdentity`](telos_agent) is the *seam's* D15 identity: seven
//! validated components, parsed, with the revocation epoch carried separately on the
//! current deployment. [`IdentityTuple`] is the *controller's*: the same seven components
//! plus the epoch in the tuple itself, and free of the agent crate so `telos-core` can
//! own it (`telos-agent` depends on `telos-core`, not the reverse). They are two
//! representations of one tuple and are deliberately **not** interchangeable: nothing here
//! converts one into the other, and no code path may read one as the other. Binding the
//! controller's population to the running process's own identity — so a change of either
//! invalidates both — is an **owed** conversion, named in
//! `docs/EVOLVER.md` D15's residual, not something this module guesses.
//!
//! # The decision core, and what stays owed (W46 L1b)
//!
//! The decision is two bodies over data a machine can read, and they carry the markers:
//! [`ineligible`] takes three facts about one target and returns the closed-set cause, and
//! [`first_eligible`] takes the eligibility vector and returns the index to deploy. The
//! private [`deployment_ineligibility`] is the wrapper that projects a target into those
//! three facts, and [`decide_deployment`] is the wrapper that projects the population into
//! the vector and the state; both keep the signatures they had, and both stay **unmarked**,
//! because the tuple equality, the `Option` and the `Vec` are the encoding boundary rather
//! than the decision.
//!
//! Their Aeneas extraction and refinement against the canonical D15 revalidation definition
//! are **owed**, for the wrappers as well as for the cores: each `[[core]]` row carries
//! `artifact_sha256 = "owed"` and `proofs = []`, which is an admission of scope and never a
//! proof claim. `proof_register` refuses both mistakes — a marker with no row, and a row
//! with no marker — so the split below is the only shape that keeps the register honest.
//!
//! The evidence for this module is therefore `tested`, never `proved`: the `ctrl_d15_*`
//! fixtures in `telos-runtime/tests/w43_deployment_controller.rs`, plus
//! `ctrl_d15_decide_deployment_agrees_with_the_recorded_production_rule`, which checks the
//! refactor against the recorded pre-refactor body over an exhaustive grid.
//!
//! # Trust boundary
//!
//! Nothing here distinguishes a genuine evidence collection from a fabricated one. The rule
//! is an equality and a clock comparison over values the caller supplies: a host that
//! hands over a tuple it never validated hands over authority for it. The expiry clock is
//! the controller's own (`i64` microseconds as passed in), so a caller that passes a
//! frozen clock revalidates against that clock and no other. Revocation epochs are trusted
//! to be monotone: the tuple compares them, it does not order them, so a *lower* epoch is
//! refused only because it is not equal, and an epoch that moves backwards is a defect this
//! module cannot see.

use telos_pure_core::pure_core;

/// The identity tuple every deployment receipt is bound to.
///
/// Equality is the whole rule: a receipt validated under any other tuple is evidence
/// about a different contract, not authority for this one. `revocation_epoch` is a
/// field of the tuple rather than a comparison, so a receipt minted at a *higher* epoch
/// than the current one is not a match either.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IdentityTuple {
    /// Digest of the program under deployment.
    pub program_digest: String,
    /// Digest of the constitution/policy the deployment is authorised under.
    pub policy_digest: String,
    /// Digest of the validator that admitted the evidence.
    pub validator_digest: String,
    /// Environment and dependency identity.
    pub environment: String,
    /// Capability/isolation configuration.
    pub capability: String,
    /// The validation population the evidence was collected over.
    pub validation_population: String,
    /// The evidence schema the receipt is written in.
    pub evidence_schema: String,
    /// Monotone revocation epoch; a bump invalidates every receipt below it.
    pub revocation_epoch: u64,
}

/// Why a target is not deployable under the current tuple (D15). A closed set, so a
/// refusal names a cause rather than a sentence.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ineligible {
    /// No evidence at all. Absence is not a grant, as in D16.
    NoEvidence,
    /// The evidence names a tuple that is not the current one: a changed authorisation
    /// dependency, a replaced validator, a moved environment or capability, a bumped
    /// revocation epoch. A historical receipt — a rollback target's — is this and
    /// nothing else, which is what makes it no exception.
    SupersededContract,
    /// The evidence's own expiry has passed at the revalidation instant.
    EvidenceExpired,
}

impl Ineligible {
    /// The closed-set cause a refusal prints.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::NoEvidence => "no_evidence",
            Self::SupersededContract => "superseded_contract",
            Self::EvidenceExpired => "evidence_expired",
        }
    }
}

/// One program offered for deployment, with the evidence the controller judges it by.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DeploymentTarget {
    /// The program's identity.
    pub program: String,
    /// The identity tuple the evidence was validated against. `None` is
    /// [`Ineligible::NoEvidence`]: there is deliberately no constructor that mints a
    /// receipt, so a target cannot arrive carrying a tuple nothing validated.
    pub evidence: Option<IdentityTuple>,
    /// When the evidence stops being current, on the controller's clock. Required, not
    /// an `Option`: a receipt that states no expiry states no freshness either, and
    /// unknown evidence is ineligible, so there is no way to build a standing grant —
    /// the same rule as `selection::Interval::unmeasured`.
    pub expires_at_us: i64,
}

impl DeploymentTarget {
    /// A target carrying `evidence`, current until `expires_at_us`.
    pub fn with_evidence(program: &str, evidence: IdentityTuple, expires_at_us: i64) -> Self {
        Self {
            program: program.to_string(),
            evidence: Some(evidence),
            expires_at_us,
        }
    }

    /// A target the record carries no receipt for.
    pub fn unevidenced(program: &str) -> Self {
        Self {
            program: program.to_string(),
            evidence: None,
            expires_at_us: 0,
        }
    }
}

/// D15's deployment state after revalidation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DeploymentState {
    /// The named program is currently valid and deployed, so work may be admitted.
    Active(String),
    /// Nothing is currently valid: nothing is admitted and nothing is launched.
    Paused,
}

/// One target's verdict under the current tuple.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TargetVerdict {
    pub program: String,
    /// `None` when the target is eligible for deployment.
    pub ineligible: Option<Ineligible>,
}

/// D15's revalidation result: the state, and one verdict per target so a receipt shows
/// why each program was refused rather than only that one was.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DeploymentDecision {
    pub state: DeploymentState,
    pub verdicts: Vec<TargetVerdict>,
}

impl DeploymentDecision {
    /// `true` while a currently valid program is deployed.
    pub fn admits(&self) -> bool {
        !matches!(self.state, DeploymentState::Paused)
    }

    /// The closed-set cause of every refusal, in target order. Empty while admitting.
    pub fn refusals(&self) -> Vec<&'static str> {
        self.verdicts
            .iter()
            .filter_map(|verdict| verdict.ineligible.map(Ineligible::as_str))
            .collect()
    }
}

/// One target's D15 verdict, over the three facts about it a projection can read.
///
/// `has_evidence` and `identity_matches` are the presence of a receipt and the whole tuple
/// equality, taken as facts rather than as a `DeploymentTarget` and an `IdentityTuple` so
/// that the decision carries no `String`, no `Option` and no comparison: everything here is
/// a `bool` and an `i64`. `identity_matches` is unread when `has_evidence` is `false`,
/// because the first arm has already named the cause and there is no receipt for the
/// equality to be about.
///
/// The order is the rule, not an implementation detail: a receipt naming a superseded tuple
/// reads as [`Ineligible::SupersededContract`] even when it has also expired, because the
/// contract it speaks to is not this one, and a target carrying no receipt reads as
/// [`Ineligible::NoEvidence`] whatever its clock says, because there is nothing to have
/// expired. Expiry is inclusive: a receipt whose `expires_at_us` **is** `now_us` has expired.
///
/// `None` is the eligible verdict, not a refusal with a cause to discover.
#[pure_core]
pub fn ineligible(
    has_evidence: bool,
    identity_matches: bool,
    expires_at_us: i64,
    now_us: i64,
) -> Option<Ineligible> {
    if !has_evidence {
        return Some(Ineligible::NoEvidence);
    }
    if !identity_matches {
        return Some(Ineligible::SupersededContract);
    }
    if expires_at_us <= now_us {
        return Some(Ineligible::EvidenceExpired);
    }
    None
}

/// The index of the first eligible target in the order offered, `None` when none is.
///
/// The choice is positional and nothing else: the first eligible target is deployed, and
/// the rest stay eligible but not activated, so a receipt distinguishes "refused" from "not
/// chosen". `None` over an empty or all-ineligible vector is the total case, and the caller
/// turns it into [`DeploymentState::Paused`] — never a fallback to the incumbent, and never
/// an index into a shorter vector.
#[pure_core]
pub fn first_eligible(eligible: &[bool]) -> Option<usize> {
    let mut index = 0;
    while index < eligible.len() {
        if eligible[index] {
            return Some(index);
        }
        index += 1;
    }
    None
}

/// One target's eligibility against `current`, in refusal order.
///
/// The projection, not the decision: it reads the receipt's presence and its tuple equality
/// off the target and hands [`ineligible`] three facts and an instant. It is O(1) — one tuple
/// equality and one clock comparison — and it carries no marker because the equality and the
/// `Option` are the encoding boundary, the same split the D16 axis module makes.
fn deployment_ineligibility(
    target: &DeploymentTarget,
    current: &IdentityTuple,
    now_us: i64,
) -> Option<Ineligible> {
    let (has_evidence, identity_matches) = match target.evidence.as_ref() {
        Some(evidence) => (true, evidence == current),
        None => (false, false),
    };
    ineligible(has_evidence, identity_matches, target.expires_at_us, now_us)
}

/// D15's revalidation: decide which target, if any, may be deployed under `current`.
///
/// Pure and total. Every target is judged against `current` alone — never against a
/// tuple it was previously validated under — so a stale incumbent and a rollback
/// receipt carrying a historical pass are alike ineligible and the receipt is no
/// exception. With no eligible target the decision is [`DeploymentState::Paused`],
/// never a fallback to the incumbent.
///
/// The first eligible target in the order offered is deployed; the rest are recorded
/// as eligible but not activated, so a receipt distinguishes "refused" from "not
/// chosen".
///
/// The projection: [`ineligible`] judges each target and [`first_eligible`] chooses the
/// program, so the eligibility vector is the only thing between a recorded population and
/// a deployment state. This function and the [`deployment_ineligibility`] it reads stay
/// unmarked wrappers over those two cores — see the module head.
///
/// Cost: O(t) in targets, one tuple comparison and one clock comparison each.
pub fn decide_deployment(
    current: &IdentityTuple,
    targets: &[DeploymentTarget],
    now_us: i64,
) -> DeploymentDecision {
    let mut verdicts = Vec::with_capacity(targets.len());
    let mut eligible = Vec::with_capacity(targets.len());
    for target in targets {
        let ineligible = deployment_ineligibility(target, current, now_us);
        eligible.push(ineligible.is_none());
        verdicts.push(TargetVerdict {
            program: target.program.clone(),
            ineligible,
        });
    }
    DeploymentDecision {
        state: match first_eligible(&eligible) {
            Some(index) => DeploymentState::Active(targets[index].program.clone()),
            None => DeploymentState::Paused,
        },
        verdicts,
    }
}
