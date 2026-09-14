//! `POST /events` — append an economic Event to the ledger.

use crate::error::ApiError;
use crate::state::AppState;
use axum::{extract::State, http::HeaderMap, Json};
use margin_ledger::{Event, LedgerError, Snapshot};
use serde::Deserialize;

/// Request body for `/events`.
#[derive(Debug, Deserialize)]
pub struct EventsRequest {
    /// The event to append.
    pub event: Event,
}

/// Response body for `/events`.
#[derive(Debug, serde::Serialize)]
pub struct EventsResponse {
    pub snapshot: Snapshot,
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

/// `POST /events`
///
/// Appends an economic `Event` to the ledger, enforcing all invariants
/// at the append boundary. Returns the resulting `Snapshot`.
pub async fn handler(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(req): Json<EventsRequest>,
) -> Result<Json<EventsResponse>, ApiError> {
    check_auth(&state, &headers)?;

    let mut ledger = state.ledger.lock().await;

    // The ledger enforces all 7 invariants at append time.
    ledger
        .append(req.event)
        .map_err(|e: LedgerError| ApiError::BadRequest(e.to_string()))?;

    let snapshot = ledger.snapshot().map_err(ApiError::Internal)?;

    Ok(Json(EventsResponse { snapshot }))
}
