//! telos-policy — Cedar + real GoRules ZEN (JDM, via zen-engine) + P&L gate
//! authorization stack. See `engine.rs` module doc for what changed vs.
//! margin's original `services/policy`.

#[cfg(feature = "full")]
pub mod dec;
#[cfg(feature = "full")]
pub mod engine;
#[cfg(feature = "full")]
pub mod lane;
#[cfg(feature = "full")]
pub mod policy;
#[cfg(feature = "full")]
pub mod proposal;
#[cfg(feature = "full")]
pub mod staff;
#[cfg(feature = "full")]
pub mod types;

#[cfg(feature = "full")]
pub use dec::Dec;
#[cfg(feature = "full")]
pub use engine::{
    Decision, DecisionLayer, PolicyEngine, SpendBand, DEFAULT_PERMIT_CEDAR, MARGIN_CEDAR,
    MARGIN_SPEND_BANDS_JDM, STAFF_RBAC_CEDAR, STAFF_RBAC_SCHEMA, UNLIMITED_JDM,
};
#[cfg(feature = "full")]
pub use policy::agent_profiles::{AgentProfileGate, AGENT_PROFILES_CEDAR, PROFILE_NAMES};
#[cfg(feature = "full")]
pub use proposal::{ActionProposal, AgentContext, ToolCallProposal};
#[cfg(feature = "full")]
pub use staff::{
    StaffAction, StaffActionKind, StaffGroup, StaffPrincipal, StaffPrincipalKind, StaffResource,
    StaffRole,
};
#[cfg(feature = "full")]
pub use types::Capability;

/// Cedar-only record crossing gate, available without the commercial engine.
pub mod crossing;
