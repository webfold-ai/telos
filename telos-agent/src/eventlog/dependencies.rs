//! Observed inputs and results. These pins are local evidence only. Neither
//! an event digest nor a successful tool call grants reuse or execution.
use super::{Event, EventKind};
use std::collections::BTreeMap;
use telos_core::store::{canonical_json, sha256_hex};
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Observation {
    pub seq: u64,
    pub kind: &'static str,
    pub digest: String,
    pub input_seq: Option<u64>,
}
#[derive(Default, Debug)]
pub(super) struct Dependencies {
    pub(super) rows: Vec<Observation>,
    calls: BTreeMap<(u64, String), u64>,
    attempts: BTreeMap<(u64, u64), u64>,
    last: BTreeMap<u64, u64>,
}
impl Dependencies {
    pub(super) fn replay(events: &[Event]) -> Self {
        let mut state = Self::default();
        for event in events {
            state.observe(event)
        }
        state
    }
    pub(super) fn observe(&mut self, event: &Event) {
        use serde_json::json;
        let (kind, input_seq, value) = match &event.kind {
            EventKind::ToolCallRequested(t) => {
                self.calls.insert((t.turn, t.call_id.clone()), event.seq);
                ("tool.input", None, json!([t.name, t.args]))
            }
            EventKind::ToolResultAppended(r) => (
                "tool.result",
                self.calls.remove(&(r.turn, r.call_id.clone())),
                json!([r.ok, r.output, r.error]),
            ),
            EventKind::Request(r) => {
                self.attempts.insert((r.turn, r.attempt), event.seq);
                self.last.insert(r.turn, event.seq);
                (
                    if r.request_hash.is_some() {
                        "inference.input"
                    } else {
                        "inference.opaque"
                    },
                    None,
                    json!([r.provider, r.model, r.request_hash]),
                )
            }
            EventKind::Response(r) => (
                "inference.response",
                self.attempts.remove(&(r.turn, r.attempt)),
                json!(r),
            ),
            EventKind::AssistantMessage(m) => (
                "inference.message",
                self.last.get(&m.turn).copied(),
                json!(m),
            ),
            EventKind::MemoryUse(m) => ("memory.read", None, json!([m.session, m.memory_ids])),
            EventKind::PromptBlock(b) => ("prompt.block", None, json!(b)),
            _ => return,
        };
        let digest =
            sha256_hex(canonical_json(&json!(["telos.observation.v1", kind, value])).as_bytes());
        self.rows.push(Observation {
            seq: event.seq,
            kind,
            digest,
            input_seq,
        });
    }
}
impl super::EventLog {
    pub fn observations(&self) -> &[Observation] {
        &self.dependencies.rows
    }
    pub fn dependents(&self, digest: &str) -> impl Iterator<Item = &Observation> {
        let inputs: std::collections::BTreeSet<_> = self
            .observations()
            .iter()
            .filter(|r| r.digest == digest)
            .map(|r| r.seq)
            .collect();
        self.observations()
            .iter()
            .filter(move |r| r.input_seq.is_some_and(|seq| inputs.contains(&seq)))
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::{ToolCallRequested, ToolResultAppended};
    #[test]
    fn replay_preserves_tool_edges() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("tools.jsonl");
        let mut log = super::super::EventLog::create(&path).unwrap();
        for name in ["view_observe", "document.convert"] {
            log.append(EventKind::ToolCallRequested(ToolCallRequested {
                turn: 1,
                call_id: name.into(),
                name: name.into(),
                args: serde_json::json!({"secret":"private"}),
            }))
            .unwrap();
        }
        for name in ["document.convert", "view_observe"] {
            log.append(EventKind::ToolResultAppended(ToolResultAppended {
                turn: 1,
                call_id: name.into(),
                ok: true,
                output: name.into(),
                error: None,
            }))
            .unwrap();
        }
        let rows = log.observations();
        assert_eq!(rows[3].input_seq, Some(rows[0].seq));
        assert_eq!(log.dependents(&rows[1].digest).next(), Some(&rows[2]));
        assert!(!format!("{rows:?}").contains("private"));
        assert_eq!(
            super::super::EventLog::open(&path).unwrap().observations(),
            rows
        );
    }
}
