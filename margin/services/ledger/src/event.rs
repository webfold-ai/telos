//! EconomicEvent — mirrors telos-receipt/schemas/economic-event.schema.json.

use crate::decimal::Dec;
use uuid::Uuid;

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EventType {
    PaymentSettled,
    PaymentSent,
    InvoiceIssued,
    InvoiceCollected,
    SubscriptionCancelled,
    CostBaselineRemoved,
    YieldRealized,
    CapitalInjected,
    FeePaid,
    RefundIssued,
    ReserveLossBooked,
}

impl std::str::FromStr for EventType {
    type Err = ();
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Ok(match s {
            "payment.settled" => EventType::PaymentSettled,
            "payment.sent" => EventType::PaymentSent,
            "invoice.issued" => EventType::InvoiceIssued,
            "invoice.collected" => EventType::InvoiceCollected,
            "subscription.cancelled" => EventType::SubscriptionCancelled,
            "cost.baseline_removed" => EventType::CostBaselineRemoved,
            "yield.realized" => EventType::YieldRealized,
            "capital.injected" => EventType::CapitalInjected,
            "fee.paid" => EventType::FeePaid,
            "refund.issued" => EventType::RefundIssued,
            "reserve.loss_booked" => EventType::ReserveLossBooked,
            _ => return Err(()),
        })
    }
}

impl EventType {
    pub fn as_str(&self) -> &'static str {
        match self {
            EventType::PaymentSettled => "payment.settled",
            EventType::PaymentSent => "payment.sent",
            EventType::InvoiceIssued => "invoice.issued",
            EventType::InvoiceCollected => "invoice.collected",
            EventType::SubscriptionCancelled => "subscription.cancelled",
            EventType::CostBaselineRemoved => "cost.baseline_removed",
            EventType::YieldRealized => "yield.realized",
            EventType::CapitalInjected => "capital.injected",
            EventType::FeePaid => "fee.paid",
            EventType::RefundIssued => "refund.issued",
            EventType::ReserveLossBooked => "reserve.loss_booked",
        }
    }

    /// Event types that move realized cash out and therefore must reference an
    /// on-chain Arc transaction (invariant 4).
    pub fn requires_arc_reference(&self) -> bool {
        matches!(self, EventType::PaymentSettled | EventType::PaymentSent)
    }

    /// Credits earned budget when realized (invariant 6).
    pub fn credits_earned_budget(&self) -> bool {
        matches!(
            self,
            EventType::YieldRealized | EventType::CostBaselineRemoved
        )
    }
}

#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Hash, Ord, PartialOrd, serde::Serialize, serde::Deserialize,
)]
#[serde(rename_all = "snake_case")]
pub enum Currency {
    USDC,
    EURC,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AccountingClass {
    Revenue,
    Expense,
    Asset,
    Liability,
    Capital,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Realization {
    Realized,
    Committed,
    Forecast,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct Event {
    pub event_id: Uuid,
    pub tenant_id: Uuid,
    pub event_type: EventType,
    pub amount: Dec,
    pub currency: Currency,
    pub accounting_class: AccountingClass,
    pub realization: Realization,
    pub source_system: String,
    pub source_reference: String,
    pub evidence_ids: Vec<Uuid>,
    pub idempotency_key: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AccountId {
    CashBootstrap,
    CashEarned,
    RevenueRealized,
    RevenueForecast,
    ArForecast,
    Expense,
    CapitalAccount,
    ReserveLoss,
}

impl AccountId {
    pub fn name(&self) -> &'static str {
        match self {
            AccountId::CashBootstrap => "cash.bootstrap",
            AccountId::CashEarned => "cash.earned",
            AccountId::RevenueRealized => "revenue.realized",
            AccountId::RevenueForecast => "revenue.forecast",
            AccountId::ArForecast => "ar.forecast",
            AccountId::Expense => "expense.operating",
            AccountId::CapitalAccount => "capital.owner",
            AccountId::ReserveLoss => "reserve.loss",
        }
    }
}
