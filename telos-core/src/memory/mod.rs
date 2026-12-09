//! W10 — the memory and skills store with provenance
//! (`docs/waves/w10-memory.md`, `design/knowledge-design.md` §3, §6–§7.1).
//!
//! Memory and skills are append-only, provenance-stamped records the agent is
//! the first-class consumer **and curator** of. The `.jsonl` files are
//! authoritative; [`MemoryIndex`] is a rebuildable derived index (iotadb-log, no SQLite). `class`
//! and `origin` are derived from the [`WritePath`], never writer-supplied; there
//! are no hard deletes (a "delete" is a tombstone record); and a promotion is
//! refused without an operator decision and a receipt.
//!
//! Hygiene ([`MemoryHygiene`]) measures the stale ratio against the
//! pre-registered [`STALE_RATIO_BOUND_PERMILLE`]; curation at compaction is the
//! W10 mechanism that keeps the ratio under the bound.

pub mod consolidate;
pub mod curated;
pub mod events;
pub mod hygiene;
pub mod index;
pub mod owner;
pub mod record;
pub mod review;
pub mod store;

pub use hygiene::{
    hygiene, is_stale, max_chain_depth, MemoryHygiene, MEMORY_RETENTION_MS,
    STALE_RATIO_BOUND_PERMILLE,
};
pub use index::{IndexReport, IndexRow, MemoryIndex, MemoryIndexError};
pub use record::{
    agent_session, body_hash, content_hash, is_content_hash, new_memory_id, Evidence, EvidenceKind,
    LabeledWall, MemoryClass, MemoryKind, MemoryRecord, MemoryStatus, NewMemory, Origin, Scope,
    WritePath, MEMORY_SCHEMA_VERSION,
};
pub use store::{
    dead_ids, effective, evidence_memory_refs, verify_baseline, EffectiveMemory, MemoryStore,
    MemoryStoreError, GLOBAL_STORE, PROJECT_STORE,
};

#[cfg(test)]
mod tests {
    use super::*;

    /// The body hash is the W02 revision-hash function on the W02 vectors; the
    /// agent-side control pins it equal to `telos_agent::tools::hash::content_hash`.
    #[test]
    fn body_hash_is_the_w02_revision_hash_on_shared_vectors() {
        assert_eq!(
            body_hash("abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        assert_eq!(content_hash(b""), body_hash(""));
        assert!(is_content_hash(&body_hash("hello")));
    }
}
