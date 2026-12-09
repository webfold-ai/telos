//! `POST /events` — append an economic Event to the ledger.

use crate::error::ApiError;
use crate::state::AppState;
use crate::error::json_response;
use servelet_core::{Request, Response, StatusCode};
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
/// Auth is enforced by `require_bearer_auth` in `router()` before this runs,
/// so a caller with a bad token never has its body parsed.
pub async fn handler(state: AppState, req: Request) -> Response {
    match append(state, req).await {
        Ok(body) => json_response(StatusCode::OK, &body),
        Err(e) => e.into_response(),
    }
}

async fn append(state: AppState, req: Request) -> Result<EventsResponse, ApiError> {
    let body: EventsRequest = serde_json::from_slice(req.body())
        .map_err(|e| ApiError::BadRequest(format!("invalid request body: {e}")))?;

    let mut ledger = state.ledger.lock().await;

    // The ledger enforces all 7 invariants at append time.
    ledger
        .append(body.event)
        .map_err(|e: LedgerError| ApiError::BadRequest(format!("{e:?}")))?;

    let snapshot = ledger.snapshot();

    Ok(EventsResponse { snapshot })
}
