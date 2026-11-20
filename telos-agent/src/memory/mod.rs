//! W10 — agent-side memory/skills wiring: the additive event payloads, the
//! curation pass, and the canonical memory prefix block.
//!
//! The store itself is [`telos_core::memory`]; this module is the harness side
//! (the tool, recall pricing and the compaction curation hook).

pub mod curation;
pub use telos_core::memory::events;

use telos_core::memory::store::effective;
use telos_core::memory::{MemoryRecord, MemoryStatus};

pub use curation::{curation_budget, MemoryCuratedReceipt, MemoryCurationPass};
pub use events::{MemoryCuratedEvent, MemoryEvent, MemoryHygieneEvent, MemoryUseEvent};

/// The canonical wire bytes of the live memory block: live records as a
/// canonical JSON array of `{memory_id, class, scope, body}`, ordered by id.
/// Content-addressed, so the memory block id changes exactly when the live set
/// changes — the derived cache-break cause, never a declared one.
pub fn memory_block_bytes(records: &[MemoryRecord]) -> Vec<u8> {
    let live = live_memory_records(records);
    let value = serde_json::Value::Array(
        live.iter()
            .map(|r| {
                serde_json::json!({
                    "memory_id": r.memory_id,
                    "class": r.class.as_str(),
                    "scope": r.scope.as_wire(),
                    "body": r.body,
                })
            })
            .collect(),
    );
    telos_core::store::canonical_json(&value).into_bytes()
}

/// The live records that form the canonical memory block, in block order. The
/// recall uses the same set as [`memory_block_bytes`], so a `memory_use` row
/// and the memory `prompt_block` row name the same prefix block.
pub fn live_memory_records(records: &[MemoryRecord]) -> Vec<MemoryRecord> {
    let folded = effective(records);
    let mut live: Vec<MemoryRecord> = folded
        .iter()
        .filter(|e| e.is_live() && e.record.status == MemoryStatus::Active)
        .map(|e| e.record.clone())
        .collect();
    live.sort_by(|a, b| a.memory_id.cmp(&b.memory_id));
    live
}

#[cfg(test)]
mod tests {
    use super::*;
    use telos_core::memory::record::{LabeledWall, NewMemory, Scope, WritePath};
    use telos_core::memory::MemoryStore;

    #[test]
    fn memory_block_is_content_addressed_and_ordered() {
        let dir = std::env::temp_dir().join(format!("intent-memblock-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let store = MemoryStore::project(&dir);
        let path = WritePath::agent("ses_1", "rcpt");
        store
            .add(
                &path,
                NewMemory::fact(Scope::Global, "a"),
                LabeledWall::from_system(1),
            )
            .expect("a");
        store
            .add(
                &path,
                NewMemory::fact(Scope::Global, "b"),
                LabeledWall::from_system(2),
            )
            .expect("b");
        let records = store.load().expect("load");
        let bytes = memory_block_bytes(&records);
        let again = memory_block_bytes(&records);
        assert_eq!(bytes, again);
        let text = String::from_utf8_lossy(&bytes);
        assert!(text.find("\"a\"").unwrap_or(0) < text.find("\"b\"").unwrap_or(usize::MAX));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
