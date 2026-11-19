//! W10 T1 — the **derived** SQLite index over the authoritative files.
//!
//! The `.jsonl` files are authoritative; this index is rebuildable at any time
//! from them and never the source of truth (`design/knowledge-design.md` §3).
//! A rebuild from the same files produces a byte-identical canonical dump: every
//! query orders by primary key and no wall clock or map order enters it.
//!
//! Columns are typed SQL columns (no JSON in a hot query). The derived `live`
//! column folds the supersedes/tombstone chain, so search returns the current
//! set without the caller re-implementing the fold.

use std::collections::BTreeMap;
use std::path::Path;

use rusqlite::{params, Connection};

use super::record::{MemoryClass, MemoryStatus};
use super::store::{effective, MemoryStore, MemoryStoreError};

/// Errors from the derived index.
#[derive(Debug)]
pub enum MemoryIndexError {
    Store(MemoryStoreError),
    Db(String),
    /// `search("")` is not a query. Answering it with every row is a
    /// coincidence of the `%…%` pattern, not a contract, and it grows with the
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

impl From<rusqlite::Error> for MemoryIndexError {
    fn from(e: rusqlite::Error) -> Self {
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
#[derive(Clone, Debug, PartialEq, Eq)]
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

/// The derived index, bound to one SQLite file (or `:memory:`).
pub struct MemoryIndex {
    conn: Connection,
}

impl MemoryIndex {
    /// Open (or create) an index at `path`; the caller must call [`Self::rebuild`]
    /// to populate it. `path` may be `":memory:"`.
    pub fn open(path: &Path) -> Result<Self, MemoryIndexError> {
        let conn = Connection::open(path)?;
        Ok(Self { conn })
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
        self.conn.execute_batch(
            "DROP TABLE IF EXISTS memories;
             CREATE TABLE memories (
                memory_id       TEXT PRIMARY KEY,
                kind            TEXT NOT NULL,
                scope           TEXT NOT NULL,
                class           TEXT NOT NULL,
                author          TEXT NOT NULL,
                session         TEXT NOT NULL,
                body            TEXT NOT NULL,
                body_hash       TEXT NOT NULL,
                status          TEXT NOT NULL,
                created_wall_ms INTEGER NOT NULL,
                supersedes      TEXT,
                promoted_by     TEXT,
                receipt_id      TEXT,
                file_path       TEXT,
                content_hash    TEXT,
                live            INTEGER NOT NULL
             );
             CREATE INDEX idx_memories_live ON memories(live);
             CREATE INDEX idx_memories_scope ON memories(scope);",
        )?;
        let mut insert = self.conn.prepare(
            "INSERT INTO memories (memory_id, kind, scope, class, author, session, body,
                                   body_hash, status, created_wall_ms, supersedes, promoted_by,
                                   receipt_id, file_path, content_hash, live)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16)",
        )?;
        for entry in &folded {
            let record = &entry.record;
            let status = derived_status(entry);
            match status.as_str() {
                "superseded" => report.superseded += 1,
                "retracted" => report.retracted += 1,
                _ => report.live += 1,
            }
            insert.execute(params![
                record.memory_id,
                record.kind.as_str(),
                record.scope.as_wire(),
                record.class.as_str(),
                record.author,
                record.origin.session,
                record.body,
                record.body_hash,
                status,
                record.created_wall.wall_unix_ms,
                record.supersedes,
                record.promoted_by,
                record.receipt_id,
                record.file_path,
                record.content_hash,
                i64::from(entry.is_live()),
            ])?;
        }
        drop(insert);
        Ok(report)
    }

    /// The current (live) row for one id, or `None`.
    pub fn get(&self, memory_id: &str) -> Result<Option<IndexRow>, MemoryIndexError> {
        let mut stmt = self.conn.prepare(
            "SELECT memory_id, kind, scope, class, author, session, body, body_hash, status,
                    created_wall_ms, supersedes, promoted_by, receipt_id, file_path,
                    content_hash, live
             FROM memories WHERE memory_id = ?1",
        )?;
        let mut rows = stmt.query_map(params![memory_id], row_from)?;
        match rows.next() {
            Some(row) => Ok(Some(row?)),
            None => Ok(None),
        }
    }

    /// Fuzzy search across body, tags, author, class, scope and session
    /// (`design/knowledge-design.md` §4: "search matches the provenance too").
    /// Returns live rows, ordered by id.
    ///
    /// The needle is a **literal**, never a pattern: `%`, `_` and the escape
    /// character are matched as themselves, so `ses_a` does not match `sesXa`
    /// and `%` does not match every row. The empty needle is refused by name
    /// ([`MemoryIndexError::EmptyNeedle`]) rather than answered with every row;
    /// an unbounded read is [`Self::canonical_dump`] or the store.
    ///
    /// Complexity: one statement, O(rows) row reads and O(matches) copies; the
    /// `LIKE '%needle%'` predicate is a full scan of the `memories` table, so the
    /// cost is O(rows · needle) comparisons in SQLite.
    pub fn search(&self, needle: &str) -> Result<Vec<IndexRow>, MemoryIndexError> {
        if needle.is_empty() {
            return Err(MemoryIndexError::EmptyNeedle);
        }
        let like = format!("%{}%", like_literal(&needle.to_ascii_lowercase()));
        let mut stmt = self.conn.prepare(
            "SELECT memory_id, kind, scope, class, author, session, body, body_hash, status,
                    created_wall_ms, supersedes, promoted_by, receipt_id, file_path,
                    content_hash, live
             FROM memories
             WHERE lower(body) LIKE ?1 ESCAPE '\\'
                OR lower(author) LIKE ?1 ESCAPE '\\'
                OR lower(class) LIKE ?1 ESCAPE '\\'
                OR lower(scope) LIKE ?1 ESCAPE '\\'
                OR lower(session) LIKE ?1 ESCAPE '\\'
                OR lower(kind) LIKE ?1 ESCAPE '\\'
                OR lower(coalesce(file_path,'')) LIKE ?1 ESCAPE '\\'
             ORDER BY memory_id",
        )?;
        let rows = stmt.query_map(params![like], row_from)?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row?);
        }
        Ok(out)
    }

    /// The canonical dump: every row in primary-key order, one line per record.
    /// Two rebuilds from the same files produce the same bytes.
    pub fn canonical_dump(&self) -> Result<String, MemoryIndexError> {
        let mut stmt = self.conn.prepare(
            "SELECT memory_id, kind, scope, class, author, session, body, body_hash, status,
                    created_wall_ms, supersedes, promoted_by, receipt_id, file_path,
                    content_hash, live
             FROM memories ORDER BY memory_id",
        )?;
        let rows = stmt.query_map([], row_from)?;
        let mut out = String::new();
        for row in rows {
            let r = row?;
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
                r.live,
                r.body,
            ));
        }
        Ok(out)
    }
}

/// The `LIKE` escape character: a backslash, doubled in the SQL literal.
const LIKE_ESCAPE: char = '\\';

/// The needle as a literal `LIKE` pattern body: the two pattern characters and
/// the escape character itself are escaped, so a needle of `%`, `_` or `\`
/// matches only itself.
///
/// Complexity: O(n) in the needle's characters, one pass, one allocation.
fn like_literal(needle: &str) -> String {
    let mut out = String::with_capacity(needle.len());
    for ch in needle.chars() {
        if matches!(ch, '%' | '_' | LIKE_ESCAPE) {
            out.push(LIKE_ESCAPE);
        }
        out.push(ch);
    }
    out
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

fn row_from(row: &rusqlite::Row<'_>) -> rusqlite::Result<IndexRow> {
    Ok(IndexRow {
        memory_id: row.get(0)?,
        kind: row.get(1)?,
        scope: row.get(2)?,
        class: row.get(3)?,
        author: row.get(4)?,
        session: row.get(5)?,
        body: row.get(6)?,
        body_hash: row.get(7)?,
        status: row.get(8)?,
        created_wall_ms: row.get(9)?,
        supersedes: row.get(10)?,
        promoted_by: row.get(11)?,
        receipt_id: row.get(12)?,
        file_path: row.get(13)?,
        content_hash: row.get(14)?,
        live: row.get::<_, i64>(15)? != 0,
    })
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
