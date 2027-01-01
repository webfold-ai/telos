//! Re-evaluate only the dependencies named by one recorded recall.
//! A host supplies an authorized append-only history and an active recall
//! sequence from this session. Never carry memory bodies into the inbox.
use super::{AgentError, ClaimOutcome, EventKind, EventLog, TurnInput};
use std::collections::{BTreeMap, BTreeSet};
use telos_core::memory::{effective, MemoryRecord, MemoryStatus};
use telos_core::store::{canonical_json, sha256_hex};

/// Original memory id and current replacement. None denotes retraction.
pub type MemoryChanges = BTreeMap<String, Option<String>>;

fn invalid() -> AgentError {
    AgentError::Log("invalid memory dependency history or recall".into())
}

fn changes(ids: &[String], records: &[MemoryRecord]) -> Result<MemoryChanges, AgentError> {
    if ids.len() > 4096 {
        return Err(invalid());
    }
    let folded = effective(records);
    let index: BTreeMap<_, _> = folded
        .iter()
        .map(|r| (r.record.memory_id.as_str(), r))
        .collect();
    if index.len() != records.len() {
        return Err(invalid());
    }
    let mut result = BTreeMap::new();
    let mut steps = 0usize;
    for id in ids.iter().collect::<BTreeSet<_>>() {
        let mut at = id.as_str();
        let mut visited = BTreeSet::new();
        loop {
            steps += 1;
            if steps > 65536 || !visited.insert(at) {
                return Err(invalid());
            }
            let r = index.get(at).ok_or_else(invalid)?;
            if r.retracted_by.is_some() || r.record.status == MemoryStatus::Retracted {
                result.insert(id.clone(), None);
                break;
            }
            if let Some(next) = r.superseded_by.as_deref() {
                at = next;
                continue;
            }
            if !r.is_live() {
                return Err(invalid());
            }
            if at != id.as_str() {
                result.insert(id.clone(), Some(at.to_owned()));
            }
            break;
        }
    }
    Ok(result)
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
        if workspace.is_empty()
            || session.is_empty()
            || workspace.len() > 256
            || session.len() > 256
        {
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
        let delta = changes(&recall.memory_ids, records)?;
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
