//! Re-evaluate only the dependencies named by one recorded recall.
//! A host supplies an authorized append-only history and an active recall
//! sequence from this session. Never carry memory bodies into the inbox.
use super::{AgentError, ClaimOutcome, EventKind, EventLog, TurnInput};
use std::collections::{BTreeMap, BTreeSet};
use telos_core::memory::{evidence_memory_refs, MemoryRecord, MemoryStatus};
use telos_core::store::{canonical_json, sha256_hex};

/// Original memory id and current replacement. None denotes retraction.
pub type MemoryChanges = BTreeMap<String, Option<String>>;

fn invalid() -> AgentError {
    AgentError::Log("invalid memory dependency history or recall".into())
}

/// Session-local projection of an authorized memory stream. No bodies or prompts.
/// Apply each committed row once in append order, rebuilding on gaps or rotation.
/// Existing MemoryIndex remains the searchable index over the authoritative log.
pub struct MemoryDependencies {
    workspace: String,
    session: String,
    links: BTreeMap<String, Link>,
    subscriptions: subscriptions::Routing,
}
#[derive(serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Link {
    next: Option<String>,
    removed: bool,
    active: bool,
    evidence: Vec<String>,
}
impl MemoryDependencies {
    pub fn new(workspace: &str, session: &str) -> Result<Self, AgentError> {
        if workspace.is_empty()
            || session.is_empty()
            || workspace.len() > 256
            || session.len() > 256
        {
            return Err(invalid());
        }
        Ok(Self {
            workspace: workspace.into(),
            session: session.into(),
            links: BTreeMap::new(),
            subscriptions: Default::default(),
        })
    }
    pub fn append(&mut self, row: &MemoryRecord) -> Result<(), AgentError> {
        if row.memory_id.is_empty() || self.links.contains_key(&row.memory_id) {
            return Err(invalid());
        }
        let evidence = evidence_memory_refs(row);
        if evidence.len() > 4096 {
            return Err(invalid());
        }
        let removed = row.status == MemoryStatus::Retracted;
        if let Some(previous) = row.supersedes.as_deref() {
            let link = self.links.get_mut(previous).ok_or_else(invalid)?;
            self.subscriptions.invalidate(previous);
            if removed {
                link.removed = true;
            } else {
                link.next = Some(row.memory_id.clone());
            }
        }
        self.links.insert(
            row.memory_id.clone(),
            Link {
                next: None,
                removed,
                active: row.status == MemoryStatus::Active,
                evidence,
            },
        );
        Ok(())
    }
    /// Resolve only named roots and their current transitive evidence.
    /// An incomplete authorized history is an error, never an inferred deletion.
    pub fn changes(&self, ids: &[String]) -> Result<MemoryChanges, AgentError> {
        self.resolve(ids, |_| {})
    }
    fn resolve(
        &self,
        ids: &[String],
        mut visit: impl FnMut(&str),
    ) -> Result<MemoryChanges, AgentError> {
        if ids.len() > 4096 {
            return Err(invalid());
        }
        let mut todo = ids.to_vec();
        let mut seen = BTreeSet::new();
        let mut result = BTreeMap::new();
        let mut steps = 0usize;
        let mut edges = ids.len();
        while let Some(id) = todo.pop() {
            if !seen.insert(id.clone()) {
                continue;
            }
            let mut at = id.as_str();
            loop {
                steps += 1;
                if steps > 65536 {
                    return Err(invalid());
                }
                visit(at);
                let link = self.links.get(at).ok_or_else(invalid)?;
                if link.removed {
                    result.insert(id.clone(), None);
                    break;
                }
                if let Some(next) = link.next.as_deref() {
                    at = next;
                    continue;
                }
                if !link.active {
                    return Err(invalid());
                }
                if at != id.as_str() {
                    result.insert(id.clone(), Some(at.to_owned()));
                }
                edges += link.evidence.len();
                if edges > 65536 {
                    return Err(invalid());
                }
                todo.extend(link.evidence.iter().cloned());
                break;
            }
        }
        Ok(result)
    }
}

impl EventLog {
    /// Call after a durable memory update or when recovering an outstanding
    /// subscription. The host authorizes workspace/session and selected recall
    /// before supplying the complete history. Reuse the same sequence on retry.
    /// After successful refresh subscribe to the newly recorded MemoryUse.
    pub fn claim_memory_update(
        &mut self,
        workspace: &str,
        session: &str,
        recall_seq: u64,
        records: &[MemoryRecord],
    ) -> Result<Option<(MemoryChanges, ClaimOutcome)>, AgentError> {
        let mut index = MemoryDependencies::new(workspace, session)?;
        for row in records {
            index.append(row)?;
        }
        self.claim_indexed_memory_update(workspace, session, recall_seq, &index)
    }
    /// Reuse a projection across many recalls. Claims stay in this log.
    pub fn claim_indexed_memory_update(
        &mut self,
        workspace: &str,
        session: &str,
        recall_seq: u64,
        index: &MemoryDependencies,
    ) -> Result<Option<(MemoryChanges, ClaimOutcome)>, AgentError> {
        if index.workspace != workspace || index.session != session {
            return Err(invalid());
        }
        let event = self
            .events()
            .get(usize::try_from(recall_seq).map_err(|_| invalid())?)
            .ok_or_else(invalid)?;
        let EventKind::MemoryUse(recall) = &event.kind else {
            return Err(invalid());
        };
        if event.seq != recall_seq || recall.session != session {
            return Err(invalid());
        }
        let delta = index.changes(&recall.memory_ids)?;
        if delta.is_empty() {
            return Ok(None);
        }
        let key = serde_json::json!([
            "telos.memory.refresh.v1",
            workspace,
            session,
            recall_seq,
            delta
        ]);
        let digest = sha256_hex(canonical_json(&key).as_bytes());
        let input = TurnInput::Scheduled {
            job: format!("memory:{digest}"),
        };
        let claim = self.claim_with_id(&format!("memory:{digest}"), &input)?;
        Ok(Some((delta, claim)))
    }
}
mod projection;
pub use projection::ProjectionCodec;
mod subscriptions;

mod live;
