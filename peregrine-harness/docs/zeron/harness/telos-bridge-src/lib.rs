//! `peregrine-telos-bridge` — Peregrine's telos gate at the agent-done seam.
//!
//! The Peregrine substrate's contract: "agent says it's done" is not the same
//! as "agent is allowed to mark it done". Before a `Done { status: Completed }`
//! event reaches a consumer (the UI, a sync layer, a caretakerd evidence
//! pipeline), it must pass through [`telos_client::TelosEngine::gate`].
//!
//! If the gate returns `Decision { allowed: false, .. }`, this bridge:
//!   - Downgrades the `Done` event to `DoneStatus::Errored`.
//!   - Sets `error` to the gate's `reason`.
//!   - Emits a separate `AgentEvent::TeloGateVerdict` BEFORE the downgraded
//!     `Done`, so consumers can show "telos denied: <reason>" in the UI
//!     instead of just "agent failed".
//!
//! If the gate returns `Decision { allowed: true, .. }`, the `Done` event
//! passes through unchanged, preceded by a `TeloGateVerdict { allowed: true }`.
//!
//! The bridge is a thin wrapper — it owns NO agent state. It wraps any stream
//! of [`AgentEvent`] (typically `BoxStream<'static, Result<AgentEvent, E>>`)
//! and emits the same event shape. The telos gate call is per-Done; other
//! events pass through unchanged.
//!
//! # Where it sits
//!
//! ```text
//!   pi session ─► peregrine-agent-harness ─► TelosBridge ─► peregrine-agentd / peregrine-engine
//!                                                (or any downstream)
//! ```
//!
//! # Non-money callers
//!
//! telos is money-aware in general (its Cedar + ZEN + P&L gate). Peregrine
//! coding-agent runs don't have a real money domain — they're running an
//! agent in a workspace, not executing a margin-style business action. The
//! default rulesets (`TelosEngine::with_default_rulesets()`) are
//! permit-by-default: they don't reference the money fields, so a
//! `ActionProposal::zero_cost("peregrine coding-agent: done")` always
//! returns `allowed: true`. Future per-tenant config flips this.

use std::pin::Pin;
use std::task::{Context, Poll};

use async_stream::try_stream;
use futures::{Stream, StreamExt};
use telos_client::{TelosActionProposal, TelosAgentContext, TelosDecision, TelosEngine};
use peregrine_proto::{AgentEvent, DoneStatus};

/// Wrap a `BoxStream` of `AgentEvent`s, gating every `Done { status: Completed }`
/// through the telos gate before forwarding. Non-Done events pass through unchanged.
///
/// The stream must be `Pin<Box<dyn Stream<Item = Result<AgentEvent, E>> + Send>>, E: Send + '`
/// (the shape peregrine-agent-harness's `AcpHarness::run` returns). We forward the
/// error type untouched — telos does not introduce new failure modes; if it
/// denies, that's a normal `Done(Errored)` event, not an error.
pub fn gate_stream<E>(
    inner: Pin<Box<dyn Stream<Item = Result<AgentEvent, E>> + Send>>,
    telos: TelosEngine,
    agent: TelosAgentContext,
) -> impl Stream<Item = Result<AgentEvent, E>>
where
    E: 'static,
{
    try_stream! {
        let mut inner = inner;
        while let Some(event) = inner.next().await {
            let event = event?;
            match event {
                AgentEvent::Done { status: DoneStatus::Completed, result, error, session_id } => {
                    // Only the "completed" status needs gating. Interrupted /
                    // Errored are the agent's own admission of failure — no
                    // gate needed.
                    let proposal = TelosActionProposal::zero_cost(
                        "peregrine coding-agent: assistant turn completed",
                    );
                    let decision = telos.gate(&agent, &proposal).await;
                    yield verdict_event(&decision, session_id.as_deref());
                    if decision.allowed {
                        // Allowed — forward the original Completed event.
                        yield AgentEvent::Done {
                            status: DoneStatus::Completed,
                            result,
                            error,
                            session_id,
                        };
                    } else {
                        // Denied — downgrade to Errored with the gate's reason.
                        // The agent's transcript is unchanged; only the
                        // completion marker reflects the gate's verdict.
                        yield AgentEvent::Done {
                            status: DoneStatus::Errored,
                            result: None,
                            error: Some(format!(
                                "telos denied: {}",
                                if decision.reason.is_empty() { "no reason given" } else { &decision.reason }
                            )),
                            session_id,
                        };
                    }
                }
                other => yield other,
            }
        }
    }
}

/// Build a `TeloGateVerdict` event from a decision. Useful when a caller
/// wants to emit the verdict WITHOUT gating (e.g. for tests, or for a caller
/// that gates at a different seam).
pub fn verdict_event(decision: &TelosDecision, session_id: Option<&str>) -> AgentEvent {
    AgentEvent::TeloGateVerdict {
        allowed: decision.allowed,
        layer: decision.layer.as_ref().map(|l| l.as_str().to_owned()),
        reason: decision.reason.clone(),
        policy_versions: decision.policy_versions.0.iter()
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect(),
        session_id: session_id.map(str::to_owned),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use async_stream::try_stream;
    use futures::stream;
    use telos_client::{TelosAgentContext, TelosEngine};
    use telos_policy::PolicyEngine;
    use peregrine_proto::{AgentEvent, DoneStatus, TextDelta};

    fn test_engine() -> TelosEngine {
        // DEFAULT_PERMIT_CEDAR + UNLIMITED_JDM: zero-cost proposals always allow.
        TelosEngine::with_default_rulesets().expect("default rulesets must build")
    }

    fn text_event() -> AgentEvent {
        AgentEvent::TextDelta { text: "hello".into() }
    }

    fn completed_event() -> AgentEvent {
        AgentEvent::Done {
            status: DoneStatus::Completed,
            result: None,
            error: None,
            session_id: Some("sess-1".into()),
        }
    }

    fn interrupted_event() -> AgentEvent {
        AgentEvent::Done {
            status: DoneStatus::Interrupted,
            result: None,
            error: None,
            session_id: Some("sess-1".into()),
        }
    }

    fn errored_event() -> AgentEvent {
        AgentEvent::Done {
            status: DoneStatus::Errored,
            result: None,
            error: Some("crash".into()),
            session_id: Some("sess-1".into()),
        }
    }

    fn run_through(events: Vec<AgentEvent>) -> Vec<AgentEvent> {
        let s: Pin<Box<dyn Stream<Item = Result<AgentEvent, ()>> + Send>> =
            Box::pin(stream::iter(events.into_iter().map(Ok)));
        let agent = TelosAgentContext::no_budget("test-tenant");
        let telos = test_engine();
        let rt = tokio::runtime::Runtime::new().unwrap();
        rt.block_on(async {
            let gated = gate_stream(s, telos, agent);
            gated.map(|r| r.unwrap()).collect().await
        })
    }

    #[tokio::test]
    async fn text_passes_through_unchanged() {
        let s: Pin<Box<dyn Stream<Item = Result<AgentEvent, ()>> + Send>> =
            Box::pin(stream::iter(vec![Ok(text_event())]));
        let agent = TelosAgentContext::no_budget("test-tenant");
        let telos = test_engine();
        let mut gated = Box::pin(gate_stream(s, telos, agent));
        let event = gated.next().await.unwrap().unwrap();
        assert!(matches!(event, AgentEvent::TextDelta { .. }));
    }

    #[tokio::test]
    async fn completed_emits_verdict_then_completed_with_default_rules() {
        let s: Pin<Box<dyn Stream<Item = Result<AgentEvent, ()>> + Send>> =
            Box::pin(stream::iter(vec![Ok(completed_event())]));
        let agent = TelosAgentContext::no_budget("test-tenant");
        let telos = test_engine();
        let mut gated = Box::pin(gate_stream(s, telos, agent));
        // First event: verdict
        let verdict = gated.next().await.unwrap().unwrap();
        match verdict {
            AgentEvent::TeloGateVerdict { allowed, .. } => assert!(allowed),
            other => panic!("expected verdict event first, got {:?}", other),
        }
        // Second event: the original Completed passes through
        let done = gated.next().await.unwrap().unwrap();
        match done {
            AgentEvent::Done { status, .. } => assert_eq!(status, DoneStatus::Completed),
            other => panic!("expected Done, got {:?}", other),
        }
    }

    #[tokio::test]
    async fn interrupted_passes_through_without_verdict() {
        // Interrupted is the agent's own admission — no gate needed.
        let s: Pin<Box<dyn Stream<Item = Result<AgentEvent, ()>> + Send>> =
            Box::pin(stream::iter(vec![Ok(interrupted_event())]));
        let agent = TelosAgentContext::no_budget("test-tenant");
        let telos = test_engine();
        let mut gated = Box::pin(gate_stream(s, telos, agent));
        let event = gated.next().await.unwrap().unwrap();
        match event {
            AgentEvent::Done { status, .. } => assert_eq!(status, DoneStatus::Interrupted),
            other => panic!("expected Done(Interrupted), got {:?}", other),
        }
        // No further events.
        assert!(gated.next().await.is_none());
    }

    #[tokio::test]
    async fn errored_passes_through_without_verdict() {
        let s: Pin<Box<dyn Stream<Item = Result<AgentEvent, ()>> + Send>> =
            Box::pin(stream::iter(vec![Ok(errored_event())]));
        let agent = TelosAgentContext::no_budget("test-tenant");
        let telos = test_engine();
        let mut gated = Box::pin(gate_stream(s, telos, agent));
        let event = gated.next().await.unwrap().unwrap();
        match event {
            AgentEvent::Done { status, error, .. } => {
                assert_eq!(status, DoneStatus::Errored);
                assert_eq!(error.as_deref(), Some("crash"));
            }
            other => panic!("expected Done(Errored), got {:?}", other),
        }
        assert!(gated.next().await.is_none());
    }

    #[tokio::test]
    async fn multiple_completions_each_gated() {
        // Two turns, both completed. Each emits its own verdict.
        let s: Pin<Box<dyn Stream<Item = Result<AgentEvent, ()>> + Send>> =
            Box::pin(stream::iter(vec![
                Ok(completed_event()),
                Ok(text_event()),
                Ok(completed_event()),
            ]));
        let agent = TelosAgentContext::no_budget("test-tenant");
        let telos = test_engine();
        let mut gated = Box::pin(gate_stream(s, telos, agent));
        // First verdict + completed
        let _v1 = gated.next().await.unwrap().unwrap();
        let _d1 = gated.next().await.unwrap().unwrap();
        // text
        let _t = gated.next().await.unwrap().unwrap();
        // Second verdict + completed
        let v2 = gated.next().await.unwrap().unwrap();
        let d2 = gated.next().await.unwrap().unwrap();
        assert!(matches!(v2, AgentEvent::TeloGateVerdict { allowed: true, .. }));
        assert!(matches!(d2, AgentEvent::Done { status: DoneStatus::Completed, .. }));
        assert!(gated.next().await.is_none());
    }

    #[tokio::test]
    async fn stream_error_passes_through() {
        // The bridge must NOT swallow harness errors — they're not Done events,
        // they pass through with their original `Result::Err` shape.
        let s: Pin<Box<dyn Stream<Item = Result<AgentEvent, &'static str>> + Send>> =
            Box::pin(stream::iter(vec![Err("boom")]));
        let agent = TelosAgentContext::no_budget("test-tenant");
        let telos = test_engine();
        let mut gated = Box::pin(gate_stream(s, telos, agent));
        let err = gated.next().await.unwrap();
        assert_eq!(err.unwrap_err(), "boom");
    }
}
