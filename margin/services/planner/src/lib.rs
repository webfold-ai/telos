//! margin-planner — intent → ActionProposal.
//!
//! The planner turns a SpendIntent into an ActionProposal that is
//! *constructively submittable*: every proposal it emits is arithmetically
//! capable of passing the full policy stack (Cedar → ZEN → P&L gate). It never
//! authorizes anything — that remains the policy engine's job — it just refuses
//! at planning time what the stack would deny anyway, so no dead proposal is
//! ever submitted. Money rule: `rust_decimal` end to end, no floats.

use margin_ledger::Dec;
use telos_policy::types::dec;
use telos_policy::{ActionProposal, AgentContext, PolicyEngine};

/// Attribution methods the Cedar permit clause allowlists
/// (policies/cedar/margin.cedar). Mirrored here for fail-fast planning;
/// alignment is pinned by the end-to-end test in tests/planning.rs.
pub const ATTRIBUTION_METHODS: &[&str] = &[
    "holdout",
    "ab_test",
    "before_after",
    "matched_control",
    "direct_reconciliation",
];

/// What the agent wants to spend on, before policy arithmetic.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct SpendIntent {
    pub purpose: String,
    pub capability: telos_policy::Capability,
    /// Nominal estimated cost (2dp decimal string, e.g. "0.40").
    pub estimated_cost_nominal: Dec,
    /// Safety multiplier applied to nominal to get worst case (>= 1).
    pub cost_overrun_factor: Dec,
    /// Lowest plausible realized revenue from the action.
    pub expected_revenue_low: Dec,
    pub attribution_method: String,
    pub counterparty_screened: bool,
    pub stop_conditions: Vec<String>,
    pub rollback: Option<String>,
    pub evidence_ids: Vec<uuid::Uuid>,
}

/// Why a plan was refused. Planning-time honesty: each variant names a
/// condition the policy stack would have denied anyway.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PlanError {
    /// Cedar rejects this attribution method.
    AttributionMethodRejected { method: String },
    /// Cedar requires stop conditions for capabilities with side effects.
    NoStopConditions,
    /// Cedar requires a rollback plan for capabilities with side effects.
    NoRollbackPlan,
    /// No JDM spend band exists for this purpose — the ZEN layer would deny.
    NoBand { purpose: String },
    /// Worst-case cost exceeds the JDM per-action cap.
    SpendBandExceeded { worst: Dec, cap: Dec, purpose: String },
    /// Treasury after the action would fall below the protected 10 USDC
    /// reserve — the solvency invariant, checked before anything else moves.
    ReserveBreach { would_leave: Dec },
    /// Lower-bound profit must be strictly positive (P&L gate).
    NoPositiveLowerBound { lower_bound: Dec },
}

/// The planner: holds the agent's budget context and a read-only view of the
/// policy engine (spend bands), and refuses what cannot pass the stack.
pub struct Planner<'a> {
    agent: AgentContext,
    engine: &'a PolicyEngine,
}

impl<'a> Planner<'a> {
    pub fn new(agent: AgentContext, engine: &'a PolicyEngine) -> Self {
        Self { agent, engine }
    }

    /// Plan a spend intent into a submittable proposal, or refuse honestly.
    pub fn plan(&self, intent: SpendIntent) -> Result<ActionProposal, PlanError> {
        let paid = !intent.capability.side_effects.is_empty();

        // --- Cedar preconditions (fail fast, mirrored from the policy) ---
        if !ATTRIBUTION_METHODS.contains(&intent.attribution_method.as_str()) {
            return Err(PlanError::AttributionMethodRejected {
                method: intent.attribution_method,
            });
        }
        if paid && intent.stop_conditions.iter().all(|c| c.trim().is_empty()) {
            return Err(PlanError::NoStopConditions);
        }
        if paid && intent.rollback.as_deref().is_none_or(|r| r.trim().is_empty()) {
            return Err(PlanError::NoRollbackPlan);
        }

        // --- Money arithmetic: exact decimals, worst case rounded to 2dp ---
        let worst = round2(mul(intent.estimated_cost_nominal, intent.cost_overrun_factor));

        // --- Solvency FIRST: treasury AFTER the action must keep the reserve ---
        // Control hierarchy: identity → solvency → commercial. A reserve
        // breach must never be masked by (or race) a commercial-band refusal.
        let reserve = dec("10.00");
        let treasury =
            self.agent.bootstrap_budget_remaining + self.agent.earned_budget_available;
        let cash_after = treasury - worst;
        if cash_after < reserve {
            return Err(PlanError::ReserveBreach {
                would_leave: cash_after,
            });
        }

        // --- ZEN spend band (per-action cap) — commercial layer, after solvency ---
        let band = self
            .engine
            .spend_band(&intent.purpose)
            .ok_or_else(|| PlanError::NoBand {
                purpose: intent.purpose.clone(),
            })?;
        if worst > band.per_action_cap_usdc {
            return Err(PlanError::SpendBandExceeded {
                worst,
                cap: band.per_action_cap_usdc,
                purpose: intent.purpose.clone(),
            });
        }

        // --- P&L gate: strictly positive lower-bound profit ---
        let lower_bound_profit = intent.expected_revenue_low - worst;
        if lower_bound_profit <= Dec::ZERO {
            return Err(PlanError::NoPositiveLowerBound {
                lower_bound: lower_bound_profit,
            });
        }

        Ok(ActionProposal {
            capability: intent.capability,
            purpose: intent.purpose,
            estimated_cost_worst_case: worst,
            lower_bound_profit,
            // The most this action can lose is what it spends.
            maximum_loss: worst,
            protected_reserve: reserve,
            worst_case_cash_after: cash_after,
            attribution_method: intent.attribution_method,
            has_stop_conditions: true,
            has_rollback: true,
            counterparty_screened: intent.counterparty_screened,
            evidence_ids: intent
                .evidence_ids
                .into_iter()
                .map(|id| id.to_string())
                .collect(),
        })
    }
}

/// Exact decimal multiply (rust_decimal, no float crossing).
fn mul(a: Dec, b: Dec) -> Dec {
    Dec(a.0 * b.0)
}

/// Round to 2 decimal places (half away from zero), the money scale.
fn round2(d: Dec) -> Dec {
    Dec(d.0.round_dp(2))
}
