//! The per-agent MCP tool profiles: the 0sec/Strix least-privilege table as
//! typed policy (Orca item orchestrate-active-pi-11-FJNEflstpE6xKp7tB2o4OR,
//! row 1 of `docs/0sec-strix-port.md`).
//!
//! The lesson (webfold-ai/0security, config/agent-profiles.v1.json, six rows —
//! console 94 tools, code 42, security 39, discovery 37, verify 41, report 51,
//! unknown agent 0): an agent sees only what its row grants, default deny, and
//! a profile is loaded strictly or refused. This module is the Telos side of
//! that row: the committed Cedar set
//! [`policies/cedar/agent_profiles.cedar`](../../policies/cedar/agent_profiles.cedar)
//! is the policy of record. 0security consumes it (slice P2 of the plan): it
//! pins a byte-identical copy of the Cedar text and renders its profile file
//! from it, its console loads that file checked against the set, and the drift
//! test here (`telos-policy/tests/agent_profiles.rs`) pins the GENERATED file as
//! its fixture (`tests/fixtures/agent-profiles.v1.json`): a difference in either
//! direction fails, so the test's role is "the consumer was regenerated".
//!
//! The request shape is the telos-gate one (`PolicyEngine::authorize`):
//! principal `Margin::Agent::"agent-{profile}"`, action `Action::"invoke"`,
//! resource `Margin::Capability` named `mcp.tool.{server}.{tool}`. The 0sec
//! consumer names the same tool `mcp__<server>__<tool>` — a 1:1 mapping.
//!
//! Fail-closed by construction: [`PolicyEngine::from_sources`] refuses a
//! policy that does not parse, every engine error is a denial, and a profile
//! name with no permit matches nothing (Cedar's default deny).

use crate::engine::{Decision, PolicyEngine, UNLIMITED_JDM};

/// The committed per-profile Cedar set (versioned with the binary, like the
/// bridge's allowlist).
pub const AGENT_PROFILES_CEDAR: &str = include_str!("../../policies/cedar/agent_profiles.cedar");

/// The six profile names, in the 0sec file's row order. A caller asking for a
/// name outside this set is denied, never defaulted.
pub const PROFILE_NAMES: [&str; 6] = [
    "console",
    "code",
    "security",
    "discovery",
    "verify",
    "report",
];

/// The resource name a profile call carries: `mcp.tool.{server}.{tool}`.
#[must_use]
pub fn resource_name(server: &str, tool: &str) -> String {
    format!("mcp.tool.{server}.{tool}")
}

/// The principal id the engine builds for a profile: `Margin::Agent::"agent-{profile}"`.
/// The engine owns the `agent-` prefix ([`PolicyEngine::authorize`] wraps the
/// tenant id itself), so a caller passes the bare profile name.
#[must_use]
pub fn principal_id(profile: &str) -> String {
    format!("agent-{profile}")
}

/// The per-profile Cedar gate.
pub struct AgentProfileGate {
    engine: PolicyEngine,
}

impl AgentProfileGate {
    /// Build from the embedded policy set.
    ///
    /// # Errors
    /// The engine's message when the committed Cedar stops parsing (fail
    /// closed: there is no degraded-allow mode).
    pub fn embedded() -> Result<Self, String> {
        Self::from_cedar(AGENT_PROFILES_CEDAR)
    }

    /// Build from caller-supplied Cedar (tests use mutated variants to prove
    /// the negative paths).
    ///
    /// # Errors
    /// The engine's message when the Cedar does not parse.
    pub fn from_cedar(cedar: &str) -> Result<Self, String> {
        // A profile decision is never a money decision: UNLIMITED_JDM is the
        // non-money caller's documented choice and lets only Cedar deny.
        Ok(Self {
            engine: PolicyEngine::from_sources(cedar, UNLIMITED_JDM)?,
        })
    }

    /// Authorize one MCP tool for one profile.
    ///
    /// Unknown profile, unknown server and unknown tool all fall out of Cedar's
    /// default deny; an engine error is a denial carrying the error text.
    #[must_use]
    pub fn authorize(&self, profile: &str, server: &str, tool: &str) -> Decision {
        let mut proposal = crate::ActionProposal::zero_cost("agent-profile");
        proposal.capability = crate::types::Capability {
            name: resource_name(server, tool),
            side_effects: vec!["tool_call".into()],
            max_unit_cost: crate::Dec::ZERO,
        };
        let agent = crate::proposal::AgentContext::no_budget(profile.to_string());
        self.engine.authorize_blocking(&agent, &proposal)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_embedded_policy_parses() {
        AgentProfileGate::embedded().expect("the committed profile policy parses");
    }

    #[test]
    fn the_six_profile_names_are_the_fixture_rows() {
        let fx = serde_json::from_str::<serde_json::Value>(include_str!(
            "../../tests/fixtures/agent-profiles.v1.json"
        ))
        .expect("the pinned fixture parses");
        let rows: Vec<&String> = fx["profiles"]["console"]["agents"]
            .as_object()
            .expect("fixture carries agent rows")
            .keys()
            .collect();
        assert_eq!(rows.len(), PROFILE_NAMES.len());
        for name in PROFILE_NAMES {
            assert!(
                rows.iter().any(|r| r.as_str() == name),
                "profile {name} has no fixture row"
            );
        }
    }
}
