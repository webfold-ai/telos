//! margin-ledger — event-sourced double-entry ledger.
//!
//! Invariants enforced at the append boundary (see tests/invariants.rs):
//! 1. Decimal strings only — `rust_decimal`, strict parsing, no float crossing.
//! 2. realized / committed / forecast are distinct classes; forecasts never
//!    post as realized or credit cash/earned accounts.
//! 3. Append-only; corrections are compensating entries.
//! 4. payment.settled / payment.sent must carry an Arc tx hash reference.
//! 5. Σ debits == Σ credits per tenant per currency at every event boundary.
//! 6. Bootstrap and earned budgets are separate; earned credits only from
//!    realized profit / validated savings.
//! 7. Every event references evidence_ids.
//! Plus: idempotent appends and the protected 10 USDC reserve.

pub mod accounts;
pub mod decimal;
pub mod event;
pub mod ledger;

pub use accounts::{account_name, CHART_OF_ACCOUNTS};
pub use decimal::{Dec, ParseDecError};
pub use event::{AccountingClass, Currency, Event, EventType, Realization};
pub use ledger::{Journal, Ledger, LedgerError, Snapshot};
