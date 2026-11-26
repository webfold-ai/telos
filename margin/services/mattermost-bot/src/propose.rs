//! `POST /propose` — accept a SpendIntent, plan, authorize, return a Decision.

use crate::error::ApiError;
use crate::state::AppState;
use axum::{extract::State, Json};
use margin_planner::SpendIntent;
use telos_policy::{ActionProposal, Decision};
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

    // Authorize the proposal against the policy engine. telos's `authorize` future is not `Send` (the ZEN
    // evaluator it drives is not), so a handler cannot await it; the blocking wrapper runs it on a
    // blocking thread with its own one-shot runtime.
    let engine = state.policy_engine.clone();
    let agent = state.agent.clone();
    let for_authorize = proposal.clone();
    let decision = tokio::task::spawn_blocking(move || engine.authorize_blocking(&agent, &for_authorize))
        .await
        .map_err(|e| ApiError::Internal(format!("authorize task failed: {e}")))?;

    Ok(Json(ProposeResponse {
        decision,
        proposal: Some(proposal),
    }))
}
