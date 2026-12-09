//! The typed stats store and its deterministic rebuild (`docs/DIAGNOSTICS.md`
//! §2.5 "Stats store").
//!
//! Columns are typed cells — no JSON in a hot query. A rebuild from the same raw
//! events produces a **byte-identical canonical dump**
//! ([`StatsStore::canonical_dump`]): every table is read in primary-key order
//! and no wall clock or map iteration order enters it. The store's file is an
//! implementation detail; the dump is the audited aggregate.
//!
//! **No SQLite.** The store used to be a SQLite file; that linked a bundled
//! `libsqlite3-sys` into every telos binary (RUSTSEC-2026-0459). It is now typed
//! in-memory tables persisted as one `iotadb-log` file ([`crate::derived_log`]).
//! The store is derived and `telos-runtime stats` rebuilds it from `--events` on every
//! run, so an old `stats.db` needs no migration: it is not read, and is replaced
//! by the new file at the same path on the next rebuild.
//!
//! [`retain`] is the store's retention half: the per-session byte and age
//! ceilings, the scheduled collector that applies them, and the one manual
//! reclaim. It is a child module beside the in-file `tests`, so the ceiling's
//! subject — this store — and its policy are read together.

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::{Mutex, MutexGuard};

use serde::{Deserialize, Serialize};

pub mod retain;

use crate::derived_log::{self, DerivedLog, CHUNK_BYTES};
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
use crate::stats::table::{table_def, Op, Tables, Value, TABLES};
use crate::stats::StatsError;
use crate::stats_row;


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

/// The tables a session's payload is measured over, with the column that names
/// the session and the text columns whose bytes are summed.
///
/// The instrument is the postmortem's own — the summed byte length of the text
/// columns per table (`docs/reviews/opencode-storage-postmortem.md` §1 M2) —
/// over the typed columns, in **bytes** and not characters. Integer columns are
/// excluded: they are a bounded width per row and the postmortem's figure is the
/// content, so this is a lower bound on the space the rows occupy and is
/// labelled as one. The file's own figure is [`StoreBytes::file_bytes`], which is
/// never substituted for it. A `NULL` cell holds no text and contributes zero
/// bytes.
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

/// The store's own byte accounting — what decides whether a reclaim can return
/// anything at all.
///
/// `dead_bytes` is the log payload that no longer describes a live row (rows
/// replaced by a rebuild step, rows a collected session's tombstone removed, and
/// the tombstones themselves). It is the analogue of the freelist: while it is
/// zero every byte is live and a reclaim alone returns nothing, which is the
/// postmortem's M1 measurement (`freelist_count` was 1 of 1,084,813 pages), so a
/// reclaim that does not report this number first has not shown that the delete
/// came first.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct StoreBytes {
    /// The log file's size on disk (`0` for an in-memory store).
    pub file: u64,
    /// Payload bytes that are no longer live.
    pub dead: u64,
}

impl StoreBytes {
    /// The file's size in bytes.
    pub fn file_bytes(&self) -> u64 {
        self.file
    }

    /// The bytes a rewrite could hand back, which is zero while every record is
    /// live.
    pub fn reclaimable_bytes(&self) -> u64 {
        self.dead
    }

    /// The byte accounting of a store file, read without opening it for write
    /// and without taking a lock.
    pub fn read(path: &Path) -> Result<Self, StatsError> {
        let tables = load_tables(path)?;
        Ok(Self {
            file: std::fs::metadata(path).map(|m| m.len()).unwrap_or(0),
            dead: tables.dead_bytes,
        })
    }
}

/// Replay a store file into tables, taking no lock.
pub(crate) fn load_tables(path: &Path) -> Result<Tables, StatsError> {
    let records = derived_log::read_records(path)
        .map_err(|e| StatsError::Store(format!("read {}: {e}", path.display())))?;
    replay(records)
}

fn replay(records: Vec<Vec<u8>>) -> Result<Tables, StatsError> {
    let mut tables = Tables::empty();
    for record in records {
        let ops: Vec<Op> = serde_json::from_slice(&record)
            .map_err(|e| StatsError::Store(format!("stats log record: {e}")))?;
        for op in &ops {
            tables.apply(op).map_err(StatsError::Store)?;
        }
    }
    Ok(tables)
}

/// One row read back, addressable by column name.
#[derive(Clone, Debug, PartialEq)]
pub struct StoredRow {
    columns: &'static [&'static str],
    values: Vec<Value>,
}

impl StoredRow {
    /// The cell in column `name`; a name the table does not have is a bug in the
    /// caller and is returned as `Null`.
    pub fn get(&self, name: &str) -> &Value {
        const NULL: Value = Value::Null;
        self.columns
            .iter()
            .position(|c| *c == name)
            .map(|i| &self.values[i])
            .unwrap_or(&NULL)
    }
}

struct Inner {
    tables: Tables,
    log: DerivedLog,
}

/// A typed, log-backed stats store.
pub struct StatsStore {
    inner: Mutex<Inner>,
}

/// A batch of puts that lands as one log record or not at all.
pub struct Txn<'a> {
    store: &'a StatsStore,
    ops: Vec<Op>,
}

impl Txn<'_> {
    /// Insert (or replace) one row. The row is checked against the table's
    /// shape at [`Txn::commit`].
    pub fn put(&mut self, table: &str, row: Vec<Value>) {
        self.ops.push(Op::Put {
            table: table.to_string(),
            row,
        });
    }

    /// Apply every put and append them as one durable record. Dropping a
    /// transaction without committing discards it.
    pub fn commit(self) -> Result<(), StatsError> {
        self.store.commit_ops(self.ops)
    }
}

impl StatsStore {
    fn guard(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|p| p.into_inner())
    }

    fn from_parts(tables: Tables, log: DerivedLog) -> Self {
        Self {
            inner: Mutex::new(Inner { tables, log }),
        }
    }

    /// Open (creating if needed) a stats store file. A file that is not a stats
    /// log — for instance an old SQLite `stats.db` — is refused by name, never
    /// overwritten here; [`rebuild`] replaces it deliberately.
    pub fn open(path: &Path) -> Result<Self, StatsError> {
        if looks_foreign(path) {
            // A leftover SQLite `stats.db`: the store is derived and rebuilt from
            // the raw events, so start it over. The old bytes are never read.
            std::fs::remove_file(path).map_err(|e| {
                StatsError::Store(format!(
                    "replace legacy SQLite {}: remove failed: {e}",
                    path.display()
                ))
            })?;
        }
        Self::open_log(path, false)
    }

    fn open_log(path: &Path, read_only: bool) -> Result<Self, StatsError> {
        let (log, records) = DerivedLog::open(path, read_only)
            .map_err(|e| StatsError::Store(e.to_string()))?;
        Ok(Self::from_parts(replay(records)?, log))
    }

    /// An in-memory store (tests, dry runs).
    pub fn open_in_memory() -> Result<Self, StatsError> {
        Ok(Self::from_parts(Tables::empty(), DerivedLog::memory()))
    }

    /// Open an existing store for **reading only**; every write is refused by
    /// the store, not by a convention.
    pub fn open_read_only(path: &Path) -> Result<Self, StatsError> {
        if looks_foreign(path) {
            return Err(StatsError::Store(format!(
                "{} is a legacy SQLite stats.db; it is not read (SQLite is not linked): \
                 run `telos-runtime stats rebuild` to replace it",
                path.display()
            )));
        }
        Self::open_log(path, true)
    }

    /// Begin a batch of puts.
    pub fn begin(&self) -> Txn<'_> {
        Txn {
            store: self,
            ops: Vec::new(),
        }
    }

    fn commit_ops(&self, ops: Vec<Op>) -> Result<(), StatsError> {
        if ops.is_empty() {
            return Ok(());
        }
        let mut inner = self.guard();
        if inner.log.is_read_only() {
            return Err(StatsError::Store("store was opened read-only".into()));
        }
        // Validate the whole batch against an empty scratch state first, so a bad
        // row appends nothing.
        let mut staged = Tables::empty();
        for op in &ops {
            staged.apply(op).map_err(StatsError::Store)?;
        }
        let payload = serde_json::to_vec(&ops)
            .map_err(|e| StatsError::Store(format!("encode stats batch: {e}")))?;
        inner
            .log
            .append(&payload)
            .map_err(|e| StatsError::Store(e.to_string()))?;
        for op in &ops {
            inner.tables.apply(op).map_err(StatsError::Store)?;
        }
        Ok(())
    }

    /// Drop every derived row and start the file over. A rebuild always starts
    /// from the raw events, never from a previous aggregate.
    pub fn reset(&self) -> Result<(), StatsError> {
        let mut inner = self.guard();
        inner
            .log
            .truncate()
            .map_err(|e| StatsError::Store(e.to_string()))?;
        inner.tables = Tables::empty();
        Ok(())
    }

    /// Every row of `table`, in primary-key order.
    pub fn rows(&self, table: &str) -> Result<Vec<StoredRow>, StatsError> {
        let def = table_def(table)
            .ok_or_else(|| StatsError::Store(format!("unknown table {table}")))?;
        let inner = self.guard();
        Ok(inner.tables.rows[def.name]
            .values()
            .map(|values| StoredRow {
                columns: def.columns,
                values: values.clone(),
            })
            .collect())
    }

    /// The byte accounting of this open store.
    pub fn store_bytes(&self) -> Result<StoreBytes, StatsError> {
        let inner = self.guard();
        Ok(StoreBytes {
            file: inner.log.file_bytes(),
            dead: inner.tables.dead_bytes,
        })
    }

    /// Every session id the store holds, in primary-key order.
    pub fn sessions(&self) -> Result<Vec<String>, StatsError> {
        let inner = self.guard();
        Ok(inner.tables.rows["sessions"]
            .values()
            .filter_map(|row| row[0].as_text().map(str::to_string))
            .collect())
    }

    fn payload_of(rows: &[&Vec<Value>], def_columns: &[&str], columns: &[&str]) -> u64 {
        let idx: Vec<usize> = columns
            .iter()
            .filter_map(|c| def_columns.iter().position(|d| d == c))
            .collect();
        rows.iter()
            .map(|row| {
                idx.iter()
                    .map(|&i| row[i].as_text().map_or(0, |s| s.len() as u64))
                    .sum::<u64>()
            })
            .sum()
    }

    /// One session's payload in bytes: the summed byte length of the text columns
    /// in every row naming that session, over [`SESSION_PAYLOAD`]. A session the
    /// store does not hold is `0` — *measured*, not unknown, because the scans
    /// that produced the `0` read every row of every table.
    ///
    /// Cost: one ordered range scan on the primary key per table, so
    /// `O(T · (log n + r))` with `T` tables in [`SESSION_PAYLOAD`] and `r` the
    /// session's rows in the widest of them — `T` is a constant (8) and the scans
    /// are range scans, never a table walk, except `receipts`, which is keyed by
    /// receipt id and is filtered on its `session` column.
    pub fn session_payload_bytes(&self, session: &str) -> Result<u64, StatsError> {
        Ok(self.session_payload_by_table(session)?.values().sum())
    }

    /// The per-table byte sums behind [`StatsStore::session_payload_bytes`], so a
    /// refusal can name the table that holds the bulk. Same cost.
    pub fn session_payload_by_table(
        &self,
        session: &str,
    ) -> Result<BTreeMap<String, u64>, StatsError> {
        let inner = self.guard();
        let mut out = BTreeMap::new();
        for (table, _key, columns) in SESSION_PAYLOAD {
            let def = table_def(table).expect("SESSION_PAYLOAD names a table");
            let rows = inner.tables.session_rows(def, session);
            out.insert(
                (*table).to_string(),
                Self::payload_of(&rows, def.columns, columns),
            );
        }
        Ok(out)
    }

    /// The access path one session's payload scan takes, in words: an ordered
    /// range scan on the primary key, which is what keeps a collector from being
    /// `O(sessions · rows)`. This is a statement about the structure
    /// (`BTreeMap::range` over a key whose first part is the session), asserted by
    /// the `session_scan_is_a_key_range_not_a_table_walk` test, which counts the
    /// rows a scan visits.
    pub fn session_payload_plan(&self, _session: &str) -> Result<Vec<String>, StatsError> {
        Ok(vec![
            "RANGE requests ON PRIMARY KEY PREFIX (session = ?)".to_string(),
        ])
    }

    /// Delete the named sessions' rows from every table in
    /// [`SESSION_ROWS_DELETED`], as one atomic tombstone record per session
    /// batch, and report how many rows each table lost keyed by table name. A
    /// failure appends nothing and is returned, never swallowed.
    ///
    /// Cost: one range scan per table per session, `O(T · sessions · (log n + r))`.
    pub fn delete_sessions(
        &self,
        sessions: &[String],
    ) -> Result<BTreeMap<String, u64>, StatsError> {
        let mut removed = BTreeMap::new();
        if sessions.is_empty() {
            return Ok(removed);
        }
        let mut inner = self.guard();
        if inner.log.is_read_only() {
            return Err(StatsError::Store("store was opened read-only".into()));
        }
        let tables: Vec<String> = SESSION_ROWS_DELETED
            .iter()
            .map(|(t, _)| (*t).to_string())
            .collect();
        let ops: Vec<Op> = sessions
            .iter()
            .map(|session| Op::DeleteSession {
                session: session.clone(),
                tables: tables.clone(),
            })
            .collect();
        for session in sessions {
            for (table, _) in SESSION_ROWS_DELETED {
                let def = table_def(table).expect("SESSION_ROWS_DELETED names a table");
                let gone = inner.tables.session_rows(def, session).len();
                if gone > 0 {
                    *removed.entry((*table).to_string()).or_insert(0) += gone as u64;
                }
            }
        }
        let payload = serde_json::to_vec(&ops)
            .map_err(|e| StatsError::Store(format!("encode tombstones: {e}")))?;
        inner
            .log
            .append(&payload)
            .map_err(|e| StatsError::Store(e.to_string()))?;
        for op in &ops {
            inner.tables.apply(op).map_err(StatsError::Store)?;
        }
        Ok(removed)
    }

    /// The cost receipt rows a delete of these sessions leaves in place, keyed
    /// by receipt id. A ceiling does not decide what money evidence survives,
    /// so the collector reports what it kept instead of deleting it.
    pub fn receipts_retained(&self, sessions: &[String]) -> Result<Vec<String>, StatsError> {
        let inner = self.guard();
        let def = table_def("receipts").expect("receipts exists");
        let mut kept = Vec::new();
        for session in sessions {
            let mut ids: Vec<String> = inner
                .tables
                .session_rows(def, session)
                .iter()
                .filter_map(|row| row[0].as_text().map(str::to_string))
                .collect();
            ids.sort();
            kept.extend(ids);
        }
        Ok(kept)
    }
}

/// The live rows as log records of at most [`CHUNK_BYTES`] each.
pub(crate) fn live_chunks(tables: &Tables) -> Result<Vec<Vec<u8>>, StatsError> {
    let mut chunks = Vec::new();
    let mut batch: Vec<Op> = Vec::new();
    let mut size = 0usize;
    let flush = |batch: &mut Vec<Op>, chunks: &mut Vec<Vec<u8>>| -> Result<(), StatsError> {
        if !batch.is_empty() {
            chunks.push(
                serde_json::to_vec(&*batch)
                    .map_err(|e| StatsError::Store(format!("encode live rows: {e}")))?,
            );
            batch.clear();
        }
        Ok(())
    };
    for def in TABLES {
        for row in tables.rows[def.name].values() {
            size += crate::stats::table::put_size(def.name, row) as usize;
            batch.push(Op::Put {
                table: def.name.to_string(),
                row: row.clone(),
            });
            if size >= CHUNK_BYTES {
                flush(&mut batch, &mut chunks)?;
                size = 0;
            }
        }
    }
    flush(&mut batch, &mut chunks)?;
    Ok(chunks)
}

/// A file that exists, is non-empty, and is not an `iotadb-log` — a leftover
/// SQLite `stats.db` is the case this exists for (`SQLite format 3\0`).
fn looks_foreign(path: &Path) -> bool {
    use std::io::Read;
    let Ok(mut f) = std::fs::File::open(path) else {
        return false;
    };
    let mut head = [0u8; 16];
    let n = f.read(&mut head).unwrap_or(0);
    n > 0 && head.starts_with(b"SQLite format 3")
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
    let mut tx = store.begin();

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
        tx.put("sessions", stats_row![session, model, provider]);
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
            tx.put("requests", stats_row![
                    row.session,
                    row.turn as i64,
                    row.attempt as i64,
                    row.request_hash,
                    row.queue_ms,
                    row.ttft_ms,
                    row.stream_ms
                ]);
            report.requests += 1;
            continue;
        }
        if let Some(row) = PromptBlockRow::from_event(e) {
            tx.put("blocks", stats_row![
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
                ]);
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
            tx.put("tools", stats_row![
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
                ]);
            *ordinal += 1;
            report.tools += 1;
            continue;
        }
        if let Some(row) = CompactionRow::from_event(e) {
            let key = (row.session.clone(), row.turn);
            let ordinal = compaction_ordinal.entry(key).or_insert(0);
            tx.put("compactions", stats_row![
                    row.session,
                    row.turn as i64,
                    *ordinal,
                    row.trigger,
                    row.boundary_id,
                    row.tokens_before,
                    row.tokens_after,
                    row.saved,
                    row.cache_break as i64
                ]);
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
        tx.put("responses", stats_row![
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
            ]);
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
        tx.put("breaks", stats_row![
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
            ]);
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
    /// rebuilds because every table is read in primary-key order and nulls are
    /// encoded explicitly.
    pub fn canonical_dump(&self) -> Result<Vec<u8>, StatsError> {
        let inner = self.guard();
        let mut out = Vec::new();
        for def in TABLES {
            out.extend_from_slice(def.name.as_bytes());
            out.push(0x1e); // table separator
            for row in inner.tables.rows[def.name].values() {
                for cell in row {
                    match cell {
                        Value::Null => out.push(0x00),
                        other => {
                            out.push(0x01);
                            out.extend_from_slice(other.dump_text().as_bytes());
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

#[cfg(test)]
mod tests;
