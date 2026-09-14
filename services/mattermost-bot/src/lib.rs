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
    routing::{get, post},
    Router,
};
use tower_http::trace::TraceLayer;

/// Wire up the HTTP routes.
pub fn router(state: AppState) -> Router {
    Router::new()
        .route("/health", get(health::handler))
        .route("/propose", post(propose::handler))
        .route("/events", post(events::handler))
        .layer(TraceLayer::new_for_http())
        .with_state(state)
}
