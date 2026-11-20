//! Rehydrating consolidation.
//!
//! A candidate memory is rehydrated **from the current source**: the
//! source supplies the new body — a consolidation MUST NOT draw the new
//! text from the memory itself. The previous version of every changed
//! candidate is saved before any change, so a retirement never
//! annihilates the body it replaces (`bounded_loss`).

use crate::memory::record::MemoryRecord;
use crate::memory::store::effective;

/// The current source of truth a reference resolves to. The source
/// supplies the NEW text — a consolidation MUST NOT draw the new body
/// from the memory itself.
pub trait Source {
    fn current(&self, reference: &str) -> Option<String>;
}

/// One rehydration: the candidate's previous body and the source's new
/// text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Rewrite {
    pub memory_id: String,
    pub previous_body: String,
    pub new_body: String,
}

/// The consolidation of one candidate set. `recalled` carries ids
/// forward unchanged; `rewrites` records changes separately from the
/// recalls; `retired` names candidates the source no longer supports;
/// `previous_versions` holds every saved prior body, recorded BEFORE
/// the change; `superseded_skipped` holds the ids the fold marked
/// non-live; `bounded_loss` is true iff every retired id is preserved.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Consolidation {
    pub recalled: Vec<String>,
    pub rewrites: Vec<Rewrite>,
    pub retired: Vec<String>,
    pub previous_versions: Vec<(String, String)>,
    pub superseded_skipped: Vec<String>,
    pub bounded_loss: bool,
}

/// Fold `candidates` with [`effective`] and rehydrate every live
/// candidate from `source`.
pub fn consolidate(candidates: &[MemoryRecord], source: &dyn Source) -> Consolidation {
    let mut out = Consolidation::default();
    for entry in effective(candidates) {
        let record = &entry.record;
        if !entry.is_live() {
            out.superseded_skipped.push(record.memory_id.clone());
            continue;
        }
        let references: Vec<&str> = record
            .evidence
            .iter()
            .map(|e| e.reference.as_str())
            .collect();
        if references.is_empty() {
            out.recalled.push(record.memory_id.clone());
            continue;
        }
        let resolved: Vec<String> = references
            .iter()
            .filter_map(|r| source.current(r))
            .collect();
        // The previous version is saved BEFORE any change, so a
        // retirement never annihilates the body it replaces.
        out.previous_versions
            .push((record.memory_id.clone(), record.body.clone()));
        if resolved.is_empty() {
            // No reference resolves: the source no longer supports the
            // candidate.
            out.retired.push(record.memory_id.clone());
            continue;
        }
        let new_body = resolved.join("\n");
        if new_body != record.body {
            out.rewrites.push(Rewrite {
                memory_id: record.memory_id.clone(),
                previous_body: record.body.clone(),
                new_body,
            });
        } else {
            out.recalled.push(record.memory_id.clone());
        }
    }
    out.bounded_loss = out
        .retired
        .iter()
        .all(|id| out.previous_versions.iter().any(|(saved, _)| saved == id));
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::memory::record::{
        body_hash, Evidence, EvidenceKind, LabeledWall, MemoryClass, MemoryKind, MemoryStatus,
        Origin, Scope,
    };
    use std::collections::BTreeMap;

    /// A `Source` backed by a map: the reference resolves to the
    /// map's value.
    struct MapSource(BTreeMap<String, String>);

    impl Source for MapSource {
        fn current(&self, reference: &str) -> Option<String> {
            self.0.get(reference).cloned()
        }
    }

    fn wall(ms: i64) -> LabeledWall {
        LabeledWall::from_system(ms)
    }

    fn record(
        id: &str,
        body: &str,
        evidence: Vec<Evidence>,
        status: MemoryStatus,
        supersedes: Option<String>,
    ) -> MemoryRecord {
        MemoryRecord {
            memory_id: id.to_string(),
            kind: MemoryKind::Fact,
            scope: Scope::Global,
            body: body.to_string(),
            class: MemoryClass::Human,
            author: "operator".to_string(),
            origin: Origin {
                session: "ses_t".to_string(),
                turn: None,
                event_seq: None,
                provider: None,
                model: None,
            },
            evidence,
            created_wall: wall(1),
            updated_wall: wall(1),
            supersedes,
            status,
            promoted_by: None,
            receipt_id: None,
            body_hash: body_hash(body),
            tags: vec![],
            file_path: None,
            content_hash: None,
        }
    }

    fn active(id: &str, body: &str, evidence: Vec<Evidence>) -> MemoryRecord {
        record(id, body, evidence, MemoryStatus::Active, None)
    }

    fn evidence(reference: &str) -> Evidence {
        Evidence::new(EvidenceKind::File, reference)
    }

    #[test]
    fn rehydrates_candidate_body_from_current_source() {
        let candidates = vec![active(
            "mem_1",
            "stale body",
            vec![evidence("doc/a"), evidence("doc/b")],
        )];
        let mut map = BTreeMap::new();
        map.insert("doc/a".to_string(), "text a".to_string());
        map.insert("doc/b".to_string(), "text b".to_string());
        let out = consolidate(&candidates, &MapSource(map));
        assert!(out.superseded_skipped.is_empty());
        assert!(out.retired.is_empty());
        assert!(
            out.recalled.is_empty(),
            "the body changed, so the candidate is a rewrite"
        );
        assert_eq!(
            out.previous_versions,
            vec![("mem_1".to_string(), "stale body".to_string())],
            "the previous version is saved"
        );
        assert_eq!(
            out.rewrites,
            vec![Rewrite {
                memory_id: "mem_1".to_string(),
                previous_body: "stale body".to_string(),
                new_body: "text a\ntext b".to_string(),
            }],
            "the NEW body is the source text, joined"
        );
        assert!(out.bounded_loss);
    }

    #[test]
    fn retires_a_candidate_the_source_no_longer_supports_and_saves_the_previous_version() {
        let candidates = vec![active("mem_1", "old body", vec![evidence("gone")])];
        let out = consolidate(&candidates, &MapSource(BTreeMap::new()));
        assert_eq!(out.retired, vec!["mem_1".to_string()]);
        assert_eq!(
            out.previous_versions,
            vec![("mem_1".to_string(), "old body".to_string())],
            "the previous version is saved before the retirement"
        );
        assert!(out.rewrites.is_empty());
        assert!(out.recalled.is_empty());
        assert!(out.bounded_loss, "the retired body is preserved");
    }

    #[test]
    fn records_rewrites_separately_from_recalled_memories() {
        let candidates = vec![
            active("mem_rewrite", "stale", vec![evidence("doc/a")]),
            active("mem_unchanged", "no evidence", vec![]),
            active("mem_equal", "same text", vec![evidence("doc/b")]),
        ];
        let mut map = BTreeMap::new();
        map.insert("doc/a".to_string(), "fresh".to_string());
        // `mem_equal`'s source text equals its body: it is recalled,
        // not rewritten.
        map.insert("doc/b".to_string(), "same text".to_string());
        let out = consolidate(&candidates, &MapSource(map));
        assert_eq!(
            out.rewrites,
            vec![Rewrite {
                memory_id: "mem_rewrite".to_string(),
                previous_body: "stale".to_string(),
                new_body: "fresh".to_string(),
            }],
            "only the changed candidate is a rewrite"
        );
        assert_eq!(
            out.recalled,
            vec!["mem_unchanged".to_string(), "mem_equal".to_string()],
            "the evidence-free and the equal-bodied candidates are recalled"
        );
        assert_eq!(
            out.previous_versions,
            vec![
                ("mem_rewrite".to_string(), "stale".to_string()),
                ("mem_equal".to_string(), "same text".to_string()),
            ],
            "every rewritten or equal candidate saves its previous version"
        );
        assert!(out.retired.is_empty());
        assert!(out.bounded_loss);
    }

    #[test]
    fn superseded_candidates_are_not_consolidated() {
        let first = active("mem_1", "superseded body", vec![evidence("doc/a")]);
        let second = record(
            "mem_2",
            "successor body",
            vec![],
            MemoryStatus::Active,
            Some("mem_1".to_string()),
        );
        let mut map = BTreeMap::new();
        map.insert("doc/a".to_string(), "fresh".to_string());
        let out = consolidate(&[first, second], &MapSource(map));
        assert_eq!(
            out.superseded_skipped,
            vec!["mem_1".to_string()],
            "the superseded candidate is skipped, not consolidated"
        );
        assert_eq!(out.recalled, vec!["mem_2".to_string()]);
        assert!(
            out.rewrites.is_empty(),
            "the skipped candidate is not rewritten"
        );
        assert!(out.retired.is_empty());
        assert!(out.previous_versions.is_empty());
        assert!(out.bounded_loss);
    }

    #[test]
    fn bounded_loss_holds_when_every_retired_candidate_is_preserved() {
        let candidates = vec![
            active("mem_r1", "body one", vec![evidence("gone/1")]),
            active("mem_r2", "body two", vec![evidence("gone/2")]),
            active("mem_rewrite", "stale", vec![evidence("doc/a")]),
        ];
        let mut map = BTreeMap::new();
        map.insert("doc/a".to_string(), "fresh".to_string());
        let out = consolidate(&candidates, &MapSource(map));
        assert_eq!(
            out.retired,
            vec!["mem_r1".to_string(), "mem_r2".to_string()]
        );
        for id in &out.retired {
            assert!(
                out.previous_versions.iter().any(|(saved, _)| saved == id),
                "retired {id} is preserved in previous_versions"
            );
        }
        assert!(out.bounded_loss, "every retired id is preserved");
        assert_eq!(out.rewrites.len(), 1);
    }
}
