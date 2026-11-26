//! `POST /events` — append an economic Event to the ledger.

use crate::error::ApiError;
use crate::state::AppState;
use axum::{extract::State, Json};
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

/// `POST /events`
///
/// Appends an economic `Event` to the ledger, enforcing all invariants
/// at the append boundary. Returns the resulting `Snapshot`.
///
/// Auth is enforced by the `require_bearer_auth` middleware in `router()`
/// before the body is extracted.
pub async fn handler(
    State(state): State<AppState>,
    Json(req): Json<EventsRequest>,
) -> Result<Json<EventsResponse>, ApiError> {
    let mut ledger = state.ledger.lock().await;

    // The ledger enforces all 7 invariants at append time.
    ledger
        .append(req.event)
        .map_err(|e: LedgerError| ApiError::BadRequest(format!("{e:?}")))?;

    let snapshot = ledger.snapshot();

    Ok(Json(EventsResponse { snapshot }))
}
