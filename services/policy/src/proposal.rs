//! The agent principal and the action proposal under authorization.

use super::types::{dec, Capability};
use margin_ledger::Dec;

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct AgentContext {
    pub tenant_id: String,
    pub earned_budget_available: Dec,
    pub bootstrap_budget_remaining: Dec,
}

impl AgentContext {
    /// Spendable now: bootstrap remaining after the protected reserve is
    /// carved out, plus any earned budget already unlocked.
    pub fn available_budget(&self) -> Dec {
        let reserve = dec("10.00");
        let bootstrap_spendable = if self.bootstrap_budget_remaining > reserve {
            self.bootstrap_budget_remaining - reserve
        } else {
            Dec::ZERO
        };
        self.earned_budget_available + bootstrap_spendable
    }
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct ActionProposal {
    pub capability: Capability,
    pub purpose: String,
    pub estimated_cost_worst_case: Dec,
    pub lower_bound_profit: Dec,
    pub maximum_loss: Dec,
    pub protected_reserve: Dec,
    pub worst_case_cash_after: Dec,
    pub attribution_method: String,
    pub has_stop_conditions: bool,
    pub has_rollback: bool,
    pub counterparty_screened: bool,
    pub evidence_ids: Vec<String>,
}
