//! Entry point for evaluating a proposed payment route through Telos policy.
use crate::{ActionProposal, AgentContext, Decision, PolicyEngine};

/// Evaluate all configured policy layers before a route or PSP call.
pub async fn evaluate(
    engine: &PolicyEngine,
    agent: &AgentContext,
    proposal: &ActionProposal,
) -> Decision {
    engine.authorize(agent, proposal).await
}
