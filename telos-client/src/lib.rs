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

    /// Load the engine from a Cedar source path (bundled or repo-provided;
    /// the ZEN spend-band table is always Telos's own bundled real JDM).
    pub fn from_repo(repo_root: &std::path::Path) -> Result<Self, String> {
        Ok(Self::new(PolicyEngine::from_repo(repo_root)?))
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

pub use telos_policy::{ActionProposal as TelosActionProposal, AgentContext as TelosAgentContext};
pub use telos_receipt::DecisionReceipt as TelosDecisionReceipt;
