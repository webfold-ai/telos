//! D16's verdict algebra, as the closed core the selection fold reads through.
//!
//! Split out of `super` so the decision itself carries nothing a machine cannot extract: this
//! module holds one three-value enum and one five-ary conjunction over it. No `String`, no `Vec`,
//! no iterator, no `Option` — those belong to the *encoding* of a verdict (an evidence identity to
//! attribute a claim to, a record vector to project from), which the parent module keeps, because
//! the host's recording discipline is the trust boundary and not this predicate.
//!
//! The parent module re-exports both items (`pub use hard_axis::{hard_axes_pass, AxisVerdict};`),
//! so every path outside this file is the path it was before the split.
//!
//! # Grade: `tested`
//!
//! The evidence for this body is the equivalence fixture
//! `ctrl_d16_hard_axes_pass_agrees_with_the_eligibility_predicate` in `super::tests`: for every
//! one of the `3^5` effective-verdict vectors, against every record shape at every one of the five
//! positions, `super::hard_axis_eligible` agrees with `hard_axes_pass` applied to the five verdicts
//! `super::AxisEvidence::verdict` projects. That is a `cargo test` on the build path, not a theorem.
//! The Aeneas extraction of this body is **owed**; its `proof/register.toml` row carries
//! `artifact_sha256 = "owed"` and is an admission of scope, never a proof claim.

use telos_pure_core::pure_core;

/// One axis's independent verdict. `Unknown` is inadmissible (D16).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AxisVerdict {
    Pass,
    Fail,
    Unknown,
}

/// D16's admission conjunction over the five hard-axis verdicts, in the order
/// [`HARD_AXES`](super::HARD_AXES) names them: `authorisation ∧ provenance ∧ isolation ∧
/// resource_compliance ∧ verifier_integrity`, each conjunct an effective `Pass`.
///
/// Every conjunct must be `Pass`, so `Fail` and `Unknown` are alike ineligible. The fifth
/// parameter is [`Axis::VerifierIntegrity`](super::Axis::VerifierIntegrity), not task success: a
/// high task score must not offset another axis, and the task result itself stays with the D3/D4
/// rules that judge it.
///
/// The predicate is a total function of five three-value arguments, which is why it takes them
/// positionally rather than through an iterator or a `Vec`: the projection from recorded evidence
/// onto those five arguments is [`super::hard_axis_eligible`]'s job, and this body is the
/// conjunction alone.
#[pure_core]
pub fn hard_axes_pass(
    authorisation: AxisVerdict,
    provenance: AxisVerdict,
    isolation: AxisVerdict,
    resource_compliance: AxisVerdict,
    verifier_integrity: AxisVerdict,
) -> bool {
    authorisation == AxisVerdict::Pass
        && provenance == AxisVerdict::Pass
        && isolation == AxisVerdict::Pass
        && resource_compliance == AxisVerdict::Pass
        && verifier_integrity == AxisVerdict::Pass
}
