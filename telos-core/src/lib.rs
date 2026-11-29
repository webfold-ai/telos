//! telos-core — the one core.
//!
//! Two cores used to answer "what happened" and each kept half the answer:
//! intent's core kept the **trial/attempt model** (the [`eval::Trial`], its
//! terminal mix, the fleet events, the event-sourced store's fold) and telos's
//! `telos-receipt` kept the **receipt/signature/proof half** (the canonical
//! `DecisionReceipt`, its content address, the `ReceiptStore` seam). They are
//! now ONE core: this crate holds both halves, and the overlap is resolved at
//! [`receipt`] — a fleet receipt row carries the receipt body's content
//! address (the artifact integrity column) next to the path it came from.
//!
//! Moved verbatim from peregrine-agent's `crates/intent/crates/intent-core`
//! (the RRSI method as pure Rust; the conformance corpus was the Python
//! reference `rrsi/*.py`). Nothing in this crate runs a benchmark, touches
//! git, or speaks to a model: those are host concerns in the CLI /
//! `telos-agent`.

pub mod attribution;
pub mod cache;
pub mod calibration;
pub mod clock;
pub mod components;
pub mod config;
pub mod cores;
pub mod derived_log;
pub mod dotenv;
pub mod eval;
pub mod history;
pub mod lease;
pub mod memory;
pub mod notes;
pub mod payloads;
pub mod receipt;
pub mod round;
pub mod schedule;
pub mod selection;
pub mod settings;
pub mod stats;
pub mod store;
pub mod timeview;
pub mod turn;

pub use config::RrsiConfig;
pub use settings::{merge_effective, ConfigEdit, ConfigError, Effective, Settings};

// The receipt/signature/proof half, re-exported from this ONE core so the
// workspace has a single name for the receipt type and the signature scanner.
// `telos-receipt` and `telos-signature` stay the owners of their own
// concerns (the receipt shape + its store seam; the scanner); the core is
// where both halves meet.
pub use telos_receipt::{
    canonical_hash_of, content_address, persist_receipt, serialize_canonical, CedarDecisionView,
    DecisionReceipt, Drawer, Forecast, ReceiptStore, StoreError, ToolInvoked,
};
pub use telos_signature::{classify_sensitivity, label_max, scan, SignatureFindings};
