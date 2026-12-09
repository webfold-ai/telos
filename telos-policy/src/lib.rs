//! telos-policy — Cedar + real GoRules ZEN (JDM, via zen-engine) + P&L gate
//! authorization stack. See `engine.rs` module doc for what changed vs.
//! margin's original `services/policy`.

pub mod dec;
pub mod engine;
pub mod policy;
pub mod proposal;
pub mod types;

pub use dec::Dec;
pub use engine::{
    Decision, DecisionLayer, PolicyEngine, SpendBand, DEFAULT_PERMIT_CEDAR, MARGIN_CEDAR, MARGIN_SPEND_BANDS_JDM,
    UNLIMITED_JDM,
};
pub use proposal::{ActionProposal, AgentContext, ToolCallProposal};
pub use types::Capability;
