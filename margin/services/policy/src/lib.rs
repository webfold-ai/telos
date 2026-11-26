//! margin-policy — layers 2–4 of the control hierarchy (real engines).
//!
//! Layer 2 (Cedar):  identity — may this agent invoke this capability.
//! Layer 3 (ZEN):    commercial — spend bands, vendor terms.
//! Layer 4 (P&L):    solvency — lower-bound profit, reserve, evidence.

pub mod engine;
pub mod proposal;
pub mod types;

pub use engine::{Decision, DecisionLayer, PolicyEngine, SpendBand};
pub use proposal::{ActionProposal, AgentContext};
pub use types::{dec, Capability};
