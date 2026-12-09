//! T0 of the "Verdict companion" plan: shared versioned contracts
//! (`Observation`, `CandidateAction`, `ContextBundle`, `ActionReceipt`,
//! `Capability`, `EvaluationRow`) that T1-T7 build against.
//! Internal planning documents are not part of this repository.
//!
//! # Read this before touching "Verdict" anywhere in this dependency graph
//!
//! Three unrelated types are all spelled "Verdict" across the repos this
//! crate integrates. Confirmed by direct source inspection, not assumed:
//!
//! - [`verdict::Verdict<T>`] (this workspace's own `verdict` crate) --
//!   `Act(T) / Review(T) / Escalate`, a typed N-way decision confidence gate.
//! - `autofold::contract::Verdict` -- `Pass / Fail{reasons} /
//!   Inconclusive{reason}`, a contract pass/fail check result. Mirrored here
//!   as [`contracts::ContractVerdict`] (a serializable shadow, not a
//!   dependency on autofold from this crate -- see that type's own doc).
//! - the decision verdict -- `Accepted / Rejected / Parked`,
//!   a human/agent decision outcome. The crate that defined it does not compile in
//!   this workspace right now (113 pre-existing errors from the old store API
//!   drift -- confirmed, unrelated to this crate). [`contracts::Observation`]
//!   and a future `Decision` contract reuse the observation contract's field
//!   *shape* (id/source/text/confidence/created_at/expires_at) as prior art,
//!   without depending on the broken crate.
//!
//! Never assume "Verdict" alone disambiguates which of these three a call
//! site means -- name the type.

pub mod contracts;
pub mod loop_advisory;
pub mod risk_gate;
