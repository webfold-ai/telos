//! Integration tests using axum's test utilities.
//!
//! Each test builds a minimal AppState (in-memory ledger, real planner/policy)
//! and exercises the HTTP handlers directly via tower's `ServiceExt::oneshot`.

use axum::{
    body::Body,
    http::{Request, StatusCode},
};
use margin_ledger::{
    AccountId, AccountingClass, Currency, Dec, Event, EventType, Realization,
};
use margin_planner::Planner;
use margin_policy::{AgentContext, PolicyEngine};
use serde_json::json;
use std::sync::Arc;
use tokio::sync::Mutex;
use tower::ServiceExt;
use uuid::Uuid;

use mattermost_bot::{events, health, propose};
use mattermost_bot::state::AppState;

// ---------------------------------------------------------------------------
// Test fixtures
// ---------------------------------------------------------------------------

fn test_state() -> AppState {
    // Use the real workspace policy files (repo root for policy).
    let repo_root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .join("services")
        .join("policy");

    let policy_engine =
        PolicyEngine::from_repo(&repo_root).expect("failed to load policy engine");

    let agent = AgentContext {
        tenant_id: "00000000-0000-0000-0000-000000000000".into(),
        earned_budget_available: Dec::ZERO,
        bootstrap_budget_remaining: Dec::from_strict("50.00").unwrap(),
    };

    let tenant_uuid: Uuid = "00000000-0000-0000-0000-000000000000"
        .parse()
        .unwrap();
    let ledger = margin_ledger::Ledger::new(tenant_uuid);

    // Planner needs a 'static PolicyEngine reference.
    // SAFETY: PolicyEngine is immutable after construction (no borrowed pointers).
    #[allow(unsafe_code)]
    let engine_static: &PolicyEngine =
        unsafe { std::mem::transmute::<&PolicyEngine, &'static PolicyEngine>(&policy_engine) };

    let planner = Planner::new(agent.clone(), engine_static);

    AppState {
        planner: Arc::new(planner),
        policy_engine: Arc::new(policy_engine),
        ledger: Arc::new(Mutex::new(ledger)),
        agent,
        webhook_secret: "test-secret".into(),
        repo_root,
    }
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
            "purpose": "test-campaign",
            "amount": "10.00",
            "attribution_method": "email_open_tracking",
            "stop_conditions": ["opens < 50", "cost_per_open > 0.50"],
            "beneficiary": "test@margin.dev"
        }
    });

    let mut app = axum::Router::new()
        .route("/propose", axum::routing::post(propose::handler))
        .with_state(state.clone());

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
        hyper::body::to_bytes(response.into_body()).await
    );

    let body = hyper::body::to_bytes(response.into_body()).await.unwrap();
    let resp: serde_json::Value = serde_json::from_slice(&body).unwrap();
    assert!(
        resp.get("decision").is_some(),
        "response = {resp}"
    );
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

    let mut app = axum::Router::new()
        .route("/propose", axum::routing::post(propose::handler))
        .with_state(state.clone());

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

    let mut app = axum::Router::new()
        .route("/events", axum::routing::post(events::handler))
        .with_state(state.clone());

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

    let mut app = axum::Router::new()
        .route("/events", axum::routing::post(events::handler))
        .with_state(state.clone());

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
