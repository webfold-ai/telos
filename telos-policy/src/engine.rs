//! Decision type + the three-layer authorization engine.
//!
//! Cedar (identity/capability) and the P&L gate are unchanged from margin's
//! `services/policy/src/engine.rs` — that logic was already real and tested.
//! The ZEN layer is NOT unchanged: margin's version read `rules/jdm/*.json`
//! with plain `serde_json` and only ever consulted a `currency_limits` table
//! by hand; the file's `decisions[].logic` JsonLogic blocks were dead, and no
//! `zen-engine`/`gorules` crate was a dependency anywhere. This version
//! evaluates a real JDM decision table through the real `zen-engine` crate.
//!
//! The ZEN ruleset is caller-supplied (see `PolicyEngine::from_sources`), not
//! hardcoded to margin's purpose-scoped dollar bands: discovered wiring
//! syndesi as Telos's second real caller (2026-09-19) -- syndesi's tool calls
//! (`read`/`bash`/`write`/...) have no "purpose" in margin's
//! research/marketing/tooling/settlement sense, so evaluating them against
//! margin's spend-band table would deny every normal syndesi action outright.
//! `unlimited.jdm.json` is the real (not faked) JDM table for callers with no
//! purpose-scoped spend limits configured yet.

use crate::dec::Dec;
use crate::proposal::{ActionProposal, AgentContext};
use serde_json::Value;
use std::collections::HashMap;
use std::str::FromStr;
use zen_engine::model::DecisionContent;
use zen_engine::DecisionEngine;

/// margin's real JDM decision table: purpose -> {daily_cap, per_action_cap}
/// spend bands, the same content its `currency_limits` table held, now
/// actually evaluated as a JDM graph. Use via `from_repo`/`MARGIN_SPEND_BANDS_JDM`.
pub const MARGIN_SPEND_BANDS_JDM: &str = include_str!("spend_bands.jdm.json");

/// A real, unconditional-allow JDM table for callers with no purpose-scoped
/// dollar limits configured. Still a real decision table evaluated through
/// `zen-engine` -- not a bypass of the ZEN layer, just an honest "no limits
/// configured yet" ruleset rather than reusing margin's, which doesn't apply.
pub const UNLIMITED_JDM: &str = include_str!("unlimited.jdm.json");

/// A permit-by-default Cedar ruleset for callers outside margin's money
/// domain (see the file's own header comment for why margin.cedar's hard
/// forbids don't apply to e.g. syndesi's coding-agent tool calls).
pub const DEFAULT_PERMIT_CEDAR: &str = include_str!("../policies/cedar/default-permit.cedar");

/// Where in the stack a decision was made.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DecisionLayer {
    Cedar,
    Zen,
    PnlGate,
    /// Diligence/claims integrity: evidence-verified, non-superseded,
    /// honest about enforced vs stored features.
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
///
/// Outcome is one of three, read in this order (fail-closed reading):
/// - `allowed == false`                        → Deny
/// - `allowed == true && !redact_fields.is_empty()` → Redact (forward the call
///   with the named fields stripped — see [`strip_fields`])
/// - `allowed == true && redact_fields.is_empty()`  → Allow
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct Decision {
    pub allowed: bool,
    pub layer: Option<DecisionLayer>,
    pub reason: String,
    /// Cedar policy hash + ZEN ruleset hash, pinned for re-derivation.
    pub policy_versions: HashMap<String, String>,
    /// Fields to strip from the forwarded arguments before the call runs.
    /// Empty on a plain Deny/Allow; only ever non-empty together with
    /// `allowed == true` (redaction narrows an allow, it never upgrades a
    /// deny). `#[serde(default)]` so receipts predating the field decode as
    /// plain allow/deny.
    #[serde(default)]
    pub redact_fields: Vec<String>,
}

impl Decision {
    fn deny(layer: DecisionLayer, reason: impl Into<String>) -> Self {
        Self {
            allowed: false,
            layer: Some(layer),
            reason: reason.into(),
            policy_versions: HashMap::new(),
            redact_fields: Vec::new(),
        }
    }

    fn allow(policy_versions: HashMap<String, String>) -> Self {
        Self {
            allowed: true,
            layer: Some(DecisionLayer::Cedar),
            reason: "all layers permit".into(),
            policy_versions,
            redact_fields: Vec::new(),
        }
    }

    fn redact(policy_versions: HashMap<String, String>, redact_fields: Vec<String>) -> Self {
        let mut d = Self::allow(policy_versions);
        d.reason = format!("permitted with fields redacted: {}", redact_fields.join(", "));
        d.redact_fields = redact_fields;
        d
    }

    /// The Redact outcome: forward the call, but with these fields stripped.
    pub fn is_redaction(&self) -> bool {
        self.allowed && !self.redact_fields.is_empty()
    }

    fn with_versions(mut self, v: HashMap<String, String>) -> Self {
        self.policy_versions = v;
        self
    }
}

/// Strip the named fields from `v` before a redacted call is forwarded.
/// Top-level object keys, or `dotted.paths` into nested objects. Unknown
/// fields are no-ops; non-object nodes pass through untouched. Returns a
/// clone — the caller's original arguments are never mutated.
pub fn strip_fields(v: &Value, fields: &[String]) -> Value {
    let mut out = v.clone();
    for field in fields {
        strip_one(&mut out, field.split('.').collect());
    }
    out
}

fn strip_one(node: &mut Value, mut path: Vec<&str>) {
    let Some(obj) = node.as_object_mut() else {
        return;
    };
    let key = path[0];
    if path.len() == 1 {
        obj.remove(key);
        return;
    }
    path.remove(0);
    if let Some(child) = obj.get_mut(key) {
        strip_one(child, path);
    }
}

/// The authorization stack: Cedar source + a real ZEN decision engine.
pub struct PolicyEngine {
    cedar: cedar_policy::PolicySet,
    cedar_src: String,
    zen_engine: DecisionEngine,
    zen_src: String,
    /// Per-tool (capability name → fields) redaction rules. A rule only ever
    /// narrows an allow — a denied call stays denied. Unconfigured names have
    /// no rule and pass through unredacted (fail-closed default: nothing is
    /// redacted unless explicitly configured, and a deny is never weakened).
    redaction_rules: HashMap<String, Vec<String>>,
}

impl PolicyEngine {
    /// Build the engine from repo files (Cedar source at the given path),
    /// using margin's real purpose-scoped spend bands for the ZEN layer.
    /// Fails closed: any parse error is a construction failure — there is no
    /// "degraded allow" mode.
    pub fn from_repo(repo_root: &std::path::Path) -> Result<Self, String> {
        let cedar_src = std::fs::read_to_string(repo_root.join("policies/cedar/margin.cedar"))
            .map_err(|e| format!("cedar source unreadable: {e}"))?;
        Self::from_sources(&cedar_src, MARGIN_SPEND_BANDS_JDM)
    }

    /// Build from caller-supplied Cedar + ZEN sources. Both are real,
    /// actually-evaluated rulesets (Cedar via `cedar-policy`, ZEN via
    /// `zen-engine`) — a caller with no purpose-scoped spend limits should
    /// pass `UNLIMITED_JDM`, not reuse margin's bands for an unrelated domain.
    pub fn from_sources(cedar_src: &str, zen_src: &str) -> Result<Self, String> {
        let cedar =
            cedar_policy::PolicySet::from_str(cedar_src).map_err(|e| format!("cedar parse: {e}"))?;
        let zen_engine = DecisionEngine::default();
        Ok(Self {
            cedar,
            cedar_src: cedar_src.into(),
            zen_engine,
            zen_src: zen_src.into(),
            redaction_rules: HashMap::new(),
        })
    }

    /// Configure a per-tool redaction rule: when a call to `capability_name`
    /// is otherwise allowed, forward it with `fields` stripped. Config is
    /// keyed by capability name (`ActionProposal::capability.name`).
    pub fn with_redaction_rule(
        mut self,
        capability_name: impl Into<String>,
        fields: Vec<String>,
    ) -> Self {
        self.redaction_rules
            .insert(capability_name.into(), fields);
        self
    }

    /// Bulk form of [`PolicyEngine::with_redaction_rule`].
    pub fn with_redaction_rules(mut self, rules: HashMap<String, Vec<String>>) -> Self {
        self.redaction_rules.extend(rules);
        self
    }

    /// Full stack: Cedar → ZEN (real JDM eval) → P&L gate. First deny wins.
    pub async fn authorize(&self, agent: &AgentContext, prop: &ActionProposal) -> Decision {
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

        // ---- Layer 3: ZEN spend bands (real JDM decision table) ----
        let zen_result = match self.eval_zen(prop).await {
            Ok(r) => r,
            Err(e) => {
                return Decision::deny(DecisionLayer::Zen, format!("zen eval error: {e}"))
                    .with_versions(versions)
            }
        };
        if !zen_result.allowed {
            return Decision::deny(
                DecisionLayer::Zen,
                format!("no spend band permits purpose '{}'", prop.purpose),
            )
            .with_versions(versions);
        }
        if prop.estimated_cost_worst_case > zen_result.per_action_cap_usdc {
            return Decision::deny(
                DecisionLayer::Zen,
                format!(
                    "per-action cap {} < worst-case cost {} (purpose {})",
                    zen_result.per_action_cap_usdc, prop.estimated_cost_worst_case, prop.purpose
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

        // ---- Outcome: Allow, or Redact when this tool has a rule ----
        match self.redaction_rules.get(&prop.capability.name) {
            Some(fields) if !fields.is_empty() => {
                Decision::redact(versions, fields.clone())
            }
            _ => Decision::allow(versions),
        }
    }

    /// Evaluate this engine's configured ZEN table via `zen-engine`.
    async fn eval_zen(&self, prop: &ActionProposal) -> Result<ZenSpendResult, String> {
        let content: DecisionContent =
            serde_json::from_str(&self.zen_src).map_err(|e| format!("jdm parse: {e}"))?;
        let decision = self
            .zen_engine
            .create_decision(content.into())
            .map_err(|e| format!("jdm compile: {e}"))?;

        // Estimated cost travels into the JDM graph as a plain f64 — the JDM
        // expression language has no decimal type, same reasoning Cedar's own
        // policy file documents for money comparisons. The Rust-side P&L gate
        // (layer 4, above) is what does exact rust_decimal arithmetic.
        let cost_f64: f64 = prop
            .estimated_cost_worst_case
            .to_canonical_string()
            .parse()
            .map_err(|_| "estimated_cost_worst_case not representable as f64".to_string())?;

        let response = decision
            .evaluate(
                serde_json::json!({
                    "purpose": prop.purpose,
                    "estimatedCostWorstCase": cost_f64,
                })
                .into(),
            )
            .await
            .map_err(|e| format!("jdm evaluate: {e}"))?;

        let result: serde_json::Value = serde_json::to_value(&response.result)
            .map_err(|e| format!("jdm result decode: {e}"))?;
        let allowed = result["allowed"].as_bool().unwrap_or(false);
        let per_action_cap_usdc = result["perActionCapUsdc"]
            .as_f64()
            .map(|f| Dec::from_strict(&format!("{f:.2}")).unwrap_or(Dec::ZERO))
            .unwrap_or(Dec::ZERO);
        Ok(ZenSpendResult {
            allowed,
            per_action_cap_usdc,
        })
    }

    fn eval_cedar(&self, agent: &AgentContext, prop: &ActionProposal) -> Result<bool, String> {
        use cedar_policy::{
            Authorizer, Decision, Entities, Entity, EntityUid, Request, RestrictedExpression,
        };
        use std::collections::{HashMap, HashSet};

        let rx = |s: String| RestrictedExpression::new_string(s);
        let rb = |b: bool| RestrictedExpression::new_bool(b);

        // Principal: Margin::Agent — the tenant's agent instance. Kept as
        // "Margin::" per the Cedar source's own entity types (see
        // policies/cedar/margin.cedar); a caller-neutral schema is a Phase 2+
        // concern once a second real caller (syndesi) exercises this path.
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

struct ZenSpendResult {
    allowed: bool,
    per_action_cap_usdc: Dec,
}

fn short_hash(s: &str) -> String {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    s.hash(&mut h);
    format!("{:016x}", h.finish())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::Capability;

    fn cedar_src() -> String {
        std::fs::read_to_string(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("policies/cedar/margin.cedar"),
        )
        .unwrap()
    }

    fn allowed_proposal(purpose: &str, cost: &str) -> ActionProposal {
        ActionProposal {
            capability: Capability::read_only("test"),
            purpose: purpose.into(),
            estimated_cost_worst_case: Dec::from_strict(cost).unwrap(),
            lower_bound_profit: Dec::from_strict("1.00").unwrap(),
            maximum_loss: Dec::from_strict("1.00").unwrap(),
            protected_reserve: Dec::from_strict("0.00").unwrap(),
            worst_case_cash_after: Dec::from_strict("100.00").unwrap(),
            attribution_method: "holdout".into(),
            has_stop_conditions: true,
            has_rollback: true,
            counterparty_screened: true,
            evidence_ids: vec!["ev-1".into()],
        }
    }

    fn agent() -> AgentContext {
        AgentContext {
            tenant_id: "t1".into(),
            earned_budget_available: Dec::from_strict("100.00").unwrap(),
            bootstrap_budget_remaining: Dec::from_strict("100.00").unwrap(),
        }
    }

    /// Phase 1 DoD: "MUST evaluate at least one real JDM decision table
    /// through the zen-engine crate ... a test asserting a known input
    /// produces the known-correct decision through zen-engine."
    #[tokio::test]
    async fn zen_evaluates_real_jdm_spend_band() {
        let engine = PolicyEngine::from_sources(&cedar_src(), MARGIN_SPEND_BANDS_JDM).unwrap();
        let result = engine.eval_zen(&allowed_proposal("research", "0.30")).await.unwrap();
        assert!(result.allowed);
        assert_eq!(result.per_action_cap_usdc, Dec::from_strict("0.50").unwrap());

        let unknown = engine
            .eval_zen(&allowed_proposal("nonexistent-purpose", "0.30"))
            .await
            .unwrap();
        assert!(!unknown.allowed);
    }

    #[tokio::test]
    async fn full_stack_allows_within_band() {
        let engine = PolicyEngine::from_sources(&cedar_src(), MARGIN_SPEND_BANDS_JDM).unwrap();
        let decision = engine.authorize(&agent(), &allowed_proposal("research", "0.30")).await;
        assert!(decision.allowed, "expected allow, got: {}", decision.reason);
    }

    #[tokio::test]
    async fn full_stack_denies_over_per_action_cap() {
        let engine = PolicyEngine::from_sources(&cedar_src(), MARGIN_SPEND_BANDS_JDM).unwrap();
        let decision = engine
            .authorize(&agent(), &allowed_proposal("research", "5.00"))
            .await;
        assert!(!decision.allowed);
        assert_eq!(decision.layer, Some(DecisionLayer::Zen));
    }

    #[tokio::test]
    async fn full_stack_denies_unscreened_counterparty() {
        let engine = PolicyEngine::from_sources(&cedar_src(), MARGIN_SPEND_BANDS_JDM).unwrap();
        let mut prop = allowed_proposal("research", "0.30");
        prop.counterparty_screened = false;
        let decision = engine.authorize(&agent(), &prop).await;
        assert!(!decision.allowed);
        // Cedar's own forbid-on-unscreened-counterparty rule fires before the
        // Rust-side PnlGate re-check of the same field is ever reached.
        assert_eq!(decision.layer, Some(DecisionLayer::Cedar));
    }

    /// A non-money caller (e.g. syndesi) using `DEFAULT_PERMIT_CEDAR` +
    /// `UNLIMITED_JDM` should get a real allow for a purpose margin's own
    /// spend-band table has never heard of, proving the ruleset really is
    /// caller-supplied end to end (not just accepted and ignored).
    #[tokio::test]
    async fn non_money_caller_allows_arbitrary_purpose_under_default_rulesets() {
        let engine = PolicyEngine::from_sources(DEFAULT_PERMIT_CEDAR, UNLIMITED_JDM).unwrap();
        let mut prop = allowed_proposal("syndesi.tool.read", "0.00");
        prop.estimated_cost_worst_case = Dec::ZERO;
        let decision = engine.authorize(&agent(), &prop).await;
        assert!(decision.allowed, "expected allow, got: {}", decision.reason);
    }

    /// Redact outcome: a configured per-tool rule turns what would be a plain
    /// allow into allowed-with-fields-stripped. Redaction narrows an allow.
    #[tokio::test]
    async fn redaction_rule_narrows_an_allow_into_redact() {
        let engine = PolicyEngine::from_sources(DEFAULT_PERMIT_CEDAR, UNLIMITED_JDM)
            .unwrap()
            .with_redaction_rule(
                "local.syndesi.tool.read",
                vec!["api_key".into(), "user.email".into()],
            );
        let prop = allowed_proposal("syndesi.tool.read", "0.00");
        let decision = engine.authorize(&agent(), &prop).await;
        assert!(
            decision.allowed,
            "expected allow, got: {}",
            decision.reason
        );
        assert!(decision.is_redaction());
        assert_eq!(decision.redact_fields, vec!["api_key", "user.email"]);
        assert!(decision.reason.contains("api_key"));
    }

    /// Fail-closed: a redaction rule never upgrades a deny — the deny wins
    /// and carries no redaction list.
    #[tokio::test]
    async fn redaction_rule_never_upgrades_a_deny() {
        let engine = PolicyEngine::from_sources(DEFAULT_PERMIT_CEDAR, UNLIMITED_JDM)
            .unwrap()
            .with_redaction_rule("local.test", vec!["secret".into()]);
        let mut prop = allowed_proposal("test", "0.00");
        prop.counterparty_screened = false; // Cedar forbid → deny
        let decision = engine.authorize(&agent(), &prop).await;
        assert!(!decision.allowed);
        assert!(decision.redact_fields.is_empty());
        assert!(!decision.is_redaction());
    }

    /// Fail-closed default: with no rule configured the outcome is a plain
    /// allow with an empty redaction list — nothing is stripped unless the
    /// engine was explicitly told to.
    #[tokio::test]
    async fn default_engine_has_no_redaction_rules() {
        let engine = PolicyEngine::from_sources(DEFAULT_PERMIT_CEDAR, UNLIMITED_JDM).unwrap();
        let prop = allowed_proposal("syndesi.tool.read", "0.00");
        let decision = engine.authorize(&agent(), &prop).await;
        assert!(decision.allowed);
        assert!(!decision.is_redaction());
        assert!(decision.redact_fields.is_empty());
    }

    #[test]
    fn strip_fields_removes_top_level_and_nested_paths() {
        let args = serde_json::json!({
            "api_key": "sk-live",
            "query": "select 1",
            "user": { "email": "a@b.c", "id": 7 },
            "items": [{ "token": "t", "n": 1 }]
        });
        let out = strip_fields(
            &args,
            &[
                "api_key".to_string(),
                "user.email".to_string(),
                "items[0].token".to_string(), // not a dotted path — no-op
            ],
        );
        assert!(out.get("api_key").is_none());
        assert_eq!(out["user"], serde_json::json!({ "id": 7 }));
        assert_eq!(out["query"], "select 1");
        assert_eq!(out["items"][0]["token"], "t"); // unknown path is a no-op
        // original untouched
        assert_eq!(args["api_key"], "sk-live");
    }

    /// `#[serde(default)]` on `redact_fields`: a Decision serialized before
    /// the field existed decodes as a plain allow/deny, not an error.
    #[test]
    fn decision_without_redact_fields_decodes_as_plain_outcome() {
        let legacy = r#"{"allowed":true,"layer":"cedar","reason":"ok","policy_versions":{}}"#;
        let d: Decision = serde_json::from_str(legacy).unwrap();
        assert!(d.allowed);
        assert!(d.redact_fields.is_empty());
        assert!(!d.is_redaction());
    }
}
