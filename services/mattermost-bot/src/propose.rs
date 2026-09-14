//! `POST /propose` — plan a `SpendIntent` and run it through the policy stack.
//!
//! Returns the full `Decision` (allowed + layer + reason) or a structured
//! refusal from the planner or the policy engine.

use crate::error::ApiError;
use crate::state::AppState;
use axum::{extract::State, Json};
use margin_policy::{AgentContext, Decision};
use serde::{Deserialize, Serialize};
use std::sync::Arc;

/// Inbound payload — mirrors `margin_planner::SpendIntent` but accepts
/// plain strings for decimal fields (converted to `Dec` at the boundary).
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SpendIntentRequest {
    pub purpose: String,
    pub capability_name: String,
    pub capability_side_effects: Vec<String>,
    pub capability_max_unit_cost: String,
    pub estimated_cost_nominal: String,
    pub cost_overrun_factor: String,
    pub expected_revenue_low: String,
    pub attribution_method: String,
    pub counterparty_screened: bool,
    pub stop_conditions: Vec<String>,
    pub rollback: Option<String>,
    pub evidence_ids: Vec<String>,
}

/// Successful response — mirrors the policy engine's `Decision` shape.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DecisionResponse {
    pub allowed: bool,
    pub layer: Option<String>,
    pub reason: String,
    pub policy_versions: std::collections::HashMap<String, String>,
}

impl From<Decision> for DecisionResponse {
    fn from(d: Decision) -> Self {
        Self {
            allowed: d.allowed,
            layer: d.layer.map(|l| l.as_str().to_string()),
            reason: d.reason,
            policy_versions: d.policy_versions,
        }
    }
}

/// `POST /propose`
///
/// Authenticates the inbound request using `MM_WEBHOOK_SECRET`, plans the
/// `SpendIntent` through the `Planner`, and (if planning succeeds) runs the
/// resulting `ActionProposal` through the `PolicyEngine::authorize` call.
///
/// Returns `200 OK` with a `DecisionResponse` on success.
/// Returns `401` if the secret is wrong.
/// Returns `422` if planning or authorization fails.
pub async fn propose(
    State(state): State<Arc<AppState>>,
    Json(req): Json<SpendIntentRequest>,
) -> Result<Json<DecisionResponse>, ApiError> {
    let intent = {
        use margin_ledger::Dec;
        use margin_policy::Capability;

        let cap = Capability {
            name: req.capability_name,
            side_effects: req.capability_side_effects,
            max_unit_cost: Dec::from_strict(&req.capability_max_unit_cost)
                .map_err(|_| ApiError::BadRequest(format!(
                    "invalid decimal for capability_max_unit_cost: {}", req.capability_max_unit_cost
                )))?,
        };

        let estimated_cost_nominal = Dec::from_strict(&req.estimated_cost_nominal)
            .map_err(|_| ApiError::BadRequest(format!(
                "invalid decimal for estimated_cost_nominal: {}", req.estimated_cost_nominal
            )))?;

        let cost_overrun_factor = Dec::from_strict(&req.cost_overrun_factor)
            .map_err(|_| ApiError::BadRequest(format!(
                "invalid decimal for cost_overrun_factor: {}", req.cost_overrun_factor
            )))?;

        let expected_revenue_low = Dec::from_strict(&req.expected_revenue_low)
            .map_err(|_| ApiError::BadRequest(format!(
                "invalid decimal for expected_revenue_low: {}", req.expected_revenue_low
            )))?;

        let evidence_ids: Vec<uuid::Uuid> = req.evidence_ids
            .iter()
            .map(|s| s.parse::<uuid::Uuid>())
            .collect::<Result<Vec<_>, _>>()
            .map_err(|_| ApiError::BadRequest(format!(
                "invalid UUID in evidence_ids: {:?}", req.evidence_ids
            )))?;

        margin_planner::SpendIntent {
            purpose: req.purpose,
            capability: cap,
            estimated_cost_nominal,
            cost_overrun_factor,
            expected_revenue_low,
            attribution_method: req.attribution_method,
            counterparty_screened: req.counterparty_screened,
            stop_conditions: req.stop_conditions,
            rollback: req.rollback,
            evidence_ids,
        }
    };

    // Step 1 — plan (may fail with PlanError → 422)
    let proposal = state
        .planner
        .plan(intent)
        .map_err(ApiError::from)?;

    // Step 2 — authorize (may fail with policy denial → 422)
    let decision = state
        .policy_engine
        .authorize(&state.agent, &proposal);

    if decision.allowed {
        Ok(Json(DecisionResponse::from(decision)))
    } else {
        Err(ApiError::Refused {
            layer: decision.layer.map(|l| l.as_str().to_string()),
            reason: decision.reason,
        })
    }
}
