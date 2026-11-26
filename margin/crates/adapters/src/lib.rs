//! margin-adapters — fold adapters for Margin's settlement and evidence layer.
//!
//! Provides the external-facing trait abstractions that the ledger, policy, and
//! planner services use to interact with:
//!
//! - **x402 payments** — [`PaymentAdapter`] trait + Circle testnet mock
//! - **Evidence store** — [`EvidenceStore`] trait + in-memory Arc-backed impl
//! - **Treasury snapshot** — [`TreasurySnapshotProvider`] that feeds [`AgentContext`]
//!
//! All money arithmetic uses [`Dec`](margin_ledger::Dec) (strict decimal-string,
//! 18 dp canonical) — no floats, no rounding traps.

pub mod evidence;
pub mod payment;
pub mod treasury;

pub use evidence::{Evidence, EvidenceStore, MemoryEvidenceStore};
pub use payment::{CircleTestnet, PaymentAdapter, PaymentAuth, PaymentResult};
pub use treasury::{TreasuryError, TreasurySnapshot, TreasurySnapshotProvider};
