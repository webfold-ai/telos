//! `trace_emit` — translate intent's `EventKind` into a memoryfold
//! `TraceEventInput`, the substrate contract that the open-ontology
//! transcription consumes.
//!
//! This is the **intent half of T19** (memoryfold holds the substrate;
//! this file is the producer). The function is pure: same `EventKind`
//! value, same `TraceEventInput`. Persistence is the caller's job —
//! the natural sink is `iotadb::Lorelake::commit_indexed` on a row keyed
//! by `("tracenode", session_id, node_id)`, and the row face is the
//! `memoryfold::TraceNode` JSON.
//!
//! ## What this module does NOT do
//!
//! - **No I/O.** No file writes, no network, no Lorelake handle.
//! - **No schema migration.** The `EventKind` enum and the
//!   `TraceKind` enum are the union of the existing Webfold primitives;
//!   the mapping is many-to-one, not many-to-many.
//! - **No strix-scope dependency.** `branch_scope: Option<String>` is
//!   carried as an opaque string; the strix-scope ScopeId (T01) is
//!   separate work and not yet a code dependency.
//!
//! ## Source
//!
//! - Webfold subspace: `prime-agent-features-in`, scope-3.
//! - Operately tasks: T18 (memoryfold side, Done) and T19 (this file).
//! - Branch: `yokoszn/t19-trace-emit` on `Webfold/intent`.
//! - Companion: `Webfold/memoryfold` `yokoszn/t19-trace-ontology`.
//! - Companion: `webfold-ai/iotadb` `yokoszn/t19-trace-sink` (T19 follow-on).

#![allow(dead_code)] // wired in T19; not yet called by the seam.

use std::time::{SystemTime, UNIX_EPOCH};

use crate::types::{
    AssistantMessage, EventKind, ProvenanceLogged, ToolCallRequested, ToolResultAppended,
};

/// Re-export the memoryfold substrate so the intent side does not duplicate the taxonomy.
/// This is the only Webfold dependency this file introduces.
pub use iotadb::memory::trace_ontology::{
    Actor, Confidence, NodeStatus, TraceEventInput, TraceKind,
};

/// Build a `TraceEventInput` from a single `EventKind` produced by the telos-agent seam
/// (`telos-agent/src/seam.rs:36-94`). The function is total: every variant returns
/// either a `TraceEventInput` or `None` for events the trace does not care about (e.g.
/// `StreamDispatch` and `ProvenanceLogged` are bookkeeping, not content).
///
/// `session_id`, `actor`, `content` and `temporal_range` are best-effort from the event;
/// the caller (typically the seam) is responsible for filling in `parent_id` from the
/// running `EventLog` cursor.
///
/// `turn`: the `turn: u64` field on the seam's event constructors. Used as a stable
/// `parent_id` for action/observation pairs when the event does not carry its own.
///
/// `tool_name` and `tool_call_id` for action/observation events come from the seam's
/// `ToolCallRequested` and `ToolResultAppended` payloads.
#[must_use]
pub fn from_event_kind(
    kind: &EventKind,
    session_id: &str,
    turn: u64,
) -> Option<TraceEventInput> {
    let now_ms = unix_millis_now();
    let mut id = None;
    let mut parent_id = Some(format!("turn:{session_id}:{turn}"));
    let mut trace_kind = None;
    let mut content = String::new();
    let mut confidence = Confidence::Asserted;
    let mut actor = Actor::Agent;
    let mut status = NodeStatus::Active;
    let mut tool_name = None;
    let mut tool_call_id = None;

    match kind {
        EventKind::SessionStarted(s) => {
            id = Some(format!("session_start:{}:{}", session_id, s.session));
            trace_kind = Some(TraceKind::Intent);
            content = format!("session {} started (model {})", s.session, s.model);
            confidence = Confidence::Reported;
            status = NodeStatus::Active;
        }
        EventKind::TurnStarted(t) => {
            id = Some(format!("turn_start:{}:{}", session_id, t.turn));
            trace_kind = Some(TraceKind::Intent);
            content = format!("turn {} (intent: {:?})", t.turn, t.intent_kind);
            status = NodeStatus::Active;
        }
        EventKind::AssistantMessage(m) => {
            id = Some(format!("assistant:{}:{}", session_id, m.message_id));
            trace_kind = Some(TraceKind::Claim);
            content = m.text.clone();
            actor = Actor::Agent;
            status = NodeStatus::Active;
        }
        EventKind::ToolCallRequested(t) => {
            id = Some(format!("action:{}:{}", session_id, t.call_id));
            parent_id = Some(format!("turn:{session_id}:{turn}"));
            trace_kind = Some(TraceKind::Action);
            content = format!("call {} name={} args_len={}", t.call_id, t.name, t.args.len());
            tool_name = Some(t.name.clone());
            tool_call_id = Some(t.call_id.clone());
            actor = Actor::Agent;
            status = NodeStatus::Active;
        }
        EventKind::ToolResultAppended(t) => {
            id = Some(format!("observation:{}:{}", session_id, t.call_id));
            parent_id = Some(format!("action:{}:{}", session_id, t.call_id));
            trace_kind = Some(TraceKind::Observation);
            content = if t.ok {
                format!("ok: output_len={}", t.output.len())
            } else {
                format!("err: {}", t.error)
            };
            tool_call_id = Some(t.call_id.clone());
            // ok=true without explicit citations is asserted (the model said it worked);
            // ok=false is the model's own admission of failure and is reported rather than
            // asserted.
            confidence = if t.ok {
                Confidence::Asserted
            } else {
                Confidence::Reported
            };
            actor = Actor::Tool;
            status = if t.ok {
                NodeStatus::Active
            } else {
                NodeStatus::Stale
            };
        }
        EventKind::ApprovalDenied(a) => {
            id = Some(format!("decision:{}:{}", session_id, a.call_id));
            parent_id = Some(format!("action:{}:{}", session_id, a.call_id));
            trace_kind = Some(TraceKind::Decision);
            content = format!("denied {}: {}", a.tool, a.reason);
            actor = Actor::System;
            status = NodeStatus::Active;
            confidence = Confidence::Reported;
        }
        EventKind::ProvenanceLogged(p) => {
            id = Some(format!("provenance:{}:{}", session_id, p.id));
            trace_kind = Some(TraceKind::Policy);
            content = p.label.clone();
            actor = Actor::System;
            status = NodeStatus::Active;
            confidence = Confidence::Reported;
        }
        EventKind::TaskOpen(t) => {
            id = Some(format!("episode_open:{}:{}", session_id, t.task_id));
            trace_kind = Some(TraceKind::Hypothesis);
            content = t.intent.clone();
            actor = Actor::Agent;
            status = NodeStatus::Active;
        }
        EventKind::TaskClose(t) => {
            id = Some(format!("episode_close:{}:{}", session_id, t.task_id));
            parent_id = Some(format!("episode_open:{}:{}", session_id, t.task_id));
            trace_kind = Some(TraceKind::Outcome);
            content = format!("closed task {}", t.task_id);
            status = NodeStatus::Verified;
            confidence = Confidence::Asserted;
        }
        EventKind::SessionFinished(s) => {
            id = Some(format!("session_end:{}:{}", session_id, s.session));
            trace_kind = Some(TraceKind::Outcome);
            content = format!("session {} ended", s.session);
            status = NodeStatus::Verified;
        }
        EventKind::ErrorRaised(e) => {
            id = Some(format!("error:{}:{}", session_id, e.code));
            trace_kind = Some(TraceKind::Lesson);
            content = format!("error code={} message={}", e.code, e.message);
            status = NodeStatus::Disproved;
            confidence = Confidence::Reported;
        }
        // Bookkeeping events the trace does not care about.
        EventKind::StreamDispatch(_)
        | EventKind::StreamState(_)
        | EventKind::StreamResult(_)
        | EventKind::StreamCancel(_)
        | EventKind::StreamWait(_)
        | EventKind::Digest(_)
        | EventKind::ModelSwitch(_)
        | EventKind::Compaction(_)
        | EventKind::MemoryCurationSkipped(_)
        | EventKind::ToolRetention(_)
        | EventKind::Outcome(_)
        | EventKind::Feedback(_)
        | EventKind::GuardTrip(_)
        | EventKind::PlanProposed(_)
        | EventKind::Estimate(_)
        | EventKind::Actual(_)
        | EventKind::ClockAnchor(_)
        | EventKind::ClockStep(_)
        | EventKind::StreamRetry(_)
        | EventKind::TurnFinished(_)
        | EventKind::InboxClaimed(_)
        | EventKind::Forked(_)
        | EventKind::Request(_)
        | EventKind::Resume(_) => return None,
    }

    let id = id?;
    let trace_kind = trace_kind?;

    Some(TraceEventInput {
        id,
        parent_id,
        kind: trace_kind,
        content,
        session_id: session_id.to_string(),
        temporal_range: (now_ms, now_ms),
        source_refs: Vec::new(),
        actor,
        status,
        confidence,
        tool_name,
        tool_call_id,
        branch_scope: None,
    })
}

/// `now` in unix-milliseconds. Fails to `0` if the system clock is before the epoch
/// (i.e. on a misconfigured box), which the trace treats as a `Disproved` anchor in tests.
fn unix_millis_now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::{
        AssistantMessage, EventKind, ProvenanceLogged, ToolCallRequested, ToolResultAppended,
    };

    #[test]
    fn assistant_message_becomes_a_claim() {
        let event = EventKind::AssistantMessage(AssistantMessage {
            message_id: "m1".into(),
            turn: 1,
            text: "I think the manifest is empty because no commit happened.".into(),
        });
        let out = from_event_kind(&event, "sess_a", 1).expect("transcribe");
        assert_eq!(out.kind, TraceKind::Claim);
        assert_eq!(out.id, "assistant:sess_a:m1");
        assert!(out.content.contains("manifest"));
    }

    #[test]
    fn tool_call_then_result_becomes_action_then_observation() {
        let call = EventKind::ToolCallRequested(ToolCallRequested {
            turn: 7,
            call_id: "c1".into(),
            name: "shell".into(),
            args: serde_json::json!({"cmd": "ls"}),
        });
        let out = from_event_kind(&call, "sess_b", 7).expect("transcribe");
        assert_eq!(out.kind, TraceKind::Action);
        assert_eq!(out.tool_name.as_deref(), Some("shell"));
        assert_eq!(out.tool_call_id.as_deref(), Some("c1"));
        assert_eq!(out.parent_id.as_deref(), Some("turn:sess_b:7"));

        let result = EventKind::ToolResultAppended(ToolResultAppended {
            turn: 7,
            call_id: "c1".into(),
            ok: true,
            output: "file1\nfile2\n".into(),
            error: String::new(),
        });
        let out = from_event_kind(&result, "sess_b", 7).expect("transcribe");
        assert_eq!(out.kind, TraceKind::Observation);
        assert_eq!(out.parent_id.as_deref(), Some("action:sess_b:c1"));
        assert!(matches!(out.confidence, Confidence::Asserted));
    }

    #[test]
    fn failed_tool_result_marks_node_stale_and_reported() {
        let result = EventKind::ToolResultAppended(ToolResultAppended {
            turn: 1,
            call_id: "c2".into(),
            ok: false,
            output: String::new(),
            error: "permission denied".into(),
        });
        let out = from_event_kind(&result, "sess_c", 1).expect("transcribe");
        assert_eq!(out.kind, TraceKind::Observation);
        assert!(matches!(out.confidence, Confidence::Reported));
        assert!(matches!(out.status, NodeStatus::Stale));
    }

    #[test]
    fn provenance_logged_becomes_policy() {
        let event = EventKind::ProvenanceLogged(ProvenanceLogged {
            id: "p1".into(),
            label: "system-prompt:injected".into(),
            detail: None,
        });
        let out = from_event_kind(&event, "sess_d", 1).expect("transcribe");
        assert_eq!(out.kind, TraceKind::Policy);
    }

    #[test]
    fn bookkeeping_event_returns_none() {
        // StreamDispatch has no meaningful trace; the dispatcher records it but the
        // ontology does not need a node.
        let event = EventKind::StreamDispatch(crate::types::StreamDispatch {
            stream: "child_1".into(),
            kind: crate::types::StreamKind::SubAgent,
            parent: "main".into(),
            session: "sess_e".into(),
            child_session: None,
            prompt: "do thing".into(),
            model: "x".into(),
            tools: vec![],
            budget: None,
            expect_us: None,
            worktree: None,
        });
        assert!(from_event_kind(&event, "sess_e", 1).is_none());
    }
}
