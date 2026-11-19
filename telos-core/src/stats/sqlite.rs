//! The typed `stats.db` and its deterministic rebuild (`docs/DIAGNOSTICS.md`
//! §2.5 "Stats store").
//!
//! Columns are typed SQL columns — no JSON in a hot query. A rebuild from the
//! same raw events produces a **byte-identical canonical dump**
//! ([`StatsStore::canonical_dump`]): every query orders by primary key and no
//! wall clock or map iteration order enters it. The SQLite *file* is an
//! implementation detail; the dump is the audited aggregate.
//!
//! [`retain`] is the store's retention half: the per-session byte and age
//! ceilings, the scheduled collector that applies them, and the one manual
//! reclaim. It is a child module beside the in-file `tests`, so the ceiling's
//! subject — this store — and its policy are read together.

use std::collections::BTreeMap;
use std::path::Path;

use rusqlite::{params, Connection};
use serde::{Deserialize, Serialize};

pub mod retain;

use crate::stats::breaks::PricedBreak;
use crate::stats::prefix::{
    compositions_from_rows, prefix_hashes, shared_prefix_len, Block, BlockKind, Composition,
    Provenance,
};
use crate::stats::rates::{RateRegistry, TokenCounts};
use crate::stats::raw::{
    CompactionRow, PromptBlockRow, RawEvent, RequestRow, ResponseRow, ToolRow,
};
use crate::stats::shape::{classify_change, LocalPrefixShape};
use crate::stats::StatsError;

/// Row counts from one rebuild — evidence for the acceptance report.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RebuildReport {
    pub sessions: usize,
    pub requests: usize,
    pub blocks: usize,
    pub responses: usize,
    pub tools: usize,
    pub compactions: usize,
    pub breaks: usize,
    /// Responses whose cost could not be computed (missing/unknown rate
    /// version). They are refused, never approximated: the count is surfaced.
    pub cost_refused: usize,
    /// Breaks whose changed suffix or rate table could not be priced. Refused,
    /// never priced as zero (`docs/DIAGNOSTICS.md` §0 "unknown ≠ zero").
    pub breaks_refused: usize,
    /// Responses whose schema `cost.usd` disagreed with the recomputation. The
    /// provider number is displayed, but the disagreement is labelled.
    pub cost_disagreements: usize,
    /// Non-schema `cost_micro_usd` fields seen and not displayed (they cannot be
    /// validated against the recomputation).
    pub unverified_cost_ignored: usize,
}

/// One derived cache break, before pricing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BreakRow {
    pub session: String,
    pub turn: u64,
    pub attempt: u64,
    pub cause: crate::stats::shape::BreakCause,
    pub shared_prefix_len: usize,
    /// Tokens in the changed suffix; `None` when any suffix block's token count
    /// is unknown — an unknown suffix MUST NOT price as zero.
    pub changed_suffix_tokens: Option<i64>,
    pub cost_micro_usd: Option<i64>,
    pub rate_version: Option<String>,
    pub provenance: Provenance,
    /// The model reference in effect *before* the break. A `model_switch` prices
    /// at the previous model's table (`docs/DIAGNOSTICS.md` §2.5: "at the
    /// previous rate_version"); every other cause keeps the same model across
    /// the pair.
    pub model: Option<String>,
}

const SCHEMA: &str = r#"
CREATE TABLE sessions(
    session TEXT PRIMARY KEY,
    model TEXT,
    provider TEXT
);
CREATE TABLE requests(
    session TEXT, turn INTEGER, attempt INTEGER,
    request_hash TEXT, queue_ms INTEGER, ttft_ms INTEGER, stream_ms INTEGER,
    PRIMARY KEY(session, turn, attempt)
);
CREATE TABLE blocks(
    session TEXT, turn INTEGER, attempt INTEGER, idx INTEGER,
    kind TEXT, tokens INTEGER, source TEXT, bytes INTEGER,
    cache_status TEXT, prefix_hash TEXT, block_id TEXT,
    PRIMARY KEY(session, turn, attempt, idx)
);
CREATE TABLE responses(
    session TEXT, turn INTEGER, attempt INTEGER,
    in_tokens INTEGER, out_tokens INTEGER, reasoning_tokens INTEGER,
    cache_read INTEGER, cache_write INTEGER, cost_micro_usd INTEGER,
    rate_version TEXT, source TEXT, cost_disagrees INTEGER,
    PRIMARY KEY(session, turn, attempt)
);
CREATE TABLE tools(
    session TEXT, turn INTEGER, ordinal INTEGER,
    name TEXT, args_digest TEXT, duration_us INTEGER, output_bytes INTEGER,
    output_tokens INTEGER, ok INTEGER, error_class TEXT,
    PRIMARY KEY(session, turn, ordinal)
);
CREATE TABLE compactions(
    session TEXT, turn INTEGER, ordinal INTEGER,
    trigger TEXT, boundary_id TEXT, tokens_before INTEGER, tokens_after INTEGER,
    saved INTEGER, cache_break INTEGER,
    PRIMARY KEY(session, turn, ordinal)
);
CREATE TABLE breaks(
    session TEXT, turn INTEGER, attempt INTEGER,
    cause TEXT, shared_prefix_len INTEGER, changed_suffix_tokens INTEGER,
    cost_micro_usd INTEGER, rate_version TEXT, provenance TEXT,
    PRIMARY KEY(session, turn, attempt)
);
CREATE TABLE econ_rounds(
    round INTEGER PRIMARY KEY, variant TEXT, s REAL, c REAL, delta REAL,
    verdict TEXT, receipt_id TEXT
);
CREATE TABLE receipts(
    receipt_id TEXT PRIMARY KEY, session TEXT, round INTEGER, rate_version TEXT,
    cost_micro_usd INTEGER
);
"#;

/// The canonical dump order: table name, ordered column projection.
const DUMP_QUERIES: &[(&str, &str)] = &[
    (
        "sessions",
        "SELECT session, model, provider FROM sessions ORDER BY session",
    ),
    (
        "requests",
        "SELECT session, turn, attempt, request_hash, queue_ms, ttft_ms, stream_ms \
         FROM requests ORDER BY session, turn, attempt",
    ),
    (
        "blocks",
        "SELECT session, turn, attempt, idx, kind, tokens, source, bytes, \
                cache_status, prefix_hash, block_id \
         FROM blocks ORDER BY session, turn, attempt, idx",
    ),
    (
        "responses",
        "SELECT session, turn, attempt, in_tokens, out_tokens, reasoning_tokens, \
                cache_read, cache_write, cost_micro_usd, rate_version, source, \
                cost_disagrees \
         FROM responses ORDER BY session, turn, attempt",
    ),
    (
        "tools",
        "SELECT session, turn, ordinal, name, args_digest, duration_us, \
                output_bytes, output_tokens, ok, error_class \
         FROM tools ORDER BY session, turn, ordinal",
    ),
    (
        "compactions",
        "SELECT session, turn, ordinal, trigger, boundary_id, tokens_before, \
                tokens_after, saved, cache_break \
         FROM compactions ORDER BY session, turn, ordinal",
    ),
    (
        "breaks",
        "SELECT session, turn, attempt, cause, shared_prefix_len, \
                changed_suffix_tokens, cost_micro_usd, rate_version, provenance \
         FROM breaks ORDER BY session, turn, attempt",
    ),
    (
        "econ_rounds",
        "SELECT round, variant, s, c, delta, verdict, receipt_id \
         FROM econ_rounds ORDER BY round",
    ),
    (
        "receipts",
        "SELECT receipt_id, session, round, rate_version, cost_micro_usd \
         FROM receipts ORDER BY receipt_id",
    ),
];

/// A typed SQLite-backed stats store.
pub struct StatsStore {
    conn: Connection,
}

impl StatsStore {
    /// Open (creating if needed) a `stats.db`.
    pub fn open(path: &Path) -> Result<Self, StatsError> {
        let conn = Connection::open(path)?;
        let store = Self { conn };
        store.configure()?;
        Ok(store)
    }

    /// An in-memory store (tests, dry runs).
    pub fn open_in_memory() -> Result<Self, StatsError> {
        let conn = Connection::open_in_memory()?;
        let store = Self { conn };
        store.configure()?;
        Ok(store)
    }

    /// Open an existing `stats.db` for **reading only**, with the connection
    /// itself refusing every write — the reader the postmortem's 4.14 GB
    /// fixture is opened through. `SQLITE_OPEN_READ_ONLY` is the flag, so the
    /// refusal is SQLite's and not a convention this module keeps.
    ///
    /// [`StatsStore::configure`] is deliberately not called: `PRAGMA
    /// journal_mode` is a write, and a read-only connection cannot run it. So a
    /// read-only store answers with the file's own durability settings, not
    /// with the ones a rebuilt store would have.
    pub fn open_read_only(path: &Path) -> Result<Self, StatsError> {
        let conn = Connection::open_with_flags(path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)?;
        Ok(Self { conn })
    }

    fn configure(&self) -> Result<(), StatsError> {
        // Determinism and speed: no WAL side files, no fsync-dependent layout.
        self.conn
            .execute_batch("PRAGMA journal_mode=OFF; PRAGMA synchronous=OFF;")?;
        Ok(())
    }

    pub fn connection(&self) -> &Connection {
        &self.conn
    }

    /// Drop every derived row and recreate the typed schema. A rebuild always
    /// starts from the raw events, never from a previous aggregate.
    pub fn reset(&self) -> Result<(), StatsError> {
        self.conn.execute_batch(
            "DROP TABLE IF EXISTS sessions; DROP TABLE IF EXISTS requests; \
             DROP TABLE IF EXISTS blocks; DROP TABLE IF EXISTS responses; \
             DROP TABLE IF EXISTS tools; DROP TABLE IF EXISTS compactions; \
             DROP TABLE IF EXISTS breaks; DROP TABLE IF EXISTS econ_rounds; \
             DROP TABLE IF EXISTS receipts;",
        )?;
        self.conn.execute_batch(SCHEMA)?;
        Ok(())
    }
}

// ---------------------------------------------------------------------------
// W40 T4 — the aggregate figures the per-session ceiling is measured against.
// The row cap is nowhere here: a session's rows are each small, and it is the
// *sum* over the session that has to be bounded
// (`docs/reviews/opencode-storage-postmortem.md` §2, "Bound the aggregate, not
// the row"). The collector that consumes these is `retain`.
// ---------------------------------------------------------------------------

/// The tables a session's payload is measured over, with the column that names
/// the session and the text columns whose bytes are summed.
///
/// The instrument is the postmortem's own — `SUM(LENGTH(data))` per table,
/// §1 M2 — generalised from one JSON column to the typed columns, with
/// `CAST(… AS BLOB)` so `LENGTH` counts **bytes** and not characters. Integer
/// columns are excluded: they are a bounded width per row and the postmortem's
/// figure is the content, so this is a lower bound on the space the rows
/// occupy and is labelled as one. The file's own figure is
/// [`StoreBytes::file_bytes`], which is never substituted for it.
///
/// `receipts` is measured but never deleted: a cost receipt is money evidence,
/// and no storage ceiling decides what money evidence survives
/// (`docs/DIAGNOSTICS.md` §2.5, "receipts MUST store the rate-table version").
const SESSION_PAYLOAD: &[(&str, &str, &[&str])] = &[
    ("sessions", "session", &["model", "provider"]),
    ("requests", "session", &["request_hash"]),
    (
        "blocks",
        "session",
        &["kind", "source", "cache_status", "prefix_hash", "block_id"],
    ),
    ("responses", "session", &["rate_version", "source"]),
    ("tools", "session", &["name", "args_digest", "error_class"]),
    ("compactions", "session", &["trigger", "boundary_id"]),
    (
        "breaks",
        "session",
        &["cause", "rate_version", "provenance"],
    ),
    ("receipts", "session", &["receipt_id", "rate_version"]),
];

/// The tables a collected session's rows are deleted from, in the same order as
/// [`SESSION_PAYLOAD`]. Everything in [`SESSION_PAYLOAD`] except `receipts`:
/// a per-session byte or age ceiling is a storage decision, and a money receipt
/// is not storage. The receipt rows stay and are named in the settlement's
/// [`retain::Settlement::receipts_retained`].
const SESSION_ROWS_DELETED: &[(&str, &str)] = &[
    ("sessions", "session"),
    ("requests", "session"),
    ("blocks", "session"),
    ("responses", "session"),
    ("tools", "session"),
    ("compactions", "session"),
    ("breaks", "session"),
];

/// A database file's own page accounting — the three `PRAGMA`s that decide
/// whether a `VACUUM` can reclaim anything at all.
///
/// `free_pages` is the postmortem's M1 measurement: on the 4.14 GB OpenCode
/// fixture `freelist_count` was 1 of 1,084,813 pages, so every page was live
/// and `VACUUM` alone reclaimed nothing. A reclaim that does not report this
/// number first has not shown that the delete came first.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct StoreBytes {
    pub page_size: u64,
    pub page_count: u64,
    pub free_pages: u64,
}

impl StoreBytes {
    /// The file's size in bytes as SQLite accounts it.
    pub fn file_bytes(&self) -> u64 {
        self.page_size.saturating_mul(self.page_count)
    }

    /// The bytes a `VACUUM` could hand back, which is zero while every page is
    /// live.
    pub fn reclaimable_bytes(&self) -> u64 {
        self.page_size.saturating_mul(self.free_pages)
    }

    /// The page accounting of a database file, read through a connection opened
    /// **read-only** (`SQLITE_OPEN_READ_ONLY`): this is the reader the
    /// postmortem's fixture is opened with, and it cannot write.
    pub fn read(path: &Path) -> Result<Self, StatsError> {
        let conn = Connection::open_with_flags(path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)?;
        Self::of(&conn)
    }

    /// The page accounting of an open connection.
    pub fn of(conn: &Connection) -> Result<Self, StatsError> {
        Ok(Self {
            page_size: pragma_u64(conn, "page_size")?,
            page_count: pragma_u64(conn, "page_count")?,
            free_pages: pragma_u64(conn, "freelist_count")?,
        })
    }
}

/// The one payload expression every per-session reader uses, so the figure, the
/// per-table breakdown and the query plan cannot drift apart.
///
/// Each term is `COALESCE(LENGTH(CAST(col AS BLOB)), 0)`, and the `COALESCE` is
/// load-bearing rather than defensive: a plain `+` over a row with a `NULL`
/// column (`prefix_hash` and `source` are both nullable) yields `NULL`, `SUM`
/// over `NULL` rows is `NULL`, and an outer `COALESCE` then reports **0 bytes
/// for a populated table**. An absent value holds no text, so it contributes
/// zero bytes — a measurement of the content, labelled as a lower bound on the
/// space the rows occupy, and not a claim about the record header.
fn payload_query(table: &str, key: &str, columns: &[&str]) -> String {
    let sum = columns
        .iter()
        .map(|column| format!("COALESCE(LENGTH(CAST({column} AS BLOB)), 0)"))
        .collect::<Vec<_>>()
        .join(" + ");
    format!("SELECT COALESCE(SUM({sum}), 0) FROM {table} WHERE {key} = ?1")
}

fn pragma_u64(conn: &Connection, name: &str) -> Result<u64, StatsError> {
    let value: i64 = conn.query_row(&format!("PRAGMA {name}"), [], |row| row.get(0))?;
    u64::try_from(value).map_err(|_| {
        StatsError::Store(format!(
            "PRAGMA {name} returned {value}, which is not a byte or page count"
        ))
    })
}

impl StatsStore {
    /// The page accounting of this open store.
    pub fn store_bytes(&self) -> Result<StoreBytes, StatsError> {
        StoreBytes::of(&self.conn)
    }

    /// Every session id the store holds, in primary-key order.
    pub fn sessions(&self) -> Result<Vec<String>, StatsError> {
        let mut stmt = self
            .conn
            .prepare("SELECT session FROM sessions ORDER BY session")?;
        let rows = stmt.query_map([], |row| row.get::<_, String>(0))?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row?);
        }
        Ok(out)
    }

    /// One session's payload in bytes: the summed `LENGTH(CAST(… AS BLOB))` of
    /// the text columns in every row naming that session, over
    /// [`SESSION_PAYLOAD`]. A session the store does not hold is `0` —
    /// *measured*, not unknown, because the queries that produced the `0` read
    /// every row of every table.
    ///
    /// Cost: one indexed range scan per table, so `O(T · (log n + r))` with `T`
    /// tables in [`SESSION_PAYLOAD`] and `r` the session's rows in the widest of
    /// them — `T` is a constant (8) and each scan is a `SEARCH … USING` on the
    /// primary-key index, never a `SCAN`, which the generated control asserts
    /// from SQLite's own `EXPLAIN QUERY PLAN`. One `prepare` per call.
    pub fn session_payload_bytes(&self, session: &str) -> Result<u64, StatsError> {
        let mut total: u64 = 0;
        for (table, key, columns) in SESSION_PAYLOAD {
            let query = payload_query(table, key, columns);
            let bytes: i64 = self
                .conn
                .query_row(&query, params![session], |row| row.get(0))?;
            total = total.saturating_add(u64::try_from(bytes).map_err(|_| {
                StatsError::Store(format!(
                    "{table}.{key} for {session} summed a negative byte count"
                ))
            })?);
        }
        Ok(total)
    }

    /// The per-table byte sums behind [`StatsStore::session_payload_bytes`], so a
    /// refusal can name the table that holds the bulk. Same cost: one indexed
    /// scan per table.
    pub fn session_payload_by_table(
        &self,
        session: &str,
    ) -> Result<BTreeMap<String, u64>, StatsError> {
        let mut out = BTreeMap::new();
        for (table, key, columns) in SESSION_PAYLOAD {
            let query = payload_query(table, key, columns);
            let bytes: i64 = self
                .conn
                .query_row(&query, params![session], |row| row.get(0))?;
            out.insert(
                (*table).to_string(),
                u64::try_from(bytes).map_err(|_| {
                    StatsError::Store(format!(
                        "{table}.{key} for {session} summed a negative byte count"
                    ))
                })?,
            );
        }
        Ok(out)
    }

    /// The query plan SQLite chooses for one session's payload scan, as
    /// `EXPLAIN QUERY PLAN` reports it. A collector that reads every row of
    /// every table once per session is `O(sessions · rows)`, which is the
    /// unbounded cost the ceiling is meant to bound; this is how the control
    /// shows the plan is an index search.
    pub fn session_payload_plan(&self, session: &str) -> Result<Vec<String>, StatsError> {
        let (table, key, columns) = SESSION_PAYLOAD
            .iter()
            .find(|(name, _, _)| *name == "requests")
            .ok_or_else(|| StatsError::Store("the requests table is not measured".into()))?;
        let query =
            payload_query(table, key, columns).replacen("SELECT ", "EXPLAIN QUERY PLAN SELECT ", 1);
        let mut stmt = self.conn.prepare(&query)?;
        let mut rows = stmt.query(params![session])?;
        let mut out = Vec::new();
        while let Some(row) = rows.next()? {
            out.push(row.get::<_, String>(3)?);
        }
        Ok(out)
    }

    /// Delete the named sessions' rows from every table in
    /// [`SESSION_ROWS_DELETED`], in one transaction, and report how many rows
    /// each table lost keyed by table name. The `sessions` row itself goes
    /// first within the transaction, so a store that is only partly deleted
    /// cannot claim a session it has no rows for; a failure rolls the whole
    /// transaction back and is returned, never swallowed.
    ///
    /// Cost: one indexed range scan per table per session, so
    /// `O(T · sessions · (log n + r))`, inside one transaction.
    pub fn delete_sessions(
        &self,
        sessions: &[String],
    ) -> Result<BTreeMap<String, u64>, StatsError> {
        let mut removed = BTreeMap::new();
        if sessions.is_empty() {
            return Ok(removed);
        }
        let tx = self.conn.unchecked_transaction()?;
        for session in sessions {
            for (table, key) in SESSION_ROWS_DELETED {
                let query = format!("DELETE FROM {table} WHERE {key} = ?1");
                let gone = tx.execute(&query, params![session])?;
                if gone > 0 {
                    *removed.entry((*table).to_string()).or_insert(0) += gone as u64;
                }
            }
        }
        tx.commit()?;
        Ok(removed)
    }

    /// The cost receipt rows a delete of these sessions leaves in place, keyed
    /// by receipt id. A ceiling does not decide what money evidence survives,
    /// so the collector reports what it kept instead of deleting it.
    pub fn receipts_retained(&self, sessions: &[String]) -> Result<Vec<String>, StatsError> {
        let mut kept = Vec::new();
        for session in sessions {
            let mut stmt = self.conn.prepare(
                "SELECT receipt_id FROM receipts WHERE session = ?1 ORDER BY receipt_id",
            )?;
            let rows = stmt.query_map(params![session], |row| row.get::<_, String>(0))?;
            for row in rows {
                kept.push(row?);
            }
        }
        Ok(kept)
    }
}

/// Split a model reference into `(provider, model)` when it is written
/// `provider/model` (the wire spelling of `model_switch.new`), else `(None,
/// reference)`.
fn model_ref_parts(model: &str) -> (Option<&str>, &str) {
    match model.split_once('/') {
        Some((provider, rest)) if !provider.is_empty() && !rest.is_empty() => {
            (Some(provider), rest)
        }
        _ => (None, model),
    }
}

/// The model reference in effect for each request, derived from the raw events.
///
/// The session (`session_started`) or stream dispatch model seeds a session;
/// every `model_switch` event advances it from its `new` reference (tolerating
/// the review's `to` spelling). A request-scoped event's own `model` field
/// overrides the stream value, so a request before and a request after a
/// mid-session switch keep their own identities. Keyed by
/// `(session, turn, attempt)`; `docs/DIAGNOSTICS.md` §2.5 `model_switch`.
pub fn request_models(events: &[RawEvent]) -> BTreeMap<(String, u64, u64), String> {
    use serde_json::Value;

    let mut ordered: Vec<&RawEvent> = events.iter().collect();
    ordered.sort_by_key(|e| e.seq);

    let mut current: BTreeMap<String, String> = BTreeMap::new();
    let mut explicit: BTreeMap<(String, u64, u64), String> = BTreeMap::new();
    let mut in_effect: BTreeMap<(String, u64, u64), String> = BTreeMap::new();

    for e in ordered {
        let Some(session) = e.session.clone() else {
            continue;
        };
        match e.kind.as_str() {
            "session_started" | "stream_dispatch" => {
                if let Some(model) = &e.model {
                    current.insert(session.clone(), model.clone());
                }
            }
            "model_switch" => {
                let new = e
                    .value
                    .get("new")
                    .and_then(Value::as_str)
                    .or_else(|| e.value.get("to").and_then(Value::as_str));
                if let Some(model) = new {
                    current.insert(session.clone(), model.to_string());
                }
            }
            _ => {}
        }
        if !matches!(e.kind.as_str(), "request" | "prompt_block" | "response") {
            continue;
        }
        let key = (
            session.clone(),
            e.turn.unwrap_or(0),
            e.value.get("attempt").and_then(Value::as_u64).unwrap_or(1),
        );
        if let Some(model) = &e.model {
            explicit.insert(key, model.clone());
        } else if let Some(model) = current.get(&session) {
            in_effect.entry(key).or_insert_with(|| model.clone());
        }
    }
    let mut out = in_effect;
    out.extend(explicit);
    out
}

/// Rebuild the store from raw events. Input order is irrelevant: rows are
/// keyed and inserted in `seq` order, so the canonical dump is identical for
/// any permutation of the same events.
pub fn rebuild(
    store: &StatsStore,
    events: &[RawEvent],
    rates: &RateRegistry,
) -> Result<RebuildReport, StatsError> {
    store.reset()?;
    let mut sorted: Vec<RawEvent> = events.to_vec();
    sorted.sort_by_key(|e| e.seq);

    let mut report = RebuildReport::default();
    let tx = store.conn.unchecked_transaction()?;

    // Sessions and their model identity.
    let mut sessions: BTreeMap<String, (Option<String>, Option<String>)> = BTreeMap::new();
    for e in &sorted {
        if let Some(session) = &e.session {
            let entry = sessions.entry(session.clone()).or_default();
            if e.model.is_some() {
                entry.0 = e.model.clone();
            }
            if e.provider.is_some() {
                entry.1 = e.provider.clone();
            }
        }
    }
    for (session, (model, provider)) in &sessions {
        tx.execute(
            "INSERT OR REPLACE INTO sessions(session, model, provider) VALUES(?1, ?2, ?3)",
            params![session, model, provider],
        )?;
        report.sessions += 1;
    }

    // Per-(session,turn) ordinal counters for the tool/compaction rows.
    let mut tool_ordinal: BTreeMap<(String, u64), i64> = BTreeMap::new();
    let mut compaction_ordinal: BTreeMap<(String, u64), i64> = BTreeMap::new();

    let mut responses: Vec<ResponseRow> = Vec::new();
    let mut rate_versions: BTreeMap<(String, u64, u64), Option<String>> = BTreeMap::new();

    // Per-request model identity, so a mid-session switch costs each response
    // at its own model instead of the session's last-wins value.
    let model_of = request_models(&sorted);

    // T1's composition-sum property runs on the live rebuild, not only in
    // tests: when the request declares a prompt total, the block buckets MUST
    // sum to it (an unknown block makes the total estimated, so the check
    // cannot fire — unknown ≠ zero).
    let request_totals: BTreeMap<(String, u64, u64), i64> = sorted
        .iter()
        .filter_map(RequestRow::from_event)
        .filter_map(|r| {
            r.prompt_tokens
                .map(|total| ((r.session, r.turn, r.attempt), total))
        })
        .collect();
    if !request_totals.is_empty() {
        let block_rows: Vec<PromptBlockRow> = sorted
            .iter()
            .filter_map(PromptBlockRow::from_event)
            .collect();
        let mut compositions = compositions_from_rows(&block_rows);
        for composition in &mut compositions {
            if let Some(total) = request_totals.get(&(
                composition.session.clone(),
                composition.turn,
                composition.attempt,
            )) {
                composition.request_total = Some(*total);
            }
            composition.verify_sum()?;
        }
    }

    for e in &sorted {
        if let Some(row) = RequestRow::from_event(e) {
            tx.execute(
                "INSERT OR REPLACE INTO requests(session, turn, attempt, request_hash, \
                 queue_ms, ttft_ms, stream_ms) VALUES(?1,?2,?3,?4,?5,?6,?7)",
                params![
                    row.session,
                    row.turn as i64,
                    row.attempt as i64,
                    row.request_hash,
                    row.queue_ms,
                    row.ttft_ms,
                    row.stream_ms
                ],
            )?;
            report.requests += 1;
            continue;
        }
        if let Some(row) = PromptBlockRow::from_event(e) {
            tx.execute(
                "INSERT OR REPLACE INTO blocks(session, turn, attempt, idx, kind, tokens, \
                 source, bytes, cache_status, prefix_hash, block_id) \
                 VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11)",
                params![
                    row.session,
                    row.turn as i64,
                    row.attempt as i64,
                    row.index,
                    row.kind.as_str(),
                    row.tokens,
                    row.tokens_source().as_str(),
                    row.bytes,
                    row.cache_status.as_str(),
                    row.prefix_hash,
                    row.block_id,
                ],
            )?;
            report.blocks += 1;
            continue;
        }
        if let Some(row) = ResponseRow::from_event(e) {
            rate_versions.insert(
                (row.session.clone(), row.turn, row.attempt),
                row.rate_version.clone(),
            );
            responses.push(row);
            continue;
        }
        if let Some(row) = ToolRow::from_event(e) {
            let key = (row.session.clone(), row.turn);
            let ordinal = tool_ordinal.entry(key).or_insert(0);
            tx.execute(
                "INSERT OR REPLACE INTO tools(session, turn, ordinal, name, args_digest, \
                 duration_us, output_bytes, output_tokens, ok, error_class) \
                 VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10)",
                params![
                    row.session,
                    row.turn as i64,
                    *ordinal,
                    row.name,
                    row.args_digest,
                    row.duration_us,
                    row.output_bytes,
                    row.output_tokens,
                    row.ok as i64,
                    row.error_class
                ],
            )?;
            *ordinal += 1;
            report.tools += 1;
            continue;
        }
        if let Some(row) = CompactionRow::from_event(e) {
            let key = (row.session.clone(), row.turn);
            let ordinal = compaction_ordinal.entry(key).or_insert(0);
            tx.execute(
                "INSERT OR REPLACE INTO compactions(session, turn, ordinal, trigger, \
                 boundary_id, tokens_before, tokens_after, saved, cache_break) \
                 VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9)",
                params![
                    row.session,
                    row.turn as i64,
                    *ordinal,
                    row.trigger,
                    row.boundary_id,
                    row.tokens_before,
                    row.tokens_after,
                    row.saved,
                    row.cache_break as i64
                ],
            )?;
            *ordinal += 1;
            report.compactions += 1;
        }
    }

    // Responses: recompute cost when possible, refuse otherwise.
    for row in &responses {
        let tokens = TokenCounts {
            input: row.input.unwrap_or(0),
            output: row.output.unwrap_or(0),
            reasoning: row.reasoning.unwrap_or(0),
            cache_read: row.cache_read.unwrap_or(0),
            cache_write: row.cache_write.unwrap_or(0),
        };
        let key = (row.session.clone(), row.turn, row.attempt);
        let model = model_of
            .get(&key)
            .cloned()
            .or_else(|| sessions.get(&row.session).and_then(|(m, _)| m.clone()));
        let session_provider = sessions.get(&row.session).and_then(|(_, p)| p.clone());
        let computed = match (session_provider.as_deref(), model.as_deref()) {
            (Some(provider), Some(model)) if row.rate_version.is_some() => {
                let (prefix_provider, model_name) = model_ref_parts(model);
                rates
                    .cost(
                        prefix_provider.unwrap_or(provider),
                        model_name,
                        &row.session,
                        row.turn,
                        row.rate_version.as_deref(),
                        &tokens,
                    )
                    .ok()
            }
            _ => None,
        };
        // Cost: the schema `cost.usd` is authoritative and validated against
        // the recomputation; the non-schema `cost_micro_usd` is ignored (it
        // cannot be validated); with neither, the recomputation stands as
        // `estimated`. A cost this rebuild computed is never displayed as
        // `provider_reported` (`docs/DIAGNOSTICS.md` §0.2–0.3).
        let (cost, source, disagrees) = if let Some(reported) = row.schema_cost_micro_usd {
            let disagrees = computed.is_some_and(|c| c != reported);
            if disagrees {
                report.cost_disagreements += 1;
            }
            (Some(reported), row.source, disagrees)
        } else {
            (computed, Provenance::Estimated, false)
        };
        if row.cost_micro_usd.is_some() {
            report.unverified_cost_ignored += 1;
        }
        if cost.is_none() {
            report.cost_refused += 1;
        }
        tx.execute(
            "INSERT OR REPLACE INTO responses(session, turn, attempt, in_tokens, out_tokens, \
             reasoning_tokens, cache_read, cache_write, cost_micro_usd, rate_version, source, \
             cost_disagrees) \
             VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12)",
            params![
                row.session,
                row.turn as i64,
                row.attempt as i64,
                row.input,
                row.output,
                row.reasoning,
                row.cache_read,
                row.cache_write,
                cost,
                row.rate_version,
                source.as_str(),
                disagrees as i64
            ],
        )?;
        report.responses += 1;
    }

    // Derived cache breaks.
    let break_rows = derive_breaks(&sorted);
    // The session provider is the fallback when a model reference is bare.
    let session_provider: BTreeMap<String, Option<String>> = sessions
        .iter()
        .map(|(session, (_, provider))| (session.clone(), provider.clone()))
        .collect();
    for row in &break_rows {
        let provider = session_provider.get(&row.session).cloned().unwrap_or(None);
        let priced = price_break_row(row, provider.as_deref(), rates);
        // An unpriced break is refused: `NULL` cost, no `provenance` claim, and
        // a count. It is never shown as a counterfactual zero.
        let provenance = priced.as_ref().map(|_| Provenance::Counterfactual.as_str());
        if priced.is_none() {
            report.breaks_refused += 1;
        }
        tx.execute(
            "INSERT OR REPLACE INTO breaks(session, turn, attempt, cause, \
             shared_prefix_len, changed_suffix_tokens, cost_micro_usd, rate_version, provenance) \
             VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9)",
            params![
                row.session,
                row.turn as i64,
                row.attempt as i64,
                row.cause.as_str(),
                row.shared_prefix_len as i64,
                row.changed_suffix_tokens,
                priced
                    .as_ref()
                    .map(|p| p.cost_micro_usd)
                    .or(row.cost_micro_usd),
                priced
                    .as_ref()
                    .map(|p| p.rate_version.clone())
                    .or(row.rate_version.clone()),
                provenance,
            ],
        )?;
        report.breaks += 1;
    }
    let _ = rate_versions;

    tx.commit()?;
    Ok(report)
}

fn price_break_row(
    row: &BreakRow,
    default_provider: Option<&str>,
    rates: &RateRegistry,
) -> Option<PricedBreak> {
    let version = row.rate_version.as_deref()?;
    let suffix = row.changed_suffix_tokens?;
    let (prefix_provider, model_name) = model_ref_parts(row.model.as_deref()?);
    let provider = prefix_provider.or(default_provider)?;
    let table = rates.get(provider, model_name, version)?;
    PricedBreak::price(table, row.cause, row.shared_prefix_len, suffix).ok()
}

/// Derive the cache breaks from the block projections, in deterministic
/// `(session, turn, attempt)` order.
pub fn derive_breaks(events: &[RawEvent]) -> Vec<BreakRow> {
    let rows: Vec<PromptBlockRow> = events
        .iter()
        .filter_map(PromptBlockRow::from_event)
        .collect();
    let compositions = compositions_from_rows(&rows);
    let rate_versions: BTreeMap<(String, u64, u64), Option<String>> = events
        .iter()
        .filter_map(ResponseRow::from_event)
        .map(|r| ((r.session.clone(), r.turn, r.attempt), r.rate_version))
        .collect();

    let model_of = request_models(events);

    let mut by_session: BTreeMap<String, Vec<Composition>> = BTreeMap::new();
    for c in compositions {
        by_session.entry(c.session.clone()).or_default().push(c);
    }

    let mut out = Vec::new();
    for (session, comps) in by_session {
        for pair in comps.windows(2) {
            let prev = &pair[0];
            let cur = &pair[1];
            let prev_ids = prev.block_ids();
            let cur_ids = cur.block_ids();
            let prev_model = model_of
                .get(&(session.clone(), prev.turn, prev.attempt))
                .cloned()
                .unwrap_or_default();
            let cur_model = model_of
                .get(&(session.clone(), cur.turn, cur.attempt))
                .cloned()
                .unwrap_or_default();
            let mut shared = shared_prefix_len(&prev_ids, &cur_ids);
            if prev_model != cur_model {
                // A model switch invalidates the whole prefix: no block
                // survives the change, so the changed suffix is the whole
                // train (W25 `admit_switch`; §2.5 highest priority).
                shared = 0;
            }
            let first_diff = if shared < cur.blocks.len() {
                Some(cur.blocks[shared].kind)
            } else {
                None
            };
            let prev_shape = shape_of(prev);
            let cur_shape = shape_of(cur);
            let mut cause =
                classify_change(&prev_shape, &cur_shape, &prev_model, &cur_model, first_diff);
            if cause == crate::stats::shape::BreakCause::ContentAppended
                && shared < prev.blocks.len()
            {
                // The frozen prefix hash is unchanged, but the tail did not
                // merely grow: `content_appended` means *only the tail grew*,
                // so an unchanged-hash tail rewrite is still an undeclared
                // rewrite (a break), never a free append.
                cause = crate::stats::shape::BreakCause::RewriteVersionChanged;
            }
            if !cause.is_break() {
                continue;
            }
            // Unknown ≠ zero: a suffix block with no token count makes the
            // suffix unknown, so the break refuses pricing rather than pricing
            // the known part and calling it the whole (`§0` "raw first").
            let changed_suffix_tokens: Option<i64> = {
                let suffix: Vec<Option<i64>> =
                    cur.blocks.iter().skip(shared).map(|b| b.tokens).collect();
                if suffix.iter().any(Option::is_none) {
                    None
                } else {
                    Some(suffix.iter().map(|t| t.unwrap_or(0)).sum())
                }
            };
            let rate_version = rate_versions
                .get(&(session.clone(), prev.turn, prev.attempt))
                .cloned()
                .flatten()
                .or_else(|| {
                    rate_versions
                        .get(&(session.clone(), cur.turn, cur.attempt))
                        .cloned()
                        .flatten()
                });
            out.push(BreakRow {
                session: session.clone(),
                turn: cur.turn,
                attempt: cur.attempt,
                cause,
                shared_prefix_len: shared,
                changed_suffix_tokens,
                cost_micro_usd: None,
                rate_version,
                provenance: Provenance::Counterfactual,
                model: (!prev_model.is_empty()).then_some(prev_model),
            });
        }
    }
    out
}

/// A frozen-prefix block is stable-first: it anchors the provider cache and
/// MUST NOT change when the append-only tail grows (`docs/DIAGNOSTICS.md` §2.5:
/// `content_appended` is "only the tail grew"). `History`/`ToolResult` (and
/// forward-compatible `Other`) are the append-only tail and are excluded.
fn is_frozen_prefix_kind(kind: BlockKind) -> bool {
    matches!(
        kind,
        BlockKind::System
            | BlockKind::Tools
            | BlockKind::Instructions
            | BlockKind::Memory
            | BlockKind::Skill
            | BlockKind::Summary
    )
}

fn shape_of(comp: &Composition) -> LocalPrefixShape {
    // Hash the stable-first blocks only, so a pure tail append is
    // tail-invariant and derives `content_appended` (not a priced rewrite).
    let frozen: Vec<String> = comp
        .blocks
        .iter()
        .filter(|b| is_frozen_prefix_kind(b.kind))
        .map(|b: &Block| b.block_id.clone())
        .collect();
    let last_prefix = prefix_hashes(&frozen).pop().unwrap_or_default();
    let first_id_of = |kind: BlockKind| -> String {
        comp.blocks
            .iter()
            .find(|b| b.kind == kind)
            .map(|b| b.block_id.clone())
            .unwrap_or_default()
    };
    let has_context = comp.blocks.iter().any(|b| {
        matches!(
            b.kind,
            BlockKind::Instructions | BlockKind::Memory | BlockKind::Skill
        )
    });
    let mut shape = LocalPrefixShape::new(
        &first_id_of(BlockKind::System),
        &first_id_of(BlockKind::Tools),
        &last_prefix,
    );
    if has_context {
        shape = shape.with_session_context(&first_id_of(BlockKind::Instructions));
    }
    shape
}

impl StatsStore {
    /// A canonical byte dump of every typed table: deterministic across
    /// rebuilds because every query orders by primary key and nulls are
    /// encoded explicitly.
    pub fn canonical_dump(&self) -> Result<Vec<u8>, StatsError> {
        let mut out = Vec::new();
        for (table, query) in DUMP_QUERIES {
            out.extend_from_slice(table.as_bytes());
            out.push(0x1e); // table separator
            let mut stmt = self.conn.prepare(query)?;
            let column_count = stmt.column_count();
            let mut rows = stmt.query([])?;
            while let Some(row) = rows.next()? {
                for i in 0..column_count {
                    let value = row.get_ref(i)?;
                    match value {
                        rusqlite::types::ValueRef::Null => out.push(0x00),
                        other => {
                            let s = value_ref_to_string(other);
                            out.push(0x01);
                            out.extend_from_slice(s.as_bytes());
                        }
                    }
                    out.push(0x1f); // column separator
                }
                out.push(b'\n');
            }
            out.push(0x1d); // table terminator
        }
        Ok(out)
    }
}

fn value_ref_to_string(value: rusqlite::types::ValueRef<'_>) -> String {
    use rusqlite::types::ValueRef;
    match value {
        ValueRef::Null => String::new(),
        ValueRef::Integer(i) => i.to_string(),
        ValueRef::Real(f) => f.to_string(),
        ValueRef::Text(t) => String::from_utf8_lossy(t).into_owned(),
        ValueRef::Blob(b) => crate::store::to_hex(b),
    }
}

#[cfg(test)]
mod tests;
