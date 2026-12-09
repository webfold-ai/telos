//! Typed error types returned by each endpoint handler, and the JSON response helper.

use serde::Serialize;
use serde_json::json;
use servelet_core::{Response, StatusCode};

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

/// A JSON body with its status. A value that cannot be serialised is a 500, never an empty 200.
pub fn json_response<T: Serialize>(status: StatusCode, value: &T) -> Response {
    match serde_json::to_vec(value) {
        Ok(body) => Response::new(status, body).with_header("content-type", "application/json"),
        Err(e) => Response::new(
            StatusCode::INTERNAL_SERVER_ERROR,
            format!(r#"{{"error":"response could not be serialised: {e}"}}"#),
        )
        .with_header("content-type", "application/json"),
    }
}

impl ApiError {
    /// The status this error answers with.
    pub fn status(&self) -> StatusCode {
        match self {
            Self::Unauthorized(_) => StatusCode::UNAUTHORIZED,
            Self::BadRequest(_) => StatusCode::BAD_REQUEST,
            Self::NotFound(_) => StatusCode::NOT_FOUND,
            // 422 Unprocessable Entity; servelet names no constant for it.
            Self::PolicyRejected(_) => StatusCode::from_u16(422).expect("422 is a valid status"),
            Self::Internal(_) => StatusCode::INTERNAL_SERVER_ERROR,
        }
    }

    /// `{"error": "<message>"}` with this error's status.
    pub fn into_response(self) -> Response {
        let status = self.status();
        let msg = match self {
            Self::Unauthorized(m)
            | Self::BadRequest(m)
            | Self::NotFound(m)
            | Self::PolicyRejected(m)
            | Self::Internal(m) => m,
        };
        json_response(status, &json!({ "error": msg }))
    }
}
