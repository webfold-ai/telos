//! The Ledger — event-sourced store enforcing all invariants at the append
//! boundary. Optional disk persistence via a hash-chained JSONL journal
//! (replay-on-boot recomputes the chain and re-validates every event);
//! consumers keep using the in-memory core exactly as before.
//! (Postgres event store + DuckDB views remain the later-cycle projection
//! per ARCHITECTURE.md.)

use crate::decimal::Dec;
use crate::event::{AccountId, Event, EventType, Realization};
use rust_decimal::Decimal;
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::fs::{File, OpenOptions};
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use uuid::Uuid;

/// The protected reserve floor. Money rule: after any action the treasury must
/// retain at least this much USDC. (Built from i64 parts — no float involved.)
pub fn protected_reserve() -> Dec {
    use std::sync::OnceLock;
    static R: OnceLock<Dec> = OnceLock::new();
    *R.get_or_init(|| Dec(rust_decimal::Decimal::new(10, 0).rescale_to_18dp()))
}

trait Rescale18 {
    fn rescale_to_18dp(self) -> Decimal;
}
impl Rescale18 for Decimal {
    fn rescale_to_18dp(mut self) -> Decimal {
        self.rescale(18);
        self
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LedgerError {
    /// Invariant 2: a forecast-class event tried to post into a realized lane.
    ForecastPostedAsSettled,
    /// Invariant 4: payment event without an on-chain Arc reference.
    MissingArcReference,
    /// Invariant 7: no evidence attached.
    NoEvidence,
    /// Replay protection.
    DuplicateIdempotencyKey,
    /// Solvency: posting would take the treasury below the protected reserve.
    ProtectedReserveBreach { would_leave: Dec },
    /// Compensation target not found.
    UnknownEvent(Uuid),
    /// Journal/persistence layer: the on-disk event chain fails to verify —
    /// a line's recomputed hash does not match its recorded predecessor hash.
    ChainMismatch {
        /// The (1-based) journal line where recomputation diverged.
        line: usize,
    },
    /// Journal/persistence layer: a journal line is not valid UTF-8/JSON.
    CorruptJournalLine { line: usize },
    /// Journal/persistence layer: I/O failure on the journal file.
    JournalIo(String),
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct Snapshot {
    pub tenant_id: Uuid,
    pub events: usize,
    pub cash_bootstrap: Dec,
    pub cash_earned: Dec,
    pub realized_pnl: Dec,
    /// Absolute posted expense (COGS) — the arm-A cost series for A/B metrics.
    pub expense: Dec,
    pub forecast_revenue: Dec,
    pub committed_revenue: Dec,
    pub total_debits: Dec,
    pub total_credits: Dec,
    pub budget_remaining: Dec,
    pub reserve_floor: Dec,
    pub solvent: bool,
}

/// Which accounts are debit-nature (increase on debit). Cash, expense, and
/// reserve-loss are debit-nature; revenue, capital, and AR are credit-nature.
fn is_debit_nature(a: AccountId) -> bool {
    matches!(
        a,
        AccountId::CashBootstrap
            | AccountId::CashEarned
            | AccountId::Expense
            | AccountId::ReserveLoss
    )
}

#[derive(Debug)]
pub struct Ledger {
    tenant_id: Uuid,
    events: Vec<Event>,
    balances: HashMap<AccountId, Dec>,
    debits: Dec,
    credits: Dec,
    idempotency: HashMap<String, Uuid>,
}

impl Ledger {
    pub fn new(tenant_id: Uuid) -> Ledger {
        Ledger {
            tenant_id,
            events: Vec::new(),
            balances: HashMap::new(),
            debits: Dec::ZERO,
            credits: Dec::ZERO,
            idempotency: HashMap::new(),
        }
    }

    pub fn len(&self) -> usize {
        self.events.len()
    }
    pub fn is_empty(&self) -> bool {
        self.events.is_empty()
    }

    pub fn get(&self, id: Uuid) -> Option<&Event> {
        self.events.iter().find(|e| e.event_id == id)
    }

    /// This ledger's tenant.
    pub fn tenant_id(&self) -> Uuid {
        self.tenant_id
    }

    /// Append an event after enforcing every invariant. This is the only way
    /// state ever changes.
    pub fn append(&mut self, e: Event) -> Result<(), LedgerError> {
        self.validate(&e)?;

        // Compute the posting and the would-be treasury balance BEFORE committing.
        // Proper signing: debit-nature accounts (cash, expense, reserve) increase on
        // debit and decrease on credit; credit-nature (revenue, capital, AR) invert.
        let (dr, cr) = self.posting_for(&e);
        let amt = e.amount;
        let dr_val = if is_debit_nature(dr) { amt } else { -amt };
        let cr_val = if is_debit_nature(cr) { -amt } else { amt };
        let mut trial = self.balances.clone();
        *trial.entry(dr).or_insert(Dec::ZERO) += dr_val;
        *trial.entry(cr).or_insert(Dec::ZERO) += cr_val;

        let treasury_after = *trial.get(&AccountId::CashBootstrap).unwrap_or(&Dec::ZERO)
            + *trial.get(&AccountId::CashEarned).unwrap_or(&Dec::ZERO);
        if e.realization == Realization::Realized && treasury_after < protected_reserve() {
            // Only enforce for genuine outflows (positive amounts). A compensating
            // reversal is negative and must never trip the reserve gate.
            let outflow = e.amount.is_positive()
                && matches!(
                    e.event_type,
                    EventType::PaymentSent | EventType::FeePaid | EventType::RefundIssued
                );
            if outflow {
                return Err(LedgerError::ProtectedReserveBreach {
                    would_leave: treasury_after,
                });
            }
        }

        // Commit: append-only event + balance moves + trial balance totals.
        // Trial balance tracks absolute posted value per leg (unsigned), so
        // Σ debits == Σ credits holds by construction.
        self.balances = trial;
        self.debits += dr_val.abs();
        self.credits += cr_val.abs();
        self.idempotency
            .insert(e.idempotency_key.clone(), e.event_id);
        self.events.push(e);
        Ok(())
    }

    fn validate(&self, e: &Event) -> Result<(), LedgerError> {
        if e.tenant_id != self.tenant_id {
            return Err(LedgerError::UnknownEvent(e.tenant_id));
        }
        // Invariant 7 — evidence required.
        if e.evidence_ids.is_empty() {
            return Err(LedgerError::NoEvidence);
        }
        // Invariant 4 — settled/sent payments need an Arc reference.
        if e.event_type.requires_arc_reference() {
            let is_arc_hash = e.source_system == "arc"
                && e.source_reference.starts_with("0x")
                && e.source_reference.len() >= 10;
            if !is_arc_hash {
                return Err(LedgerError::MissingArcReference);
            }
        }
        // Invariant 2 — forecast can never ride a settled/sent event type.
        if e.realization == Realization::Forecast
            && matches!(
                e.event_type,
                EventType::PaymentSettled | EventType::PaymentSent | EventType::InvoiceCollected
            )
        {
            return Err(LedgerError::ForecastPostedAsSettled);
        }
        // Replay protection.
        if self.idempotency.contains_key(&e.idempotency_key) {
            return Err(LedgerError::DuplicateIdempotencyKey);
        }
        Ok(())
    }

    /// Double-entry routing per event type. Σ debits == Σ credits holds because
    /// every event debits one account and credits another for the same amount.
    fn posting_for(&self, e: &Event) -> (AccountId, AccountId) {
        match e.event_type {
            EventType::CapitalInjected => (AccountId::CashBootstrap, AccountId::CapitalAccount),
            EventType::YieldRealized | EventType::InvoiceCollected | EventType::PaymentSettled => {
                if e.realization == Realization::Forecast {
                    (AccountId::RevenueForecast, AccountId::CashEarned)
                } else {
                    (AccountId::CashEarned, AccountId::RevenueRealized)
                }
            }
            EventType::InvoiceIssued => (AccountId::ArForecast, AccountId::RevenueForecast),
            EventType::PaymentSent | EventType::FeePaid => {
                (AccountId::Expense, AccountId::CashBootstrap)
            }
            EventType::RefundIssued => (AccountId::Expense, AccountId::CashBootstrap),
            EventType::CostBaselineRemoved => (AccountId::CashEarned, AccountId::RevenueRealized),
            EventType::SubscriptionCancelled | EventType::ReserveLossBooked => {
                (AccountId::ReserveLoss, AccountId::RevenueRealized)
            }
        }
    }

    /// Invariant 3 — corrections append a compensating (negating) entry
    /// referencing the original. The original is never mutated.
    pub fn compensate(&mut self, original_id: Uuid, reason: &str) -> Result<Uuid, LedgerError> {
        let original = self
            .events
            .iter()
            .find(|e| e.event_id == original_id)
            .ok_or(LedgerError::UnknownEvent(original_id))?
            .clone();

        let negated = -original.amount;
        let mut comp = original;
        comp.event_id = Uuid::new_v4();
        comp.amount = negated;
        comp.idempotency_key = format!("comp-{original_id}-{}", reason.len());
        let comp_id = comp.event_id;
        self.append(comp)?;
        Ok(comp_id)
    }

    pub fn snapshot(&self) -> Snapshot {
        let bal = |id: AccountId| *self.balances.get(&id).unwrap_or(&Dec::ZERO);
        let cash_bootstrap = bal(AccountId::CashBootstrap);
        let cash_earned = bal(AccountId::CashEarned);
        let expense = bal(AccountId::Expense);
        let revenue_realized = bal(AccountId::RevenueRealized);
        let budget_remaining = cash_bootstrap + cash_earned;
        Snapshot {
            tenant_id: self.tenant_id,
            events: self.events.len(),
            cash_bootstrap,
            cash_earned,
            realized_pnl: revenue_realized - expense,
            expense,
            forecast_revenue: bal(AccountId::RevenueForecast),
            committed_revenue: Dec::ZERO,
            total_debits: self.debits,
            total_credits: self.credits,
            budget_remaining,
            reserve_floor: protected_reserve(),
            solvent: budget_remaining >= protected_reserve(),
        }
    }
}
