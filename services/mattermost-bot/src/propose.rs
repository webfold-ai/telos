//! `POST /propose` — accept a SpendIntent, plan, authorize, return a Decision.

use crate::error::ApiError;
use crate::state::AppState;
use axum::{extract::State, http::HeaderMap, Json};
use margin_planner::{Planner, SpendIntent};
use margin_policy::{ActionProposal, Decision, PolicyEngine};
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

/// Verify the `Authorization: Bearer <MM_WEBHOOK_SECRET>` header.
fn check_auth(state: &AppState, headers: &HeaderMap) -> Result<(), ApiError> {
    let token = headers
        .get("authorization")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "))
        .ok_or_else(|| ApiError::Unauthorized("missing or malformed Authorization header".into()))?;

    if token != state.webhook_secret {
        return Err(ApiError::Unauthorized("invalid token".into()));
    }
    Ok(())
}

/// `POST /propose`
///
/// Accepts a `SpendIntent`, runs `Planner::plan()` then
/// `PolicyEngine::authorize()`, and returns the `Decision` as JSON.
pub async fn handler(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(req): Json<ProposeRequest>,
) -> Result<Json<ProposeResponse>, ApiError> {
    check_auth(&state, &headers)?;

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
