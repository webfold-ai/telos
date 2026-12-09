//! The transcript: the canonical projection of an event log (T4 replay
//! equality is defined against this). Deterministic — the fold of events
//! into the ordered model-visible work: assistant messages and tool
//! call/result pairs.

use serde::{Deserialize, Serialize};

use crate::types::{Event, EventKind};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "item", rename_all = "snake_case")]
pub enum TranscriptItem {
    Assistant {
        content: String,
    },
    ToolCall {
        call_id: String,
        name: String,
    },
    ToolResult {
        call_id: String,
        ok: bool,
        output: String,
        error: Option<String>,
    },
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Transcript {
    pub items: Vec<TranscriptItem>,
}

impl Transcript {
    pub fn from_events(events: &[Event]) -> Self {
        let mut items = Vec::new();
        for event in events {
            match &event.kind {
                EventKind::AssistantMessage(m) => {
                    items.push(TranscriptItem::Assistant {
                        content: m.content.clone(),
                    });
                }
                EventKind::ToolCallRequested(c) => items.push(TranscriptItem::ToolCall {
                    call_id: c.call_id.clone(),
                    name: c.name.clone(),
                }),
                EventKind::ToolResultAppended(r) => items.push(TranscriptItem::ToolResult {
                    call_id: r.call_id.clone(),
                    ok: r.ok,
                    output: r.output.clone(),
                    error: r.error.clone(),
                }),
                _ => {}
            }
        }
        Self { items }
    }

    /// Never-orphan invariant: every tool call has exactly one result, and no
    /// result exists without a call. Returns the first violation.
    pub fn orphan_violation(&self) -> Option<String> {
        use std::collections::HashMap;
        let mut calls: HashMap<String, usize> = HashMap::new();
        let mut results: HashMap<String, usize> = HashMap::new();
        for item in &self.items {
            match item {
                TranscriptItem::ToolCall { call_id, .. } => {
                    *calls.entry(call_id.clone()).or_default() += 1;
                }
                TranscriptItem::ToolResult { call_id, .. } => {
                    *results.entry(call_id.clone()).or_default() += 1;
                }
                _ => {}
            }
        }
        for (id, n) in &calls {
            let got = results.get(id).copied().unwrap_or(0);
            if got != 1 {
                return Some(format!(
                    "tool_use {id}: {n} call(s), {got} result(s) — expected exactly one result"
                ));
            }
        }
        for id in results.keys() {
            if !calls.contains_key(id) {
                return Some(format!("result {id} has no tool_use"));
            }
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::{
        AssistantMessage, ToolCallRequested, ToolResult, ToolResultAppended, TurnFinish,
        TurnFinished,
    };

    fn ev(seq: u64, kind: EventKind) -> Event {
        Event::new(seq, kind)
    }

    #[test]
    fn folds_events_into_ordered_items() {
        let events = vec![
            ev(
                0,
                EventKind::AssistantMessage(AssistantMessage {
                    turn: 0,
                    content: "doing it".into(),
                    reasoning: None,
                }),
            ),
            ev(
                1,
                EventKind::ToolCallRequested(ToolCallRequested {
                    turn: 0,
                    call_id: "a".into(),
                    name: "write".into(),
                    args: serde_json::json!({}),
                }),
            ),
            ev(
                2,
                EventKind::ToolResultAppended(ToolResultAppended {
                    turn: 0,
                    call_id: "a".into(),
                    ok: true,
                    output: "wrote".into(),
                    error: None,
                }),
            ),
            ev(
                3,
                EventKind::TurnFinished(TurnFinished {
                    turn: 0,
                    reason: TurnFinish::Complete,
                }),
            ),
        ];
        let t = Transcript::from_events(&events);
        assert_eq!(t.items.len(), 3);
        assert_eq!(
            t.items[0],
            TranscriptItem::Assistant {
                content: "doing it".into()
            }
        );
        assert!(t.orphan_violation().is_none());
    }

    #[test]
    fn detects_orphaned_and_double_resulted_calls() {
        let mut t = Transcript::default();
        t.items.push(TranscriptItem::ToolCall {
            call_id: "a".into(),
            name: "write".into(),
        });
        assert!(t.orphan_violation().is_some(), "orphan undetected");
        let mut t2 = t.clone();
        t2.items.push(TranscriptItem::ToolResult {
            call_id: "a".into(),
            ok: true,
            output: String::new(),
            error: None,
        });
        assert!(t2.orphan_violation().is_none());
        t2.items.push(TranscriptItem::ToolResult {
            call_id: "a".into(),
            ok: true,
            output: String::new(),
            error: None,
        });
        assert!(t2.orphan_violation().is_some(), "double result undetected");
        let _ = ToolResult::denied("x", "y");
    }
}
