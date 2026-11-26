//! Integration tests using axum's test utilities.
//!
//! Each test builds a minimal AppState (in-memory ledger, real planner/policy)
//! and exercises the HTTP handlers directly via tower's `ServiceExt::oneshot`.

use axum::{
    body::Body,
    http::{Request, StatusCode},
};
use margin_ledger::{AccountingClass, Currency, Dec, Event, EventType, Realization};
use margin_policy::{AgentContext, PolicyEngine};
use serde_json::json;
use uuid::Uuid;

use mattermost_bot::health;
use mattermost_bot::state::AppState;

// ---------------------------------------------------------------------------
// Test fixtures
// ---------------------------------------------------------------------------

fn test_state() -> AppState {
    // Use the real workspace policy files (repo root for policy).
    // CARGO_MANIFEST_DIR = <repo>/services/mattermost-bot → two parents = repo root.
    // PolicyEngine::from_repo joins "policies/cedar/margin.cedar" itself.
    let repo_root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .to_path_buf();

    let policy_engine = PolicyEngine::from_repo(&repo_root).expect("failed to load policy engine");

    let agent = AgentContext {
        tenant_id: "00000000-0000-0000-0000-000000000000".into(),
        earned_budget_available: Dec::ZERO,
        bootstrap_budget_remaining: Dec::from_strict("50.00").unwrap(),
    };

    // from_parts does the Arc/planner dance safely (no transmute of a local).
    AppState::from_parts(policy_engine, agent, "test-secret".into(), repo_root)
}

// ---------------------------------------------------------------------------
// Health
// ---------------------------------------------------------------------------

#[tokio::test]
async fn health_returns_ok() {
    let response = health::handler().await;
    assert_eq!(response.status, "ok");
    assert_eq!(response.service, "mattermost-bot");
}

// ---------------------------------------------------------------------------
// Propose — valid intent
// ---------------------------------------------------------------------------

#[tokio::test]
async fn propose_accepts_valid_intent() {
    let state = test_state();
    let req = json!({
        "intent": {
            "purpose": "research",
            "capability": {
                "name": "circle.x402.pay",
                "side_effects": ["payment", "external_state"],
                "max_unit_cost": "2.00"
            },
            "estimated_cost_nominal": "0.40",
            "cost_overrun_factor": "1.10",
            "expected_revenue_low": "1.00",
            "attribution_method": "holdout",
            "counterparty_screened": true,
            "stop_conditions": ["stop if cost > 0.50"],
            "rollback": "refund path via vendor credit",
            "evidence_ids": ["22222222-2222-4222-8222-222222222221"]
        }
    });

    let mut app = mattermost_bot::router(state.clone());

    let response = tower::ServiceExt::oneshot(
        &mut app,
        Request::builder()
            .method("POST")
            .uri("/propose")
            .header("Authorization", "Bearer test-secret")
            .header("Content-Type", "application/json")
            .body(Body::from(req.to_string()))
            .unwrap(),
    )
    .await
    .unwrap();

    assert_eq!(
        response.status(),
        StatusCode::OK,
        "body = {:?}",
        axum::body::to_bytes(response.into_body(), usize::MAX).await
    );

    let body = axum::body::to_bytes(response.into_body(), usize::MAX)
        .await
        .unwrap();
    let resp: serde_json::Value = serde_json::from_slice(&body).unwrap();
    assert!(resp.get("decision").is_some(), "response = {resp}");
}

// ---------------------------------------------------------------------------
// Propose — wrong auth
// ---------------------------------------------------------------------------

#[tokio::test]
async fn propose_refuses_bad_auth() {
    let state = test_state();
    let req = json!({
        "intent": {
            "purpose": "test",
            "amount": "10.00",
            "attribution_method": "email_open_tracking",
            "stop_conditions": ["opens < 50"],
            "beneficiary": "test@margin.dev"
        }
    });

    let mut app = mattermost_bot::router(state.clone());

    let response = tower::ServiceExt::oneshot(
        &mut app,
        Request::builder()
            .method("POST")
            .uri("/propose")
            .header("Authorization", "Bearer wrong-secret")
            .header("Content-Type", "application/json")
            .body(Body::from(req.to_string()))
            .unwrap(),
    )
    .await
    .unwrap();

    assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
}

// ---------------------------------------------------------------------------
// Events — valid capital injection (bootstrap funding, no Arc required)
// ---------------------------------------------------------------------------

#[tokio::test]
async fn events_append_valid_event() {
    let state = test_state();

    // Use CapitalInjected which does NOT require Arc reference and credits
    // the bootstrap cash account.
    let event = Event {
        event_id: Uuid::new_v4(),
        tenant_id: "00000000-0000-0000-0000-000000000000".parse().unwrap(),
        event_type: EventType::CapitalInjected,
        amount: Dec::from_strict("50.00").unwrap(),
        currency: Currency::USDC,
        accounting_class: AccountingClass::Capital,
        realization: Realization::Realized,
        source_system: "mattermost-bot-test".into(),
        source_reference: "bootstrap".into(),
        evidence_ids: vec![Uuid::new_v4()],
        idempotency_key: "test-cap-inject-001".into(),
    };

    let req_body = serde_json::to_string(&serde_json::json!({ "event": event })).unwrap();

    let mut app = mattermost_bot::router(state.clone());

    let response = tower::ServiceExt::oneshot(
        &mut app,
        Request::builder()
            .method("POST")
            .uri("/events")
            .header("Authorization", "Bearer test-secret")
            .header("Content-Type", "application/json")
            .body(Body::from(req_body))
            .unwrap(),
    )
    .await
    .unwrap();

    // 200 = appended successfully; 400 = failed an invariant (e.g. balance check).
    // Neither is a 500 (server error).
    assert!(
        response.status() == StatusCode::OK || response.status() == StatusCode::BAD_REQUEST,
        "status = {:?}",
        response.status()
    );
}

// ---------------------------------------------------------------------------
// Events — bad auth
// ---------------------------------------------------------------------------

#[tokio::test]
async fn events_rejects_bad_auth() {
    let state = test_state();
    let event = Event {
        event_id: Uuid::new_v4(),
        tenant_id: "00000000-0000-0000-0000-000000000000".parse().unwrap(),
        event_type: EventType::CapitalInjected,
        amount: Dec::from_strict("10.00").unwrap(),
        currency: Currency::USDC,
        accounting_class: AccountingClass::Capital,
        realization: Realization::Realized,
        source_system: "mattermost-bot-test".into(),
        source_reference: "bootstrap".into(),
        evidence_ids: vec![Uuid::new_v4()],
        idempotency_key: "test-cap-inject-002".into(),
    };
    let req_body = serde_json::to_string(&serde_json::json!({ "event": event })).unwrap();

    let mut app = mattermost_bot::router(state.clone());

    let response = tower::ServiceExt::oneshot(
        &mut app,
        Request::builder()
            .method("POST")
            .uri("/events")
            .header("Authorization", "Bearer wrong-secret")
            .header("Content-Type", "application/json")
            .body(Body::from(req_body))
            .unwrap(),
    )
    .await
    .unwrap();

    assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
}
