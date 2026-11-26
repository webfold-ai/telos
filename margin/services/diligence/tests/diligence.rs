//! Integration tests for the diligence publish gate (integrity.rs), the
//! Cedar `Action::"publish"` mirror, and the JDM diligence rules.
//!
//! Every refusal law (L1–L6) is exercised, plus the happy path, the Cedar
//! permit/forbid cases, and the room-creation entitlement gate.

use std::str::FromStr;

use cedar_policy::{
    Authorizer, Context, Decision, Entities, Entity, EntityId, EntityTypeName, EntityUid,
    PolicySet, Request, RestrictedExpression,
};

use margin_diligence::claims::{Claim, Confidence, FieldRegistry, ManualOverride, ValueType};
use margin_diligence::features::FeatureRegistry;
use margin_diligence::integrity::{IntegrityEngine, PublishRequest, PublishVerdict};
use margin_diligence::room::{AccessMode, Room, RoomState};
use margin_diligence::store::{EvidenceRef, QuoteHash, SourceKind, SourceStore};
use margin_diligence::supersede::{FactId, Supersession, SupersessionIndex};
use margin_ledger::Dec;

// ── fixture ─────────────────────────────────────────────────────────────────

/// Source document with known, byte-exact text. All decimal strings are in
/// strict form (`-?[0-9]+\.[0-9]{2,18}`) so Dec::from_strict accepts them.
const DOC_TEXT: &str = "Pacific Capital Partners Fund III — Q2 2026 report.\n\
Performance: DPI 0.42, RVPI 1.13, TVPI 1.55. Net IRR: 11.20.\n\
Capital activity: Called capital: 60.00, Uncalled capital: 40.00, Total commitments: 100.00.\n\
Fees: management fee basis is committed_capital.\n";

struct Fixture {
    engine: IntegrityEngine,
    doc_id: String,
}

impl Fixture {
    fn new() -> Self {
        let mut engine = IntegrityEngine {
            registry: FieldRegistry::new(),
            features: FeatureRegistry::seed_margin(),
            store: SourceStore::default(),
            supersessions: SupersessionIndex::default(),
        };
        let doc = engine.store.ingest(
            SourceKind::Text,
            "pcp-quarterly".to_string(),
            DOC_TEXT.to_string(),
        );
        Fixture {
            engine,
            doc_id: doc.id,
        }
    }

    /// Byte-exact evidence for `quote` inside the ingested document.
    fn evidence(&self, quote: &str) -> EvidenceRef {
        let offset = DOC_TEXT
            .find(quote)
            .unwrap_or_else(|| panic!("quote '{quote}' not in DOC_TEXT"))
            as u64;
        self.engine
            .store
            .find_quote(&self.doc_id, quote, offset)
            .expect("evidence must byte-verify")
    }

    fn dec_claim(&self, field: &str, value: &str, quote: &str) -> Claim {
        Claim {
            field: field.to_string(),
            value: ValueType::Decimal(
                Dec::from_strict(value).unwrap_or_else(|_| panic!("strict dec: {value}")),
            ),
            confidence: Confidence::High,
            evidence: self.evidence(quote),
            overrides: vec![],
        }
    }

    /// Verified claims with EXACT arithmetic identities:
    /// dpi+rvpi==tvpi (0.42+1.13==1.55) and called+uncalled==commitments
    /// (60.00+40.00==100.00).
    fn good_claims(&self) -> Vec<Claim> {
        vec![
            self.dec_claim("performance_metrics.dpi", "0.42", "0.42"),
            self.dec_claim("performance_metrics.rvpi", "1.13", "1.13"),
            self.dec_claim("performance_metrics.tvpi", "1.55", "1.55"),
            self.dec_claim("capital_activity.called_capital", "60.00", "60.00"),
            self.dec_claim("capital_activity.uncalled_capital", "40.00", "40.00"),
            self.dec_claim("capital_activity.total_commitments", "100.00", "100.00"),
        ]
    }

    fn request(&self) -> PublishRequest {
        PublishRequest {
            claims: self.good_claims(),
            overrides: vec![],
            asserted_features: vec!["evidence_stamp".to_string()],
        }
    }

    fn live_room(&self) -> Room {
        Room {
            id: "r-live".to_string(),
            access_mode: AccessMode::Passcode,
            state: RoomState::Live,
            nda_text: None,
            expires_at: Some("2027-01-01T00:00:00Z".to_string()),
            documents: vec![],
        }
    }
}

/// Mark `performance_metrics.dpi` as superseded by a newer fact.
fn supersede_dpi(engine: &IntegrityEngine) -> IntegrityEngine {
    let mut supersessions = engine.supersessions.clone();
    supersessions
        .apply(Supersession {
            old: FactId("performance_metrics.dpi".to_string()),
            new: FactId("performance_metrics.dpi.q3".to_string()),
            superseded_by_document: "doc-q3".to_string(),
            at: "2026-09-01T00:00:00Z".to_string(),
        })
        .expect("supersession applies");
    IntegrityEngine {
        registry: engine.registry.clone(),
        features: engine.features.clone(),
        store: engine.store.clone(),
        supersessions,
    }
}

fn refused_parts(verdict: PublishVerdict) -> (String, Option<String>) {
    match verdict {
        PublishVerdict::Refused { reason, suggestion } => (reason, suggestion),
        other => panic!("expected Refused, got {other:?}"),
    }
}

fn refused_reason(verdict: PublishVerdict) -> String {
    refused_parts(verdict).0
}

// ── happy path ──────────────────────────────────────────────────────────────

#[test]
fn happy_path_publishes_with_disclosures() {
    let fx = Fixture::new();
    let mut req = fx.request();
    // Low-confidence claim: verified, but named in the disclosures.
    let mut low = fx.dec_claim("performance_metrics.irr_net", "11.20", "11.20");
    low.confidence = Confidence::Low;
    req.claims.push(low);
    // Tracked override on an extracted field: disclosed, never silent.
    req.overrides.push(ManualOverride {
        field: "performance_metrics.dpi".to_string(),
        original_value: "0.42".to_string(),
        override_value: "0.44".to_string(),
        overridden_by: "mike@example.com".to_string(),
        reason: "post-audit correction".to_string(),
    });

    let verdict = fx
        .engine
        .review(&req, Some(&fx.live_room()), "2026-09-15T00:00:00Z");
    match verdict {
        PublishVerdict::Publish { disclosures } => {
            assert!(
                disclosures
                    .iter()
                    .any(|d| d.contains("performance_metrics.dpi") && d.contains("0.44")),
                "override disclosure line missing: {disclosures:?}"
            );
            assert!(
                disclosures.iter().any(|d| d
                    .to_lowercase()
                    .contains("low confidence")
                    && d.contains("performance_metrics.irr_net")),
                "low-confidence claim not named: {disclosures:?}"
            );
            assert!(
                disclosures.iter().any(|d| d.starts_with("fields_not_found:")),
                "fields_not_found note missing: {disclosures:?}"
            );
        }
        other => panic!("expected Publish, got {other:?}"),
    }
}

#[test]
fn override_for_unextracted_field_refused() {
    let fx = Fixture::new();
    let mut req = fx.request();
    req.overrides.push(ManualOverride {
        field: "fee_structure.carried_interest_rate".to_string(), // no claim for this field
        original_value: "0.20".to_string(),
        override_value: "0.25".to_string(),
        overridden_by: "mike@example.com".to_string(),
        reason: "side letter".to_string(),
    });
    let reason = refused_reason(fx.engine.review(&req, None, "2026-09-15T00:00:00Z"));
    assert!(
        reason.contains("override") && reason.contains("fee_structure.carried_interest_rate"),
        "unexpected reason: {reason}"
    );
}

// ── L1: unknown / unvalidatable field ───────────────────────────────────────

#[test]
fn l1_unknown_field_refused_with_suggestion() {
    let fx = Fixture::new();
    let mut req = fx.request();
    req.claims.push(fx.dec_claim("performance_metrics.dppi", "0.42", "0.42")); // typo
    let (reason, suggestion) = refused_parts(fx.engine.review(&req, None, "2026-09-15T00:00:00Z"));
    assert!(reason.contains("L1"), "reason must name the law: {reason}");
    assert_eq!(
        suggestion,
        Some("performance_metrics.dpi".to_string()),
        "typo failsafe must suggest the closest registered field"
    );
}

#[test]
fn l1_unvalidatable_vocab_refused() {
    let fx = Fixture::new();
    let mut req = fx.request();
    req.claims.push(Claim {
        field: "fee_structure.management_fee_basis".to_string(),
        value: ValueType::Vocab("mark_to_market".to_string()), // not in registered vocab
        confidence: Confidence::High,
        evidence: fx.evidence("committed_capital"),
        overrides: vec![],
    });
    let reason = refused_reason(fx.engine.review(&req, None, "2026-09-15T00:00:00Z"));
    assert!(
        reason.contains("L1") && reason.contains("management_fee_basis"),
        "unexpected reason: {reason}"
    );
}

// ── L2: evidence must byte-verify ───────────────────────────────────────────

#[test]
fn l2_unverifiable_evidence_refused() {
    let fx = Fixture::new();
    let mut req = fx.request();
    // Forged evidence: quote text does not match the recorded offset.
    req.claims[0].evidence.quote = "0.43".to_string();
    let reason = refused_reason(fx.engine.review(&req, None, "2026-09-15T00:00:00Z"));
    assert!(
        reason.contains("L2") && reason.contains("performance_metrics.dpi"),
        "unexpected reason: {reason}"
    );
}

// ── L3: superseded facts ────────────────────────────────────────────────────

#[test]
fn l3_superseded_fact_refused() {
    let fx = Fixture::new();
    let engine = supersede_dpi(&fx.engine);
    let reason = refused_reason(engine.review(&fx.request(), None, "2026-09-15T00:00:00Z"));
    assert!(
        reason.contains("L3") && reason.contains("performance_metrics.dpi"),
        "unexpected reason: {reason}"
    );
}

#[test]
fn l3_pinned_fact_allowed() {
    let fx = Fixture::new();
    let mut engine = supersede_dpi(&fx.engine);
    engine
        .supersessions
        .pin(&FactId("performance_metrics.dpi".to_string()));
    let verdict = engine.review(&fx.request(), None, "2026-09-15T00:00:00Z");
    assert!(
        matches!(verdict, PublishVerdict::Publish { .. }),
        "pinned fact must survive supersession, got {verdict:?}"
    );
}

// ── L4: exact arithmetic identities on Dec ──────────────────────────────────

#[test]
fn l4_tvpi_identity_refused_with_numbers() {
    let fx = Fixture::new();
    let mut req = fx.request();
    // Evidence stays verified (quote 1.55 byte-matches); the claimed VALUE breaks the identity.
    req.claims[2] = fx.dec_claim("performance_metrics.tvpi", "1.56", "1.55");
    let reason = refused_reason(fx.engine.review(&req, None, "2026-09-15T00:00:00Z"));
    assert!(reason.contains("L4"), "reason must name the law: {reason}");
    for needle in ["0.42", "1.13", "1.56"] {
        assert!(reason.contains(needle), "reason must contain {needle}: {reason}");
    }
}

#[test]
fn l4_commitments_identity_refused_with_numbers() {
    let fx = Fixture::new();
    let mut req = fx.request();
    req.claims[4] = fx.dec_claim("capital_activity.uncalled_capital", "41.00", "40.00");
    let reason = refused_reason(fx.engine.review(&req, None, "2026-09-15T00:00:00Z"));
    assert!(reason.contains("L4"), "reason must name the law: {reason}");
    for needle in ["60.00", "41.00", "100.00"] {
        assert!(reason.contains(needle), "reason must contain {needle}: {reason}");
    }
}

// ── L5: feature honesty ─────────────────────────────────────────────────────

#[test]
fn l5_stored_only_feature_refused() {
    let fx = Fixture::new();
    let mut req = fx.request();
    req.asserted_features.push("room_watermark".to_string()); // StoredOnly in seed_margin()
    let reason = refused_reason(fx.engine.review(&req, None, "2026-09-15T00:00:00Z"));
    assert!(
        reason.contains("L5") && reason.contains("room_watermark"),
        "unexpected reason: {reason}"
    );
}

// ── L6: room liveness + expiry ──────────────────────────────────────────────

#[test]
fn l6_locked_room_refused() {
    let fx = Fixture::new();
    let room = Room::locked("r-locked");
    let reason = refused_reason(fx.engine.review(&fx.request(), Some(&room), "2026-09-15T00:00:00Z"));
    assert!(
        reason.contains("L6") && reason.contains("not live"),
        "unexpected reason: {reason}"
    );
}

#[test]
fn l6_expired_room_refused() {
    let fx = Fixture::new();
    let room = Room {
        id: "r-expired".to_string(),
        access_mode: AccessMode::Passcode,
        state: RoomState::Live,
        nda_text: None,
        expires_at: Some("2020-01-01T00:00:00Z".to_string()),
        documents: vec![],
    };
    let reason = refused_reason(fx.engine.review(&fx.request(), Some(&room), "2026-09-15T00:00:00Z"));
    assert!(
        reason.contains("L6") && reason.contains("expired") && reason.contains("2020-01-01T00:00:00Z"),
        "unexpected reason: {reason}"
    );
}

// ── Cedar mirror: Action::"publish" on Margin::Capability ───────────────────

#[test]
fn cedar_eval_publish_allows_clean_publish() {
    let fx = Fixture::new();
    let allowed = fx
        .engine
        .cedar_eval_publish(true, true, true, "acme")
        .expect("cedar eval");
    assert!(allowed, "verified + disclosed must be permitted");
}

#[test]
fn cedar_eval_publish_forbids_undisclosed_overrides() {
    let fx = Fixture::new();
    let allowed = fx
        .engine
        .cedar_eval_publish(true, false, true, "acme")
        .expect("cedar eval");
    assert!(!allowed, "silent overrides are a hard forbid");
}

#[test]
fn cedar_eval_publish_forbids_unverified_evidence() {
    let fx = Fixture::new();
    let allowed = fx
        .engine
        .cedar_eval_publish(false, true, false, "acme")
        .expect("cedar eval");
    assert!(!allowed, "unverified evidence is a hard forbid");
}

#[test]
fn cedar_eval_publish_wrong_tenant_still_allowed_when_context_ok() {
    // Tenant identity is layer 2's job (invoke gate); the publish gate is
    // context-driven only — any principal with clean context is permitted.
    let fx = Fixture::new();
    let allowed = fx
        .engine
        .cedar_eval_publish(true, true, true, "evil-tenant")
        .expect("cedar eval");
    assert!(allowed, "identity is not this layer's job");
}

// ── JDM diligence rules ─────────────────────────────────────────────────────

#[test]
fn diligence_rules_jdm_file_parses_via_engine() {
    let fx = Fixture::new();
    let rules = fx.engine.jdm_diligence().expect("diligence-rules.json parses");
    assert_eq!(rules.room_limits.max_live_rooms, 10);
    assert_eq!(rules.room_limits.max_viewers_per_room, 200);
    assert_eq!(rules.entitlement.plan_required, "business");
    assert_eq!(
        rules.entitlement.role_required,
        vec!["owner".to_string(), "admin".to_string()]
    );
}

#[test]
fn room_create_allowed_within_limits() {
    let fx = Fixture::new();
    fx.engine
        .enforce_room_create(9, "business", "owner")
        .expect("within limits");
    fx.engine
        .enforce_room_create(0, "business", "admin")
        .expect("admin role ok");
}

#[test]
fn room_create_wrong_plan_refused_with_alternative() {
    let fx = Fixture::new();
    let err = fx
        .engine
        .enforce_room_create(0, "growth", "owner")
        .expect_err("plan gate");
    assert!(err.contains("business"), "error names required plan: {err}");
    assert!(
        err.contains("publish documents normally") || err.contains("tracked proposal"),
        "error must name the honest alternative, never imply a room exists: {err}"
    );
}

#[test]
fn room_create_wrong_role_refused() {
    let fx = Fixture::new();
    let err = fx
        .engine
        .enforce_room_create(0, "business", "member")
        .expect_err("role gate");
    assert!(
        err.contains("owner") && err.contains("admin") && err.contains("member"),
        "error names required roles and the given one: {err}"
    );
}

#[test]
fn room_create_limit_refused() {
    let fx = Fixture::new();
    let err = fx
        .engine
        .enforce_room_create(10, "business", "owner")
        .expect_err("limit gate");
    assert!(err.contains("10") && err.contains("max"), "error names the limit: {err}");
}

// ── Cedar policy file: parses, and both new forbids actually fire ──────────

const MARGIN_CEDAR: &str = include_str!("../../../policies/cedar/margin.cedar");

fn cedar_entities() -> Entities {
    let action = Entity::new_no_attrs(
        EntityUid::from_type_name_and_id(
            EntityTypeName::from_str("Action").unwrap(),
            EntityId::from_str("publish").unwrap(),
        ),
        std::collections::HashSet::new(),
    );
    let principal = Entity::new_no_attrs(
        EntityUid::from_type_name_and_id(
            EntityTypeName::from_str("Margin::Agent").unwrap(),
            EntityId::from_str("agent-acme").unwrap(),
        ),
        std::collections::HashSet::new(),
    );
    let resource = Entity::new_no_attrs(
        EntityUid::from_type_name_and_id(
            EntityTypeName::from_str("Margin::Capability").unwrap(),
            EntityId::from_str("diligence.publish").unwrap(),
        ),
        std::collections::HashSet::new(),
    );
    Entities::from_entities([principal, resource, action], None).expect("entities")
}

fn cedar_decision(has_overrides: bool, discloses_overrides: bool, all_evidence_verified: bool) -> Decision {
    let policies = PolicySet::from_str(MARGIN_CEDAR).expect("margin.cedar parses");
    let principal = EntityUid::from_type_name_and_id(
        EntityTypeName::from_str("Margin::Agent").unwrap(),
        EntityId::from_str("agent-acme").unwrap(),
    );
    let action = EntityUid::from_type_name_and_id(
        EntityTypeName::from_str("Action").unwrap(),
        EntityId::from_str("publish").unwrap(),
    );
    let resource = EntityUid::from_type_name_and_id(
        EntityTypeName::from_str("Margin::Capability").unwrap(),
        EntityId::from_str("diligence.publish").unwrap(),
    );
    let context = Context::from_pairs([
        (
            "has_overrides".to_string(),
            RestrictedExpression::new_bool(has_overrides),
        ),
        (
            "discloses_overrides".to_string(),
            RestrictedExpression::new_bool(discloses_overrides),
        ),
        (
            "all_evidence_verified".to_string(),
            RestrictedExpression::new_bool(all_evidence_verified),
        ),
    ])
    .expect("context");
    let request = Request::new(principal, action, resource, context, None::<&cedar_policy::Schema>)
        .expect("request");
    let entities = cedar_entities();
    Authorizer::new()
        .is_authorized(&request, &policies, &entities)
        .decision()
}

#[test]
fn margin_cedar_parses_and_new_forbids_fire() {
    // The whole file (existing policies + appended publish section) parses.
    PolicySet::from_str(MARGIN_CEDAR).expect("margin.cedar parses");

    // Permit: verified + disclosed.
    assert_eq!(cedar_decision(true, true, true), Decision::Allow);
    // Forbid: overrides present but undisclosed (fundlens: never silent).
    assert_eq!(cedar_decision(true, false, true), Decision::Deny);
    // Forbid: unverified evidence (kalsin: no evidence ⇒ refuse).
    assert_eq!(cedar_decision(false, true, false), Decision::Deny);
    // Both forbids fire ⇒ still deny (forbid overrides permit, always).
    assert_eq!(cedar_decision(true, false, false), Decision::Deny);
    // Default-deny is intact: no overrides but ALSO not marked verified
    // and nothing discloses — permit's `when` fails, so Deny.
    assert_eq!(cedar_decision(false, false, true), Decision::Deny);
}
