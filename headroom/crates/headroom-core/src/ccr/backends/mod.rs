//! Pluggable CCR backends — **memoryfold** (the substrate's own store) and
//! the optional Redis backend. There is no SQLite backend: it linked a bundled
//! `libsqlite3-sys` (RUSTSEC-2026-0459) and was off by default and unused.
//!
//! No in-memory DashMap, no kleis, no loro, no sangdb — memoryfold IS the
//! substrate store. The CCR cache IS the memory substrate.
//!
//! Selection is driven by [`CcrBackendConfig`]. The [`from_config`]
//! factory surfaces every backend-init failure to the caller — there
//! is no silent fallback to the in-memory backend
//! (`feedback_no_silent_fallbacks.md`).

pub mod memoryfold;

use std::path::PathBuf;

use thiserror::Error;

use crate::ccr::CcrStore;

// The store itself is headroom's own CCR backend over the substrate's memory face; the
// substrate used to ship it as `memoryfold::MemoryfoldCcrStore` and no longer does.
pub use self::memoryfold::MemoryfoldCcrStore;
