//! Margin Arm-A bare solvent agent crate.
//!
//! Implements the arm-A "bare solvent" agent for the Margin A/B test per
//! `docs/plan/solvent-vs-margin-ab-test.md` and `docs/research/solvent-vs-generalized-pnl-agent.md`.
//!
//! ## Law citations
//!
//! - `job.rs`: `SOLVENT system model` §State machine (research doc lines 237–249)
//! - `gate.rs`: `SOLVENT system model` §Pricing algebra (line 91) + §Spend constraints (lines 199–220)
//! - `agent.rs`: `SOLVENT system model` §State machine (collect-before-fulfilment, line 47),
//!   §Cash and accounting (bootstrap as capital, line 147), §Failure semantics (line 261)
//! - `receipt.rs`: `telos-receipt/schemas/decision-receipt.schema.json`; policy fields null per plan §2
//! - `cycle.rs`: plan §5 cycle alignment

pub mod agent;
pub mod cycle;
pub mod gate;
pub mod job;
pub mod receipt;

// Re-export for convenience.
pub use agent::{FeedEvent, SolventAgent};
pub use cycle::{CycleOutcome, CycleShim};
pub use gate::{margin_gate, SpendGuard, SpendGuardReason};
pub use job::{Job, JobInput, JobStage, TransitionError};
pub use receipt::{DecisionReceipt, StateObserved};
