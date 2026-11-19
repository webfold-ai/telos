//! W20 diagnostics v0 — the pure core behind `intent stats`.
//!
//! Everything in this module is a pure function of bytes already in hand: the
//! raw session event JSONL is the single boundary (`docs/DIAGNOSTICS.md` §0),
//! and every aggregate here is recomputable from it. Money is `i64`
//! micro-USD — there is no `f64` on any cost path (§2.5 "Cost engine").
//!
//! The modules:
//! - [`raw`]: the read-side view of the schema v1.1 event rows (tolerant to
//!   kinds this wave does not understand).
//! - [`rates`]: versioned rate tables and the integer cost engine.
//! - [`request_cost`]: the conservative allocation figure for one unsent
//!   request and the counterfactual cache-savings forecast beside it.
//! - [`prefix`]: block identity, `prefix_hash`, shared-prefix length and the
//!   per-block composition with provenance.
//! - [`shape`]: the [`shape::PrefixShape`] seam W05 fills with its concrete
//!   type, and the derived break-cause classifier.
//! - [`breaks`]: priced (counterfactual) cache breaks.
//! - [`capability`]: the one per-vendor cache capability table and the
//!   internal `lineage_key` (never the vendor's `prompt_cache_key`).
//! - [`sqlite`]: the typed `stats.db` and its deterministic rebuild.
//!
//! **PrefixShape merge point.** W05 owns the concrete
//! `telos-core/src/cache/PrefixShape` (`docs/waves/w05-prefix-compaction.md`
//! T5) and runs concurrently with this wave. Until it lands, the classifier
//! consumes the documented shape through the local [`shape::PrefixShape`]
//! trait; adding `impl PrefixShape for telos_core::cache::PrefixShape` is the
//! only adapter needed. Nothing in this module creates files under
//! `telos-core/src/cache/`.

pub mod bench_calibration;
pub mod breaks;
pub mod capability;
pub mod prefix;
pub mod rates;
pub mod raw;
pub mod request_cost;
pub mod shape;
pub mod sqlite;

use std::fmt;

/// A typed refusal. Nothing here approximates: an unknown rate version or an
/// absent provider number is surfaced, never coerced to zero
/// (`docs/DIAGNOSTICS.md` §2.5 "unknown ≠ zero").
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StatsError {
    /// A raw JSONL line was unreadable or missing a required common field.
    Raw(String),
    /// The response named a rate version the registry does not know.
    UnknownRateVersion(String),
    /// The response carried no `rate_version`; cost MUST refuse, not guess.
    MissingRateVersion { session: String, turn: u64 },
    /// The registry has no table for this provider/model/version.
    UnknownModel {
        provider: String,
        model: String,
        version: String,
    },
    /// A rate table carried a price below zero, so the table is refused by name
    /// rather than priced: the cost comes out smaller than the turn it covers
    /// and the deficit is invisible in a total. `path` names the table (a file
    /// path when the loader found it, the registry key when a caller built it)
    /// and `field` the offending price.
    RateTable { path: String, field: String },
    /// Integer cost arithmetic overflowed `i64` micro-USD.
    CostOverflow,
    /// A token count or a declared cap was negative, so the composition has no
    /// meaning. Refused rather than priced: a negative figure rounds to a charge
    /// smaller than the turn it covers.
    TokenCount(String),
    /// A block sum and the request total disagree while no value is missing.
    CompositionSum {
        session: String,
        turn: u64,
        sum: i64,
        request_total: i64,
    },
    /// A decimal string could not be encoded as micro-USD exactly.
    MoneyEncoding(String),
    /// The SQLite store refused (open/write/rebuild).
    Store(String),
}

impl fmt::Display for StatsError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            StatsError::Raw(m) => write!(f, "raw event: {m}"),
            StatsError::UnknownRateVersion(v) => write!(f, "unknown rate_version {v:?}"),
            StatsError::MissingRateVersion { session, turn } => write!(
                f,
                "response {session}/turn {turn} has no rate_version; cost MUST refuse"
            ),
            StatsError::UnknownModel {
                provider,
                model,
                version,
            } => write!(
                f,
                "no rate table for {provider}/{model} version {version:?}"
            ),
            StatsError::RateTable { path, field } => {
                write!(f, "{path}: rate table: negative price for {field}")
            }
            StatsError::CostOverflow => write!(f, "cost arithmetic overflowed i64 micro-USD"),
            StatsError::TokenCount(m) => write!(f, "token count: {m}"),
            StatsError::CompositionSum {
                session,
                turn,
                sum,
                request_total,
            } => write!(
                f,
                "composition sum {sum} != request total {request_total} for {session}/turn {turn}"
            ),
            StatsError::MoneyEncoding(m) => write!(f, "money encoding: {m}"),
            StatsError::Store(m) => write!(f, "stats store: {m}"),
        }
    }
}

impl std::error::Error for StatsError {}

impl From<rusqlite::Error> for StatsError {
    fn from(e: rusqlite::Error) -> Self {
        StatsError::Store(e.to_string())
    }
}
