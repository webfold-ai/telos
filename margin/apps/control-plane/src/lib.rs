//! margin-control-plane — the loop owner for Margin.
//!
//! Spine: OBSERVE→RECONCILE→DIAGNOSE→GENERATE→RESEARCH→SIMULATE→SELECT→
//! AUTHORIZE→EXECUTE→VERIFY→ATTRIBUTE→LEARN, composed as: intent → planner
//! (constructive submittability) → policy engine (Cedar → ZEN → P&L,
//! default-deny) → Executor port (arc-adapter in prod) → external
//! verification → ledger posting → decision receipt.
//!
//! Invariants enforced here (never delegated):
//!   * Nothing executes unless BOTH planner and policy engine pass.
//!   * Tool success ≠ verification — an execution only counts after the
//!     external reference is independently confirmed.
//!   * Every executed/failed action emits a schema-conformant decision
//!     receipt with canonical_hash = keccak256(canonical JSON).
//!   * Same action_id never executes or posts twice (replay, not re-execute).
//!   * Money: rust_decimal end to end, decimal strings at every boundary.
//!
//! The control-plane never authorizes anything itself and never signs
//! anything — authorization is the policy engine's alone; execution is the
//! Executor port's alone (arc-adapter, testnet keys only).

mod helpers;
mod plane;
mod port;
mod receipt;
pub mod room_receipts;
mod arc_executor;

pub use plane::ControlPlane;
pub use port::{ExecutionReport, Executor, Outcome};
pub use receipt::{
    canonical_hash_of, serialize_canonical, CedarDecisionView, DecisionReceipt,
    ExternalVerification, Forecast, ToolInvoked,
};

/// Convenience: the receipt inside an Outcome, if any.
pub fn receipt_of(o: &Outcome) -> &DecisionReceipt {
    match o {
        Outcome::Executed { receipt, .. } => receipt,
        Outcome::Failed { receipt, .. } => receipt,
        Outcome::Refused { .. } => panic!("refused outcomes carry no receipt"),
    }
}
