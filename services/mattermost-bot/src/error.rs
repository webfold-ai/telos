//! Typed error types returned by each endpoint handler.

use axum::{http::StatusCode, response::IntoResponse, Json};
use serde_json::json;

/// API error shapes returned as JSON.
#[derive(Debug)]
pub enum ApiError {
    /// 401 — missing or invalid MM_WEBHOOK_SECRET.
    Unauthorized(String),
    /// 400 — malformed request body or failed invariant check.
    BadRequest(String),
    /// 404 — resource not found.
    NotFound(String),
    /// 422 — the spend intent was rejected by the policy engine.
    PolicyRejected(String),
    /// 500 — internal error (ledger corruption, planner panic, etc.).
    Internal(String),
}

impl IntoResponse for ApiError {
    fn into_response(self) -> axum::response::Response {
        let (status, msg) = match &self {
            Self::Unauthorized(m) => (StatusCode::UNAUTHORIZED, m.clone()),
            Self::BadRequest(m) => (StatusCode::BAD_REQUEST, m.clone()),
            Self::NotFound(m) => (StatusCode::NOT_FOUND, m.clone()),
            Self::PolicyRejected(m) => (StatusCode::UNPROCESSABLE_ENTITY, m.clone()),
            Self::Internal(m) => (StatusCode::INTERNAL_SERVER_ERROR, m.clone()),
        };
        (status, Json(json!({ "error": msg }))).into_response()
    }
}

impl<T: std::fmt::Display> From<T> for ApiError {
    fn from(e: T) -> Self {
        Self::Internal(e.to_string())
    }
}
