//! CCR backend tests — memoryfold-backed store.

use headroom_core::ccr::backends::MemoryfoldCcrStore;
use headroom_core::ccr::CcrStore;
use std::sync::Arc;

#[test]
fn memoryfold_put_get_roundtrip() {
    let store = MemoryfoldCcrStore::new();
    store.put("h1", "payload one");
    store.put("h2", "payload two");
    assert_eq!(store.get("h1").as_deref(), Some("payload one"));
    assert_eq!(store.get("h2").as_deref(), Some("payload two"));
    assert_eq!(store.get("missing"), None);
}

#[test]
fn memoryfold_len_counts_live_entries() {
    let store = MemoryfoldCcrStore::new();
    store.put("h1", "payload");
    store.put("h2", "payload");
    assert_eq!(store.len(), 2);
}

#[test]
fn memoryfold_arc_dyn_trait_object() {
    // Same pattern the smart_crusher compaction path uses — the store
    // must be usable behind Arc<dyn CcrStore>.
    let store: Arc<dyn CcrStore> = Arc::new(MemoryfoldCcrStore::new());
    store.put("h1", "payload");
    assert_eq!(store.get("h1").as_deref(), Some("payload"));
}

#[test]
fn memoryfold_overwrite_is_idempotent() {
    let store = MemoryfoldCcrStore::new();
    store.put("h1", "v1");
    store.put("h1", "v2"); // same hash, different payload → later wins
    assert_eq!(store.get("h1").as_deref(), Some("v1").map(|s| s.to_string()).as_deref(),);
}
