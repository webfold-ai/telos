//! Where a keyed harness lives, and what it remembers.
//!
//! The substrate is `iotadb-log`: iotadb's durable, CRC-framed, segmented
//! append-only log (the same member crate `conduit`'s task queue and outbox fold
//! over). Three reasons and no others:
//!
//! * it is **std-only** — this crate runs inside PreToolUse, so the per-call path
//!   cannot pull a transport stack, an async runtime or the iotadb engine;
//! * it is **versioned and durable** — every record keeps its byte offset, a
//!   torn tail is truncated to its longest valid prefix on open, and
//!   `FsyncPolicy::EveryRecord` means a receipt that returned is on disk;
//! * it is **one file per key**, because [`crate::HarnessKey::log_path`] derives
//!   the path from the key. Two tasks in one repository therefore never share a
//!   file, an offset or an append. Isolation is structural: there is no lock to
//!   forget and no owner check to skip.
//!
//! The record stream is the history: `Harness` snapshots (generate, per phase),
//! `Phase` changes and `Receipt`s from `verify`. `state()` folds it to the latest
//! snapshot plus the phase and receipts that followed it.

use crate::record::Harness;
use crate::HarnessKey;
use iotadb_log::{FileWriter, FsyncPolicy, Log};
use serde::{Deserialize, Serialize};
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// One verification receipt: what ran, what it returned, and when.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Receipt {
    pub step_id: String,
    pub command: String,
    pub exit_code: i32,
    pub passed: bool,
    pub at_unix: i64,
    /// The tail of the step's combined output — enough to see the failure,
    /// bounded so a receipt stays a receipt.
    pub output_tail: String,
}

/// What a record holds. The tag is in the JSON, so a reader never has to guess.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "record", rename_all = "snake_case")]
pub enum Body {
    /// A full harness snapshot (the first record, and one per re-generation).
    Harness(Box<Harness>),
    /// The phase moved. A phase is a record, not an edit: the history keeps
    /// every phase the task passed through.
    Phase { phase: String },
    /// A verification step ran.
    Receipt(Box<Receipt>),
}

/// A record as it came back from the log, with the offset that orders it.
#[derive(Clone, Debug, PartialEq)]
pub struct Stored {
    pub offset: u64,
    pub at_unix: i64,
    pub body: Body,
}

/// The folded state of one key: the latest harness plus everything after it.
#[derive(Clone, Debug, PartialEq)]
pub struct HarnessState {
    pub key: HarnessKey,
    pub harness: Harness,
    /// The current phase: the snapshot's, unless a later `Phase` record moved it.
    pub phase: String,
    pub receipts: Vec<Receipt>,
    pub records: usize,
    pub last_offset: u64,
    pub updated_unix: i64,
}

#[derive(Debug)]
pub enum StoreError {
    Io(String),
    Record(String),
    Corrupt(String),
}

impl std::fmt::Display for StoreError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            StoreError::Io(e) => write!(f, "store io: {e}"),
            StoreError::Record(e) => write!(f, "store record: {e}"),
            StoreError::Corrupt(e) => write!(f, "store corrupt: {e}"),
        }
    }
}

impl std::error::Error for StoreError {}

/// The read/write API. Two implementations: [`KeyedLogStore`] is durable,
/// [`MemStore`] is the in-memory control that a durability test must fail on.
pub trait HarnessStore {
    /// Append one record under a key; returns its offset in that key's log.
    fn append(&self, key: &HarnessKey, body: Body, at_unix: i64) -> Result<u64, StoreError>;
    /// Every record under a key, in order.
    fn records(&self, key: &HarnessKey) -> Result<Vec<Stored>, StoreError>;
    /// The folded state under a key, if the key has a harness snapshot.
    fn state(&self, key: &HarnessKey) -> Result<Option<HarnessState>, StoreError>;
    /// Every key the store holds.
    fn keys(&self) -> Result<Vec<HarnessKey>, StoreError>;

    // Convenience: the common writes.
    fn put_harness(&self, key: &HarnessKey, harness: &Harness) -> Result<u64, StoreError> {
        self.append(key, Body::Harness(Box::new(harness.clone())), now_unix())
    }
    fn set_phase(&self, key: &HarnessKey, phase: &str) -> Result<u64, StoreError> {
        self.append(
            key,
            Body::Phase {
                phase: phase.to_string(),
            },
            now_unix(),
        )
    }
    fn put_receipt(&self, key: &HarnessKey, receipt: Receipt) -> Result<u64, StoreError> {
        self.append(key, Body::Receipt(Box::new(receipt)), now_unix())
    }
}

pub fn now_unix() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

/// Fold a record stream into the state a reader wants.
pub fn fold(key: &HarnessKey, records: Vec<Stored>) -> Option<HarnessState> {
    let mut harness: Option<Harness> = None;
    let mut phase: Option<String> = None;
    let mut receipts: Vec<Receipt> = Vec::new();
    let mut last_offset = 0;
    let mut updated = 0;
    for r in &records {
        last_offset = r.offset.max(last_offset);
        updated = updated.max(r.at_unix);
        match &r.body {
            Body::Harness(h) => {
                harness = Some((**h).clone());
                phase = Some(h.phase.clone());
                receipts.clear();
            }
            Body::Phase { phase: p } => phase = Some(p.clone()),
            Body::Receipt(x) => receipts.push((**x).clone()),
        }
    }
    let mut harness = harness?;
    if let Some(p) = phase {
        harness.phase = p.clone();
    }
    Some(HarnessState {
        key: key.clone(),
        phase: harness.phase.clone(),
        harness,
        receipts,
        records: records.len(),
        last_offset,
        updated_unix: updated,
    })
}

// ---------------------------------------------------------------------------
// The durable store
// ---------------------------------------------------------------------------

/// A store whose directory holds one `iotadb-log` per key.
#[derive(Clone, Debug)]
pub struct KeyedLogStore {
    dir: PathBuf,
}

impl KeyedLogStore {
    pub fn new(dir: impl Into<PathBuf>) -> Self {
        Self { dir: dir.into() }
    }

    /// The default store: `$TELOS_HARNESS_DIR`, else `$XDG_STATE_HOME/telos/harness`,
    /// else `~/.local/state/telos/harness`. Never inside a repository.
    pub fn default_dir() -> PathBuf {
        if let Some(dir) = std::env::var_os("TELOS_HARNESS_DIR") {
            return PathBuf::from(dir);
        }
        if let Some(state) = std::env::var_os("XDG_STATE_HOME") {
            return PathBuf::from(state).join("telos").join("harness");
        }
        let home = std::env::var_os("HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("."));
        home.join(".local")
            .join("state")
            .join("telos")
            .join("harness")
    }

    pub fn default_store() -> Self {
        Self::new(Self::default_dir())
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    fn open(&self, key: &HarnessKey) -> Result<Log<FileWriter>, StoreError> {
        let path = key.log_path(&self.dir);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|e| StoreError::Io(format!("{}: {e}", parent.display())))?;
        }
        let writer = FileWriter::open_append(&path)
            .map_err(|e| StoreError::Io(format!("{}: {e}", path.display())))?;
        let (log, report) = Log::open(writer, path.clone(), FsyncPolicy::EveryRecord)
            .map_err(|e| StoreError::Io(format!("{}: {e}", path.display())))?;
        if report.bytes_dropped > 0 {
            // Reported, not swallowed: a torn tail means a write was interrupted.
            eprintln!(
                "telos-harness: recovered {} (dropped {} bytes of torn tail)",
                path.display(),
                report.bytes_dropped
            );
        }
        Ok(log)
    }
}

impl HarnessStore for KeyedLogStore {
    fn append(&self, key: &HarnessKey, body: Body, at_unix: i64) -> Result<u64, StoreError> {
        let mut log = self.open(key)?;
        let payload =
            serde_json::to_vec(&(at_unix, &body)).map_err(|e| StoreError::Record(e.to_string()))?;
        let offset = log
            .append(&payload)
            .map_err(|e| StoreError::Io(e.to_string()))?;
        log.sync().map_err(|e| StoreError::Io(e.to_string()))?;
        Ok(offset)
    }

    fn records(&self, key: &HarnessKey) -> Result<Vec<Stored>, StoreError> {
        self.records_at(&key.log_path(&self.dir))
    }

    fn state(&self, key: &HarnessKey) -> Result<Option<HarnessState>, StoreError> {
        Ok(fold(key, self.records(key)?))
    }

    fn keys(&self) -> Result<Vec<HarnessKey>, StoreError> {
        let mut out = Vec::new();
        let Ok(repos) = std::fs::read_dir(&self.dir) else {
            return Ok(out);
        };
        for repo in repos.flatten() {
            if !repo.path().is_dir() {
                continue;
            }
            let Ok(files) = std::fs::read_dir(repo.path()) else {
                continue;
            };
            for file in files.flatten() {
                let path = file.path();
                if path.extension().and_then(|e| e.to_str()) != Some("log") {
                    continue;
                }
                // The canonical key is *in* the record, so it is read back rather
                // than reconstructed from a sanitised file name.
                let provisional = HarnessKey::new(
                    repo.file_name().to_string_lossy().to_string(),
                    path.file_stem()
                        .map(|s| s.to_string_lossy().to_string())
                        .unwrap_or_default(),
                );
                match fold(&provisional, self.records_at(&path)?) {
                    Some(state) => {
                        out.push(HarnessKey::new(state.harness.repo, state.harness.task_id))
                    }
                    None => out.push(provisional),
                }
            }
        }
        out.sort();
        out.dedup();
        Ok(out)
    }
}

impl KeyedLogStore {
    /// Every record in one log file. The path is taken as given, because `keys()`
    /// has a file path and not a key.
    fn records_at(&self, path: &Path) -> Result<Vec<Stored>, StoreError> {
        if !path.is_file() {
            return Ok(Vec::new());
        }
        let writer = FileWriter::open_append(path)
            .map_err(|e| StoreError::Io(format!("{}: {e}", path.display())))?;
        let (log, report) = Log::open(writer, path.to_path_buf(), FsyncPolicy::EveryRecord)
            .map_err(|e| StoreError::Io(format!("{}: {e}", path.display())))?;
        if report.bytes_dropped > 0 {
            eprintln!(
                "telos-harness: recovered {} (dropped {} bytes of a torn tail)",
                path.display(),
                report.bytes_dropped
            );
        }
        let mut out = Vec::new();
        for rec in log.read_from(0) {
            let rec = rec.map_err(|e| StoreError::Corrupt(format!("{}: {e:?}", path.display())))?;
            let (at_unix, body): (i64, Body) =
                serde_json::from_slice(&rec.payload).map_err(|e| {
                    StoreError::Record(format!("{}@{}: {e}", path.display(), rec.offset))
                })?;
            out.push(Stored {
                offset: rec.offset,
                at_unix,
                body,
            });
        }
        Ok(out)
    }
}

// ---------------------------------------------------------------------------
// The in-memory control
// ---------------------------------------------------------------------------

/// The in-memory store. It exists to be the negative control: a durability test
/// that passes against this proves nothing. Never use it for a real harness.
#[derive(Default, Debug)]
pub struct MemStore {
    inner: RefCell<BTreeMap<String, Vec<Stored>>>,
}

impl MemStore {
    pub fn new() -> Self {
        Self::default()
    }
}

impl HarnessStore for MemStore {
    fn append(&self, key: &HarnessKey, body: Body, at_unix: i64) -> Result<u64, StoreError> {
        let mut map = self.inner.borrow_mut();
        let log = map.entry(key.uri()).or_default();
        let offset = log.last().map(|r| r.offset + 1).unwrap_or(0);
        log.push(Stored {
            offset,
            at_unix,
            body,
        });
        Ok(offset)
    }

    fn records(&self, key: &HarnessKey) -> Result<Vec<Stored>, StoreError> {
        Ok(self
            .inner
            .borrow()
            .get(&key.uri())
            .cloned()
            .unwrap_or_default())
    }

    fn state(&self, key: &HarnessKey) -> Result<Option<HarnessState>, StoreError> {
        Ok(fold(key, self.records(key)?))
    }

    fn keys(&self) -> Result<Vec<HarnessKey>, StoreError> {
        let map = self.inner.borrow();
        let mut out: Vec<HarnessKey> = map
            .values()
            .filter_map(|records| match records.first().map(|r| &r.body) {
                Some(Body::Harness(h)) => Some(HarnessKey::new(h.repo.clone(), h.task_id.clone())),
                _ => None,
            })
            .collect();
        out.sort();
        out.dedup();
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::compile;

    fn harness(key: &HarnessKey, dir: &Path, task: &str) -> Harness {
        compile::generate(key, dir, task, None, 1_700_000_000)
    }

    fn round_trip(store: &dyn HarnessStore) {
        let dir = tempfile::tempdir().unwrap();
        let key = HarnessKey::new("webfold-ai/telos", "task-a");
        store
            .put_harness(&key, &harness(&key, dir.path(), "a task"))
            .unwrap();
        store.set_phase(&key, "Build").unwrap();
        store
            .put_receipt(
                &key,
                Receipt {
                    step_id: "test".into(),
                    command: "cargo test --quiet".into(),
                    exit_code: 0,
                    passed: true,
                    at_unix: 1_700_000_001,
                    output_tail: "ok".into(),
                },
            )
            .unwrap();

        let state = store.state(&key).unwrap().expect("a state");
        assert_eq!(state.harness.task, "a task");
        assert_eq!(state.phase, "Build", "a phase record moves the phase");
        assert_eq!(state.receipts.len(), 1);
        assert_eq!(state.records, 3, "the history keeps every record");
        assert!(store.keys().unwrap().contains(&key));
    }

    #[test]
    fn the_durable_store_round_trips_the_history() {
        let dir = tempfile::tempdir().unwrap();
        round_trip(&KeyedLogStore::new(dir.path()));
    }

    #[test]
    fn the_memory_control_round_trips_the_same_history() {
        round_trip(&MemStore::new());
    }

    #[test]
    fn the_durable_store_survives_a_reopen_and_the_memory_control_does_not() {
        let dir = tempfile::tempdir().unwrap();
        let key = HarnessKey::new("webfold-ai/telos", "task-a");
        let work = tempfile::tempdir().unwrap();
        {
            let store = KeyedLogStore::new(dir.path());
            store
                .put_harness(&key, &harness(&key, work.path(), "a task"))
                .unwrap();
        }
        // A new handle, a new process in all but name: the record is on disk.
        let reopened = KeyedLogStore::new(dir.path());
        assert_eq!(
            reopened.state(&key).unwrap().unwrap().harness.task,
            "a task"
        );

        let memory = MemStore::new();
        memory
            .put_harness(&key, &harness(&key, work.path(), "a task"))
            .unwrap();
        let forgotten = MemStore::new();
        assert!(
            forgotten.state(&key).unwrap().is_none(),
            "the control must lose it, or the durability test proves nothing"
        );
    }

    #[test]
    fn the_default_store_is_never_inside_a_repository() {
        let dir = KeyedLogStore::default_dir();
        let s = dir.display().to_string();
        assert!(s.contains("telos/harness"), "{s}");
        assert!(
            s.starts_with('/'),
            "an absolute path, not a repo-relative one: {s}"
        );
    }
}
