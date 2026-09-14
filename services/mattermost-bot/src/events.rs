//! `POST /events` — append an economic `Event` to the ledger.
//!
//! Ledger invariants enforced at the append boundary (never bypassed):
//! 1. Decimal strings only — no float crossing.
//! 2. realized / committed / forecast are distinct classes.
//! 3. Append-only; corrections are compensating entries.
//! 4. payment.settled / payment.sent must carry an on-chain Arc tx hash.
//! 5. Σ debits == Σ credits per tenant at every event boundary.
//! 6. Bootstrap and earned budgets are separate.
//! 7. Every event must reference evidence_ids.

use crate::error::ApiError;
use crate::state::AppState;
use axum::{extract::State, Json};
use margin_ledger::{AccountingClass, Currency, Dec, Event, EventType, Realization};
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use uuid::Uuid;

/// Inbound payload — mirrors `margin_ledger::Event`.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EventRequest {
    pub event_type: String,
    pub amount: String,
    pub currency: String,
    pub accounting_class: String,
    pub realization: String,
    pub source_system: String,
    pub source_reference: String,
    pub evidence_ids: Vec<String>,
    pub idempotency_key: String,
}

/// Append response mirrors the current ledger snapshot.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AppendResponse {
    pub event_id: String,
    pub events_count: usize,
    pub cash_bootstrap: String,
    pub cash_earned: String,
    pub realized_pnl: String,
    pub solvent: bool,
}

impl From<margin_ledger::Snapshot> for AppendResponse {
    fn from(s: margin_ledger::Snapshot) -> Self {
        Self {
            event_id: s.events.to_string(),
            events_count: s.events,
            cash_bootstrap: s.cash_bootstrap.to_canonical_string(),
            cash_earned: s.cash_earned.to_canonical_string(),
            realized_pnl: s.realized_pnl.to_canonical_string(),
            solvent: s.solvent,
        }
    }
}

/// `POST /events`
///
/// Validates the inbound event, enforces all ledger invariants, appends it,
/// and returns the updated snapshot.
///
/// Returns `200 OK` with an `AppendResponse` on success.
/// Returns `400` if the event fails invariant validation.
pub async fn events(
    State(state): State<Arc<AppState>>,
    Json(req): Json<EventRequest>,
) -> Result<Json<AppendResponse>, ApiError> {
    let event = {
        let event_type: EventType = req
            .event_type
            .parse()
            .map_err(|_| ApiError::BadRequest(format!("unknown event_type: {}", req.event_type)))?;

        let currency: Currency = match req.currency.as_str() {
            "USDC" => Currency::USDC,
            "EURC" => Currency::EURC,
            _ => {
                return Err(ApiError::BadRequest(format!(
                    "unknown currency: {} (expected USDC or EURC)", req.currency
                )));
            }
        };

        let accounting_class: AccountingClass = match req.accounting_class.as_str() {
            "revenue" => AccountingClass::Revenue,
            "expense" => AccountingClass::Expense,
            "asset" => AccountingClass::Asset,
            "liability" => AccountingClass::Liability,
            "capital" => AccountingClass::Capital,
            _ => {
                return Err(ApiError::BadRequest(format!(
                    "unknown accounting_class: {}", req.accounting_class
                )));
            }
        };

        let realization: Realization = match req.realization.as_str() {
            "realized" => Realization::Realized,
            "committed" => Realization::Committed,
            "forecast" => Realization::Forecast,
            _ => {
                return Err(ApiError::BadRequest(format!(
                    "unknown realization: {} (expected realized / committed / forecast)",
                    req.realization
                )));
            }
        };

        let amount = Dec::from_strict(&req.amount)
            .map_err(|_| ApiError::BadRequest(format!(
                "invalid decimal for amount: {}", req.amount
            )))?;

        let evidence_ids: Vec<Uuid> = req
            .evidence_ids
            .iter()
            .map(|s| s.parse::<uuid::Uuid>())
            .collect::<Result<Vec<_>, _>>()
            .map_err(|_| ApiError::BadRequest(format!(
                "invalid UUID in evidence_ids: {:?}", req.evidence_ids
            )))?;

        let tenant_id: Uuid = state.agent.tenant_id.parse().map_err(|_| {
            ApiError::Internal("agent tenant_id is not a valid UUID".into())
        })?;

        Event {
            event_id: Uuid::new_v4(),
            tenant_id,
            event_type,
            amount,
            currency,
            accounting_class,
            realization,
            source_system: req.source_system,
            source_reference: req.source_reference,
            evidence_ids,
            idempotency_key: req.idempotency_key,
        }
    };

    // Ledger append enforces all invariants; failure → 400 with descriptive reason.
    {
        let mut ledger = state.ledger.lock().await;
        ledger.append(event).map_err(ApiError::from)?;
    }

    let snapshot = {
        let ledger = state.ledger.lock().await;
        ledger.snapshot()
    };

    Ok(Json(AppendResponse::from(snapshot)))
}
