//! W40 T4 — the session store's **aggregate** ceiling and the scheduled
//! collector that applies it (`docs/reviews/opencode-storage-postmortem.md` §2
//! "Bound the aggregate, not the row" and row T4 of its §4 task list).
//!
//! # What is bounded, and what was already bounded
//!
//! The postmortem's mechanism M2 is a per-row cap: OpenCode truncates a tool
//! output at 50 KiB and, on its own measurement, 84,989 tool parts averaged
//! 12,799 B — every one under the cap, 1.09 GB inline. A row cap is the right
//! shape and intent has its own ([`crate::stats::sqlite::SESSION_PAYLOAD`] is
//! measured against typed columns; the agent's own row cap is the spill
//! threshold in `telos-agent`). What M2 has no answer for is how many rows a
//! session may accumulate, so this module bounds the **sum**: a per-session byte
//! ceiling and an age ceiling, both applied by [`collect`].
//!
//! # The `FileRetention` pattern, and where each part lands
//!
//! The postmortem names `FileRetention.cleanup` as the collector already tested
//! in production on two paths, and adopts its semantics. Part by part:
//!
//! | `FileRetention.cleanup` | here |
//! |---|---|
//! | mtime-based selection | the **age ceiling**, on the caller's last-activity stamp per session |
//! | 8-way concurrent | **serial**: one store, one connection. The bounded unit is the table list, a constant |
//! | `Effect.ignore` on failure | a **named** failure per session, and a store-level error returned. Nothing is ignored |
//! | runs on a schedule | [`collect`] is the entry a scheduler calls. No thread is started here: a collector that owns a clock cannot be pinned by a fixture, and the schedule is the caller's |
//!
//! # The age arm's source, and why it is the caller's
//!
//! The derived store carries **no timestamp column** — `docs/DIAGNOSTICS.md`
//! §2.5 types every column, and none of them is a wall clock. The raw JSONL
//! does (`wall_unix_ms` per event), so the age arm takes the last-activity stamp
//! per session from the caller that read those events. A session with no stamp
//! is listed in [`Settlement::unmeasured_ages`] and is **never** collected on
//! the age arm: an age nobody could read is not a fresh one, and it is certainly
//! not an old one.
//!
//! # What the collector does not do
//!
//! - It does not call [`reclaim_idle`]. Delete and reclaim are separate acts: the
//!   postmortem's M1 measured `freelist_count = 1` of 1,084,813 pages, so a
//!   `VACUUM` with nothing deleted reclaims nothing, and the delete is the
//!   ceiling's decision while the reclaim is the operator's.
//! - It does not delete a cost receipt. [`super::StatsStore::receipts_retained`]
//!   reports what a delete leaves behind instead.
//! - It does not start a thread, take a lock, or read a clock. `now_ms` is a
//!   parameter, so every arm is pinned by a fixture rather than by the wall.

use std::collections::BTreeMap;
use std::fmt;
use std::path::Path;

use super::{StatsError, StatsStore, StoreBytes};

/// The two ceilings, and the shipped numbers.
///
/// **Both numbers are derived, not authoritative.** The byte ceiling is 20x the
/// mean per-session payload measured on the postmortem's fixture — 828,550 B
/// over 2,983 sessions, read-only on 2026-10-03 — and 7.7x below its largest
/// single session (128,531,697 B), so it refuses the extreme and admits the
/// typical. The age ceiling is the 30-day window
/// [`crate::memory::MEMORY_RETENTION_MS`] already uses, so the repository
/// carries one retention window rather than two; the fixture's own ages run
/// 0–99 days with a mean of 9, so it prunes the long tail and keeps the
/// ordinary case. The values are constants so the control can raise one and
/// watch the refusal disappear.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SessionCeiling {
    /// The ceiling on one session's summed payload bytes, over every table in
    /// [`super::SESSION_PAYLOAD`].
    pub max_session_bytes: u64,
    /// The ceiling on one session's age, in milliseconds since its last
    /// activity.
    pub max_age_ms: i64,
}

/// The shipped ceiling. `16 MiB` and 30 days; see [`SessionCeiling`].
pub const SESSION_CEILING: SessionCeiling = SessionCeiling {
    max_session_bytes: 16 * 1024 * 1024,
    max_age_ms: 30 * 24 * 60 * 60 * 1000,
};

/// Which of the two ceilings a session crossed. A closed set, so a refusal is
/// nameable and never a bare "too big".
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CeilingArm {
    Bytes,
    Age,
}

impl CeilingArm {
    /// The closed set's spelling, as it appears in a refusal or a settlement.
    pub fn reason_name(self) -> &'static str {
        match self {
            CeilingArm::Bytes => "bytes_above_ceiling",
            CeilingArm::Age => "age_above_ceiling",
        }
    }
}

impl fmt::Display for CeilingArm {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.reason_name())
    }
}

/// One session as the collector measured it. `age_ms` is `None` when the caller
/// supplied no last-activity stamp for it — the unmeasured case, which is not a
/// zero age.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Measured {
    pub session: String,
    pub payload_bytes: u64,
    pub age_ms: Option<i64>,
}

/// One session the ceiling collected, and the arm that named it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Collected {
    pub session: String,
    pub arm: CeilingArm,
    /// The session's payload as measured before the delete.
    pub payload_bytes: u64,
    /// Its age, or `None` when unmeasured.
    pub age_ms: Option<i64>,
    /// Rows deleted, keyed by table name.
    pub rows_deleted: BTreeMap<String, u64>,
}

/// What one [`collect`] pass did, in figures.
///
/// `before` and `after_delete` are both [`StoreBytes`] readings of the same open
/// store, and they are usually **equal**: deleting rows frees pages into the
/// freelist, and the file does not shrink until a `VACUUM`. That equality is the
/// evidence for the postmortem's M1 ordering, and it is why
/// [`Settlement::reclaimable_bytes`] is reported beside them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Settlement {
    /// The store's page accounting when the pass started.
    pub before: StoreBytes,
    /// The store's page accounting after the deletes, before any `VACUUM`.
    pub after_delete: StoreBytes,
    /// How many sessions the pass measured.
    pub measured: usize,
    /// The sessions the ceiling collected.
    pub collected: Vec<Collected>,
    /// Sessions with no last-activity stamp: named, never aged, never collected
    /// on the age arm.
    pub unmeasured_ages: Vec<String>,
    /// Cost receipt ids a delete left in place.
    pub receipts_retained: Vec<String>,
    /// Sessions refused on the byte arm, named with the measurement. Not
    /// deleted — a refusal is a decision, and the caller acts on it.
    pub refused: Vec<Refused>,
}

impl Settlement {
    /// The bytes [`reclaim_idle`] would return after this pass, measured as the
    /// freelist the deletes left behind.
    pub fn reclaimable_bytes(&self) -> u64 {
        self.after_delete.reclaimable_bytes()
    }

    /// The sessions this pass collected, by name.
    pub fn collected_sessions(&self) -> Vec<&str> {
        self.collected.iter().map(|c| c.session.as_str()).collect()
    }
}

/// A session the collector refused, with the arm and the measurement.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Refused {
    pub session: String,
    pub arm: CeilingArm,
    pub payload_bytes: u64,
    pub age_ms: Option<i64>,
    pub ceiling: u64,
}

impl fmt::Display for Refused {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match (self.arm, self.age_ms) {
            (CeilingArm::Bytes, _) => write!(
                f,
                "{}: session `{}` is {} B over the {} B ceiling",
                self.arm.reason_name(),
                self.session,
                self.payload_bytes.saturating_sub(self.ceiling),
                self.ceiling
            ),
            (CeilingArm::Age, Some(age_ms)) => write!(
                f,
                "{}: session `{}` is {} ms over the {} ms ceiling",
                self.arm.reason_name(),
                self.session,
                age_ms - self.ceiling as i64,
                self.ceiling
            ),
            // The collector never builds this arm without a measured age, and a
            // refusal with no age names the absence rather than reading it as zero.
            (CeilingArm::Age, None) => write!(
                f,
                "{}: session `{}` has no measured age and the {} ms ceiling cannot be read \
                 against it",
                self.arm.reason_name(),
                self.session,
                self.ceiling
            ),
        }
    }
}

/// Measure every session in the store against the two ceilings, without
/// deleting anything.
///
/// `ages` is the caller's last-activity stamp per session in milliseconds since
/// the epoch; a session absent from it is [`Measured::age_ms`] `None`. `now_ms`
/// is the same clock the caller's stamps come from.
///
/// Cost: one indexed range scan per table per session — `O(sessions · T · r)`,
/// `T` the constant table count and `r` the widest session — and no writes.
pub fn measure(
    store: &StatsStore,
    ages: &BTreeMap<String, i64>,
    now_ms: i64,
) -> Result<Vec<Measured>, StatsError> {
    let mut out = Vec::new();
    for session in store.sessions()? {
        let payload_bytes = store.session_payload_bytes(&session)?;
        let age_ms = ages.get(&session).map(|last| now_ms - last);
        out.push(Measured {
            session,
            payload_bytes,
            age_ms,
        });
    }
    Ok(out)
}

/// The collector: one pass of the two ceilings over one store, and the
/// settlement that reports what it did.
///
/// A session is **collected** when its payload exceeds
/// [`SessionCeiling::max_session_bytes`] or its measured age exceeds
/// [`SessionCeiling::max_age_ms`]. An unmeasured age is never collected on the
/// age arm and is listed in [`Settlement::unmeasured_ages`]. Every delete of
/// every collected session is one transaction: either the session's rows are
/// gone or none of them are, and the page accounting is read before and after so
/// the caller can see the freelist the delete produced.
///
/// A ceiling of zero is not a ceiling: a store measured with
/// `max_session_bytes = 0` would collect every session that has a row, which is
/// the whole store. [`SessionCeiling::is_admitting`] is the guard, and
/// [`collect`] returns [`CeilingRefusal::NotACeiling`] rather than doing that.
///
/// Cost: [`measure`]'s cost, plus one transaction whose deletes are one indexed
/// range scan per table per collected session, `O(collected · T · r)`.
pub fn collect(
    store: &StatsStore,
    ages: &BTreeMap<String, i64>,
    now_ms: i64,
    ceiling: &SessionCeiling,
) -> Result<Settlement, CeilingRefusal> {
    if !ceiling.is_admitting() {
        return Err(CeilingRefusal::NotACeiling {
            max_session_bytes: ceiling.max_session_bytes,
            max_age_ms: ceiling.max_age_ms,
        });
    }
    let before = store.store_bytes().map_err(CeilingRefusal::Store)?;
    let measured = measure(store, ages, now_ms).map_err(CeilingRefusal::Store)?;

    let mut unmeasured_ages = Vec::new();
    let mut over = Vec::new();
    let mut refused = Vec::new();
    for m in &measured {
        if m.age_ms.is_none() {
            unmeasured_ages.push(m.session.clone());
        }
        let bytes = m.payload_bytes > ceiling.max_session_bytes;
        let age = m.age_ms.is_some_and(|age| age > ceiling.max_age_ms);
        // The byte arm is reported first when a session crosses both, so the
        // settlement names one reason per session and the order is fixed.
        let arm = if bytes {
            Some(CeilingArm::Bytes)
        } else if age {
            Some(CeilingArm::Age)
        } else {
            None
        };
        if let Some(arm) = arm {
            refused.push(Refused {
                session: m.session.clone(),
                arm,
                payload_bytes: m.payload_bytes,
                age_ms: m.age_ms,
                ceiling: match arm {
                    CeilingArm::Bytes => ceiling.max_session_bytes,
                    CeilingArm::Age => ceiling.max_age_ms.max(0) as u64,
                },
            });
            over.push(m.clone());
        }
    }
    unmeasured_ages.sort();
    refused.sort_by(|a, b| a.session.cmp(&b.session));

    let sessions: Vec<String> = over.iter().map(|m| m.session.clone()).collect();
    let receipts_retained = store
        .receipts_retained(&sessions)
        .map_err(CeilingRefusal::Store)?;
    let removed = store
        .delete_sessions(&sessions)
        .map_err(CeilingRefusal::Store)?;
    let after_delete = store.store_bytes().map_err(CeilingRefusal::Store)?;

    let mut collected = Vec::new();
    for m in &over {
        let arm = refused
            .iter()
            .find(|r| r.session == m.session)
            .map(|r| r.arm)
            .unwrap_or(CeilingArm::Bytes);
        let mut rows = removed.clone();
        rows.retain(|_, count| *count > 0);
        collected.push(Collected {
            session: m.session.clone(),
            arm,
            payload_bytes: m.payload_bytes,
            age_ms: m.age_ms,
            rows_deleted: rows,
        });
    }

    Ok(Settlement {
        before,
        after_delete,
        measured: measured.len(),
        collected,
        unmeasured_ages,
        receipts_retained,
        refused,
    })
}

impl SessionCeiling {
    /// Whether this ceiling bounds anything: both arms positive. A zero arm is
    /// a number that every populated store crosses, which is not a ceiling.
    pub fn is_admitting(&self) -> bool {
        self.max_session_bytes > 0 && self.max_age_ms > 0
    }
}

/// The collector's own closed set of refusals, one sentence each. A `StatsError`
/// from the store arrives as [`CeilingRefusal::Store`]: the collector does not
/// translate a storage failure into a silent no-op.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CeilingRefusal {
    /// The store refused, or could not be read. The message is the store's.
    Store(StatsError),
    /// The ceiling bounds nothing: an arm is zero, so every populated store
    /// would be collected.
    NotACeiling {
        max_session_bytes: u64,
        max_age_ms: i64,
    },
    /// The reclaim was asked for on a store another connection is using. The
    /// exclusive lock is taken by measurement, not assumed.
    NotIdle { path: String, detail: String },
    /// A `VACUUM` was asked for with nothing deleted, so it would reclaim
    /// nothing. The postmortem's M1: `freelist_count = 1` of 1,084,813 pages.
    NothingToReclaim { path: String, free_pages: u64 },
}

impl CeilingRefusal {
    /// The closed set's spelling, as it appears in a diagnostic.
    pub fn reason_name(&self) -> &'static str {
        match self {
            CeilingRefusal::Store(_) => "store_refused",
            CeilingRefusal::NotACeiling { .. } => "not_a_ceiling",
            CeilingRefusal::NotIdle { .. } => "store_not_idle",
            CeilingRefusal::NothingToReclaim { .. } => "nothing_to_reclaim",
        }
    }
}

impl fmt::Display for CeilingRefusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            CeilingRefusal::Store(error) => write!(f, "store_refused: {error}"),
            CeilingRefusal::NotACeiling {
                max_session_bytes,
                max_age_ms,
            } => write!(
                f,
                "not_a_ceiling: max_session_bytes = {max_session_bytes}, \
                 max_age_ms = {max_age_ms}; a zero arm collects every populated store"
            ),
            CeilingRefusal::NotIdle { path, detail } => {
                write!(f, "store_not_idle: {path}: {detail}")
            }
            CeilingRefusal::NothingToReclaim { path, free_pages } => write!(
                f,
                "nothing_to_reclaim: {path}: freelist_count = {free_pages}; a VACUUM \
                 with nothing deleted reclaims nothing"
            ),
        }
    }
}

impl From<StatsError> for CeilingRefusal {
    fn from(error: StatsError) -> Self {
        CeilingRefusal::Store(error)
    }
}

/// What one [`reclaim_idle`] returned, in pages and bytes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Reclaim {
    /// The page accounting before the `VACUUM`.
    pub before: StoreBytes,
    /// The page accounting after it.
    pub after: StoreBytes,
    /// `before - after`, in bytes, as a signed figure: a `VACUUM` that grew the
    /// file is reported, not clamped to zero.
    pub reclaimed_bytes: i64,
}

/// How long [`reclaim_idle`] waits for a competing lock before refusing, in
/// milliseconds. A deliberate operator action on a store nothing else is
/// supposed to be using: a store that is busy for longer than this is busy for a
/// reason, and the refusal names it rather than waiting out a live writer.
pub const RECLAIM_BUSY_TIMEOUT_MS: u64 = 500;

/// The one **manual** reclaim: the pages a delete freed, returned to the
/// filesystem. Not the collector's — see the module header.
///
/// The order is fixed and the order is the mechanism. The delete comes first
/// (else the freelist is empty and nothing is returned), and the store must be
/// **idle**: the lock is taken by measurement, and a store another connection is
/// using is refused as [`CeilingRefusal::NotIdle`] rather than vacuumed under a
/// live writer.
///
/// What "idle" is measured to be, precisely — and this is two statements, not
/// one, because the first is not a measurement:
///
/// 1. `PRAGMA locking_mode = EXCLUSIVE` only *records* the mode. SQLite acquires
///    the lock lazily, at the next read or write, so a store another connection
///    is using answers `exclusive` here anyway. Reading the pragma as a proof of
///    idleness is a check that cannot fail.
/// 2. `BEGIN EXCLUSIVE` is the measurement: it is granted only when no other
///    connection holds any lock on the database, and it fails with `SQLITE_BUSY`
///    after [`RECLAIM_BUSY_TIMEOUT_MS`] otherwise. The `COMMIT` that follows does
///    not give the file lock back, because exclusive mode holds it until the mode
///    is reset to `normal` — so the lock stays held across the `VACUUM`.
///
/// It still does **not** detect a connection that has the file open and holds no
/// lock: SQLite exposes no O(1) test for that, so "no other process has this
/// store open" stays an operator precondition and is named in the trust boundary.
/// What is enforced here is the part SQLite can answer.
///
/// Cost: `O(file bytes)` — `VACUUM` writes the whole database into a temporary
/// file and copies it back, so the reclaimed bytes are paid for in writes, and
/// the temporary file needs free space for the database's size.
pub fn reclaim_idle(path: &Path) -> Result<Reclaim, CeilingRefusal> {
    let conn = rusqlite::Connection::open(path).map_err(|error| {
        CeilingRefusal::Store(StatsError::Store(format!(
            "reclaim {}: {error}",
            path.display()
        )))
    })?;
    // Busy timeout first, so "another connection is using it" is measured as a
    // refusal rather than as a race against a zero timeout.
    conn.busy_timeout(std::time::Duration::from_millis(RECLAIM_BUSY_TIMEOUT_MS))
        .map_err(|error| CeilingRefusal::Store(StatsError::Store(error.to_string())))?;
    let release = |conn: &rusqlite::Connection| {
        let _ = conn.query_row("PRAGMA locking_mode = NORMAL", [], |row| {
            row.get::<_, String>(0)
        });
    };
    let mode: String = conn
        .query_row("PRAGMA locking_mode = EXCLUSIVE", [], |row| row.get(0))
        .map_err(|error| {
            release(&conn);
            CeilingRefusal::NotIdle {
                path: path.display().to_string(),
                detail: format!("locking_mode = EXCLUSIVE refused: {error}"),
            }
        })?;
    if mode != "exclusive" {
        let detail = format!("locking_mode answered `{mode}`, not `exclusive`");
        // Hand the store back before refusing, so a refusal leaves no lock held.
        release(&conn);
        return Err(CeilingRefusal::NotIdle {
            path: path.display().to_string(),
            detail,
        });
    }
    // The measurement. A busy store is refused here, before its page accounting
    // is read, so a refusal never reports a figure taken under someone else's
    // transaction.
    if let Err(error) = conn.execute_batch("BEGIN EXCLUSIVE") {
        let detail = format!("BEGIN EXCLUSIVE refused after {RECLAIM_BUSY_TIMEOUT_MS} ms: {error}");
        release(&conn);
        return Err(CeilingRefusal::NotIdle {
            path: path.display().to_string(),
            detail,
        });
    }
    // Exclusive mode keeps the file lock across the COMMIT, so the store stays
    // held for the reading and the `VACUUM` below.
    if let Err(error) = conn.execute_batch("COMMIT") {
        release(&conn);
        return Err(CeilingRefusal::Store(StatsError::Store(format!(
            "reclaim {}: COMMIT after the exclusive lock: {error}",
            path.display()
        ))));
    }
    let before = match StoreBytes::of(&conn) {
        Ok(bytes) => bytes,
        Err(error) => {
            release(&conn);
            return Err(CeilingRefusal::Store(error));
        }
    };
    if before.free_pages == 0 {
        release(&conn);
        return Err(CeilingRefusal::NothingToReclaim {
            path: path.display().to_string(),
            free_pages: 0,
        });
    }
    conn.execute_batch("VACUUM").map_err(|error| {
        release(&conn);
        CeilingRefusal::Store(StatsError::Store(format!(
            "VACUUM {}: {error}",
            path.display()
        )))
    })?;
    let after = match StoreBytes::of(&conn) {
        Ok(bytes) => bytes,
        Err(error) => {
            release(&conn);
            return Err(CeilingRefusal::Store(error));
        }
    };
    release(&conn);
    drop(conn);
    Ok(Reclaim {
        before,
        after,
        reclaimed_bytes: before.file_bytes() as i64 - after.file_bytes() as i64,
    })
}
