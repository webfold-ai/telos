//! The Mattermost bot service — an axum HTTP server that exposes Margin's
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

use axum::{
    extract::State,
    http::{HeaderMap, StatusCode},
    middleware::{self, Next},
    response::Response,
    routing::{get, post},
    Router,
};
use tower_http::trace::TraceLayer;

/// Verify the `Authorization: Bearer <MM_WEBHOOK_SECRET>` header on every
/// protected route. Runs as middleware BEFORE body extraction, so callers
/// with a bad token get 401 without their payload ever being parsed.
pub async fn require_bearer_auth(
    State(state): State<AppState>,
    headers: HeaderMap,
    request: axum::extract::Request,
    next: Next,
) -> Result<Response, StatusCode> {
    let token = headers
        .get("authorization")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "))
        .ok_or(StatusCode::UNAUTHORIZED)?;

    if !constant_time_eq(token.as_bytes(), state.webhook_secret.as_bytes()) {
        return Err(StatusCode::UNAUTHORIZED);
    }

    Ok(next.run(request).await)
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

/// Wire up the HTTP routes.
pub fn router(state: AppState) -> Router {
    let protected = Router::new()
        .route("/propose", post(propose::handler))
        .route("/events", post(events::handler))
        .layer(middleware::from_fn_with_state(
            state.clone(),
            require_bearer_auth,
        ));

    Router::new()
        .route("/health", get(health::handler))
        .merge(protected)
        .layer(TraceLayer::new_for_http())
        .with_state(state)
}
