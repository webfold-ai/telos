//! `POST /propose` — accept a SpendIntent, plan, authorize, return a Decision.

use crate::error::{json_response, ApiError};
use crate::state::AppState;
use servelet_core::{Request, Response, StatusCode};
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
/// `PolicyEngine::authorize_offloaded()`, and returns the `Decision` as JSON.
///
/// Auth is enforced by `require_bearer_auth` in `router()` before this runs.
pub async fn handler(state: AppState, req: Request) -> Response {
    match propose(state, req).await {
        Ok(body) => json_response(StatusCode::OK, &body),
        Err(e) => e.into_response(),
    }
}

async fn propose(state: AppState, req: Request) -> Result<ProposeResponse, ApiError> {
    let body: ProposeRequest = serde_json::from_slice(req.body())
        .map_err(|e| ApiError::BadRequest(format!("invalid request body: {e}")))?;

    // Run the planner to generate an action proposal.
    let proposal = state
        .planner
        .plan(body.intent)
        .map_err(|e| ApiError::BadRequest(format!("plan error: {e:?}")))?;

    // Authorize the proposal against the policy engine. `authorize_offloaded` is the `Send` form of telos's
    // authorization (its plain future is not `Send`, so a servelet handler cannot await it).
    let decision = state
        .policy_engine
        .clone()
        .authorize_offloaded(state.agent.clone(), proposal.clone())
        .await;

    Ok(ProposeResponse {
        decision,
        proposal: Some(proposal),
    })
}
