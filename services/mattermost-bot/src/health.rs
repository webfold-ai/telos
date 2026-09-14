//! Health check endpoint.

use axum::Json;
use serde::Serialize;

#[derive(Serialize)]
pub struct HealthResponse {
    pub status: &'static str,
    pub service: &'static str,
}

pub fn health() -> Json<HealthResponse> {
    Json(HealthResponse {
        status: "ok",
        service: "mattermost-bot",
    })
}
