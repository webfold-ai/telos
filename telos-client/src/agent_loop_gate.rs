//! agent_loop_gate — telos-client's real (first) implementation of
//! `agent_loop::gate::PolicyGate` (TIM-SPEC.md T10): a `telos`-native host
//! that drives `TelosEngine::gate` directly, with no AIM/sangDB/Cedar-entity/
//! guardrail types anywhere near the trait boundary.
//!
//! This mirrors the exact `AgentContext::no_budget`/`ActionProposal::zero_cost`
//! shape `syndesi`'s own `gate_and_guardrail_check` already uses to call
//! Telos (`syndesi/src/main.rs`'s `agent`/`prop`/`telos_engine().gate(...)`
//! lines) — the same real, already-shipped call path, not a new one. What's
//! different here is that Telos alone IS the gate (syndesi folds it in as
//! the last of four layers behind its own `State`); `check_local` always
//! allows, because telos-policy has no separate synchronous, no-I/O concept
//! of its own to short-circuit on — every real decision happens inside
//! `check_full`'s unmodified `TelosEngine::gate` call.
//!
//! This adapter does not change what `PolicyEngine::authorize` decides. It
//! only translates `agent_loop::action::CodeAction` + a tool name into the
//! same `AgentContext`/`ActionProposal` shape syndesi already builds, calls
//! the real `gate()`, and maps the real `Decision{allowed, layer, reason}`
//! onto `Result<(), String>` — the trait's own contract.

use agent_loop::action::CodeAction;
use agent_loop::gate::{LocalDecision, PolicyGate};

use crate::TelosEngine;
use telos_policy::{ActionProposal, AgentContext};

/// A `telos`-native `PolicyGate`: no other enforcement layer in front of or
/// behind it, just the real Cedar -> ZEN -> P&L stack behind
/// `TelosEngine::gate`.
pub struct TelosPolicyGate {
    engine: TelosEngine,
    agent: AgentContext,
    subject: String,
}

impl TelosPolicyGate {
    /// `subject` is what shows up in a `dispatch_action` deny message
    /// (`PolicyGate::subject`) — kept independent of `agent.tenant_id` the
    /// same way syndesi's own `State::subject()` (`self.identity.subject()`)
    /// is a caller-facing label, not the Cedar/ZEN principal id.
    pub fn new(engine: TelosEngine, agent: AgentContext, subject: impl Into<String>) -> Self {
        Self {
            engine,
            agent,
            subject: subject.into(),
        }
    }

    /// The common, no-money case: `AgentContext::no_budget` + telos-policy's
    /// bundled default rulesets (permit-by-default Cedar, unlimited ZEN) —
    /// the exact rulesets `syndesi::build_telos_engine`'s fallback branch
    /// uses. The natural default for a host with no real P&L domain (e.g.
    /// `agent-loop`'s own action-dispatch loop running standalone).
    pub fn no_budget(tenant_id: impl Into<String>) -> Result<Self, String> {
        let tenant_id = tenant_id.into();
        Ok(Self::new(
            TelosEngine::with_default_rulesets()?,
            AgentContext::no_budget(tenant_id.clone()),
            tenant_id,
        ))
    }
}

impl PolicyGate for TelosPolicyGate {
    fn subject(&self) -> String {
        self.subject.clone()
    }

    /// telos-policy has no synchronous, no-I/O fast path of its own — the
    /// real decision lives entirely inside `check_full`'s `TelosEngine::gate`
    /// call. Always allowing here changes nothing about what gets decided;
    /// it just means Telos's own stack is evaluated once, not twice.
    fn check_local(&self, _action: &CodeAction) -> LocalDecision {
        LocalDecision::Allow
    }

    async fn check_full(&self, _action: &CodeAction, tool_name: &str) -> Result<(), String> {
        let prop = ActionProposal::zero_cost(format!("agent_loop.tool.{tool_name}"));
        let decision = self.engine.gate(&self.agent, &prop).await;
        if decision.allowed {
            Ok(())
        } else {
            Err(format!(
                "telos denied [{}]: {}",
                decision.layer.map(|l| l.as_str()).unwrap_or("unknown"),
                decision.reason
            ))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use agent_loop::gate::dispatch_action;

    /// telos-policy's own margin ruleset directory, real files on disk — not
    /// a fabricated fixture. `TelosEngine::from_repo` reads
    /// `policies/cedar/margin.cedar` relative to this path and pairs it with
    /// the real `MARGIN_SPEND_BANDS_JDM` table.
    fn telos_policy_repo_root() -> std::path::PathBuf {
        std::path::PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/../telos-policy"))
    }

    #[tokio::test]
    async fn allow_flows_through_the_adapter_under_default_rulesets() {
        // Real rulesets syndesi itself runs with in production
        // (`build_telos_engine`'s fallback branch): permit-by-default Cedar,
        // unlimited ZEN. A zero-cost proposal must be allowed.
        let gate = TelosPolicyGate::no_budget("agent-loop-test").unwrap();
        let result = dispatch_action(
            &gate,
            &CodeAction::Think {
                thought: "hi".into(),
            },
            "think",
            true,
            false,
        )
        .await;
        assert!(result.ok, "expected allow, got: {:?}", result.error);
    }

    #[tokio::test]
    async fn deny_flows_through_the_adapter_under_margins_real_cedar_policy() {
        // Real margin.cedar (not a fabricated policy) requires
        // `attribution_method` to be one of a fixed set for its `permit` to
        // fire (`policies/cedar/margin.cedar`, layer 2). `ActionProposal::
        // zero_cost`'s `attribution_method` is `"n/a"`, which is not in that
        // set — Cedar's own real, unmodified evaluation denies (default-deny,
        // no permit fires), before ZEN or the P&L gate are even reached.
        let engine = TelosEngine::from_repo(&telos_policy_repo_root()).unwrap();
        let agent = AgentContext::no_budget("agent-loop-test");
        let gate = TelosPolicyGate::new(engine, agent, "agent-loop-test");

        let result = dispatch_action(
            &gate,
            &CodeAction::Bash {
                command: "rm -rf /tmp/x".into(),
            },
            "bash",
            true,
            false,
        )
        .await;
        assert!(!result.ok);
        let err = result.error.unwrap();
        assert!(
            err.contains("telos denied [cedar]"),
            "expected a real Cedar-layer deny, got: {err}"
        );
    }

    #[tokio::test]
    async fn check_local_always_allows_deferring_the_real_decision_to_check_full() {
        let gate = TelosPolicyGate::no_budget("agent-loop-test").unwrap();
        assert_eq!(
            gate.check_local(&CodeAction::Think {
                thought: "x".into()
            }),
            LocalDecision::Allow
        );
    }
}
