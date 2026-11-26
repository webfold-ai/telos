//! Decision type + the three-layer authorization engine.

use crate::proposal::{ActionProposal, AgentContext};
use margin_ledger::Dec;
use std::collections::HashMap;
use std::str::FromStr;

/// Where in the stack a decision was made.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DecisionLayer {
    Cedar,
    Zen,
    PnlGate,
    /// Diligence/claims integrity: evidence-verified, non-superseded,
    /// honest about enforced vs stored features (services/diligence).
    Integrity,
}

impl DecisionLayer {
    pub fn as_str(&self) -> &'static str {
        match self {
            DecisionLayer::Cedar => "cedar",
            DecisionLayer::Zen => "zen",
            DecisionLayer::PnlGate => "pnl_gate",
            DecisionLayer::Integrity => "integrity",
        }
    }
}

/// Authorization decision — always carried into the decision receipt.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct Decision {
    pub allowed: bool,
    pub layer: Option<DecisionLayer>,
    pub reason: String,
    /// Cedar policy hash + ZEN ruleset hash, pinned for re-derivation.
    pub policy_versions: HashMap<String, String>,
}

impl Decision {
    fn deny(layer: DecisionLayer, reason: impl Into<String>) -> Self {
        Self {
            allowed: false,
            layer: Some(layer),
            reason: reason.into(),
            policy_versions: HashMap::new(),
        }
    }

    fn allow(policy_versions: HashMap<String, String>) -> Self {
        Self {
            allowed: true,
            layer: Some(DecisionLayer::Cedar),
            reason: "all layers permit".into(),
            policy_versions,
        }
    }

    fn with_versions(mut self, v: HashMap<String, String>) -> Self {
        self.policy_versions = v;
        self
    }
}

/// Layer-3 spend band (from rules/jdm/commercial-rules.json).
#[derive(Debug, Clone)]
pub struct SpendBand {
    pub purpose: String,
    pub daily_cap_usdc: Dec,
    pub per_action_cap_usdc: Dec,
}

/// The authorization stack over the git-tracked Cedar + ZEN sources.
pub struct PolicyEngine {
    cedar: cedar_policy::PolicySet,
    cedar_src: String,
    zen_src: String,
    spend_bands: HashMap<String, SpendBand>,
}

impl PolicyEngine {
    /// Build the engine from repo files. Fails closed: any parse error is a
    /// construction failure — there is no "degraded allow" mode.
    pub fn from_repo(repo_root: &std::path::Path) -> Result<Self, String> {
        let cedar_src = std::fs::read_to_string(repo_root.join("policies/cedar/margin.cedar"))
            .map_err(|e| format!("cedar source unreadable: {e}"))?;
        let zen_src = std::fs::read_to_string(repo_root.join("rules/jdm/commercial-rules.json"))
            .map_err(|e| format!("esrc unreadable: {e}"))?;
        Self::from_sources(&cedar_src, &zen_src)
    }

    pub fn from_sources(cedar_src: &str, zen_src: &str) -> Result<Self, String> {
        let cedar = cedar_policy::PolicySet::from_str(cedar_src)
            .map_err(|e| format!("cedar parse: {e}"))?;
        let zen: serde_json::Value =
            serde_json::from_str(zen_src).map_err(|e| format!("zen parse: {e}"))?;

        let mut spend_bands = HashMap::new();
        if let Some(rows) = zen["tables"]["currency_limits"].as_array() {
            for row in rows {
                let purpose = row["input"]["purpose"].as_str().unwrap_or("").to_string();
                let band = SpendBand {
                    purpose: purpose.clone(),
                    daily_cap_usdc: parse_dec(&row["input"]["daily_cap_usdc"])?,
                    per_action_cap_usdc: parse_dec(&row["input"]["per_action_cap_usdc"])?,
                };
                spend_bands.insert(purpose, band);
            }
        }
        Ok(Self {
            cedar,
            cedar_src: cedar_src.into(),
            zen_src: zen_src.into(),
            spend_bands,
        })
    }

    /// Read-only view of the JDM spend band for a purpose (used by the
    /// planner for honest planning-time refusal). None = no band = will deny.
    pub fn spend_band(&self, purpose: &str) -> Option<&SpendBand> {
        self.spend_bands.get(purpose)
    }

    /// Full stack: Cedar → ZEN bands → P&L gate. First deny wins.
    pub fn authorize(&self, agent: &AgentContext, prop: &ActionProposal) -> Decision {
        let mut versions = HashMap::new();
        versions.insert("cedar".into(), short_hash(&self.cedar_src));
        versions.insert("zen".into(), short_hash(&self.zen_src));

        // ---- Layer 2: Cedar (identity/capability; real PolicySet eval) ----
        match self.eval_cedar(agent, prop) {
            Ok(true) => {}
            Ok(false) => {
                return Decision::deny(DecisionLayer::Cedar, "cedar policy denies")
                    .with_versions(versions)
            }
            Err(e) => {
                return Decision::deny(DecisionLayer::Cedar, format!("cedar eval error: {e}"))
                    .with_versions(versions)
            }
        }

        // ---- Layer  patch: ZEN spend bands ----
        let Some(band) = self.spend_bands.get(&prop.purpose) else {
            return Decision::deny(
                DecisionLayer::Zen,
                format!("no spend band for purpose '{}'", prop.purpose),
            )
            .with_versions(versions);
        };
        if prop.estimated_cost_worst_case > band.per_action_cap_usdc {
            return Decision::deny(
                DecisionLayer::Zen,
                format!(
                    "per-action cap {} < worst-case cost {} (purpose {})",
                    band.per_action_cap_usdc, prop.estimated_cost_worst_case, prop.purpose
                ),
            )
            .with_versions(versions);
        }
        if prop.estimated_cost_worst_case > agent.available_budget() {
            return Decision::deny(
                DecisionLayer::Zen,
                "cost exceeds available budget (earned + bootstrap)",
            )
            .with_versions(versions);
        }

        // ---- Layer 4: P&L gate ----
        if prop.lower_bound_profit <= Dec::ZERO {
            return Decision::deny(DecisionLayer::PnlGate, "lower-bound profit must be > 0")
                .with_versions(versions);
        }
        if prop.worst_case_cash_after < prop.protected_reserve {
            return Decision::deny(
                DecisionLayer::PnlGate,
                format!(
                    "worst-case cash {} would breach protected reserve {}",
                    prop.worst_case_cash_after, prop.protected_reserve
                ),
            )
            .with_versions(versions);
        }
        if !prop.counterparty_screened {
            return Decision::deny(DecisionLayer::PnlGate, "counterparty not screened")
                .with_versions(versions);
        }
        if prop.evidence_ids.is_empty() {
            return Decision::deny(DecisionLayer::PnlGate, "no evidence attached")
                .with_versions(versions);
        }

        Decision::allow(versions)
    }

    fn eval_cedar(&self, agent: &AgentContext, prop: &ActionProposal) -> Result<bool, String> {
        use cedar_policy::{
            Authorizer, Decision, Entities, Entity, EntityUid, Request, RestrictedExpression,
        };
        use std::collections::{HashMap, HashSet};

        let rx = |s: String| RestrictedExpression::new_string(s);
        let rb = |b: bool| RestrictedExpression::new_bool(b);

        // Principal: Margin::Agent — the tenant's agent instance.
        let agent_type = "Margin::Agent"
            .parse::<cedar_policy::EntityTypeName>()
            .map_err(|e| e.to_string())?;
        let agent_eid = cedar_policy::EntityId::new(format!("agent-{}", agent.tenant_id));
        let principal_uid = EntityUid::from_type_name_and_id(agent_type, agent_eid);
        let mut p_attrs: HashMap<String, RestrictedExpression> = HashMap::new();
        p_attrs.insert("tenant_id".into(), rx(agent.tenant_id.clone()));
        p_attrs.insert(
            "earned_budget_available".into(),
            rx(agent.earned_budget_available.to_canonical_string()),
        );
        p_attrs.insert(
            "bootstrap_budget_remaining".into(),
            rx(agent.bootstrap_budget_remaining.to_canonical_string()),
        );
        let principal = Entity::new(principal_uid.clone(), p_attrs, HashSet::new())
            .map_err(|e| e.to_string())?;

        // Resource: Margin::Capability.
        let capability_type = "Margin::Capability"
            .parse::<cedar_policy::EntityTypeName>()
            .map_err(|e| e.to_string())?;
        let capability_eid = cedar_policy::EntityId::new(prop.capability.name.clone());
        let resource_uid = EntityUid::from_type_name_and_id(capability_type, capability_eid);
        let mut r_attrs: HashMap<String, RestrictedExpression> = HashMap::new();
        r_attrs.insert("name".into(), rx(prop.capability.name.clone()));
        r_attrs.insert(
            "side_effects".into(),
            RestrictedExpression::new_set(
                prop.capability
                    .side_effects
                    .iter()
                    .map(|s| rx(s.clone()))
                    .collect::<Vec<_>>(),
            ),
        );
        r_attrs.insert(
            "max_unit_cost".into(),
            rx(prop.capability.max_unit_cost.to_canonical_string()),
        );
        r_attrs.insert("requires_attribution_plan".into(), rb(true));
        r_attrs.insert("requires_rollback_plan".into(), rb(true));
        let resource = Entity::new(resource_uid.clone(), r_attrs, HashSet::new())
            .map_err(|e| e.to_string())?;

        // Action: Action::"invoke" — must exist in the entity set for evaluation.
        let action_type = "Action"
            .parse::<cedar_policy::EntityTypeName>()
            .map_err(|e| e.to_string())?;
        let action_eid = cedar_policy::EntityId::new("invoke");
        let action_uid = EntityUid::from_type_name_and_id(action_type, action_eid);
        let action = Entity::new_no_attrs(action_uid.clone(), HashSet::new());

        let entities = Entities::from_entities([principal, resource, action], None)
            .map_err(|e| e.to_string())?;

        let ctx = cedar_policy::Context::from_pairs([
            (
                "estimated_cost_worst_case".into(),
                rx(prop.estimated_cost_worst_case.to_canonical_string()),
            ),
            (
                "lower_bound_profit".into(),
                rx(prop.lower_bound_profit.to_canonical_string()),
            ),
            (
                "maximum_loss".into(),
                rx(prop.maximum_loss.to_canonical_string()),
            ),
            (
                "worst_case_cash_after".into(),
                rx(prop.worst_case_cash_after.to_canonical_string()),
            ),
            (
                "protected_reserve".into(),
                rx(prop.protected_reserve.to_canonical_string()),
            ),
            (
                "attribution_method".into(),
                rx(prop.attribution_method.clone()),
            ),
            ("has_stop_conditions".into(), rb(prop.has_stop_conditions)),
            ("has_rollback".into(), rb(prop.has_rollback)),
            (
                "counterparty_screened".into(),
                rb(prop.counterparty_screened),
            ),
        ])
        .map_err(|e| e.to_string())?;

        let request = Request::new(
            principal_uid,
            action_uid,
            resource_uid,
            ctx,
            None::<&cedar_policy::Schema>,
        )
        .map_err(|e| e.to_string())?;

        let ans = Authorizer::new().is_authorized(&request, &self.cedar, &entities);
        Ok(matches!(ans.decision(), Decision::Allow))
    }
}

fn parse_dec(v: &serde_json::Value) -> Result<Dec, String> {
    v.as_str()
        .and_then(|s| Dec::from_strict(s).ok())
        .ok_or_else(|| "bad or non-string decimal field".to_string())
}

fn short_hash(s: &str) -> String {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    s.hash(&mut h);
    format!("{:016x}", h.finish())
}
