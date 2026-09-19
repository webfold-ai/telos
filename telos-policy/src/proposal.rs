//! The agent principal and the action proposal under authorization.

use crate::dec::Dec;
use crate::types::{dec, Capability};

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

    /// A caller with no real budget concept (e.g. syndesi's tool-call gate).
    /// Zero available budget is fine paired with `ActionProposal::zero_cost`,
    /// whose `estimated_cost_worst_case` is also zero (0 > 0 is false).
    pub fn no_budget(tenant_id: impl Into<String>) -> Self {
        Self {
            tenant_id: tenant_id.into(),
            earned_budget_available: Dec::ZERO,
            bootstrap_budget_remaining: Dec::ZERO,
        }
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

impl ActionProposal {
    /// A trivially-passing proposal for callers with no real money/P&L
    /// concept (e.g. syndesi's tool-call gate under `UNLIMITED_JDM` +
    /// `DEFAULT_PERMIT_CEDAR`, which don't reference these fields at all).
    /// The P&L gate still runs unconditionally (it's generic Rust, not
    /// caller-configurable) — these defaults are chosen to always satisfy
    /// it (cost 0, profit > 0, reserve 0, screened, evidence attached), not
    /// to bypass it. Set `purpose`/`capability` to the caller's real values.
    pub fn zero_cost(purpose: impl Into<String>) -> Self {
        let purpose = purpose.into();
        Self {
            capability: Capability::read_only(&purpose),
            purpose,
            estimated_cost_worst_case: Dec::ZERO,
            lower_bound_profit: dec("0.01"),
            maximum_loss: Dec::ZERO,
            protected_reserve: Dec::ZERO,
            worst_case_cash_after: Dec::ZERO,
            attribution_method: "n/a".into(),
            has_stop_conditions: true,
            has_rollback: true,
            counterparty_screened: true,
            evidence_ids: vec!["non-money-caller".into()],
        }
    }
}
