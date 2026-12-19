//! The authorization gate: the existing `telos-policy` Cedar entry point, over
//! an allowlist. No policy engine lives here; this module only builds the same
//! request shape `telos-gate` builds and reads the decision back.

use std::collections::BTreeMap;

use telos_policy::{
    ActionProposal, AgentContext, Capability, Dec, PolicyEngine, UNLIMITED_JDM,
};

/// The bridge's Cedar allowlist (embedded: the policy is versioned with the binary).
pub const BRIDGE_CEDAR: &str = include_str!("../policies/bridge_mcp.cedar");

/// A tool name: `[a-z][a-z0-9_]{0,63}` (the gate wire's rule).
#[must_use]
pub fn valid_tool_name(s: &str) -> bool {
    let mut c = s.chars();
    matches!(c.next(), Some(x) if x.is_ascii_lowercase())
        && s.len() <= 64
        && c.all(|x| x.is_ascii_lowercase() || x.is_ascii_digit() || x == '_')
}

/// What the policy decided, as the bridge reports and receipts it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PolicyDecision {
    pub allowed: bool,
    pub reason: String,
    pub layer: Option<String>,
    pub policy_versions: BTreeMap<String, String>,
}

/// The Cedar gate.
pub struct BridgePolicy {
    engine: PolicyEngine,
}

impl BridgePolicy {
    /// Build from the embedded allowlist.
    ///
    /// # Errors
    /// The engine's message when the policy does not parse.
    pub fn embedded() -> Result<Self, String> {
        Self::from_cedar(BRIDGE_CEDAR)
    }

    /// Build from caller-supplied Cedar (tests use a narrower or wider set).
    ///
    /// # Errors
    /// The engine's message when the policy does not parse.
    pub fn from_cedar(cedar: &str) -> Result<Self, String> {
        // The ZEN table is never consulted by a tool-call decision beyond the
        // spend-band layer; UNLIMITED_JDM is the non-money caller's documented
        // choice and lets only Cedar deny.
        let engine = PolicyEngine::from_sources(cedar, UNLIMITED_JDM)?;
        Ok(Self { engine })
    }

    /// Authorize `tool` for the principal `tenant`.
    ///
    /// The shape is `telos-gate`'s exactly: resource `mcp.tool.{tool}`, action
    /// `invoke`, principal `agent-{tenant}`, a zero-cost proposal. Any engine
    /// error is a denial carrying the error text (fail closed).
    #[must_use]
    pub fn authorize(&self, tenant: &str, tool: &str, side_effect: &str) -> PolicyDecision {
        let mut proposal = ActionProposal::zero_cost("telos-bridge");
        proposal.capability = Capability {
            name: format!("mcp.tool.{tool}"),
            side_effects: side_effect_tags(side_effect),
            max_unit_cost: Dec::ZERO,
        };
        let agent = AgentContext::no_budget(tenant.to_string());
        let decision = self.engine.authorize_blocking(&agent, &proposal);
        PolicyDecision {
            allowed: decision.allowed,
            reason: decision.reason,
            layer: decision.layer.map(|l| l.as_str().to_string()),
            policy_versions: decision
                .policy_versions
                .iter()
                .map(|(k, v)| (k.clone(), v.clone()))
                .collect(),
        }
    }
}

/// The side-effect tags the capability carries, in telos' own vocabulary
/// (`telos-gate-core::wire::side_effect_tags` is the one definition; kept in
/// step by its test).
#[must_use]
pub fn side_effect_tags(side_effect: &str) -> Vec<String> {
    match side_effect {
        "write_local" => vec!["tool_call".into(), "write".into()],
        "write_external" => vec!["tool_call".into(), "write".into(), "external_state".into()],
        "destructive" => vec![
            "tool_call".into(),
            "write".into(),
            "external_state".into(),
            "irreversible".into(),
        ],
        _ => vec!["tool_call".into()],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TENANT: &str = "00000000-0000-0000-0000-000000000001";

    #[test]
    fn the_embedded_allowlist_permits_the_read_tools() {
        let p = BridgePolicy::embedded().unwrap();
        for tool in ["memory_recall", "policy_check", "receipt_list", "orca_status"] {
            let d = p.authorize(TENANT, tool, "read_only");
            assert!(d.allowed, "{tool}: {} ({:?})", d.reason, d.layer);
        }
    }

    #[test]
    fn the_write_tool_has_its_own_explicit_permit() {
        let p = BridgePolicy::embedded().unwrap();
        assert!(p.authorize(TENANT, "memory_record", "write_local").allowed);
    }

    #[test]
    fn a_tool_outside_the_allowlist_is_denied_with_the_policy_reason() {
        let p = BridgePolicy::embedded().unwrap();
        for tool in ["memory_forget", "shell", "orca_worktree_rm"] {
            let d = p.authorize(TENANT, tool, "read_only");
            assert!(!d.allowed, "{tool} was allowed");
            assert_eq!(d.layer.as_deref(), Some("cedar"));
            assert!(!d.reason.is_empty());
        }
    }

    #[test]
    fn an_empty_policy_denies_everything() {
        let p = BridgePolicy::from_cedar("").unwrap();
        assert!(!p.authorize(TENANT, "memory_recall", "read_only").allowed);
    }

    #[test]
    fn a_broken_policy_is_an_error_at_construction_not_a_permit() {
        assert!(BridgePolicy::from_cedar("permit ( this is not cedar").is_err());
    }

    #[test]
    fn tool_names_follow_the_gate_rule() {
        for good in ["memory_recall", "a", "orca_status"] {
            assert!(valid_tool_name(good), "{good}");
        }
        for bad in ["", "Memory", "a b", "9x", &"x".repeat(65)] {
            assert!(!valid_tool_name(bad), "{bad:?}");
        }
    }
}
