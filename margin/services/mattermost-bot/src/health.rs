//! `GET /health` — liveness probe (no auth required).

use crate::error::json_response;
use serde::Serialize;
use servelet_core::{Response, StatusCode};

#[derive(Serialize)]
pub struct HealthResponse {
    pub status: &'static str,
    pub service: &'static str,
}

/// `GET /health` — always returns 200 OK with a JSON body.
pub fn handler() -> Response {
    json_response(
        StatusCode::OK,
        &HealthResponse {
            status: "ok",
            service: "mattermost-bot",
        },
    )
}
