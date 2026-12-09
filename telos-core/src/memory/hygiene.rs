//! W10 hygiene metrics (`design/knowledge-design.md` §7.1; `docs/DIRECTION.md`
//! 2026-09-25): the stale ratio, the orphan count and the supersedes chain
//! depth, exposed for W32 and the Log summary.
//!
//! **Trigger and verdict are separate .** An entry's *age* is a
//! trigger; the *verdict* is per type. [`review_due`] is the age trigger and it
//! is reported for every record (the `review_due` figure on
//! [`MemoryHygiene`]); [`stale_verdict`] is the verdict, and which trigger it
//! reads is the record's [`Expiry`]:
//!
//! | Record | [`Expiry`] | Verdict reads | Age is a verdict |
//! |---|---|---|---|
//! | operator note (`author` `operator`) | [`Never`](Expiry::Never) | superseded evidence | no |
//! | preference | [`ReviewOnly`](Expiry::ReviewOnly) | superseded evidence | no |
//! | fact with `File` support | [`FileSupport`](Expiry::FileSupport) | superseded evidence, [drift](FileDrift) | no |
//! | temporary hypothesis ([`TEMPORARY_TAG`]) | [`ExpiresAtWindow`](Expiry::ExpiresAtWindow) | superseded evidence, the window | yes |
//! | any other record | [`ExpiresAtWindow`](Expiry::ExpiresAtWindow) | superseded evidence, the window | yes |
//!
//! An old but still-resolving preference is reviewed, never expired, so it is
//! not stale. The control is `ctrl_old_valid_preference_survives_review`; it is
//! red if the age rule is left as the verdict for that type.
//!
//! **Pre-registered bound.** [`STALE_RATIO_BOUND_PERMILLE`] is the fraction of
//! *live* entries whose evidence is superseded, whose file support moved, or
//! whose type expires at [`MEMORY_RETENTION_MS`], in thousandths. A compaction
//! that leaves the stale ratio above the bound is a red control. The ratio is
//! computed over integer counts only, so it is deterministic and a
//! `#[pure_core]` candidate; no float enters the decision.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use telos_pure_core::pure_core;

use super::record::{EvidenceKind, MemoryKind, MemoryRecord, MemoryStatus};
use super::store::{dead_ids, effective, verify_baseline};

/// The pre-registered stale-ratio bound: 250‰ (25%) of live entries.
pub const STALE_RATIO_BOUND_PERMILLE: u32 = 250;

/// The pre-registered retention window: 30 days in milliseconds.
///
/// Age is a *review trigger* for every record ([`review_due`]) and the expiry
/// *verdict* only for [`Expiry::ExpiresAtWindow`] records. It is never the
/// verdict for an operator note, a preference or a file-supported fact.
pub const MEMORY_RETENTION_MS: i64 = 30 * 24 * 60 * 60 * 1000;

/// The author token of an operator note (a `human` record, or any record the
/// operator wrote). `record.rs` requires this exact token for class `human`.
pub const OPERATOR_AUTHOR: &str = "operator";

/// The tag marking a temporary hypothesis: a claim held open until it expires
/// at the window or becomes a result. A supersede that records the result is
/// the cure; there is no in-place edit.
pub const TEMPORARY_TAG: &str = "temporary";

/// The measured hygiene of one memory store snapshot.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MemoryHygiene {
    /// Records that are current (not superseded/retracted).
    pub live: u64,
    /// Live records whose evidence is superseded, whose file support moved, or
    /// whose type expires at the window — the verdict, per [`stale_verdict`].
    pub stale: u64,
    /// Live records whose *age alone* is past [`MEMORY_RETENTION_MS`]. The age
    /// figure is kept as a review trigger and is reported beside `stale`; it is
    /// not the verdict, so `review_due >= stale` need not hold and an old
    /// preference contributes here but not to `stale`.
    pub review_due: u64,
    /// Live temporary hypotheses past the window ([`TEMPORARY_TAG`]). Each one
    /// expires or is superseded by its result; the counter is the open work.
    pub expired: u64,
    /// Records whose `supersedes` target is absent from the store.
    pub orphans: u64,
    /// The longest supersedes chain in the store.
    pub max_chain_depth: u64,
    /// Records a later record superseded or retracted.
    pub dead: u64,
}

impl MemoryHygiene {
    /// The stale ratio in thousandths (0 when there are no live entries).
    pub fn stale_ratio_permille(&self) -> u32 {
        stale_ratio_permille(self.stale, self.live)
    }

    /// Whether this snapshot meets the pre-registered bound.
    pub fn within_bound(&self) -> bool {
        self.stale_ratio_permille() <= STALE_RATIO_BOUND_PERMILLE
    }
}

/// The stale ratio in thousandths: `stale / live`, over integer counts only.
///
/// Total: a zero `live` has ratio 0 (no entries, no staleness); because
/// `stale <= live` by construction the result is bounded by 1000. No float
/// enters the decision, so it is a `#[pure_core]` candidate (registered as an
/// owed W10 row in `proof/register.toml`).
#[pure_core]
pub fn stale_ratio_permille(stale: u64, live: u64) -> u32 {
    if live == 0 {
        return 0;
    }
    ((stale.saturating_mul(1000)) / live) as u32
}

/// Which trigger a record's type reads for the stale verdict. Derived from the
/// record, never stored; the order is the one in the module table.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Expiry {
    /// An operator note: never auto-expired. Superseded evidence is an explicit
    /// record, not a clock, so it is the only thing that can stale it.
    Never,
    /// A preference: a standing instruction. Age reviews it; it does not expire.
    ReviewOnly,
    /// A source-derived fact: stale when its supporting file changed, not when it
    /// is old. Age reviews it.
    FileSupport,
    /// Expires at [`MEMORY_RETENTION_MS`]: a temporary hypothesis
    /// ([`TEMPORARY_TAG`]), and the default for a record no other rule names.
    ExpiresAtWindow,
}

/// The rule a record falls under, from its own fields. Order: an operator note
/// first (never auto-expired), then the kind rules (a) preference, (b) a fact
/// with `File` support, then the window.
pub fn expiry_of(record: &MemoryRecord) -> Expiry {
    if record.author == OPERATOR_AUTHOR {
        return Expiry::Never;
    }
    if record.kind == MemoryKind::Preference {
        return Expiry::ReviewOnly;
    }
    if record.kind == MemoryKind::Fact && has_file_support(record) {
        return Expiry::FileSupport;
    }
    Expiry::ExpiresAtWindow
}

/// Whether this record is a temporary hypothesis: it must expire or become a
/// result.
pub fn is_temporary(record: &MemoryRecord) -> bool {
    record.tags.iter().any(|t| t == TEMPORARY_TAG)
}

/// The age trigger, reported for every record: created before `now_ms -
/// retention_ms`. A trigger, not a verdict — see [`stale_verdict`].
pub fn review_due(record: &MemoryRecord, now_ms: i64, retention_ms: i64) -> bool {
    past_window(record, now_ms, retention_ms)
}

/// Whether one live record is stale. Its evidence is superseded, or its type
/// says so: see [`Expiry`].
///
/// Age is the verdict only for [`Expiry::ExpiresAtWindow`] records. An old but
/// resolving preference or operator note is review-only, and an old
/// file-supported fact is review-only until its file moves. `dead` is the dead
/// set from [`dead_ids`]; `drift` is the observed state of the files a snapshot
/// names — an empty [`FileDrift`] observes nothing and yields no drift verdict.
pub fn stale_verdict(
    record: &MemoryRecord,
    dead: &BTreeSet<String>,
    drift: &FileDrift,
    now_ms: i64,
    retention_ms: i64,
) -> bool {
    if record.status != MemoryStatus::Active {
        return true;
    }
    if superseded_by_memory(record, dead) {
        return true;
    }
    match expiry_of(record) {
        Expiry::Never | Expiry::ReviewOnly => false,
        Expiry::FileSupport => file_drifted(record, drift),
        Expiry::ExpiresAtWindow => past_window(record, now_ms, retention_ms),
    }
}

/// Whether one live record is stale, with no file observation: the four-argument
/// form curation and the compaction boundary use. A record whose verdict needs
/// drift ([`Expiry::FileSupport`]) is not stale here, because nothing was
/// observed; it is review-only until a caller passes [`FileDrift::scan`].
pub fn is_stale(
    record: &MemoryRecord,
    dead: &BTreeSet<String>,
    now_ms: i64,
    retention_ms: i64,
) -> bool {
    stale_verdict(record, dead, &FileDrift::default(), now_ms, retention_ms)
}

/// The current state of one supporting file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FileState {
    /// The file resolved under the scan root and hashes to this digest.
    Digest(String),
    /// The file did not resolve under the scan root (unreadable, or a path that
    /// escapes it). Either way its support does not resolve as recorded.
    Missing,
}

/// The observed state of every supporting file a snapshot names: the path as the
/// record wrote it, to what is on disk now. The observation is separated from the
/// verdict so [`stale_verdict`] stays pure over the store; [`FileDrift::scan`] is
/// the one IO boundary, and it reuses the T6 verifier
/// ([`verify_baseline`](super::store::verify_baseline)).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FileDrift(BTreeMap<String, FileState>);

impl FileDrift {
    /// Nothing observed.
    pub fn new() -> Self {
        Self(BTreeMap::new())
    }

    /// The observed state of `path`, if it was scanned.
    pub fn get(&self, path: &str) -> Option<&FileState> {
        self.0.get(path)
    }

    /// Record one observation. Total: a path can be observed once, last wins.
    pub fn observe(&mut self, path: impl Into<String>, state: FileState) -> &mut Self {
        self.0.insert(path.into(), state);
        self
    }

    /// How many files were observed.
    pub fn len(&self) -> usize {
        self.0.len()
    }

    /// Whether nothing was observed.
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// Observe every `File` evidence and every skill baseline named by `records`
    /// under `root`. This is the IO: one `verify_baseline` read per distinct path,
    /// named trust (`docs/TRUST.md` #4) like every other file read in this crate.
    pub fn scan(root: &Path, records: &[MemoryRecord]) -> Self {
        let mut drift = FileDrift::new();
        for path in supporting_files(records) {
            let state = match verify_baseline(root, &path, None) {
                Ok(digest) => FileState::Digest(digest),
                Err(_) => FileState::Missing,
            };
            drift.observe(path, state);
        }
        drift
    }
}

/// The distinct paths a set of records names as file support, sorted.
fn supporting_files(records: &[MemoryRecord]) -> Vec<String> {
    let mut paths: BTreeSet<String> = BTreeSet::new();
    for record in records {
        for evidence in &record.evidence {
            if evidence.kind == EvidenceKind::File && !evidence.reference.is_empty() {
                paths.insert(evidence.reference.clone());
            }
        }
        if record.kind.is_skill() {
            if let Some(path) = record.file_path.as_deref() {
                if !path.is_empty() {
                    paths.insert(path.to_string());
                }
            }
        }
    }
    paths.into_iter().collect()
}

/// Whether the record names file support at all.
fn has_file_support(record: &MemoryRecord) -> bool {
    record.evidence.iter().any(|e| e.kind == EvidenceKind::File)
}

/// Whether a named supporting file moved: it no longer resolves, or it hashes to
/// something other than the recorded digest. An unrecorded digest or an
/// unobserved path yields no drift verdict (review-only, not stale).
fn file_drifted(record: &MemoryRecord, drift: &FileDrift) -> bool {
    record
        .evidence
        .iter()
        .filter(|e| e.kind == EvidenceKind::File)
        .any(|e| match (e.digest.as_deref(), drift.get(&e.reference)) {
            (_, Some(FileState::Missing)) => true,
            (Some(recorded), Some(FileState::Digest(now))) => recorded != now.as_str(),
            _ => false,
        })
}

/// Whether the record's age is past the window.
fn past_window(record: &MemoryRecord, now_ms: i64, retention_ms: i64) -> bool {
    now_ms.saturating_sub(record.created_wall.wall_unix_ms) > retention_ms
}

/// Whether a `memory` reference names a record that is no longer live.
fn superseded_by_memory(record: &MemoryRecord, dead: &BTreeSet<String>) -> bool {
    record
        .evidence
        .iter()
        .filter(|e| e.kind == EvidenceKind::Memory)
        .any(|e| dead.contains(&e.reference))
}

/// Compute the hygiene snapshot from the append-only records, with no file
/// observation. Pure; see [`hygiene_with_drift`] for the observed form.
pub fn hygiene(records: &[MemoryRecord], now_ms: i64, retention_ms: i64) -> MemoryHygiene {
    hygiene_with_drift(records, &FileDrift::default(), now_ms, retention_ms)
}

/// Compute the hygiene snapshot with the observed [`FileDrift`]. Pure over
/// `records` and `drift`.
pub fn hygiene_with_drift(
    records: &[MemoryRecord],
    drift: &FileDrift,
    now_ms: i64,
    retention_ms: i64,
) -> MemoryHygiene {
    let folded = effective(records);
    let dead = dead_ids(&folded);
    let mut live = 0u64;
    let mut stale = 0u64;
    let mut due = 0u64;
    let mut expired = 0u64;
    for entry in &folded {
        if !entry.is_live() {
            continue;
        }
        live += 1;
        if stale_verdict(&entry.record, &dead, drift, now_ms, retention_ms) {
            stale += 1;
        }
        if review_due(&entry.record, now_ms, retention_ms) {
            due += 1;
            if is_temporary(&entry.record) {
                expired += 1;
            }
        }
    }
    let present: BTreeSet<&str> = records.iter().map(|r| r.memory_id.as_str()).collect();
    let orphans = records
        .iter()
        .filter(|r| {
            r.supersedes
                .as_deref()
                .is_some_and(|target| !present.contains(target))
        })
        .count() as u64;
    MemoryHygiene {
        live,
        stale,
        review_due: due,
        expired,
        orphans,
        max_chain_depth: max_chain_depth(records),
        dead: dead.len() as u64,
    }
}

/// The longest supersedes chain. Pure; follows `supersedes` edges from each
/// record and reports the maximum depth seen.
pub fn max_chain_depth(records: &[MemoryRecord]) -> u64 {
    let parent: BTreeMap<&str, &str> = records
        .iter()
        .filter_map(|r| r.supersedes.as_deref().map(|p| (r.memory_id.as_str(), p)))
        .collect();
    let mut best = 0u64;
    for record in records {
        let mut depth = 1u64;
        let mut cursor = record.memory_id.as_str();
        let mut guard = 0usize;
        while let Some(next) = parent.get(cursor) {
            guard += 1;
            if guard > records.len() {
                break; // a cycle is pathological; do not loop forever
            }
            depth += 1;
            cursor = next;
        }
        best = best.max(depth);
    }
    best
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::memory::record::{
        body_hash, content_hash, Evidence, LabeledWall, MemoryClass, MemoryKind, Scope, WritePath,
    };
    use crate::memory::store::MemoryStore;

    fn wall(ms: i64) -> LabeledWall {
        LabeledWall::from_system(ms)
    }

    fn record(
        id: &str,
        body: &str,
        created_ms: i64,
        evidence: Vec<super::super::record::Evidence>,
    ) -> MemoryRecord {
        MemoryRecord {
            memory_id: id.into(),
            kind: MemoryKind::Fact,
            scope: Scope::Global,
            body: body.into(),
            class: MemoryClass::AgentAuthored,
            author: "agent:ses_1".into(),
            origin: super::super::record::Origin {
                session: "ses_1".into(),
                turn: None,
                event_seq: None,
                provider: None,
                model: None,
            },
            evidence,
            created_wall: wall(created_ms),
            updated_wall: wall(created_ms),
            supersedes: None,
            status: MemoryStatus::Active,
            promoted_by: None,
            receipt_id: Some("rcpt".into()),
            body_hash: body_hash(body),
            tags: vec![],
            file_path: None,
            content_hash: None,
        }
    }

    /// A record of an explicit kind/class/author/tags, so a per-type rule is
    /// exercised on the record shape itself and not only through a store write.
    #[allow(clippy::too_many_arguments)]
    fn record_of(
        id: &str,
        kind: MemoryKind,
        class: MemoryClass,
        author: &str,
        body: &str,
        created_ms: i64,
        evidence: Vec<Evidence>,
        tags: &[&str],
    ) -> MemoryRecord {
        let mut r = record(id, body, created_ms, evidence);
        r.kind = kind;
        r.class = class;
        r.author = author.into();
        r.tags = tags.iter().map(|t| (*t).to_string()).collect();
        r
    }

    #[test]
    fn stale_ratio_is_integer_and_bounded() {
        let h = MemoryHygiene {
            live: 4,
            stale: 1,
            ..Default::default()
        };
        assert_eq!(h.stale_ratio_permille(), 250);
        assert!(h.within_bound());
        let h = MemoryHygiene {
            live: 3,
            stale: 1,
            ..Default::default()
        };
        assert_eq!(h.stale_ratio_permille(), 333);
        assert!(!h.within_bound(), "333‰ exceeds the 250‰ bound");
        assert_eq!(MemoryHygiene::default().stale_ratio_permille(), 0);
    }

    #[test]
    fn old_and_evidence_superseded_are_stale() {
        let now = 1_000_000_000_000;
        let fresh = record("m1", "fresh", now, vec![]);
        assert!(!is_stale(
            &fresh,
            &BTreeSet::new(),
            now,
            MEMORY_RETENTION_MS
        ));
        let old = record("m2", "old", now - MEMORY_RETENTION_MS - 1, vec![]);
        assert!(is_stale(&old, &BTreeSet::new(), now, MEMORY_RETENTION_MS));
        let mut dead = BTreeSet::new();
        dead.insert("m1".to_string());
        let depends = record(
            "m3",
            "depends",
            now,
            vec![super::super::record::Evidence::new(
                EvidenceKind::Memory,
                "m1",
            )],
        );
        assert!(is_stale(&depends, &dead, now, MEMORY_RETENTION_MS));
    }

    // ── controls: the trigger is age, the verdict is per type ──────

    /// The falsifiable control for the trigger/verdict split. An old but valid
    /// preference SURVIVES a review: age is due, the verdict is not stale.
    /// Red if the age rule is left as the verdict.
    #[test]
    fn ctrl_old_valid_preference_survives_review() {
        let now = 1_000_000_000_000;
        let old_ms = now - MEMORY_RETENTION_MS - 1;

        // (d) An operator's own preference is an operator note: never
        // auto-expired, whatever its kind.
        let mut owner = record_of(
            "p1",
            MemoryKind::Preference,
            MemoryClass::Human,
            OPERATOR_AUTHOR,
            "prefers tabs over spaces",
            old_ms,
            vec![],
            &[],
        );
        owner.receipt_id = None; // a `human` record needs no receipt
                                 // The same preference as the agent recorded it: (a) review-only.
        let agent = record_of(
            "p2",
            MemoryKind::Preference,
            MemoryClass::AgentAuthored,
            "agent:ses_1",
            "prefers tabs over spaces",
            old_ms,
            vec![],
            &[],
        );
        let note = record_of(
            "p4",
            MemoryKind::Procedure,
            MemoryClass::Human,
            OPERATOR_AUTHOR,
            "operator note: do not rebase main",
            old_ms,
            vec![],
            &[],
        );

        assert_eq!(expiry_of(&owner), Expiry::Never);
        assert_eq!(expiry_of(&note), Expiry::Never, "(d) an operator note");
        assert_eq!(expiry_of(&agent), Expiry::ReviewOnly, "(a) a preference");

        for rec in [&owner, &agent, &note] {
            assert!(
                review_due(rec, now, MEMORY_RETENTION_MS),
                "age stays a review trigger for every record"
            );
            assert!(
                !is_stale(rec, &BTreeSet::new(), now, MEMORY_RETENTION_MS),
                "age MUST NOT be the verdict for a preference or an operator note"
            );
        }

        let h = hygiene(&[owner, agent, note], now, MEMORY_RETENTION_MS);
        assert_eq!(
            (h.live, h.stale, h.review_due),
            (3, 0, 3),
            "three old but valid entries: reviewed, none stale, bound met"
        );
        assert!(h.within_bound());

        // The record, not the clock, still stales a preference: a live entry it
        // depends on was superseded.
        let mut dead = BTreeSet::new();
        dead.insert("m9".to_string());
        let depending = record_of(
            "p3",
            MemoryKind::Preference,
            MemoryClass::AgentAuthored,
            "agent:ses_1",
            "prefers the winner of m9",
            old_ms,
            vec![Evidence::new(EvidenceKind::Memory, "m9")],
            &[],
        );
        assert!(is_stale(&depending, &dead, now, MEMORY_RETENTION_MS));
    }

    /// (b) A source-derived fact is flagged when its supporting file changed,
    /// not when it is old. The file is a real file under a scan root.
    #[test]
    fn ctrl_file_fact_is_flagged_on_drift_not_on_age() {
        let now = 1_000_000_000_000;
        let old_ms = now - MEMORY_RETENTION_MS - 1;
        let dir = std::env::temp_dir().join(format!("intent-hygiene-drift-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let rel = "support.md";
        let path = dir.join(rel);
        std::fs::write(&path, b"the build uses cargo\n").expect("write");

        let fact = |id: &str, digest: Option<&str>| {
            let mut evidence = Evidence::new(EvidenceKind::File, rel);
            if let Some(digest) = digest {
                evidence = evidence.with_digest(digest);
            }
            record_of(
                id,
                MemoryKind::Fact,
                MemoryClass::AgentAuthored,
                "agent:ses_1",
                "the build uses cargo",
                old_ms,
                vec![evidence],
                &[],
            )
        };
        let undigested = fact("f2", None);
        let unchanged = fact("f1", Some(content_hash(b"the build uses cargo\n").as_str()));

        assert_eq!(expiry_of(&unchanged), Expiry::FileSupport);
        assert!(
            review_due(&unchanged, now, MEMORY_RETENTION_MS),
            "age still triggers review of a source fact"
        );
        assert!(
            !stale_verdict(
                &unchanged,
                &BTreeSet::new(),
                &FileDrift::default(),
                now,
                MEMORY_RETENTION_MS
            ),
            "an unobserved file yields no drift verdict"
        );

        // Observed on disk, unchanged: old but valid.
        let scanned = FileDrift::scan(&dir, std::slice::from_ref(&unchanged));
        assert_eq!(scanned.len(), 1);
        assert!(!stale_verdict(
            &unchanged,
            &BTreeSet::new(),
            &scanned,
            now,
            MEMORY_RETENTION_MS
        ));

        // No recorded digest on a file that still resolves: nothing to compare.
        let scanned = FileDrift::scan(&dir, std::slice::from_ref(&undigested));
        assert_eq!(
            scanned.get(rel),
            Some(&FileState::Digest(content_hash(b"the build uses cargo\n")))
        );
        assert!(!stale_verdict(
            &undigested,
            &BTreeSet::new(),
            &scanned,
            now,
            MEMORY_RETENTION_MS
        ));

        // The file moved: flagged, and the age was never the reason.
        std::fs::write(&path, b"the build uses just\n").expect("rewrite");
        let scanned = FileDrift::scan(&dir, std::slice::from_ref(&unchanged));
        assert!(stale_verdict(
            &unchanged,
            &BTreeSet::new(),
            &scanned,
            now,
            MEMORY_RETENTION_MS
        ));

        // Gone: the support no longer resolves as recorded, recorded digest or
        // not.
        std::fs::remove_file(&path).expect("remove");
        let scanned = FileDrift::scan(&dir, std::slice::from_ref(&unchanged));
        assert_eq!(scanned.get(rel), Some(&FileState::Missing));
        assert!(stale_verdict(
            &unchanged,
            &BTreeSet::new(),
            &scanned,
            now,
            MEMORY_RETENTION_MS
        ));
        let scanned = FileDrift::scan(&dir, std::slice::from_ref(&undigested));
        assert!(stale_verdict(
            &undigested,
            &BTreeSet::new(),
            &scanned,
            now,
            MEMORY_RETENTION_MS
        ));

        // Through the snapshot: the verdict is drift, the age figure is review.
        std::fs::write(&path, b"the build uses just\n").expect("rewrite");
        let moved = FileDrift::scan(&dir, std::slice::from_ref(&unchanged));
        let h = hygiene_with_drift(&[unchanged], &moved, now, MEMORY_RETENTION_MS);
        assert_eq!(
            (h.live, h.stale, h.review_due),
            (1, 1, 1),
            "stale because the file moved; the age figure is reported beside it"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// (c) A temporary hypothesis expires at the window, or a result supersedes
    /// it; both ends are counted.
    #[test]
    fn temporary_hypothesis_expires_or_becomes_a_result() {
        let now = 1_000_000_000_000;
        let open = record_of(
            "h1",
            MemoryKind::Fact,
            MemoryClass::AgentAuthored,
            "agent:ses_1",
            "the loop converges",
            now - MEMORY_RETENTION_MS + 1,
            vec![],
            &[TEMPORARY_TAG],
        );
        assert!(is_temporary(&open));
        assert_eq!(expiry_of(&open), Expiry::ExpiresAtWindow);
        assert!(
            !is_stale(&open, &BTreeSet::new(), now, MEMORY_RETENTION_MS),
            "inside the window a hypothesis is open"
        );

        let hypothesis = record_of(
            "h2",
            MemoryKind::Fact,
            MemoryClass::AgentAuthored,
            "agent:ses_1",
            "the loop converges",
            now - MEMORY_RETENTION_MS - 1,
            vec![],
            &[TEMPORARY_TAG],
        );
        assert!(
            is_stale(&hypothesis, &BTreeSet::new(), now, MEMORY_RETENTION_MS),
            "past the window an unresolved hypothesis expires"
        );
        let h = hygiene(std::slice::from_ref(&hypothesis), now, MEMORY_RETENTION_MS);
        assert_eq!(
            (h.live, h.stale, h.review_due, h.expired),
            (1, 1, 1, 1),
            "an expired hypothesis is open work"
        );

        // Or it became a result: the supersede is the cure, nothing is open.
        let mut result = record_of(
            "h3",
            MemoryKind::Fact,
            MemoryClass::AgentAuthored,
            "agent:ses_1",
            "the loop converges in three turns",
            now - 1,
            vec![],
            &[],
        );
        result.supersedes = Some("h2".into());
        let h = hygiene(&[hypothesis, result], now, MEMORY_RETENTION_MS);
        assert_eq!(
            (h.live, h.stale, h.dead, h.expired),
            (1, 0, 1, 0),
            "the result is live; the hypothesis is dead, not open work"
        );
        assert_eq!(h.max_chain_depth, 2);
    }

    #[test]
    fn orphans_and_chain_depth_are_measured() {
        let mut child = record("m2", "child", 1, vec![]);
        child.supersedes = Some("missing".into());
        let records = vec![record("m1", "root", 1, vec![]), child];
        let h = hygiene(&records, 1, MEMORY_RETENTION_MS);
        assert_eq!(h.orphans, 1);
        assert_eq!(h.max_chain_depth, 2);
        assert_eq!(h.live, 2);
    }

    #[test]
    fn store_hygiene_runs_over_real_records() {
        let dir = std::env::temp_dir().join(format!("intent-hygiene-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let store = MemoryStore::project(&dir);
        let path = WritePath::agent("ses_1", "rcpt");
        let live = store
            .add(
                &path,
                super::super::record::NewMemory::fact(Scope::Global, "live"),
                wall(1),
            )
            .expect("live");
        let old = store
            .add(
                &path,
                super::super::record::NewMemory::fact(Scope::Global, "old"),
                wall(1),
            )
            .expect("old");
        let mut records = store.load().expect("load");
        let h = hygiene(&records, MEMORY_RETENTION_MS * 2, MEMORY_RETENTION_MS);
        assert_eq!(h.live, 2);
        assert_eq!(h.stale, 2, "both records are older than the window");
        assert_eq!(h.review_due, 2, "and both are due for review");
        assert_eq!(h.expired, 0, "neither is a temporary hypothesis");
        assert!(!h.within_bound());
        // Superseding one removes it from live (stale count) without dropping it.
        records.push(
            store
                .supersede(
                    &live,
                    &path,
                    "live v2",
                    vec![],
                    wall(MEMORY_RETENTION_MS * 2),
                )
                .expect("supersede"),
        );
        let h = hygiene(&records, MEMORY_RETENTION_MS * 2, MEMORY_RETENTION_MS);
        assert_eq!(h.live, 2, "the original is superseded, the new one is live");
        let _ = old;
        let _ = std::fs::remove_dir_all(&dir);
    }
}
