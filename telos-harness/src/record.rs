//! The harness record, its identity hash and its freshness.
//!
//! The shape is the one `syndesi harness generate` wrote to
//! `<repo>/.harness/harness.json`, field for field, so an existing slot can be
//! read into a keyed record without a translation table. What changed is not the
//! shape but the home: it lives under a key, in the durable store, never in a
//! working tree.

use serde::{Deserialize, Serialize};
use telos_pure_core::hash::{sha256, Sha256};

/// Bumped when the record shape changes, so an old record reads as STALE instead
/// of being silently misread.
pub const SCHEMA: u32 = 1;
/// Bumped when the compiled policy changes (constraint set, ranking, steps), for
/// the same reason. A harness compiled by an older policy is STALE, not wrong.
/// Policy 2 narrows `.git` to components/resolved prefixes. Policy-1 records
/// require explicit regeneration after an approved engine update; neither loading
/// a record nor this source change migrates or rewrites any live record.
pub const POLICY: u32 = 2;

/// One constraint in the numbered list. `rank` 0 is a refusal: the engine will
/// not authorise an action that trips it, whatever the phase. Ranks above 0 are
/// obligations on the agent, most urgent first.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Constraint {
    pub id: String,
    pub rank: u8,
    /// Where the constraint came from: `machine floor`, or the document path.
    pub source: String,
    pub text: String,
    /// The machine-checkable form of the constraint (`path:.env`), when there is
    /// one. `check` is what `authorize_action` enforces.
    #[serde(default)]
    pub check: Option<String>,
}

/// One verification step. `command` is `None` when the step is a judgement call
/// the agent has to make, which `verify` reports but cannot run.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Step {
    pub id: String,
    pub text: String,
    #[serde(default)]
    pub command: Option<String>,
}

/// The content hash of one source document, so staleness is a comparison and not
/// a timestamp guess.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SourceDigest {
    pub path: String,
    pub hash: String,
}

/// A per-task harness. Keyed by [`crate::HarnessKey`]; this struct does not carry
/// the key, the store does, so a record can never claim to belong to a key it was
/// not filed under.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Harness {
    pub schema: u32,
    pub policy: u32,
    pub task: String,
    /// The task or session the harness was generated for. Equal to the task half
    /// of the key at generation time; kept in the record so a reader who is
    /// given only the record can still say whose it is.
    pub task_id: String,
    #[serde(default)]
    pub session_id: Option<String>,
    pub repo: String,
    pub repo_root: String,
    pub created_by: String,
    pub phase: String,
    pub constraints: Vec<Constraint>,
    pub steps: Vec<Step>,
    pub created_unix: i64,
    pub task_hash: String,
    pub sources: Vec<SourceDigest>,
}

impl Harness {
    /// The constraints whose rank makes them a refusal, in rank order.
    pub fn refusals(&self) -> impl Iterator<Item = &Constraint> {
        self.constraints.iter().filter(|c| c.rank == 0)
    }

    /// Recompute the identity hash from the world as it is now.
    ///
    /// `task_hash` covers exactly what makes a harness *this* task's: the task
    /// text, the schema and policy versions, and the content of every source
    /// document the constraint list was compiled from. It does not cover mtimes,
    /// branches or the phase — none of those change what the agent was told to
    /// do, and treating them as identity is what made every doc edit stale every
    /// agent's slot.
    pub fn recompute_hash(task: &str, sources: &[SourceDigest]) -> String {
        let mut h = Sha256::new();
        h.update(SCHEMA.to_le_bytes());
        h.update(POLICY.to_le_bytes());
        h.update(task.trim().as_bytes());
        h.update(&[0]);
        for s in sources {
            h.update(s.path.as_bytes());
            h.update(&[0]);
            h.update(s.hash.as_bytes());
            h.update(&[0]);
        }
        hex16(&h.finalize())
    }

    /// The identity hash of the sources as they are on disk now.
    pub fn hash_now(&self) -> String {
        let sources = crate::compile::source_digests(std::path::Path::new(&self.repo_root));
        Self::recompute_hash(&self.task, &sources)
    }
}

pub(crate) fn hex16(digest: &[u8]) -> String {
    digest[..8].iter().map(|b| format!("{b:02x}")).collect()
}

/// The sha256 of a document's bytes, as 16 hex characters — the same width the
/// old `harness.json` `sources[].hash` used, so the two can be compared.
pub fn digest_file(path: &std::path::Path) -> Option<String> {
    let bytes = std::fs::read(path).ok()?;
    Some(hex16(&sha256(&bytes)))
}

/// FRESH, STALE (with the reason) or ABSENT.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Freshness {
    /// The stored hash still describes the task and its sources.
    Fresh,
    /// The harness exists but no longer matches: the task changed, a source
    /// document changed, or it was compiled by an older schema/policy.
    Stale { reason: String },
    /// No harness for this key, in this store.
    Absent,
}

impl Freshness {
    pub fn is_fresh(&self) -> bool {
        matches!(self, Freshness::Fresh)
    }

    pub fn verdict_word(&self) -> &'static str {
        match self {
            Freshness::Fresh => "FRESH",
            Freshness::Stale { .. } => "STALE",
            Freshness::Absent => "ABSENT",
        }
    }
}

impl Harness {
    pub fn freshness(&self) -> Freshness {
        if self.schema != SCHEMA {
            return Freshness::Stale {
                reason: format!(
                    "record schema {} is not this engine's schema {SCHEMA}",
                    self.schema
                ),
            };
        }
        if self.policy != POLICY {
            return Freshness::Stale {
                reason: format!(
                    "compiled by policy {} and this engine is policy {POLICY}",
                    self.policy
                ),
            };
        }
        let root = std::path::Path::new(&self.repo_root);
        let now = crate::compile::source_digests(root);
        let mut changed: Vec<String> = Vec::new();
        for old in &self.sources {
            match now.iter().find(|n| n.path == old.path) {
                Some(n) if n.hash == old.hash => {}
                Some(_) => changed.push(format!("{} (edited)", old.path)),
                None => changed.push(format!("{} (gone)", old.path)),
            }
        }
        for new in &now {
            if !self.sources.iter().any(|o| o.path == new.path) {
                changed.push(format!("{} (new)", new.path));
            }
        }
        let hash = Harness::recompute_hash(&self.task, &now);
        if hash != self.task_hash || !changed.is_empty() {
            return Freshness::Stale {
                reason: format!(
                    "the constraints no longer match {}: {}",
                    if changed.is_empty() {
                        "the task".to_string()
                    } else {
                        changed.join(", ")
                    },
                    if hash == self.task_hash {
                        "hash unchanged"
                    } else {
                        "task_hash moved"
                    }
                ),
            };
        }
        Freshness::Fresh
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn record(policy: u32) -> Harness {
        Harness {
            schema: SCHEMA,
            policy,
            task: "synthetic policy revision".into(),
            task_id: "synthetic-task".into(),
            session_id: None,
            repo: "synthetic/repo".into(),
            // Policy mismatch must refuse before consulting any filesystem path.
            repo_root: "/not-consulted-by-policy-mismatch".into(),
            created_by: "synthetic test".into(),
            phase: "Harness".into(),
            constraints: vec![],
            steps: vec![],
            created_unix: 0,
            task_hash: Harness::recompute_hash("synthetic policy revision", &[]),
            sources: vec![],
        }
    }

    #[test]
    fn policy_one_records_are_stale_even_with_a_current_task_hash() {
        assert_eq!(POLICY, 2);
        let old = record(1);
        assert!(matches!(old.freshness(), Freshness::Stale { reason }
            if reason == "compiled by policy 1 and this engine is policy 2"));
        assert_eq!(old.policy, 1, "reading does not migrate the record");
    }

    #[test]
    fn regeneration_uses_a_different_identity_without_changing_the_schema() {
        let current = record(POLICY);
        let mut old_hash = Sha256::new();
        old_hash.update(SCHEMA.to_le_bytes());
        old_hash.update(1u32.to_le_bytes());
        old_hash.update(current.task.as_bytes());
        old_hash.update(&[0]);
        assert_eq!(SCHEMA, 1);
        assert_ne!(current.task_hash, hex16(&old_hash.finalize()));
        assert_eq!(
            current.task_hash,
            Harness::recompute_hash(&current.task, &[])
        );
    }
}
