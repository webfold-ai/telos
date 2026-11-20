//! the memory review cadence and the revalidation count.
//!
//! A memory review runs at compaction, when supporting evidence
//! changes, and on a configured event cadence
//! ([`ReviewCadence`], [`DEFAULT_REVIEW_CADENCE_EVENTS`]). It folds
//! the append-only store with [`effective`] and, over the live
//! records only:
//!
//! - merges duplicates by content ([`ReviewReport::merged`]), the
//!   lexicographically smallest `memory_id` of a `body_hash` group
//!   surviving as canonical;
//! - flags contradictions — same scope wire spelling, intersecting
//!   tags, different bodies — without merging them;
//! - revalidates every other live record, counting revalidations
//!   **separately** from rewrites;
//! - retires unsupported entries (empty `evidence`) by naming the
//!   tombstone the existing `retract` append would write.
//!
//! History is preserved: the originals stay in `records`, and
//! [`ReviewReport::superseded`] carries the from/by lineage of every
//! merge. Nothing here appends; the report names the append a caller
//! makes.

use std::collections::{BTreeMap, BTreeSet};

use crate::memory::record::MemoryRecord;
use crate::memory::store::effective;

/// The pre-registered cadence: a review is due every 50 events when
/// nothing else fires.
pub const DEFAULT_REVIEW_CADENCE_EVENTS: u64 = 50;

/// How often a review runs on the event cadence. `last_review_seq` is
/// the event sequence of the most recent review; it only moves when a
/// review actually runs ([`ReviewCadence::mark`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ReviewCadence {
    pub every_events: u64,
    pub last_review_seq: u64,
}

impl ReviewCadence {
    pub fn new(every_events: u64) -> Self {
        Self {
            every_events,
            last_review_seq: 0,
        }
    }

    /// A review is due when at least `every_events` have passed since
    /// the last one. A sequence that moves backwards is never due: the
    /// saturating difference is zero, which cannot reach a positive
    /// bound.
    pub fn due(&self, current_seq: u64) -> bool {
        current_seq.saturating_sub(self.last_review_seq) >= self.every_events
    }

    /// Record that a review ran at `current_seq`.
    pub fn mark(&mut self, current_seq: u64) {
        self.last_review_seq = current_seq;
    }
}

/// The three ways a review fires. Any one is sufficient.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ReviewTrigger {
    pub at_compaction: bool,
    pub supporting_evidence_changed: bool,
    pub current_seq: u64,
}

impl ReviewTrigger {
    pub fn should_run(&self, cadence: &ReviewCadence) -> bool {
        self.at_compaction || self.supporting_evidence_changed || cadence.due(self.current_seq)
    }
}

/// What one review found. Every count is a count of named items:
/// `rewrites` counts merges (each is one rewrite of the corpus), and
/// `revalidations` counts revalidations — the two are separate
/// because a revalidation is **not** a rewrite.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ReviewReport {
    pub ran: bool,
    /// `(duplicate_id, canonical_id)` for every merged duplicate.
    pub merged: Vec<(String, String)>,
    /// `(id_a, id_b)` with the ids sorted: a contradiction, unmerged.
    pub contradictions: Vec<(String, String)>,
    /// `(from_id, by_id)` supersession lineage created by merging.
    pub superseded: Vec<(String, String)>,
    /// Ids of unsupported live records: the tombstone append names them.
    pub tombstones: Vec<String>,
    /// Ids of the live records that were revalidated.
    pub revalidated: Vec<String>,
    /// Counted separately from `rewrites`; a revalidation is not a rewrite.
    pub revalidations: u64,
    /// One per merge.
    pub rewrites: u64,
}

/// Run one review. When the trigger does not fire, the report says so
/// and the cadence is untouched; otherwise the cadence is marked before
/// the fold, so a review that runs is a review counted.
pub fn review(
    records: &[MemoryRecord],
    trigger: &ReviewTrigger,
    cadence: &mut ReviewCadence,
) -> ReviewReport {
    if !trigger.should_run(cadence) {
        return ReviewReport {
            ran: false,
            ..Default::default()
        };
    }
    cadence.mark(trigger.current_seq);
    let mut report = ReviewReport {
        ran: true,
        ..Default::default()
    };

    // The fold decides liveness: a record a later record superseded
    // or retracted is dead and the review never touches it.
    let folded = effective(records);
    let live: Vec<&MemoryRecord> = folded
        .iter()
        .filter(|entry| entry.is_live())
        .map(|entry| &entry.record)
        .collect();

    // Merge duplicates by content: one group per body_hash, the
    // lexicographically smallest memory_id the canonical survivor.
    // Every other member is merged into it and superseded by it —
    // one rewrite each.
    let mut groups: BTreeMap<String, Vec<&MemoryRecord>> = BTreeMap::new();
    for record in &live {
        groups
            .entry(record.body_hash.clone())
            .or_default()
            .push(record);
    }
    let mut merged_ids: BTreeSet<String> = BTreeSet::new();
    for group in groups.values_mut() {
        group.sort_by(|a, b| a.memory_id.cmp(&b.memory_id));
        let canonical = group
            .first()
            .map(|record| record.memory_id.clone())
            .expect("a group holds at least one record");
        for record in group {
            if record.memory_id != canonical {
                report
                    .merged
                    .push((record.memory_id.clone(), canonical.clone()));
                report
                    .superseded
                    .push((record.memory_id.clone(), canonical.clone()));
                report.rewrites += 1;
                merged_ids.insert(record.memory_id.clone());
            }
        }
    }

    // Contradictions: same scope wire spelling, non-empty intersecting
    // tags, different bodies. They are named, never merged.
    let mut contradiction_ids: BTreeSet<String> = BTreeSet::new();
    for i in 0..live.len() {
        for j in (i + 1)..live.len() {
            let (a, b) = (live[i], live[j]);
            let shares_tag = a.tags.iter().any(|tag| b.tags.contains(tag));
            if a.scope.as_wire() == b.scope.as_wire() && shares_tag && a.body_hash != b.body_hash {
                let pair = if a.memory_id <= b.memory_id {
                    (a.memory_id.clone(), b.memory_id.clone())
                } else {
                    (b.memory_id.clone(), a.memory_id.clone())
                };
                report.contradictions.push(pair);
                contradiction_ids.insert(a.memory_id.clone());
                contradiction_ids.insert(b.memory_id.clone());
            }
        }
    }

    // Revalidate the survivors — a revalidation is not a rewrite —
    // and retire the unsupported: a live record with no evidence
    // names the tombstone the `retract` append writes.
    for record in &live {
        if record.evidence.is_empty() {
            report.tombstones.push(record.memory_id.clone());
        }
        if !merged_ids.contains(&record.memory_id) && !contradiction_ids.contains(&record.memory_id)
        {
            report.revalidated.push(record.memory_id.clone());
            report.revalidations += 1;
        }
    }
    report
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::memory::record::{
        body_hash, Evidence, EvidenceKind, LabeledWall, MemoryClass, MemoryKind, MemoryStatus,
        Origin, Scope,
    };

    /// A minimal, valid-shaped record: the body hash is computed from
    /// the body, provenance is operator-derived, and one evidence link
    /// keeps the record supported unless a test empties it.
    fn record(id: &str, body: &str) -> MemoryRecord {
        MemoryRecord {
            memory_id: id.to_string(),
            kind: MemoryKind::Fact,
            scope: Scope::Global,
            body: body.to_string(),
            class: MemoryClass::Human,
            author: "operator".to_string(),
            origin: Origin {
                session: "ses_1".to_string(),
                turn: None,
                event_seq: None,
                provider: None,
                model: None,
            },
            evidence: vec![Evidence::new(EvidenceKind::File, "file:///tmp/evidence")],
            created_wall: LabeledWall::from_system(1),
            updated_wall: LabeledWall::from_system(1),
            supersedes: None,
            status: MemoryStatus::Active,
            promoted_by: None,
            receipt_id: None,
            body_hash: body_hash(body),
            tags: Vec::new(),
            file_path: None,
            content_hash: None,
        }
    }

    fn compaction(seq: u64) -> ReviewTrigger {
        ReviewTrigger {
            at_compaction: true,
            supporting_evidence_changed: false,
            current_seq: seq,
        }
    }

    #[test]
    fn review_runs_at_compaction_evidence_change_and_cadence() {
        assert_eq!(DEFAULT_REVIEW_CADENCE_EVENTS, 50);
        let records = vec![record("m_1", "the build uses cargo")];

        // Nothing fires: no run, and the cadence is untouched.
        let mut cadence = ReviewCadence::new(DEFAULT_REVIEW_CADENCE_EVENTS);
        let quiet = ReviewTrigger {
            at_compaction: false,
            supporting_evidence_changed: false,
            current_seq: 49,
        };
        let report = review(&records, &quiet, &mut cadence);
        assert!(!report.ran, "no trigger fires below the cadence");
        assert_eq!(report, ReviewReport::default());
        assert_eq!(cadence.last_review_seq, 0, "a skipped review does not mark");

        // Compaction fires with no cadence progress at all.
        let mut cadence = ReviewCadence::new(DEFAULT_REVIEW_CADENCE_EVENTS);
        let report = review(&records, &compaction(5), &mut cadence);
        assert!(report.ran, "compaction fires the review");
        assert_eq!(cadence.last_review_seq, 5, "a run marks the cadence");

        // A supporting-evidence change fires with no cadence progress.
        let mut cadence = ReviewCadence::new(DEFAULT_REVIEW_CADENCE_EVENTS);
        let evidence = ReviewTrigger {
            at_compaction: false,
            supporting_evidence_changed: true,
            current_seq: 5,
        };
        let report = review(&records, &evidence, &mut cadence);
        assert!(report.ran, "an evidence change fires the review");
        assert_eq!(cadence.last_review_seq, 5);

        // The cadence alone fires when the event count crosses the bound.
        let mut cadence = ReviewCadence::new(DEFAULT_REVIEW_CADENCE_EVENTS);
        let report = review(&records, &quiet, &mut cadence);
        assert!(!report.ran, "below the bound");
        let due = ReviewTrigger {
            at_compaction: false,
            supporting_evidence_changed: false,
            current_seq: 50,
        };
        let report = review(&records, &due, &mut cadence);
        assert!(report.ran, "the cadence fires at the bound");
        assert_eq!(cadence.last_review_seq, 50);
        // And a marked cadence is not due again until the next window.
        let report = review(&records, &due, &mut cadence);
        assert!(!report.ran, "the same sequence does not fire twice");
    }

    #[test]
    fn merges_duplicate_bodies_by_content_hash() {
        // Same body, three ids: the lexicographically smallest id is
        // canonical and the other two merge into it.
        let records = vec![
            record("m_b", "the build uses cargo"),
            record("m_a", "the build uses cargo"),
            record("m_c", "the build uses cargo"),
        ];
        let mut cadence = ReviewCadence::new(1);
        let report = review(&records, &compaction(1), &mut cadence);
        assert!(report.ran);
        assert_eq!(
            report.merged,
            vec![
                ("m_b".to_string(), "m_a".to_string()),
                ("m_c".to_string(), "m_a".to_string()),
            ],
            "the smallest id is canonical"
        );
        assert_eq!(
            report.superseded, report.merged,
            "every merge is a supersession"
        );
        assert_eq!(report.rewrites, 2, "each merge is one rewrite");
        assert!(
            report.contradictions.is_empty(),
            "identical bodies never contradict"
        );
        assert_eq!(
            report.revalidated,
            vec!["m_a".to_string()],
            "the canonical survives"
        );
        assert_eq!(report.revalidations, 1);
        assert!(report.tombstones.is_empty(), "the records are supported");
        assert_eq!(records.len(), 3, "the originals are never deleted");
    }

    #[test]
    fn flags_contradictions_without_merging() {
        // Same scope, a shared tag, different bodies: a contradiction,
        // named and left alone.
        let mut a = record("m_a", "the build uses cargo");
        a.tags = vec!["build".to_string()];
        let mut b = record("m_b", "the build uses bazel");
        b.tags = vec!["build".to_string()];
        let records = vec![a, b];

        let mut cadence = ReviewCadence::new(1);
        let report = review(&records, &compaction(1), &mut cadence);
        assert!(report.ran);
        assert_eq!(
            report.contradictions,
            vec![("m_a".to_string(), "m_b".to_string())],
            "the pair is named with sorted ids"
        );
        assert!(report.merged.is_empty(), "a contradiction is not merged");
        assert_eq!(report.rewrites, 0, "naming a contradiction writes nothing");
        assert!(
            report.revalidated.is_empty(),
            "a contradiction is not revalidated"
        );
        assert_eq!(report.revalidations, 0);
        assert!(report.tombstones.is_empty(), "both records carry evidence");
        assert_eq!(records.len(), 2, "the originals are never deleted");

        // No shared tag, no contradiction: the intersection must be non-empty.
        let mut a = record("m_a", "the build uses cargo");
        a.tags = vec!["build".to_string()];
        let mut b = record("m_b", "the build uses bazel");
        b.tags = vec!["tooling".to_string()];
        let records = vec![a, b];
        let mut cadence = ReviewCadence::new(1);
        let report = review(&records, &compaction(1), &mut cadence);
        assert!(
            report.contradictions.is_empty(),
            "disjoint tags do not contradict"
        );
        assert_eq!(report.revalidations, 2, "both records are revalidated");
    }

    #[test]
    fn retires_unsupported_and_keeps_a_tombstone() {
        // A live record with no evidence is unsupported: the review
        // names the tombstone the `retract` append would write, and
        // the record itself stays in the store.
        let mut supported = record("m_a", "the build uses cargo");
        supported.evidence = vec![Evidence::new(EvidenceKind::Receipt, "rcpt_1")];
        let mut unsupported = record("m_b", "the build used bazel");
        unsupported.evidence = vec![];
        let records = vec![supported, unsupported];

        let mut cadence = ReviewCadence::new(1);
        let report = review(&records, &compaction(1), &mut cadence);
        assert!(report.ran);
        assert_eq!(
            report.tombstones,
            vec!["m_b".to_string()],
            "the unsupported id is named"
        );
        assert_eq!(records.len(), 2, "a tombstone names; it never deletes");
        assert!(
            report.revalidated.contains(&"m_a".to_string()),
            "the supported record is revalidated"
        );
        assert_eq!(report.rewrites, 0, "retiring is not a rewrite");
    }

    #[test]
    fn counts_revalidations_separately_from_rewrites() {
        // One duplicate pair (one merge, one rewrite) beside a
        // distinct supported record: the merge is a rewrite, the two
        // survivors are revalidations, and the counts never mix.
        let records = vec![
            record("m_a", "the build uses cargo"),
            record("m_b", "the build uses cargo"),
            record("m_c", "the build uses bazel"),
        ];
        let mut cadence = ReviewCadence::new(1);
        let report = review(&records, &compaction(1), &mut cadence);
        assert!(report.ran);

        assert_eq!(report.merged.len(), 1, "one duplicate merges");
        assert_eq!(report.rewrites, 1, "a merge is exactly one rewrite");
        assert_eq!(
            report.revalidated,
            vec!["m_a".to_string(), "m_c".to_string()],
            "the canonical and the distinct record are revalidated"
        );
        assert_eq!(report.revalidations, 2, "each survivor is one revalidation");
        assert_ne!(
            report.revalidations, report.rewrites,
            "revalidations are counted separately from rewrites"
        );
        assert_eq!(
            report.rewrites + report.revalidations,
            3,
            "the two counters partition the work"
        );
    }
}
