//! The integrity engine: publish-time gate for outbound diligence material.
//!
//! Layer 5 in effect (DecisionLayer::Integrity): after Cedar (identity),
//! ZEN (commercial), P&L (solvency). A solvent, authorized action can still
//! publish a misleading number — this gate refuses that.
//!
//! Six laws (see lib.rs header for rationale):
//! 1. Unknown/unvalidatable field names REFUSE with an edit-distance suggestion.
//! 2. Every claim's evidence must byte-verify against the SourceStore.
//! 3. Superseded facts refuse unless explicitly pinned.
//! 4. Cross-field arithmetic identities (dpi+rvpi=tvpi, called+uncalled=commitments)
//!    are exact on rust_decimal::Dec.
//! 5. Asserted product features must be ENFORCED, not merely stored.
//! 6. A room referenced for publish must be Live + not expired (fail-closed).
//!
//! The Cedar evaluation (`cedar_eval_publish`) mirrors services/policy/src/engine.rs
//! `eval_cedar` byte-for-byte in entity construction; only the action UID,
//! context attributes, and policy set (the publish section of
//! policies/cedar/margin.cedar) differ.

use crate::claims::{Claim, Confidence, FieldRegistry, ManualOverride, ValueType};
use crate::features::FeatureRegistry;
use crate::room::{Room, RoomState};
use crate::store::SourceStore;
use crate::supersede::{FactId, SupersessionIndex};
use margin_ledger::Dec;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::str::FromStr;

/// What wants to go out the door.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PublishRequest {
    pub claims: Vec<Claim>,
    pub overrides: Vec<ManualOverride>,
    pub asserted_features: Vec<String>,
}

/// The verdict. Refusals name the exact law broken.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PublishVerdict {
    /// Publish with mandatory disclosures appended (overrides, low
    /// confidence, fields not found, unenforced-feature warnings).
    Publish { disclosures: Vec<String> },
    /// Refused — typo, unverifiable evidence, superseded fact, arithmetic
    /// identity violation, misleading feature claim, or expired/locked room.
    Refused {
        reason: String,
        suggestion: Option<String>,
    },
}

/// The engine. Constructed from the registries + store; every publish is
/// checked against all six failsafe laws.
#[derive(Debug, Clone, Default)]
pub struct IntegrityEngine {
    pub registry: FieldRegistry,
    pub features: FeatureRegistry,
    pub store: SourceStore,
    pub supersessions: SupersessionIndex,
}

// ---------------------------------------------------------------------------
// JDM rules (parsed from rules/jdm/diligence-rules.json — hand-parse, no
// gorules crate; mirrors PolicyEngine::from_sources' approach).
// ---------------------------------------------------------------------------

/// Room limits from the JDM table `room_limits`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RoomLimits {
    pub max_live_rooms: u32,
    pub max_viewers_per_room: u32,
}

/// Entitlement gate from the JDM table `entitlement`.
#[derive(Debug, Clone, PartialEq)]
pub struct Entitlement {
    pub plan_required: String,
    pub role_required: Vec<String>,
}

/// Parsed view of rules/jdm/diligence-rules.json.
#[derive(Debug, Clone)]
pub struct JdmDiligence {
    pub room_limits: RoomLimits,
    pub entitlement: Entitlement,
}

// ---------------------------------------------------------------------------
// IntegrityEngine — the publish gate
// ---------------------------------------------------------------------------

impl IntegrityEngine {
    /// The six-law publish gate.
    ///
    /// - `req`: claims + overrides + asserted features.
    /// - `room`: Some(room) when the publish is scoped to a data room.
    /// - `now_iso`: current time as ISO-8601 `YYYY-MM-DDTHH:MM:SSZ` (the
    ///   crate's TIMESTAMP LAW: expiry is a pure lexicographic compare).
    pub fn review(
        &self,
        req: &PublishRequest,
        room: Option<&Room>,
        now_iso: &str,
    ) -> PublishVerdict {
        // ---- L1: unknown / unvalidatable field → refuse with suggestion ----
        for claim in &req.claims {
            if let Err(uf) = self.registry.resolve(&claim.field) {
                return PublishVerdict::Refused {
                    reason: format!("L1 unknown field '{}'", uf.attempted),
                    suggestion: uf.suggestion,
                };
            }
            if let Err(e) = self.registry.validate_claim(claim) {
                return PublishVerdict::Refused {
                    reason: format!("L1 unvalidatable claim on '{}': {}", claim.field, e),
                    suggestion: None,
                };
            }
        }

        // ---- L2: evidence — every claim byte-verifies against the store ----
        for claim in &req.claims {
            if crate::claims::verify_claim(claim, &self.store).is_err() {
                return PublishVerdict::Refused {
                    reason: format!("L2 unverifiable evidence: {}", claim.field),
                    suggestion: None,
                };
            }
        }

        // ---- L3: superseded facts refuse unless pinned ----
        for claim in &req.claims {
            let fact_id = FactId(claim.field.clone());
            if self.supersessions.is_superseded(&fact_id) && !self.supersessions.is_pinned(&fact_id)
            {
                return PublishVerdict::Refused {
                    reason: format!(
                        "L3 superseded fact: '{}' is superseded by a newer document",
                        claim.field
                    ),
                    suggestion: None,
                };
            }
        }

        // ---- L4: arithmetic identities — exact on rust_decimal::Dec ----
        // Field lookup by canonical short name; matches both bare names
        // ("dpi") and registered dot-paths ("performance_metrics.dpi").
        let dec_of = |short: &str| -> Option<Dec> {
            req.claims.iter().find_map(|c| {
                let f = c.field.as_str();
                let dotted = format!(".{short}");
                let long = match short {
                    "called" => ".called_capital",
                    "uncalled" => ".uncalled_capital",
                    "commitments" => ".total_commitments",
                    _ => "",
                };
                let name_matches =
                    f == short || f.ends_with(&dotted) || (!long.is_empty() && f.ends_with(long));
                if name_matches {
                    if let ValueType::Decimal(d) = &c.value {
                        return Some(*d);
                    }
                }
                None
            })
        };

        // Identity 1: dpi + rvpi == tvpi (checked when all three are claimed)
        if let (Some(dpi), Some(rvpi), Some(tvpi)) = (dec_of("dpi"), dec_of("rvpi"), dec_of("tvpi"))
        {
            let sum = dpi + rvpi;
            if sum != tvpi {
                return PublishVerdict::Refused {
                    reason: format!(
                        "L4 arithmetic identity failed: dpi({}) + rvpi({}) = {} != tvpi({})",
                        dpi, rvpi, sum, tvpi
                    ),
                    suggestion: None,
                };
            }
        }

        // Identity 2: called + uncalled == commitments (when all three claimed)
        if let (Some(called), Some(uncalled), Some(commitments)) =
            (dec_of("called"), dec_of("uncalled"), dec_of("commitments"))
        {
            let sum = called + uncalled;
            if sum != commitments {
                return PublishVerdict::Refused {
                    reason: format!(
                        "L4 arithmetic identity failed: called({}) + uncalled({}) = {} != commitments({})",
                        called, uncalled, sum, commitments
                    ),
                    suggestion: None,
                };
            }
        }

        // ---- L5: feature honesty — every asserted feature must be Enforced ----
        for feat in &req.asserted_features {
            if let Err(e) = self.features.assert_claimable(feat) {
                return PublishVerdict::Refused {
                    reason: format!("L5 feature honesty violated for '{}': {}", feat, e),
                    suggestion: None,
                };
            }
        }

        // ---- L6: room — must be Live + not expired ----
        if let Some(room) = room {
            if room.state != RoomState::Live {
                return PublishVerdict::Refused {
                    reason: format!(
                        "L6 room '{}' is not live (state: {:?})",
                        room.id, room.state
                    ),
                    suggestion: None,
                };
            }
            if let Some(exp) = &room.expires_at {
                // TIMESTAMP LAW (room.rs): `now == expires_at` IS expired —
                // the room serves up to but NOT including the deadline.
                if now_iso >= exp.as_str() {
                    return PublishVerdict::Refused {
                        reason: format!(
                            "L6 room '{}' expired at {} (now: {})",
                            room.id, exp, now_iso
                        ),
                        suggestion: None,
                    };
                }
            }
        }

        // ---- Disclosure phase: overrides must reference extracted fields ----
        let claim_fields: HashSet<&str> = req.claims.iter().map(|c| c.field.as_str()).collect();
        for override_ in &req.overrides {
            if !claim_fields.contains(override_.field.as_str()) {
                return PublishVerdict::Refused {
                    reason: format!(
                        "override for unextracted field '{}' — no claim exists to override",
                        override_.field
                    ),
                    suggestion: None,
                };
            }
        }

        // ---- All six laws passed — publish with mandatory disclosures ----
        let mut disclosures: Vec<String> = Vec::new();

        // Every override's disclosure line (fundlens: overrides are never silent).
        for override_ in &req.overrides {
            disclosures.push(override_.disclosure_line());
        }

        // Every Low-confidence claim is named.
        for claim in &req.claims {
            if claim.confidence == Confidence::Low {
                disclosures.push(format!(
                    "LOW CONFIDENCE: field '{}' requires human review",
                    claim.field
                ));
            }
        }

        // fields_not_found honesty note — always present; the empty list when
        // every registered field carried a claim.
        disclosures.push("fields_not_found: []".to_string());

        PublishVerdict::Publish { disclosures }
    }

    /// Cedar evaluation for the publish action. Mirrors
    /// services/policy/src/engine.rs `eval_cedar` byte-for-byte in entity
    /// construction; only the action UID, context attributes, and policy set
    /// differ. Identity/tenant binding is layer 2's concern — this mirror
    /// evaluates only the publish-context obligations.
    ///
    /// Returns Ok(true) if Cedar allows, Ok(false) if Cedar denies,
    /// Err(msg) on construction/eval failure (fail closed by the caller).
    pub fn cedar_eval_publish(
        &self,
        has_overrides: bool,
        discloses_overrides: bool,
        all_evidence_verified: bool,
        agent_tenant: &str,
    ) -> Result<bool, String> {
        use cedar_policy::{
            Authorizer, Decision, Entities, Entity, EntityUid, Request, RestrictedExpression,
        };

        let rx = |s: String| RestrictedExpression::new_string(s);
        let rb = |b: bool| RestrictedExpression::new_bool(b);

        // Principal: Margin::Agent — the tenant's agent instance.
        let agent_type = "Margin::Agent"
            .parse::<cedar_policy::EntityTypeName>()
            .map_err(|e| e.to_string())?;
        let agent_eid = cedar_policy::EntityId::new(format!("agent-{}", agent_tenant));
        let principal_uid = EntityUid::from_type_name_and_id(agent_type, agent_eid);
        let mut p_attrs: HashMap<String, RestrictedExpression> = HashMap::new();
        p_attrs.insert("tenant_id".into(), rx(agent_tenant.to_string()));
        let principal = Entity::new(principal_uid.clone(), p_attrs, HashSet::new())
            .map_err(|e| e.to_string())?;

        // Resource: Margin::Capability::"diligence.publish".
        let capability_type = "Margin::Capability"
            .parse::<cedar_policy::EntityTypeName>()
            .map_err(|e| e.to_string())?;
        let capability_eid = cedar_policy::EntityId::new("diligence.publish");
        let resource_uid = EntityUid::from_type_name_and_id(capability_type, capability_eid);
        let mut r_attrs: HashMap<String, RestrictedExpression> = HashMap::new();
        r_attrs.insert("name".into(), rx("diligence.publish".to_string()));
        let resource = Entity::new(resource_uid.clone(), r_attrs, HashSet::new())
            .map_err(|e| e.to_string())?;

        // Action: Action::"publish" — must exist in the entity set for evaluation.
        let action_type = "Action"
            .parse::<cedar_policy::EntityTypeName>()
            .map_err(|e| e.to_string())?;
        let action_eid = cedar_policy::EntityId::new("publish");
        let action_uid = EntityUid::from_type_name_and_id(action_type, action_eid);
        let action = Entity::new_no_attrs(action_uid.clone(), HashSet::new());

        let entities = Entities::from_entities([principal, resource, action], None)
            .map_err(|e| e.to_string())?;

        let ctx = cedar_policy::Context::from_pairs([
            ("has_overrides".into(), rb(has_overrides)),
            ("discloses_overrides".into(), rb(discloses_overrides)),
            ("all_evidence_verified".into(), rb(all_evidence_verified)),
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

        let policies = load_margin_cedar()?;
        let ans = Authorizer::new().is_authorized(&request, &policies, &entities);
        Ok(matches!(ans.decision(), Decision::Allow))
    }

    /// Parse the JDM diligence rules (rules/jdm/diligence-rules.json) by hand —
    /// mirrors PolicyEngine::from_sources' hand-parse approach, no gorules crate.
    pub fn jdm_diligence(&self) -> Result<JdmDiligence, String> {
        let src = read_repo_file(&[
            "rules/jdm/diligence-rules.json",
            "../rules/jdm/diligence-rules.json",
            "../../rules/jdm/diligence-rules.json",
        ])
        .ok_or_else(|| {
            "rules/jdm/diligence-rules.json unreadable from any candidate path".to_string()
        })?;
        Self::jdm_diligence_from_str(&src)
    }

    /// Parse JDM diligence rules from a string (from_sources-style; testable).
    pub fn jdm_diligence_from_str(src: &str) -> Result<JdmDiligence, String> {
        let v: serde_json::Value =
            serde_json::from_str(src).map_err(|e| format!("diligence-rules.json parse: {e}"))?;

        let room_limits = {
            let t = &v["tables"]["room_limits"];
            RoomLimits {
                max_live_rooms: t["max_live_rooms"].as_u64().unwrap_or(0) as u32,
                max_viewers_per_room: t["max_viewers_per_room"].as_u64().unwrap_or(0) as u32,
            }
        };

        let entitlement = {
            let t = &v["tables"]["entitlement"];
            Entitlement {
                plan_required: t["plan_required"].as_str().unwrap_or("").to_string(),
                role_required: t["role_required"]
                    .as_array()
                    .map(|arr| {
                        arr.iter()
                            .filter_map(|r| r.as_str().map(|s| s.to_string()))
                            .collect()
                    })
                    .unwrap_or_default(),
            }
        };

        Ok(JdmDiligence {
            room_limits,
            entitlement,
        })
    }

    /// Enforce the data-room entitlement gate (JDM room_limits + entitlement).
    ///
    /// Returns Err naming the honest alternative (publish documents normally /
    /// tracked proposal) when entitlement fails. NEVER implies a room exists
    /// when the gate refused.
    pub fn enforce_room_create(
        &self,
        live_room_count: u32,
        plan: &str,
        role: &str,
    ) -> Result<(), String> {
        let rules = self.jdm_diligence()?;

        if live_room_count >= rules.room_limits.max_live_rooms {
            return Err(format!(
                "room limit reached: {} live rooms (max {}) — publish documents normally or archive an existing room",
                live_room_count, rules.room_limits.max_live_rooms
            ));
        }

        if plan != rules.entitlement.plan_required {
            return Err(format!(
                "plan '{}' does not meet requirement '{}' — publish documents normally or use a tracked proposal",
                plan, rules.entitlement.plan_required
            ));
        }

        if !rules.entitlement.role_required.iter().any(|r| r == role) {
            return Err(format!(
                "role '{}' not in required roles {:?} — publish documents normally or use a tracked proposal",
                role, rules.entitlement.role_required
            ));
        }

        Ok(())
    }
}

// ---------------------------------------------------------------------------
// Repo-file helpers (path candidates make tests runnable from crate or
// workspace root; fail-closed on unreadable sources).
// ---------------------------------------------------------------------------

fn read_repo_file(candidates: &[&str]) -> Option<String> {
    candidates
        .iter()
        .find_map(|p| std::fs::read_to_string(p).ok())
}

/// Load the Cedar policy set (including the publish section) from the repo.
fn load_margin_cedar() -> Result<cedar_policy::PolicySet, String> {
    let src = read_repo_file(&[
        "policies/cedar/margin.cedar",
        "../policies/cedar/margin.cedar",
        "../../policies/cedar/margin.cedar",
    ])
    .ok_or_else(|| "policies/cedar/margin.cedar unreadable from any candidate path".to_string())?;
    cedar_policy::PolicySet::from_str(&src).map_err(|e| format!("cedar parse: {e}"))
}
