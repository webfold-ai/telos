//! telos-policy — Cedar + real GoRules ZEN (JDM, via zen-engine) + P&L gate
//! authorization stack. See `engine.rs` module doc for what changed vs.
//! margin's original `services/policy`.

pub mod dec;
pub mod engine;
pub mod lane;
pub mod policy;
pub mod proposal;
pub mod staff;
pub mod types;

pub use dec::Dec;
pub use policy::agent_profiles::{AgentProfileGate, AGENT_PROFILES_CEDAR, PROFILE_NAMES};
pub use engine::{
    Decision, DecisionLayer, PolicyEngine, SpendBand, DEFAULT_PERMIT_CEDAR, MARGIN_CEDAR,
    MARGIN_SPEND_BANDS_JDM, STAFF_RBAC_CEDAR, STAFF_RBAC_SCHEMA, UNLIMITED_JDM,
};
pub use proposal::{ActionProposal, AgentContext, ToolCallProposal};
pub use staff::{
    StaffAction, StaffActionKind, StaffGroup, StaffPrincipal, StaffPrincipalKind, StaffResource,
    StaffRole,
};
pub use types::Capability;
