//! Mattermost bot service — axum webhook/bot scaffold.
//!
//! Exposes:
//! - `POST /propose`  — accepts a `SpendIntent`, runs `Planner + PolicyEngine`, returns a `Decision`
//! - `POST /events`   — appends an `Event` to the ledger (with evidence invariant enforcement)
//! - `GET  /health`   — basic liveness probe
//!
//! Configuration via environment variables:
//! - `MM_WEBHOOK_SECRET`  — shared secret for inbound webhook authentication
//! - `LISTEN_ADDR`        — socket address to bind (default `0.0.0.0:8080`)
//! - `REPO_ROOT`          — path to the margin repo root (default: auto-detected via CARGO_MANIFEST_DIR)
//!
//! The planner and policy engine are initialised once at startup from the
//! repo-root sources (Cedar `.cedar` file + ZEN `commercial-rules.json`).

pub mod error;
pub mod health;
pub mod propose;
pub mod events;
pub mod state;

pub use error::ApiError;
