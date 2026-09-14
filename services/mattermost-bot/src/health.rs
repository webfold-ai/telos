//! `GET /health` — liveness probe (no auth required).

use axum::Json;
use serde::Serialize;

#[derive(Serialize)]
pub struct HealthResponse {
    pub status: &'static str,
    pub service: &'static str,
}

/// `GET /health` — always returns 200 OK with a JSON body.
pub async fn handler() -> Json<HealthResponse> {
    Json(HealthResponse {
        status: "ok",
        service: "mattermost-bot",
    })
}
