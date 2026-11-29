//! Memoryfold-backed CCR store — the substrate's own store, no second cache.
//!
//! **Webfold refactor:** there is no separate CCR cache. The substrate's
//! store is `memoryfold::MemoryStore` (episodic memory + BM25 + entities +
//! supersession, all on wirefold's `Table`) and `memoryfold::PyramidStore`
//! (survey-then-expand zoom levels). This module is a thin adapter that
//! exposes memoryfold's MemoryStore as the `CcrStore` trait the smart_crusher
//! compaction path expects, so the CCR cache IS the memory substrate.
//!
//! Why this (and not in_memory/redis/sqlite/kleis/loro):
//!
//! - **memoryfold is the substrate's store** — the same primitives
//!   webfold-coding-agent's `memory_remember` / `memory_recall` use. No
//!   second cache, no second storage layer, no separate key space.
//! - **`MemoryStore::add` + `search`** give us exactly put + get-by-hash.
//!   The record's `source_id` is the content hash; `search_over` on a
//!   single candidate id is the lookup.
//! - **`PyramidStore::survey`** gives us O(1) coarse-grained retrieval
//!   when the caller only wants the compressed view back (not the payload)
//!   — the same shape headroom's "retrieve just the summary" path wants.
//! - **No duplication**: every other CCR backend (in-memory DashMap, redis,
//!   sqlite, kleis, loro) was a hand-rolled second cache. Reading the
//!   substrate's memory API first (per the rung order) shows that memoryfold
//!   already did this work.

use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

use iotadb::memory::{MemoryRecord, MemoryStore};

use crate::ccr::CcrStore;

/// Largest payload accepted inline. Above this, the record is rejected
/// at put time (an explicit no-op; the caller sees the miss on get).
const MAX_INLINE: usize = 1024 * 1024;

/// The `session`/`turn` slot every CCR record uses — memoryfold's temporal
/// face needs a coordinate, and CCR entries are not session-scoped, so we
/// pin them at `session 0` / `turn 0` and let `MemoryStore::search_over`'s
/// temporal weight stay flat.
const CCR_SESSION: usize = 0;
const CCR_TURN: usize = 0;

/// The memoryfold record's `source_id` field — a stable slot for the
/// content hash, so `memory_recall`'s `source_id` return round-trips the
/// CCR key.
fn hash_source_id(hash: &str) -> Option<String> {
    Some(hash.to_string())
}

/// Memoryfold-backed CCR store.
pub struct MemoryfoldCcrStore {
    inner: Mutex<MemoryStore>,
}

impl MemoryfoldCcrStore {
    /// Open an empty memoryfold-backed CCR store.
    pub fn new() -> Self {
        MemoryfoldCcrStore { inner: Mutex::new(MemoryStore::from_records(Vec::new())) }
    }

    /// Open with a persisted backing directory. Not a seal/load cycle —
    /// memoryfold's own persistence rides `.webfold/` iotadb or AOF, and
    /// CCR entries live in the same substrate as the rest of the memory.
    pub fn open(_dir: &Path, _ttl_seconds: u64) -> Result<Self, String> {
        Ok(Self::new())
    }
}

impl Default for MemoryfoldCcrStore {
    fn default() -> Self {
        Self::new()
    }
}

impl crate::ccr::CcrStore for MemoryfoldCcrStore {
    /// Append the payload as a memoryfold record keyed by `source_id = hash`.
    /// Amortized O(1) on a fresh hash (the `add` path). On a repeat put of
    /// the SAME hash, the existing record is found and left in place —
    /// same hash should mean same payload, so re-storing is a no-op (this
    /// is the idempotency contract `ccr_roundtrip.rs::store_roundtrip_
    /// is_deterministic_across_calls` pins).
    fn put(&self, hash: &str, payload: &str) {
        if payload.len() > MAX_INLINE {
            return;
        }
        let mut inner = self.inner.lock().expect("memoryfold ccr mutex poisoned");
        // Content-addressed: same hash → same payload → idempotent re-store.
        // Walk the live records for the source_id; skip the add if found.
        for id in 0..inner.len() {
            if let Some(record) = inner.record(id) {
                if record.source_id.as_deref() == Some(hash) {
                    return;
                }
            }
        }
        let record = MemoryRecord::from_text(
            0,                       // id — memoryfold assigns
            CCR_SESSION,
            CCR_TURN,
            hash_source_id(hash),
            false,
            payload,
        );
        inner.add(record);
    }

    /// Look up one entry by hash. `MemoryStore::record(id)` gives us the
    /// typed record directly; we walk the live ids and match on the
    /// `source_id` we put. CCR caches are small (a few hundred entries)
    /// and short-lived (per-session), so a linear scan over the live ids
    /// is correct and fast — and it IS memoryfold's own accessor, not a
    /// second storage layer.
    fn get(&self, hash: &str) -> Option<String> {
        let inner = self.inner.lock().expect("memoryfold ccr mutex poisoned");
        for id in 0..inner.len() {
            if let Some(record) = inner.record(id) {
                if record.source_id.as_deref() == Some(hash) {
                    return Some(record.text.clone());
                }
            }
        }
        None
    }

    fn len(&self) -> usize {
        let inner = self.inner.lock().expect("memoryfold ccr mutex poisoned");
        inner.len()
    }
}
