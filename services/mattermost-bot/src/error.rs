//! Shared error types for the Mattermost bot service.

use axum::{
    http::StatusCode,
    response::{IntoResponse, Response},
    Json,
};
use serde_json::json;

/// API-level errors that map cleanly to HTTP responses.
#[derive(Debug)]
pub enum ApiError {
    /// 401 — webhook secret missing or wrong.
    Unauthorized(String),
    /// 400 — malformed request body or missing required fields.
    BadRequest(String),
    /// 422 — planning or policy layer refused the intent.
    Refused {
        layer: Option<String>,
        reason: String,
    },
    /// 500 — internal failure (policy repo unreadable, etc.).
    Internal(String),
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        let (status, msg) = match &self {
            ApiError::Unauthorized(m) => (StatusCode::UNAUTHORIZED, m.clone()),
            ApiError::BadRequest(m) => (StatusCode::BAD_REQUEST, m.clone()),
            ApiError::Refused { layer, reason } => {
                let body = Json(json!({
                    "allowed": false,
                    "layer": layer,
                    "reason": reason,
                }));
                return (StatusCode::UNPROCESSABLE_ENTITY, body).into_response();
            }
            ApiError::Internal(m) => (StatusCode::INTERNAL_SERVER_ERROR, m.clone()),
        };
        let body = Json(json!({ "error": msg }));
        (status, body).into_response()
    }
}

impl From<margin_planner::PlanError> for ApiError {
    fn from(e: margin_planner::PlanError) -> Self {
        let (layer, reason) = match &e {
            margin_planner::PlanError::AttributionMethodRejected { method } => {
                ("planner".into(), format!("Cedar does not allow attribution method '{method}'"))
            }
            margin_planner::PlanError::NoStopConditions => {
                ("planner".into(), "Cedar requires stop conditions for capabilities with side effects".into())
            }
            margin_planner::PlanError::NoRollbackPlan => {
                ("planner".into(), "Cedar requires a rollback plan for capabilities with side effects".into())
            }
            margin_planner::PlanError::NoBand { purpose } => {
                ("planner".into(), format!("No spend band exists for purpose '{purpose}' — ZEN would deny"))
            }
            margin_planner::PlanError::SpendBandExceeded { worst, cap, purpose } => {
                ("planner".into(), format!(
                    "Worst-case cost {worst} exceeds per-action cap {cap} for purpose '{purpose}'"
                ))
            }
            margin_planner::PlanError::ReserveBreach { would_leave } => {
                ("planner".into(), format!(
                    "Treasury would leave protected reserve at {would_leave} USDC after this action"
                ))
            }
            margin_planner::PlanError::NoPositiveLowerBound { lower_bound } => {
                ("planner".into(), format!(
                    "Lower-bound profit {lower_bound} is not strictly positive — P&L gate would deny"
                ))
            }
        };
        ApiError::Refused { layer: Some(layer), reason }
    }
}

impl From<margin_ledger::LedgerError> for ApiError {
    fn from(e: margin_ledger::LedgerError) -> Self {
        use margin_ledger::LedgerError::*;
        let reason = match e {
            ForecastPostedAsSettled => "forecast event may not be posted as settled".into(),
            MissingArcReference => "payment.settled / payment.sent requires an arc tx hash in source_reference".into(),
            NoEvidence => "no evidence_ids attached to event".into(),
            DuplicateIdempotencyKey => "idempotency_key already seen — possible replay".into(),
            ProtectedReserveBreach { would_leave } => {
                format!("posting would breach protected reserve, leaving {would_leave} USDC")
            }
            UnknownEvent(id) => format!("compensating event references unknown event_id {id}"),
        };
        ApiError::BadRequest(reason)
    }
}
