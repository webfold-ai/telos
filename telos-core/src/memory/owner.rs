//! the owner-owned memory: two plain, owner-editable files
//! (`docs/study/hermes-agent.md` §8).
//!
//! The owner's memory is the owner's own data: `MEMORY.md` and
//! `USER.md` under one directory, openable in any editor. An
//! [`OwnerMemory`] loads those files as the two [`CuratedStore`]
//! layers, writes them back, injects them through one canonical
//! block, and recalls across the current layers and their
//! overwritten history, so a hash and 240 chars are not the only
//! recovery path.

use std::path::PathBuf;

use crate::memory::curated::{CuratedStore, Layer};
use crate::memory::record::{MemoryClass, MemoryRecord};

/// The versioned prefix of the canonical injected block.
const INJECTION_PREFIX: &[u8] = b"intent.owner-memory.v1\0";

/// The NUL byte separating the notes layer from the user-info layer.
const LAYER_SEPARATOR: u8 = 0x00;

/// The owner's memory directory: two plain, owner-editable files.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OwnerMemory {
    dir: PathBuf,
}

impl OwnerMemory {
    pub fn new(dir: impl Into<PathBuf>) -> Self {
        Self { dir: dir.into() }
    }

    pub fn notes_path(&self) -> PathBuf {
        self.dir.join("MEMORY.md")
    }

    pub fn user_path(&self) -> PathBuf {
        self.dir.join("USER.md")
    }

    /// Load the two layers from the plain files; a missing file is an
    /// empty layer.
    pub fn load(&self) -> CuratedStore {
        let notes = std::fs::read_to_string(self.notes_path()).unwrap_or_default();
        let user_info = std::fs::read_to_string(self.user_path()).unwrap_or_default();
        CuratedStore::from_layers(notes, user_info)
    }

    /// Write the two layers back to the plain owner-editable files.
    pub fn save(&self, store: &CuratedStore) -> std::io::Result<()> {
        std::fs::create_dir_all(&self.dir)?;
        std::fs::write(self.notes_path(), store.current(Layer::Notes))?;
        std::fs::write(self.user_path(), store.current(Layer::UserInfo))?;
        Ok(())
    }

    /// The canonical bytes injected everywhere: the notes layer, then
    /// a NUL separator, then the user-info layer
    /// (`intent.owner-memory.v1\0` prefix). Deterministic.
    pub fn injected_block(&self, store: &CuratedStore) -> Vec<u8> {
        let mut block = INJECTION_PREFIX.to_vec();
        block.extend_from_slice(store.current(Layer::Notes).as_bytes());
        block.push(LAYER_SEPARATOR);
        block.extend_from_slice(store.current(Layer::UserInfo).as_bytes());
        block
    }

    /// Recall across the current layers AND their overwritten history.
    pub fn recall(&self, store: &CuratedStore, needle: &str) -> Vec<String> {
        let mut found: Vec<String> = Vec::new();
        // The current layers first, notes before user-info.
        for layer in [Layer::Notes, Layer::UserInfo] {
            let body = store.current(layer);
            if body.contains(needle) && !found.contains(&body.to_string()) {
                found.push(body.to_string());
            }
        }
        // Then every overwritten text that matches, oldest first.
        for entry in store.search_history(needle) {
            if !found.contains(&entry.body) {
                found.push(entry.body.clone());
            }
        }
        found
    }
}

/// A record is owner-owned when its class is the owner's own
/// (`Human` or `Imported`).
pub fn is_owner_owned(record: &MemoryRecord) -> bool {
    matches!(record.class, MemoryClass::Human | MemoryClass::Imported)
}

/// The ids of the owner-owned records, in input order.
pub fn owner_owned_ids(records: &[MemoryRecord]) -> Vec<String> {
    records
        .iter()
        .filter(|record| is_owner_owned(record))
        .map(|record| record.memory_id.clone())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::memory::record::{
        body_hash, new_memory_id, LabeledWall, MemoryKind, MemoryStatus, Scope, WritePath,
    };
    use std::sync::atomic::{AtomicU64, Ordering};

    /// A unique `std::env::temp_dir()` subdirectory per test, so the
    /// plain-file tests never share state or each other's cleanup.
    static COUNTER: AtomicU64 = AtomicU64::new(0);

    fn unique_dir(tag: &str) -> PathBuf {
        let seq = COUNTER.fetch_add(1, Ordering::Relaxed);
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        std::env::temp_dir().join(format!(
            "intent-owner-memory-{}-{}-{}-{}",
            tag,
            std::process::id(),
            seq,
            nanos
        ))
    }

    #[test]
    fn owner_memory_round_trips_through_plain_files() {
        let dir = unique_dir("roundtrip");
        let owner = OwnerMemory::new(&dir);
        let mut store = CuratedStore::new();
        store.replace(Layer::Notes, "the build uses cargo");
        store.replace(Layer::UserInfo, "prefers the night shift");

        owner.save(&store).expect("the plain files save");
        assert!(owner.notes_path().is_file(), "MEMORY.md exists");
        assert!(owner.user_path().is_file(), "USER.md exists");
        assert_eq!(owner.notes_path(), dir.join("MEMORY.md"));
        assert_eq!(owner.user_path(), dir.join("USER.md"));

        let loaded = owner.load();
        assert_eq!(loaded.current(Layer::Notes), "the build uses cargo");
        assert_eq!(loaded.current(Layer::UserInfo), "prefers the night shift");

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn missing_owner_files_load_as_empty() {
        let dir = unique_dir("missing");
        std::fs::create_dir_all(&dir).expect("the empty dir exists");
        let owner = OwnerMemory::new(&dir);

        let loaded = owner.load();
        assert_eq!(loaded.current(Layer::Notes), "");
        assert_eq!(loaded.current(Layer::UserInfo), "");
        assert!(loaded.history().is_empty(), "no history from plain files");

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn injected_block_is_canonical_and_ordered() {
        let dir = unique_dir("block");
        let owner = OwnerMemory::new(&dir);
        let mut store = CuratedStore::new();
        store.replace(Layer::Notes, "alpha notes");
        store.replace(Layer::UserInfo, "beta info");

        let mut expected = b"intent.owner-memory.v1\0".to_vec();
        expected.extend_from_slice(b"alpha notes");
        expected.push(0x00);
        expected.extend_from_slice(b"beta info");
        assert_eq!(owner.injected_block(&store), expected);
        assert_eq!(owner.injected_block(&store), owner.injected_block(&store));

        // The empty store still emits the prefix and the separator, so
        // the layer order is visible in the block's own bytes.
        assert_eq!(
            owner.injected_block(&CuratedStore::new()),
            b"intent.owner-memory.v1\0\0".to_vec()
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn recall_finds_current_and_overwritten_owner_memory() {
        let dir = unique_dir("recall");
        let owner = OwnerMemory::new(&dir);
        let mut store = CuratedStore::new();
        store.replace(Layer::Notes, "first draft of the notes");
        store.replace(Layer::Notes, "second draft");
        store.replace(Layer::UserInfo, "prefers the night shift");
        store.replace(Layer::UserInfo, "prefers mornings");

        // The current notes, then the text it overwrote.
        assert_eq!(
            owner.recall(&store, "draft"),
            vec!["second draft", "first draft of the notes"]
        );
        // Overwritten user-info only, since the current one moved on.
        assert_eq!(
            owner.recall(&store, "night shift"),
            vec!["prefers the night shift"]
        );
        // Current user-info before its overwritten text.
        assert_eq!(
            owner.recall(&store, "prefers"),
            vec!["prefers mornings", "prefers the night shift"]
        );
        // Notes before user-info when both current layers match.
        store.replace(Layer::Notes, "a needle in the notes");
        store.replace(Layer::UserInfo, "a needle in the user");
        assert_eq!(
            owner.recall(&store, "needle"),
            vec!["a needle in the notes", "a needle in the user"]
        );
        // A restored text is reported once, from the current layer.
        store.replace(Layer::Notes, "same text");
        store.replace(Layer::Notes, "same text");
        assert_eq!(owner.recall(&store, "same text"), vec!["same text"]);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn owner_owned_records_are_the_owners_class_only() {
        fn record_via(path: &WritePath, entropy: &[u8], body: &str) -> MemoryRecord {
            MemoryRecord {
                memory_id: new_memory_id(1, entropy),
                kind: MemoryKind::Fact,
                scope: Scope::Global,
                body: body.to_string(),
                class: path.class(),
                author: path.author(),
                origin: path.origin(),
                evidence: vec![],
                created_wall: LabeledWall::from_system(1),
                updated_wall: LabeledWall::from_system(1),
                supersedes: None,
                status: MemoryStatus::Active,
                promoted_by: None,
                receipt_id: path.receipt_id(),
                body_hash: body_hash(body),
                tags: vec![],
                file_path: None,
                content_hash: None,
            }
        }

        let operator = record_via(
            &WritePath::operator("ses_owner"),
            b"entropy-operator",
            "the operator wrote this",
        );
        let agent = record_via(
            &WritePath::agent("ses_agent", "rcpt_1"),
            b"entropy-agent",
            "the agent wrote this",
        );
        let proposed = record_via(
            &WritePath::agent("ses_agent", "rcpt_2").proposed(),
            b"entropy-proposed",
            "the agent proposed this",
        );
        let import = record_via(
            &WritePath::Import {
                receipt_id: "rcpt_3".into(),
                path: "mem.md".into(),
                digest: crate::memory::content_hash(b"imported body"),
                version: "v1".into(),
            },
            b"entropy-import",
            "imported body",
        );

        assert!(is_owner_owned(&operator));
        assert!(!is_owner_owned(&agent));
        assert!(!is_owner_owned(&proposed));
        assert!(is_owner_owned(&import));

        let records = vec![operator.clone(), agent, proposed, import.clone()];
        assert_eq!(
            owner_owned_ids(&records),
            vec![operator.memory_id, import.memory_id]
        );
    }
}
