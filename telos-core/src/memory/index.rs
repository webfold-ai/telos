//! W10 T1 — the **derived** index over the authoritative files.
//!
//! The `.jsonl` files are authoritative; this index is rebuildable at any time
//! from them and never the source of truth (`design/knowledge-design.md` §3).
//! A rebuild from the same files produces a byte-identical canonical dump: rows
//! are held in a `BTreeMap` keyed by `memory_id`, so every read is in primary-key
//! order and no wall clock or map order enters it.
//!
//! **No SQLite.** The index used to be a SQLite file (a bundled `libsqlite3-sys`
//! in every telos binary, RUSTSEC-2026-0459). It is now typed rows persisted as
//! one `iotadb-log` file ([`crate::derived_log`]). Because it is derived, an old
//! index file needs no migration: it is never read, and the next
//! [`MemoryIndex::rebuild`] replaces it.
//!
//! The derived `live` column folds the supersedes/tombstone chain, so search
//! returns the current set without the caller re-implementing the fold.

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Mutex;

use serde::{Deserialize, Serialize};

use super::record::{MemoryClass, MemoryStatus};
use super::store::{effective, MemoryStore, MemoryStoreError};
use crate::derived_log::{DerivedLog, CHUNK_BYTES};

/// Errors from the derived index.
#[derive(Debug)]
pub enum MemoryIndexError {
    Store(MemoryStoreError),
    Db(String),
    /// `search("")` is not a query. Answering it with every row is a
    /// coincidence of substring matching, not a contract, and it grows with the
    /// store; the whole-store reads are [`MemoryIndex::canonical_dump`] and
    /// [`MemoryStore::load`].
    EmptyNeedle,
}

impl std::fmt::Display for MemoryIndexError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Store(e) => write!(f, "memory index: {e}"),
            Self::Db(e) => write!(f, "memory index db: {e}"),
            Self::EmptyNeedle => write!(
                f,
                "memory index: the search needle is empty; use canonical_dump or the store \
                 to read every row"
            ),
        }
    }
}

impl std::error::Error for MemoryIndexError {}

impl From<MemoryStoreError> for MemoryIndexError {
    fn from(e: MemoryStoreError) -> Self {
        Self::Store(e)
    }
}

impl From<std::io::Error> for MemoryIndexError {
    fn from(e: std::io::Error) -> Self {
        Self::Db(e.to_string())
    }
}

/// Row counts from one rebuild — evidence for the acceptance report.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct IndexReport {
    pub records: usize,
    pub live: usize,
    pub superseded: usize,
    pub retracted: usize,
}

/// One indexed row (the typed projection of a record).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct IndexRow {
    pub memory_id: String,
    pub kind: String,
    pub scope: String,
    pub class: String,
    pub author: String,
    pub session: String,
    pub body: String,
    pub body_hash: String,
    pub status: String,
    pub created_wall_ms: i64,
    pub supersedes: Option<String>,
    pub promoted_by: Option<String>,
    pub receipt_id: Option<String>,
    pub file_path: Option<String>,
    pub content_hash: Option<String>,
    pub live: bool,
}

struct State {
    rows: BTreeMap<String, IndexRow>,
    log: DerivedLog,
}

/// The derived index, bound to one `iotadb-log` file (or `:memory:`).
pub struct MemoryIndex {
    state: Mutex<State>,
}

impl MemoryIndex {
    fn guard(&self) -> std::sync::MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|p| p.into_inner())
    }

    /// Open (or create) an index at `path`; the caller must call [`Self::rebuild`]
    /// to populate it. `path` may be `":memory:"`. A leftover SQLite file at the
    /// path is replaced, not read.
    pub fn open(path: &Path) -> Result<Self, MemoryIndexError> {
        if path.as_os_str() == ":memory:" {
            return Ok(Self {
                state: Mutex::new(State {
                    rows: BTreeMap::new(),
                    log: DerivedLog::memory(),
                }),
            });
        }
        if is_legacy_sqlite(path) {
            std::fs::remove_file(path)?;
        }
        let (log, records) = DerivedLog::open(path, false)?;
        let mut rows = BTreeMap::new();
        for record in records {
            let batch: Vec<IndexRow> = serde_json::from_slice(&record)
                .map_err(|e| MemoryIndexError::Db(format!("index log record: {e}")))?;
            for row in batch {
                rows.insert(row.memory_id.clone(), row);
            }
        }
        Ok(Self {
            state: Mutex::new(State { rows, log }),
        })
    }

    /// Apply one contiguous batch from the same authenticated source as rebuild.
    /// A single synced iotadb-log record contains all affected rows. On a
    /// failed write reopen before retry. Rotation requires a fresh rebuild.
    pub fn apply_suffix(
        &self,
        start: u64,
        records: &[super::record::MemoryRecord],
    ) -> Result<(), MemoryIndexError> {
        let mut state = self.guard();
        let error = || MemoryIndexError::Db("invalid memory index suffix".into());
        let end = start.checked_add(records.len() as u64).ok_or_else(error)?;
        let count = state.rows.len() as u64;
        if start != count && end != count {
            return Err(error());
        }
        let mut edits = BTreeMap::new();
        for record in records {
            record.validate().map_err(MemoryIndexError::Db)?;
            let status = if record.status == MemoryStatus::Retracted {
                "retracted"
            } else {
                "active"
            }
            .to_string();
            let row = IndexRow {
                memory_id: record.memory_id.clone(),
                kind: record.kind.as_str().to_string(),
                scope: record.scope.as_wire().to_string(),
                class: record.class.as_str().to_string(),
                author: record.author.clone(),
                session: record.origin.session.clone(),
                body: record.body.clone(),
                body_hash: record.body_hash.clone(),
                status,
                created_wall_ms: record.created_wall.wall_unix_ms,
                supersedes: record.supersedes.clone(),
                promoted_by: record.promoted_by.clone(),
                receipt_id: record.receipt_id.clone(),
                file_path: record.file_path.clone(),
                content_hash: record.content_hash.clone(),
                live: record.status == MemoryStatus::Active,
            };
            if edits.contains_key(&row.memory_id)
                || (start == count && state.rows.contains_key(&row.memory_id))
            {
                return Err(error());
            }
            if let Some(old) = &row.supersedes {
                if old == &row.memory_id {
                    return Err(error());
                }
                let mut previous: IndexRow = edits
                    .get(old)
                    .or_else(|| state.rows.get(old))
                    .cloned()
                    .ok_or_else(error)?;
                if previous.status != "retracted" {
                    previous.status = if record.status == MemoryStatus::Retracted {
                        "retracted"
                    } else {
                        "superseded"
                    }
                    .to_string();
                }
                previous.live = false;
                edits.insert(old.clone(), previous);
            }
            edits.insert(row.memory_id.clone(), row);
        }
        if start != count {
            return if edits.iter().all(|(k, v)| state.rows.get(k) == Some(v)) {
                Ok(())
            } else {
                Err(error())
            };
        }
        if edits.is_empty() {
            return Ok(());
        }
        let bytes = serde_json::to_vec(&edits.values().collect::<Vec<_>>()).map_err(|_| error())?;
        if bytes.len() > CHUNK_BYTES {
            return Err(error());
        }
        state.log.append(&bytes)?;
        state.rows.extend(edits);
        Ok(())
    }

    /// Drop and rebuild the index from the authoritative store. Idempotent and
    /// deterministic.
    pub fn rebuild(&self, store: &MemoryStore) -> Result<IndexReport, MemoryIndexError> {
        let records = store.load()?;
        let folded = effective(&records);
        let mut report = IndexReport {
            records: records.len(),
            ..Default::default()
        };
        let mut rows = BTreeMap::new();
        for entry in &folded {
            let record = &entry.record;
            let status = derived_status(entry);
            match status.as_str() {
                "superseded" => report.superseded += 1,
                "retracted" => report.retracted += 1,
                _ => report.live += 1,
            }
            rows.insert(
                record.memory_id.clone(),
                IndexRow {
                    memory_id: record.memory_id.clone(),
                    kind: record.kind.as_str().to_string(),
                    scope: record.scope.as_wire().to_string(),
                    class: record.class.as_str().to_string(),
                    author: record.author.clone(),
                    session: record.origin.session.clone(),
                    body: record.body.clone(),
                    body_hash: record.body_hash.clone(),
                    status,
                    created_wall_ms: record.created_wall.wall_unix_ms,
                    supersedes: record.supersedes.clone(),
                    promoted_by: record.promoted_by.clone(),
                    receipt_id: record.receipt_id.clone(),
                    file_path: record.file_path.clone(),
                    content_hash: record.content_hash.clone(),
                    live: entry.is_live(),
                },
            );
        }
        let mut chunks: Vec<Vec<u8>> = Vec::new();
        let mut batch: Vec<&IndexRow> = Vec::new();
        let mut size = 0usize;
        for row in rows.values() {
            size += row.body.len() + 256;
            batch.push(row);
            if size >= CHUNK_BYTES {
                chunks.push(
                    serde_json::to_vec(&batch)
                        .map_err(|e| MemoryIndexError::Db(format!("encode index rows: {e}")))?,
                );
                batch.clear();
                size = 0;
            }
        }
        if !batch.is_empty() {
            chunks.push(
                serde_json::to_vec(&batch)
                    .map_err(|e| MemoryIndexError::Db(format!("encode index rows: {e}")))?,
            );
        }
        let mut state = self.guard();
        state.log.rewrite(chunks.into_iter())?;
        state.rows = rows;
        Ok(report)
    }

    /// The current (live) row for one id, or `None`.
    pub fn get(&self, memory_id: &str) -> Result<Option<IndexRow>, MemoryIndexError> {
        Ok(self.guard().rows.get(memory_id).cloned())
    }

    /// Fuzzy search across body, tags, author, class, scope and session
    /// (`design/knowledge-design.md` §4: "search matches the provenance too").
    /// Rows come back ordered by id.
    ///
    /// The needle is a **literal**: `%`, `_` and `\` are matched as themselves,
    /// so `ses_a` does not match `sesXa` and `%` does not match every row. The
    /// match is ASCII-case-insensitive substring, as SQLite's `lower()` was. The
    /// empty needle is refused by name ([`MemoryIndexError::EmptyNeedle`]) rather
    /// than answered with every row; an unbounded read is [`Self::canonical_dump`]
    /// or the store.
    ///
    /// Complexity: a scan of every row, `O(rows · needle)` comparisons.
    pub fn search(&self, needle: &str) -> Result<Vec<IndexRow>, MemoryIndexError> {
        if needle.is_empty() {
            return Err(MemoryIndexError::EmptyNeedle);
        }
        let needle = needle.to_ascii_lowercase();
        let hit = |field: &str| field.to_ascii_lowercase().contains(&needle);
        Ok(self
            .guard()
            .rows
            .values()
            .filter(|r| {
                hit(&r.body)
                    || hit(&r.author)
                    || hit(&r.class)
                    || hit(&r.scope)
                    || hit(&r.session)
                    || hit(&r.kind)
                    || hit(r.file_path.as_deref().unwrap_or(""))
            })
            .cloned()
            .collect())
    }

    /// The canonical dump: every row in primary-key order, one line per record.
    /// Two rebuilds from the same files produce the same bytes.
    pub fn canonical_dump(&self) -> Result<String, MemoryIndexError> {
        let mut out = String::new();
        for r in self.guard().rows.values() {
            out.push_str(&format!(
                "{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\n",
                r.memory_id,
                r.kind,
                r.scope,
                r.class,
                r.author,
                r.session,
                r.body_hash,
                r.status,
                r.created_wall_ms,
                r.supersedes.as_deref().unwrap_or(""),
                r.promoted_by.as_deref().unwrap_or(""),
                r.receipt_id.as_deref().unwrap_or(""),
                r.file_path.as_deref().unwrap_or(""),
                r.content_hash.as_deref().unwrap_or(""),
                i64::from(r.live),
                r.body,
            ));
        }
        Ok(out)
    }
}

/// A file starting with the SQLite magic: a leftover index from before this
/// store stopped linking SQLite.
fn is_legacy_sqlite(path: &Path) -> bool {
    use std::io::Read;
    let Ok(mut f) = std::fs::File::open(path) else {
        return false;
    };
    let mut head = [0u8; 16];
    f.read(&mut head).is_ok_and(|n| n > 0) && head.starts_with(b"SQLite format 3")
}

fn derived_status(entry: &super::store::EffectiveMemory) -> String {
    if entry.retracted_by.is_some() || entry.record.status == MemoryStatus::Retracted {
        "retracted".to_string()
    } else if entry.superseded_by.is_some() {
        "superseded".to_string()
    } else {
        "active".to_string()
    }
}

/// The in-memory id → class map, for tests and for a caller that wants the
/// derived view without SQLite.
pub fn class_map(records: &[super::record::MemoryRecord]) -> BTreeMap<String, MemoryClass> {
    records
        .iter()
        .map(|r| (r.memory_id.clone(), r.class))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::memory::record::{LabeledWall, NewMemory, Scope, WritePath};

    fn dir(label: &str) -> std::path::PathBuf {
        let n = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let dir = std::env::temp_dir().join(format!("intent-memory-index-{label}-{n}"));
        std::fs::create_dir_all(&dir).expect("dir");
        dir
    }

    #[test]
    fn rebuild_is_deterministic_and_search_matches_provenance() {
        let d = dir("index");
        let store = MemoryStore::project(&d);
        let agent = WritePath::agent("ses_abc", "rcpt_1");
        let first = store
            .add(
                &agent,
                NewMemory::fact(Scope::Project("/p".into()), "the build uses cargo"),
                LabeledWall::from_system(1),
            )
            .expect("add");
        store
            .add(
                &agent,
                NewMemory::fact(Scope::Global, "prefers evidence over assertion"),
                LabeledWall::from_system(2),
            )
            .expect("add");
        store
            .supersede(
                &first,
                &agent,
                "the build uses just",
                vec![],
                LabeledWall::from_system(3),
            )
            .expect("supersede");

        let db = d.join("memory.db");
        let index = MemoryIndex::open(&db).expect("open");
        let report = index.rebuild(&store).expect("rebuild");
        let incremental = d.join("incremental.log");
        let rows = store.load().expect("rows");
        let inc = MemoryIndex::open(&incremental).expect("open incremental");
        inc.apply_suffix(0, &rows[..2]).expect("initial");
        assert!(inc.apply_suffix(4, &rows[2..]).is_err());
        inc.apply_suffix(2, &rows[2..]).expect("suffix");
        drop(inc);
        let inc = MemoryIndex::open(&incremental).expect("reopen");
        inc.apply_suffix(2, &rows[2..]).expect("retry");
        assert_eq!(
            inc.canonical_dump().unwrap(),
            index.canonical_dump().unwrap()
        );
        assert_eq!(report.records, 3);
        assert_eq!(report.live, 2);
        assert_eq!(report.superseded, 1);

        // Search matches body, author and class, not just the body.
        assert_eq!(index.search("cargo").expect("search").len(), 1);
        assert_eq!(index.search("agent-authored").expect("search").len(), 3);
        assert_eq!(index.search("ses_abc").expect("search").len(), 3);
        assert_eq!(index.search("global").expect("search").len(), 1);

        let dump1 = index.canonical_dump().expect("dump");
        index.rebuild(&store).expect("rebuild again");
        let dump2 = index.canonical_dump().expect("dump");
        assert_eq!(dump1, dump2, "a rebuild is byte-identical");
        let _ = std::fs::remove_dir_all(&d);
    }

    /// The needle is a literal. `%`, `_` and the escape character in a needle
    /// match themselves, so `ses_a` returns the `ses_abc` row and not the
    /// `sesXa` row beside it.
    #[test]
    fn a_wildcard_in_the_needle_is_matched_literally() {
        let d = dir("literal-needle");
        let store = MemoryStore::project(&d);
        // Three sessions, one per row, so the discriminating character is not
        // shared: `ses_abc` and `sesXa` differ only in the position a wildcard
        // would stand for, and the third session matches neither. `_` reading as
        // a wildcard turns `ses_a` into `ses?a`, which matches `sesXa` too.
        let hit = store
            .add(
                &WritePath::agent("ses_abc", "rcpt_1"),
                NewMemory::fact(Scope::Project("/p".into()), "the build uses cargo"),
                LabeledWall::from_system(1),
            )
            .expect("add");
        let near = store
            .add(
                &WritePath::agent("sesXa", "rcpt_2"),
                NewMemory::fact(Scope::Project("/p".into()), "the build uses just"),
                LabeledWall::from_system(2),
            )
            .expect("add");
        // A third row whose session and body both hold the pattern characters
        // and the escape character, so each needle has exactly one literal to
        // find and a wildcard reading would widen it.
        let pct = store
            .add(
                &WritePath::agent("ses_100%", "rcpt_3"),
                NewMemory::fact(Scope::Project("/p".into()), "a% of a\\b"),
                LabeledWall::from_system(3),
            )
            .expect("add");
        let index = MemoryIndex::open(&d.join("memory.db")).expect("open");
        index.rebuild(&store).expect("rebuild");

        let ids = |rows: Vec<IndexRow>| -> Vec<String> {
            rows.into_iter().map(|r| r.memory_id).collect()
        };
        assert_eq!(
            ids(index.search("ses_a").expect("search")),
            vec![hit.memory_id.clone()],
            "`_` is a literal: `ses_a` matches `ses_abc` and not `sesXa`"
        );
        assert_eq!(
            ids(index.search("ses_a").expect("search")).len(),
            1,
            "a wildcard needle MUST NOT return the `sesXa` row"
        );
        assert_eq!(
            ids(index.search("sesXa").expect("search")),
            vec![near.memory_id.clone()],
            "the `sesXa` row is reachable by its own characters, and by nothing else"
        );
        assert_eq!(
            ids(index.search("ses_").expect("search")),
            vec![hit.memory_id.clone(), pct.memory_id.clone()],
            "an underscore at the end of a needle is literal too"
        );
        assert_eq!(
            ids(index.search("%").expect("search")),
            vec![pct.memory_id.clone()],
            "`%` is a literal: only the row containing `%` matches"
        );
        assert_eq!(
            ids(index.search("a%").expect("search")),
            vec![pct.memory_id.clone()],
            "a bare `%` in a needle matches the `%` it names"
        );
        assert_eq!(
            ids(index.search(r"a\%").expect("search")),
            Vec::<String>::new(),
            "a needle naming `a`, a backslash and a `%` matches no row: the body is `a%`, \
             not `a\\%`, and the escape is not a wildcard"
        );
        assert_eq!(
            ids(index.search(r"a\b").expect("search")),
            vec![pct.memory_id.clone()],
            "a needle holding a backslash is matched as a literal backslash"
        );
        assert_eq!(
            ids(index.search("ses_100%").expect("search")),
            vec![pct.memory_id.clone()],
            "a `%` at the end of a needle is literal too"
        );
        let _ = std::fs::remove_dir_all(&d);
    }

    /// The empty needle is refused by name, and a blank needle is not empty: a
    /// caller that wants every row has [`MemoryIndex::canonical_dump`] and the
    /// store, both unbounded reads.
    #[test]
    fn an_empty_needle_is_refused_and_a_blank_one_is_not() {
        let d = dir("empty-needle");
        let store = MemoryStore::project(&d);
        let agent = WritePath::agent("ses_abc", "rcpt_1");
        store
            .add(
                &agent,
                NewMemory::fact(Scope::Project("/p".into()), "the build uses cargo"),
                LabeledWall::from_system(1),
            )
            .expect("add");
        let index = MemoryIndex::open(&d.join("memory.db")).expect("open");
        index.rebuild(&store).expect("rebuild");

        match index.search("") {
            Err(MemoryIndexError::EmptyNeedle) => {}
            Err(other) => panic!("an empty needle MUST be refused by name, got {other}"),
            Ok(rows) => panic!(
                "an empty needle MUST be refused, not answered with {} row(s)",
                rows.len()
            ),
        }
        // A needle of one space is a real substring query, not the empty one.
        assert_eq!(
            index
                .search(" ")
                .expect("a blank needle is not empty")
                .len(),
            1,
            "a blank needle searches literally"
        );
        let _ = std::fs::remove_dir_all(&d);
    }
}
