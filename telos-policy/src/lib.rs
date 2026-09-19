//! telos-policy — Cedar + real GoRules ZEN (JDM, via zen-engine) + P&L gate
//! authorization stack. See `engine.rs` module doc for what changed vs.
//! margin's original `services/policy`.

pub mod dec;
pub mod engine;
pub mod proposal;
pub mod types;

pub use dec::Dec;
pub use engine::{Decision, DecisionLayer, PolicyEngine};
pub use proposal::{ActionProposal, AgentContext};
pub use types::Capability;
