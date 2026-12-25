//! `peregrine-tui` — a read-only terminal view over telos' decision stream.
//!
//! **What it is.** `telos-gate` decides every tool call and writes a
//! `telos_receipt::DecisionReceipt` to a durable append-only log *before* it
//! answers (`telos-gate-core/src/service.rs` -> `receipt_log.rs`:
//! `FileReceiptLog`). This crate reads that log and renders it: one row per
//! decision, with the verdict, the tool, the caller, the layer that decided and
//! the engine's reason.
//!
//! **What it is not.** It owns no policy, evaluates no rules, holds no second
//! copy of the stream, and never writes. Every field on screen is a field the
//! gate recorded — the receipt shape is `telos_receipt::DecisionReceipt`, taken
//! from telos by git dependency rather than re-declared here, so a receipt the
//! gate writes is a receipt this crate can read. If the log holds a document
//! this crate cannot read, it is shown as unreadable with the parse error: a
//! decision that cannot be displayed is not a decision that did not happen.
//!
//! The dependency arrow is one-way (`peregrine-agent -> telos`); nothing in
//! telos depends on this crate.
//!
//! Modules: [`receipt`] projects one log line, [`feed`] follows the file,
//! [`model`] holds the view state, [`ui`] renders it.

pub mod feed;
pub mod model;
pub mod receipt;
pub mod ui;

pub use feed::{DEFAULT_LIMIT, Feed};
pub use model::{Counts, Filter, Screen};
pub use receipt::{Body, Decision, Entry, Row};
