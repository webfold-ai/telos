//! `POST /propose` — accept a SpendIntent, plan, authorize, return a Decision.

use crate::error::ApiError;
use crate::state::AppState;
use axum::{extract::State, Json};
use margin_planner::SpendIntent;
use margin_policy::{ActionProposal, Decision};
use serde::Deserialize;

/// Request body for `/propose`.
#[derive(Debug, Deserialize)]
pub struct ProposeRequest {
    pub intent: SpendIntent,
}

/// Response body for `/propose`.
#[derive(Debug, serde::Serialize)]
pub struct ProposeResponse {
    pub decision: Decision,
    pub proposal: Option<ActionProposal>,
}

/// `POST /propose`
///
/// Accepts a `SpendIntent`, runs `Planner::plan()` then
/// `PolicyEngine::authorize()`, and returns the `Decision` as JSON.
///
/// Auth is enforced by the `require_bearer_auth` middleware in `router()`
/// before the body is extracted.
pub async fn handler(
    State(state): State<AppState>,
    Json(req): Json<ProposeRequest>,
) -> Result<Json<ProposeResponse>, ApiError> {
    // Run the planner to generate an action proposal.
    let proposal = state
        .planner
        .plan(req.intent)
        .map_err(|e| ApiError::BadRequest(format!("plan error: {e:?}")))?;

    // Authorize the proposal against the policy engine.
    let decision = state.policy_engine.authorize(&state.agent, &proposal);

    Ok(Json(ProposeResponse {
        decision,
        proposal: Some(proposal),
    }))
}
