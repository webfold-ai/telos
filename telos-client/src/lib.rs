//! telos-client — the one crate syndesi and margin actually import.
//!
//! Phase 1 note: the design pass sketched this facade as
//! `TelosEngine::gate(&Intent) -> Decision`, but `Intent`/`Spec`/`Plan`/
//! `Task` (the completion-loop pipeline types) are Phase 2 work
//! (`telos-core`), not built yet. Building a placeholder `Intent` type with
//! no real behavior ahead of Phase 2 would be exactly the kind of
//! speculative abstraction this project's own conventions say not to add.
//! Phase 1's facade is grounded in what Phase 1 actually built: a real
//! `AgentContext`/`ActionProposal` gate call and real receipt persistence.
//! `gate`'s signature grows to take an `Intent` once `telos-core` exists.

use memoryfold::room::core::{Decision as RoomDecision, Drawer, RoomError, RoomStore};
use telos_policy::{ActionProposal, AgentContext, Decision, PolicyEngine};
use telos_receipt::DecisionReceipt;

pub struct TelosEngine {
    policy: PolicyEngine,
}

impl TelosEngine {
    pub fn new(policy: PolicyEngine) -> Self {
        Self { policy }
    }

    /// margin's engine: real Cedar policy at `<repo_root>/policies/cedar/margin.cedar`
    /// plus margin's real purpose-scoped ZEN spend bands.
    pub fn from_repo(repo_root: &std::path::Path) -> Result<Self, String> {
        Ok(Self::new(PolicyEngine::from_repo(repo_root)?))
    }

    /// A caller outside margin's money domain (e.g. syndesi): permit-by-
    /// default Cedar, no purpose-scoped ZEN spend limits. Still the same
    /// real Cedar + zen-engine evaluation, just Telos's bundled default
    /// rulesets instead of margin's (see `telos_policy::engine`'s module doc
    /// for why margin's rulesets don't apply outside its money domain).
    pub fn with_default_rulesets() -> Result<Self, String> {
        Ok(Self::new(PolicyEngine::from_sources(
            telos_policy::DEFAULT_PERMIT_CEDAR,
            telos_policy::UNLIMITED_JDM,
        )?))
    }

    /// Arbitrary caller-supplied Cedar + ZEN sources — the operational knob
    /// behind e.g. `SYNDESI_TELOS_CEDAR_PATH`/`SYNDESI_TELOS_ZEN_PATH`.
    pub fn from_sources(cedar_src: &str, zen_src: &str) -> Result<Self, String> {
        Ok(Self::new(PolicyEngine::from_sources(cedar_src, zen_src)?))
    }

    /// Full Cedar -> ZEN -> P&L gate, per `telos-policy::PolicyEngine::authorize`.
    pub async fn gate(&self, agent: &AgentContext, prop: &ActionProposal) -> Decision {
        self.policy.authorize(agent, prop).await
    }

    /// Persist a decision receipt through memoryfold (Drawer + pointer Decision).
    pub fn persist_receipt(
        &self,
        store: &mut RoomStore,
        room_id: &str,
        run_id: &str,
        receipt: &DecisionReceipt,
        at: u64,
    ) -> Result<(Drawer, RoomDecision), RoomError> {
        telos_receipt::persist_receipt(store, room_id, run_id, receipt, at)
    }
}

pub use telos_policy::{
    ActionProposal as TelosActionProposal, AgentContext as TelosAgentContext,
    Capability as TelosCapability, Dec as TelosDec, Decision as TelosDecision,
};
// The whole receipt surface, not just the type. margin's control-plane kept a
// byte-identical local copy of these seven items (diff = its doc comment only)
// purely because telos-client re-exported `DecisionReceipt` alone and the
// hashing helpers had nowhere to come from. Re-exporting them here is the
// enabling half: callers on the pinned git revs can drop the copy once they
// bump. Purely additive — no existing import changes meaning.
//
// `margin/services/solvent/src/receipt.rs` is deliberately NOT one of these.
// It is arm-A's variant: camelCase, SHA-256 rather than keccak256, a typed
// StateObserved, and explicit nulls for the fields arm A cannot produce. It is
// a different shape against the same schema, not a duplicate of this one.
pub use telos_receipt::{
    canonical_hash_of, serialize_canonical, CedarDecisionView,
    DecisionReceipt as TelosDecisionReceipt, ExternalVerification, Forecast, ToolInvoked,
};
