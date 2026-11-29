//! Pluggable CCR backends — **memoryfold** (the substrate's own store) and
//! sqlite (backwards-compat for existing operators who already have a
//! database).
//!
//! No in-memory DashMap, no kleis, no loro, no sangdb — memoryfold IS the
//! substrate store. The CCR cache IS the memory substrate.
//!
//! Selection is driven by [`CcrBackendConfig`]. The [`from_config`]
//! factory surfaces every backend-init failure to the caller — there
//! is no silent fallback to the in-memory backend
//! (`feedback_no_silent_fallbacks.md`).

pub mod memoryfold;
// Our fork: SQLite is opt-in, not "always compiled" — upstream's own default
// links a real SQLite (via `rusqlite`), which conflicts with a consumer that
// already links its own (e.g. via `sqlx-sqlite`). Cargo's `links` key allows
// only one crate per native library in a dependency graph; two different
// SQLite bindings can't coexist.
#[cfg(feature = "sqlite")]
pub mod sqlite;

use std::path::PathBuf;

use thiserror::Error;

use crate::ccr::CcrStore;

// The store itself is headroom's own CCR backend over the substrate's memory face; the
// substrate used to ship it as `memoryfold::MemoryfoldCcrStore` and no longer does.
pub use self::memoryfold::MemoryfoldCcrStore;
#[cfg(feature = "sqlite")]
pub use sqlite::SqliteCcrStore;
