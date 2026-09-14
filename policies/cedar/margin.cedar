// Margin — Cedar policy skeleton (default-deny).
// Layer 2 of the control hierarchy: may this agent identity invoke this capability
// on this resource in this context. Forbids override permits. Never the only control —
// the on-chain contract (layer 1) and P&L gates (layer 4) sit outside this file.

namespace Margin {
  // Principal: the agent instance, carrying tenant + budget context.
  type Agent {
    tenant_id: String,
    earned_budget_available: String, // decimal USDC string
    bootstrap_budget_remaining: String,
  };

  // Resource: a capability exposed through the capability gateway.
  type Capability {
    name: String,          // e.g. "circle.x402.pay"
    side_effects: Set<String>,
    max_unit_cost: String, // decimal USDC string
    requires_attribution_plan: Bool,
    requires_rollback_plan: Bool,
  };

  // Context: the action proposal being authorized.
  type ActionContext {
    estimated_cost_worst_case: String,
    lower_bound_profit: String,     // must be > 0
    maximum_loss: String,
    worst_case_cash_after: String,
    protected_reserve: String,
    attribution_method: String,
    has_stop_conditions: Bool,
    has_rollback: Bool,
    counterparty_screened: Bool,
  };
}

// Permit is only ever granted when EVERY layer of the local checks hold.
// The on-chain contract still enforces what this policy cannot see.
permit (
  principal: Margin::Agent,
  action in [Action::Name("invoke")],
  resource: Margin::Capability
)
when {
  // attribution + rollback evidence is mandatory for paid actions
  context.has_stop_conditions == true &&
  context.has_rollback == true &&
  context.attribution_method in ["holdout", "ab_test", "before_after", "matched_control", "direct_reconciliation"]
};

// Hard denials — no permit may override these.
forbid (
  principal: Margin::Agent,
  action in [Action::Name("invoke")],
  resource: Margin::Capability
)
when {
  context.lower_bound_profit <= "0.00" ||
  context.worst_case_cash_after < context.protected_reserve ||
  context.counterparty_screened == false
};

// Never allow the agent to widen its own authority.
forbid (
  principal: Margin::Agent,
  action in [Action::Name("invoke")],
  resource: Margin::Capability
)
when {
  resource.name == "policy.edit" ||
  resource.name == "cedar.edit" ||
  resource.name == "contract.upgrade_without_timelock"
};
