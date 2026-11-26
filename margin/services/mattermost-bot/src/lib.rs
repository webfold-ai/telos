//! The Mattermost bot service — an HTTP server on servelet that exposes Margin's
//! planning and ledger capabilities as REST endpoints.
//!
//! ## Endpoints
//!
//! | Method | Path | Auth | Description |
//! |--------|------|------|-------------|
//! | `GET`  | `/health` | None | Liveness probe. |
//! | `POST` | `/propose` | `MM_WEBHOOK_SECRET` | Accepts `SpendIntent`, returns `Decision`. |
//! | `POST` | `/events` | `MM_WEBHOOK_SECRET` | Appends `Event` to the ledger. |
//!
//! ## Configuration
//!
//! | Variable | Required | Default | Description |
//! |----------|----------|---------|-------------|
//! | `MM_WEBHOOK_SECRET` | **Yes** | — | Bearer token. |
//! | `LISTEN_ADDR` | No | `0.0.0.0:8080` | TCP bind address. |
//! | `REPO_ROOT` | No | derived | Path to margin repo root. |
//! | `AGENT_BOOTSTRAP_BUDGET` | No | `50.00` | Bootstrap budget (USDC string). |
//! | `AGENT_EARNED_BUDGET` | No | `0.00` | Earned budget (USDC string). |

pub mod error;
pub mod events;
pub mod health;
pub mod propose;
pub mod state;

pub use state::AppState;

use servelet_core::{Request, Response};
use servelet_router::Router;

use crate::error::ApiError;

/// Verify the `Authorization: Bearer <MM_WEBHOOK_SECRET>` header on every
/// protected route. Runs BEFORE the body is read, so callers with a bad
/// token get 401 without their payload ever being parsed.
pub fn require_bearer_auth(state: &AppState, request: &Request) -> Result<(), Response> {
    let token = request
        .headers()
        .get("authorization")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "));
    let Some(token) = token else {
        return Err(ApiError::Unauthorized("missing bearer token".into()).into_response());
    };
    if !constant_time_eq(token.as_bytes(), state.webhook_secret.as_bytes()) {
        return Err(ApiError::Unauthorized("invalid bearer token".into()).into_response());
    }
    Ok(())
}

/// Length-safe, timing-safe-ish comparison (short-circuit only on length).
fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    constant_time_eq_inner(a, b)
}

fn constant_time_eq_inner(a: &[u8], b: &[u8]) -> bool {
    let mut diff = 0u8;
    for (x, y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

/// Wire up the HTTP routes. `/health` is open; `/propose` and `/events` check the bearer token first.
pub fn router(state: AppState) -> Router {
    let propose_state = state.clone();
    let events_state = state;
    Router::new()
        .get("/health", |_req: Request| async { health::handler() })
        .post("/propose", move |req: Request| {
            let state = propose_state.clone();
            async move {
                match require_bearer_auth(&state, &req) {
                    Err(refused) => refused,
                    Ok(()) => propose::handler(state, req).await,
                }
            }
        })
        .post("/events", move |req: Request| {
            let state = events_state.clone();
            async move {
                match require_bearer_auth(&state, &req) {
                    Err(refused) => refused,
                    Ok(()) => events::handler(state, req).await,
                }
            }
        })
}

