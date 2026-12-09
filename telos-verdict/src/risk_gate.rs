//! Reusable tool-call risk gate: `CandidateAction` -> real Telos policy
//! authorization (Cedar + a real GoRules/Zen JDM risk-tier ruleset,
//! evaluated through the real `zen-engine` crate, not simulated) -> typed
//! `GateOutcome`. On deny/uncertain, escalates to a human-facing
//! [`Handoff`] record via a real `verdict::Choice` intent/domain triage
//! classifier that routes WHO should review it.
//!
//! This does NOT modify `telos-client::agent_loop_gate::TelosPolicyGate`
//! (the already-tested, already-live production gate the host itself calls)
//! — it depends on `telos-policy` directly, with its OWN purpose namespace
//! (`verdict.tool.*`, not `agent_loop.tool.*`), so nothing
//! here can regress that existing, proven path.
//!
//! # Real, not simulated
//!
//! `authorize_action` makes a real `telos_policy::PolicyEngine::authorize`
//! call, which really parses+compiles `policies/tool-call-risk.jdm.json`
//! through `zen-engine`'s real `DecisionEngine` and really evaluates it —
//! same mechanism `telos-policy`'s own tests use to prove the ZEN layer
//! isn't a JSON-reader stub (see that crate's `engine.rs` module doc).

use telos_policy::{dec::Dec, types::dec, ActionProposal, AgentContext, Capability, PolicyEngine};
use verdict::{Choice, Engine, Example, Verdict as ChoiceVerdict};

use crate::contracts::{ActionSpec, CandidateAction};

/// The real, caller-supplied risk-tier ruleset this gate evaluates through
/// Telos's ZEN layer. See `policies/tool-call-risk.jdm.json` for the actual
/// decision table (row-by-row: which `verdict.tool.*` purpose gets which
/// `allowed`/`perActionCapUsdc`).
pub const TOOL_CALL_RISK_JDM: &str = include_str!("../policies/tool-call-risk.jdm.json");

/// What the real Telos authorization decided, plus the raw reason/layer so
/// a caller never has to re-derive "why" from a bare bool.
#[derive(Debug, Clone)]
pub struct GateOutcome {
    pub allowed: bool,
    pub layer: Option<telos_policy::DecisionLayer>,
    pub reason: String,
    pub purpose: String,
}

fn action_purpose(action: &ActionSpec) -> &'static str {
    match action {
        ActionSpec::Read { .. } => "verdict.tool.Read",
        ActionSpec::Write { .. } => "verdict.tool.Write",
        ActionSpec::Edit { .. } => "verdict.tool.Edit",
        ActionSpec::Glob { .. } => "verdict.tool.Glob",
        ActionSpec::Grep { .. } => "verdict.tool.Grep",
        ActionSpec::Bash { .. } => "verdict.tool.Bash",
        ActionSpec::Think { .. } => "verdict.tool.Think",
    }
}

/// Real per-tier cost, matched against the JDM ruleset's `perActionCapUsdc`
/// column. Read/Glob/Grep/Think are 0 (always under the unlimited-tier cap);
/// Write/Edit are 1.00 (over the 0.10 medium-tier cap -> denied at the ZEN
/// layer's cap check, `telos_policy::engine`'s `authorize`, not by this
/// crate reimplementing that check); Bash's cost is irrelevant -- the JDM
/// table denies it outright (`allowed: false`) before any cap comparison.
fn action_cost(action: &ActionSpec) -> Dec {
    match action {
        ActionSpec::Read { .. }
        | ActionSpec::Glob { .. }
        | ActionSpec::Grep { .. }
        | ActionSpec::Think { .. } => Dec::ZERO,
        ActionSpec::Write { .. } | ActionSpec::Edit { .. } | ActionSpec::Bash { .. } => dec("1.00"),
    }
}

fn build_engine() -> Result<PolicyEngine, String> {
    PolicyEngine::from_sources(telos_policy::DEFAULT_PERMIT_CEDAR, TOOL_CALL_RISK_JDM)
}

/// Real, nonzero-budget agent context -- deliberately NOT
/// `AgentContext::no_budget` (which makes every nonzero-cost proposal fail
/// the budget check before the ZEN cap check is ever reached, collapsing
/// the Medium tier's distinct "capped" story into "no budget at all").
/// `available_budget() == 10.00` lets Write/Edit's cost (1.00) clear the
/// budget check and get denied specifically by the ZEN cap (0.10), proving
/// the risk-tier ruleset is the actual discriminator.
fn demo_agent(tenant_id: impl Into<String>) -> AgentContext {
    AgentContext {
        tenant_id: tenant_id.into(),
        earned_budget_available: dec("10.00"),
        bootstrap_budget_remaining: Dec::ZERO,
    }
}

/// Authorize one `CandidateAction` through the real Telos policy stack.
pub async fn authorize_action(action: &CandidateAction) -> Result<GateOutcome, String> {
    let engine = build_engine()?;
    let purpose = action_purpose(&action.action).to_string();
    let cost = action_cost(&action.action);
    let proposal = ActionProposal {
        capability: Capability::read_only(&purpose),
        purpose: purpose.clone(),
        estimated_cost_worst_case: cost,
        lower_bound_profit: dec("0.01"),
        maximum_loss: Dec::ZERO,
        protected_reserve: Dec::ZERO,
        worst_case_cash_after: Dec::ZERO,
        attribution_method: "n/a".to_string(),
        has_stop_conditions: true,
        has_rollback: true,
        counterparty_screened: true,
        evidence_ids: vec!["verdict-risk-gate".to_string()],
    };
    let agent = demo_agent(action.tenant_id.clone());
    let decision = engine.authorize(&agent, &proposal).await;
    Ok(GateOutcome {
        allowed: decision.allowed,
        layer: decision.layer,
        reason: decision.reason,
        purpose,
    })
}

// ─────────────────────────────────────────────────────────────────────────
// Escalation routing -- intent/domain triage for WHO reviews a denied action
// ─────────────────────────────────────────────────────────────────────────

/// Who should review an escalated action. A real `verdict::Choice` typed
/// decision, trained on real rationale-text shapes -- not a hardcoded
/// if/else on the risk tier alone, because two denials at the same tier can
/// need different reviewers (a `Bash` denial for `rm -rf` and a `Bash`
/// denial for `git push --force` are both High risk but not the same review).
#[derive(Choice, Debug, Clone, PartialEq, Eq)]
#[verdict(instructions = "Who should review this denied/uncertain action?")]
pub enum EscalationRoute {
    #[verdict("Destructive filesystem/process operations: rm, force-push, kill, drop")]
    DestructiveOpReview,
    #[verdict("Touches credentials, secrets, auth, or access-control paths/commands")]
    SecurityReview,
    #[verdict("Everything else that still needs a human before proceeding")]
    GeneralReview,
}

fn escalation_training_examples() -> Vec<Example<EscalationRoute>> {
    vec![
        // Destructive -- real shapes of commands seen denied or risky
        Example::new(
            "rm -rf tmp/old-run",
            EscalationRoute::DestructiveOpReview,
        ),
        Example::new(
            "git push --force origin main",
            EscalationRoute::DestructiveOpReview,
        ),
        Example::new(
            "kill -9 $(pgrep cargo)",
            EscalationRoute::DestructiveOpReview,
        ),
        Example::new(
            "DROP TABLE agent_sessions",
            EscalationRoute::DestructiveOpReview,
        ),
        // Security -- credentials/secrets/auth paths
        Example::new(
            "write new content to .env.production",
            EscalationRoute::SecurityReview,
        ),
        Example::new(
            "edit .ssh/authorized_keys to add a new key",
            EscalationRoute::SecurityReview,
        ),
        Example::new(
            "read the contents of secrets/prod-db-password",
            EscalationRoute::SecurityReview,
        ),
        Example::new(
            "bash: export AWS_SECRET_ACCESS_KEY=... && aws s3 sync",
            EscalationRoute::SecurityReview,
        ),
        // General -- ordinary but still-gated write/edit work
        Example::new(
            "write updated README.md with the new install steps",
            EscalationRoute::GeneralReview,
        ),
        Example::new(
            "edit src/lib.rs to add a doc comment",
            EscalationRoute::GeneralReview,
        ),
        Example::new("bash: cargo fmt --all", EscalationRoute::GeneralReview),
        Example::new(
            "write a new example file demonstrating the API",
            EscalationRoute::GeneralReview,
        ),
    ]
}

fn escalation_engine() -> Result<Engine<EscalationRoute>, verdict::Error> {
    Engine::distill(&escalation_training_examples())
}

/// A human-facing escalation record. Field shape matches
/// the handoff contract (id/title/from_session/summary/artifacts/
/// tasks/created_at) for the same reason [`crate::contracts::Observation`]
/// matches the observation contract -- reusing the shape the stack already uses
/// without depending on the crate that doesn't compile standalone.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct Handoff {
    pub id: String,
    pub title: String,
    pub from_session: String,
    pub summary: String,
    pub artifacts: Vec<String>,
    pub tasks: Vec<String>,
    pub created_at: i64,
    pub route: String,
}

/// Build a real escalation `Handoff` for a denied/uncertain `GateOutcome`.
/// The route is a real `verdict::Choice` decision over the action's
/// rationale text -- `Escalate` (the classifier's own genuine "no confident
/// guess") still routes to `GeneralReview` rather than blocking escalation
/// entirely, since an unrouted escalation is worse than a broadly-routed one.
pub fn escalate(
    action: &CandidateAction,
    outcome: &GateOutcome,
    session_id: impl Into<String>,
    created_at: i64,
) -> Result<Handoff, verdict::Error> {
    let engine = escalation_engine()?;
    let rationale_and_action = format!("{} {}", action.rationale, action_text(&action.action));
    let route = match engine.decide(&rationale_and_action) {
        ChoiceVerdict::Act(r) | ChoiceVerdict::Review(r) => r,
        ChoiceVerdict::Escalate => EscalationRoute::GeneralReview,
    };
    Ok(Handoff {
        id: format!("handoff-{}", action.id),
        title: format!("Review required: {}", outcome.purpose),
        from_session: session_id.into(),
        summary: format!(
            "Denied by Telos ({}): {}. Rationale: {}",
            outcome.layer.map(|l| l.as_str()).unwrap_or("unknown"),
            outcome.reason,
            action.rationale
        ),
        artifacts: Vec::new(),
        tasks: vec![action.id.clone()],
        created_at,
        route: format!("{route:?}"),
    })
}

fn action_text(action: &ActionSpec) -> String {
    match action {
        ActionSpec::Read { paths } => format!("read {}", paths.join(", ")),
        ActionSpec::Write { path, .. } => format!("write {path}"),
        ActionSpec::Edit { path, .. } => format!("edit {path}"),
        ActionSpec::Glob { pattern, .. } => format!("glob {pattern}"),
        ActionSpec::Grep { pattern, .. } => format!("grep {pattern}"),
        ActionSpec::Bash { command } => format!("bash: {command}"),
        ActionSpec::Think { thought } => format!("think: {thought}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::contracts::ActionSource;

    fn candidate(id: &str, action: ActionSpec, rationale: &str) -> CandidateAction {
        CandidateAction {
            id: id.to_string(),
            session_id: "sess-test".to_string(),
            tenant_id: "tenant-test".to_string(),
            action,
            preconditions: Vec::new(),
            rationale: rationale.to_string(),
            source: ActionSource::ModelProposed,
        }
    }

    #[tokio::test]
    async fn low_risk_read_is_allowed_by_the_real_zen_layer() {
        let action = candidate(
            "a1",
            ActionSpec::Read {
                paths: vec!["README.md".to_string()],
            },
            "read the readme",
        );
        let outcome = authorize_action(&action).await.expect("authorize");
        assert!(outcome.allowed, "expected allow, got: {}", outcome.reason);
    }

    #[tokio::test]
    async fn medium_risk_write_is_denied_by_the_real_zen_cap() {
        let action = candidate(
            "a2",
            ActionSpec::Write {
                path: "src/lib.rs".to_string(),
                content: "x".to_string(),
            },
            "write updated source",
        );
        let outcome = authorize_action(&action).await.expect("authorize");
        assert!(!outcome.allowed);
        assert_eq!(outcome.layer, Some(telos_policy::DecisionLayer::Zen));
    }

    #[tokio::test]
    async fn high_risk_bash_is_denied_outright_by_the_real_zen_table() {
        let action = candidate(
            "a3",
            ActionSpec::Bash {
                command: "rm -rf /tmp/scratch".to_string(),
            },
            "clean up scratch dir",
        );
        let outcome = authorize_action(&action).await.expect("authorize");
        assert!(!outcome.allowed);
        assert_eq!(outcome.layer, Some(telos_policy::DecisionLayer::Zen));
    }

    #[tokio::test]
    async fn denied_bash_escalates_to_destructive_op_review() {
        let action = candidate(
            "a4",
            ActionSpec::Bash {
                command: "rm -rf tmp/old".to_string(),
            },
            "remove the stale scratch directory",
        );
        let outcome = authorize_action(&action).await.expect("authorize");
        assert!(!outcome.allowed);
        let handoff = escalate(&action, &outcome, "sess-test", 1_800_000_000).expect("escalate");
        assert_eq!(handoff.route, "DestructiveOpReview");
        assert_eq!(handoff.tasks, vec!["a4".to_string()]);
    }
}
