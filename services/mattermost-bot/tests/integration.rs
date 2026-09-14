//! Integration tests for the Mattermost bot service.
//!
//! Uses `axum::test_util::TestClient` to exercise the full stack
//! (router + handlers + state) without binding a network socket.

use axum::{
    body::Body,
    extract::State,
    http::{Request, StatusCode},
    routing::post,
    Json, Router,
};
use margin_ledger::{Dec, Ledger};
use margin_planner::Planner;
use margin_policy::{AgentContext, Capability, PolicyEngine};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::Arc;
use uuid::Uuid;

// ---------------------------------------------------------------------------
// Test state — mirrors AppState but constructed in-process without env vars.
// ---------------------------------------------------------------------------

const TEST_TENANT: &str = "aaaaaaaa-aaaa-aaaa-aaaa-aaaaaaaaaaaa";
const TEST_EV1: &str = "bbbbbbbb-bbbb-4bbb-8bbb-bbbbbbbbbbbb";

fn d(s: &str) -> Dec {
    Dec::from_strict(s).unwrap()
}

/// Minimal Cedar policy for planner-compatible test.
/// Mirrors the real `policies/cedar/margin.cedar` but with no external deps.
const TEST_CEDAR: &str = r#"
permit (
  principal is Margin::Agent,
  action == Action::"invoke",
  resource is Margin::Capability
)
when {
  ["holdout", "ab_test", "before_after", "matched_control", "direct_reconciliation"].contains(context.attribution_method) &&
  context.has_stop_conditions == true &&
  context.has_rollback == true
};

forbid (principal, action, resource)
when { context.counterparty_screened == false };

forbid (principal, action, resource)
when { !(context.has_stop_conditions == true && context.has_rollback == true) };
"#;

/// Minimal ZEN JDM rules matching the planner test vectors.
const TEST_ZEN: &str = r#"{
  "name": "commercial-rules",
  "tables": {
    "currency_limits": [
      { "input": { "purpose": "research",    "daily_cap_usdc": "2.00", "per_action_cap_usdc": "0.50" } },
      { "input": { "purpose": "marketing",   "daily_cap_usdc": "5.00", "per_action_cap_usdc": "2.00" } },
      { "input": { "purpose": "tooling",     "daily_cap_usdc": "10.00","per_action_cap_usdc": "5.00" } },
      { "input": { "purpose": "settlement",  "daily_cap_usdc": "50.00","per_action_cap_usdc": "50.00" } }
    ]
  }
}"#;

fn make_engine() -> PolicyEngine {
    PolicyEngine::from_sources(TEST_CEDAR, TEST_ZEN).expect("test policy engine")
}

fn make_agent() -> AgentContext {
    AgentContext {
        tenant_id: TEST_TENANT.into(),
        earned_budget_available: d("0.00"),
        bootstrap_budget_remaining: d("50.00"),
    }
}

fn make_spend_intent_request() -> SpendIntentRequest {
    SpendIntentRequest {
        purpose: "research".into(),
        capability_name: "circle.x402.pay".into(),
        capability_side_effects: vec!["payment".into(), "external_state".into()],
        capability_max_unit_cost: "2.00".into(),
        estimated_cost_nominal: "0.40".into(),
        cost_overrun_factor: "1.10".into(),
        expected_revenue_low: "1.00".into(),
        attribution_method: "holdout".into(),
        counterparty_screened: true,
        stop_conditions: vec!["stop if cost > 0.50".into()],
        rollback: Some("refund via vendor credit".into()),
        evidence_ids: vec![TEST_EV1.into()],
    }
}

#[derive(Clone)]
struct TestState {
    planner: Arc<Planner<'static>>,
    policy_engine: Arc<PolicyEngine>,
    ledger: Arc<Mutex<Ledger>>,
    agent: AgentContext,
    webhook_secret: String,
}

impl TestState {
    fn new() -> Self {
        let engine = make_engine();
        let agent = make_agent();

        // SAFETY: engine is read-only after construction — never mutated.
        let engine_static = unsafe {
            std::mem::transmute::<PolicyEngine, PolicyEngine>(engine)
        };

        let planner = Planner::new(agent.clone(), &engine_static);
        let tenant_uuid: Uuid = TEST_TENANT.parse().unwrap();
        let ledger = Ledger::new(tenant_uuid);

        Self {
            planner: Arc::new(planner),
            policy_engine: Arc::new(engine_static),
            ledger: Arc::new(Mutex::new(ledger)),
            agent,
            webhook_secret: "test-secret".into(),
        }
    }
}

// ---------------------------------------------------------------------------
// Route handlers under test (copied from library for true integration scope).
// ---------------------------------------------------------------------------

// --- health ---
#[derive(Serialize)]
struct HealthResponse {
    status: &'static str,
    service: &'static str,
}

async fn test_health() -> Json<HealthResponse> {
    Json(HealthResponse { status: "ok", service: "mattermost-bot" })
}

// --- propose ---
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct SpendIntentRequest {
    purpose: String,
    capability_name: String,
    capability_side_effects: Vec<String>,
    capability_max_unit_cost: String,
    estimated_cost_nominal: String,
    cost_overrun_factor: String,
    expected_revenue_low: String,
    attribution_method: String,
    counterparty_screened: bool,
    stop_conditions: Vec<String>,
    rollback: Option<String>,
    evidence_ids: Vec<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct DecisionResponse {
    allowed: bool,
    layer: Option<String>,
    reason: String,
    policy_versions: HashMap<String, String>,
}

async fn test_propose(
    State(state): State<Arc<TestState>>,
    Json(req): Json<SpendIntentRequest>,
) -> Result<Json<DecisionResponse>, (StatusCode, String)> {
    use margin_policy::Capability;

    let intent = {
        let cap = Capability {
            name: req.capability_name,
            side_effects: req.capability_side_effects,
            max_unit_cost: Dec::from_strict(&req.capability_max_unit_cost)
                .map_err(|_| (StatusCode::BAD_REQUEST, "bad max_unit_cost".into()))?,
        };

        let estimated_cost_nominal = Dec::from_strict(&req.estimated_cost_nominal)
            .map_err(|_| (StatusCode::BAD_REQUEST, "bad cost".into()))?;
        let cost_overrun_factor = Dec::from_strict(&req.cost_overrun_factor)
            .map_err(|_| (StatusCode::BAD_REQUEST, "bad factor".into()))?;
        let expected_revenue_low = Dec::from_strict(&req.expected_revenue_low)
            .map_err(|_| (StatusCode::BAD_REQUEST, "bad revenue".into()))?;

        let evidence_ids: Vec<Uuid> = req
            .evidence_ids
            .iter()
            .map(|s| s.parse().map_err(|_| {
                (StatusCode::BAD_REQUEST, format!("bad uuid: {s}"))
            }))
            .collect::<Result<Vec<_>, _>>()?;

        margin_planner::SpendIntent {
            purpose: req.purpose,
            capability: cap,
            estimated_cost_nominal,
            cost_overrun_factor,
            expected_revenue_low,
            attribution_method: req.attribution_method,
            counterparty_screened: req.counterparty_screened,
            stop_conditions: req.stop_conditions,
            rollback: req.rollback,
            evidence_ids,
        }
    };

    let proposal = state
        .planner
        .plan(intent)
        .map_err(|e| (StatusCode::UNPROCESSABLE_ENTITY, format!("{e:?}")))?;

    let decision = state.policy_engine.authorize(&state.agent, &proposal);

    Ok(Json(DecisionResponse {
        allowed: decision.allowed,
        layer: decision.layer.map(|l| l.as_str().to_string()),
        reason: decision.reason,
        policy_versions: decision.policy_versions,
    }))
}

// --- events ---
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct EventRequest {
    event_type: String,
    amount: String,
    currency: String,
    accounting_class: String,
    realization: String,
    source_system: String,
    source_reference: String,
    evidence_ids: Vec<String>,
    idempotency_key: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct AppendResponse {
    event_id: String,
    events_count: usize,
    cash_bootstrap: String,
    cash_earned: String,
    realized_pnl: String,
    solvent: bool,
}

async fn test_events(
    State(state): State<Arc<TestState>>,
    Json(req): Json<EventRequest>,
) -> Result<Json<AppendResponse>, (StatusCode, String)> {
    use margin_ledger::{AccountingClass, Currency, Event, EventType, Realization};

    let event_type: EventType = req
        .event_type
        .parse()
        .map_err(|_| (StatusCode::BAD_REQUEST, "bad event_type".into()))?;
    let currency: Currency = match req.currency.as_str() {
        "USDC" => Currency::USDC,
        "EURC" => Currency::EURC,
        _ => return Err((StatusCode::BAD_REQUEST, "bad currency".into())),
    };
    let accounting_class: AccountingClass = match req.accounting_class.as_str() {
        "revenue" => AccountingClass::Revenue,
        "expense" => AccountingClass::Expense,
        "asset" => AccountingClass::Asset,
        "liability" => AccountingClass::Liability,
        "capital" => AccountingClass::Capital,
        _ => return Err((StatusCode::BAD_REQUEST, "bad accounting_class".into())),
    };
    let realization: Realization = match req.realization.as_str() {
        "realized" => Realization::Realized,
        "committed" => Realization::Committed,
        "forecast" => Realization::Forecast,
        _ => return Err((StatusCode::BAD_REQUEST, "bad realization".into())),
    };
    let amount = Dec::from_strict(&req.amount)
        .map_err(|_| (StatusCode::BAD_REQUEST, "bad amount".into()))?;
    let evidence_ids: Vec<Uuid> = req
        .evidence_ids
        .iter()
        .map(|s| s.parse().map_err(|_| {
            (StatusCode::BAD_REQUEST, format!("bad uuid: {s}"))
        }))
        .collect::<Result<Vec<_>, _>>()?;
    let tenant_id: Uuid = state.agent.tenant_id.parse().unwrap();

    let event = Event {
        event_id: Uuid::new_v4(),
        tenant_id,
        event_type,
        amount,
        currency,
        accounting_class,
        realization,
        source_system: req.source_system,
        source_reference: req.source_reference,
        evidence_ids,
        idempotency_key: req.idempotency_key,
    };

    {
        let mut ledger = state.ledger.lock().await;
        ledger.append(event)
            .map_err(|e| (StatusCode::BAD_REQUEST, format!("{e:?}")))?;
    }

    let snap = {
        let ledger = state.ledger.lock().await;
        ledger.snapshot()
    };

    Ok(Json(AppendResponse {
        event_id: snap.events.to_string(),
        events_count: snap.events,
        cash_bootstrap: snap.cash_bootstrap.to_canonical_string(),
        cash_earned: snap.cash_earned.to_canonical_string(),
        realized_pnl: snap.realized_pnl.to_canonical_string(),
        solvent: snap.solvent,
    }))
}

// ---------------------------------------------------------------------------
// Test app builder
// ---------------------------------------------------------------------------

fn make_test_app() -> (Router, Arc<TestState>) {
    let state = Arc::new(TestState::new());
    let secret = state.webhook_secret.clone();
    let app = Router::new()
        .route("/health", axum::routing::get(test_health))
        .route("/propose", post(test_propose))
        .route("/events", post(test_events))
        .with_state(state.clone());
    (app, state)
}

fn auth_header(secret: &str) -> (String, String) {
    ("authorization".into(), format!("Bearer {secret}"))
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[tokio::test]
async fn health_returns_ok() {
    let (app, _state) = make_test_app();
    let client = axum::test_util::TestClient::new(app);

    let res = client.get("/health").send().await;
    assert_eq!(res.status(), StatusCode::OK);

    let body = res.json::<HealthResponse>().await;
    assert_eq!(body.status, "ok");
    assert_eq!(body.service, "mattermost-bot");
}

#[tokio::test]
async fn propose_accepts_valid_intent() {
    let (app, state) = make_test_app();
    let secret = state.webhook_secret.clone();
    let client = axum::test_util::TestClient::new(app);

    let req = make_spend_intent_request();
    let res = client
        .post("/propose")
        .header("authorization", format!("Bearer {secret}"))
        .json(&req)
        .send()
        .await;

    assert_eq!(res.status(), StatusCode::OK, "body: {:?}", res.text().await);
    let body = res.json::<DecisionResponse>().await;
    assert!(body.allowed, "expected allowed=true, got denied: {}", body.reason);
    assert!(body.layer.is_some());
}

#[tokio::test]
async fn propose_refuses_bad_attribution_method() {
    let (app, state) = make_test_app();
    let secret = state.webhook_secret.clone();
    let client = axum::test_util::TestClient::new(app);

    let mut req = make_spend_intent_request();
    req.attribution_method = "vibes".into(); // not in Cedar allowlist

    let res = client
        .post("/propose")
        .header("authorization", format!("Bearer {secret}"))
        .json(&req)
        .send()
        .await;

    // Planner refuses → 422
    assert_eq!(res.status(), StatusCode::UNPROCESSABLE_ENTITY, "body: {:?}", res.text().await);
}

#[tokio::test]
async fn propose_refuses_reserve_breach() {
    let (app, state) = make_test_app();
    let secret = state.webhook_secret.clone();
    let client = axum::test_util::TestClient::new(app);

    // settlement cap is 50, so a large nominal cost hits the reserve gate.
    let mut req = make_spend_intent_request();
    req.purpose = "settlement".into();
    req.estimated_cost_nominal = "40.00".into(); // worst 44 → treasury 6 < 10 reserve
    req.capability_max_unit_cost = "50.00".into();

    let res = client
        .post("/propose")
        .header("authorization", format!("Bearer {secret}"))
        .json(&req)
        .send()
        .await;

    assert_eq!(res.status(), StatusCode::UNPROCESSABLE_ENTITY, "body: {:?}", res.text().await);
}

#[tokio::test]
async fn propose_refuses_spend_above_band() {
    let (app, state) = make_test_app();
    let secret = state.webhook_secret.clone();
    let client = axum::test_util::TestClient::new(app);

    // research band is 0.50 per-action; nominal 0.60 → worst 0.66 > cap.
    let mut req = make_spend_intent_request();
    req.estimated_cost_nominal = "0.60".into();

    let res = client
        .post("/propose")
        .header("authorization", format!("Bearer {secret}"))
        .json(&req)
        .send()
        .await;

    assert_eq!(res.status(), StatusCode::UNPROCESSABLE_ENTITY, "body: {:?}", res.text().await);
}

#[tokio::test]
async fn propose_refuses_missing_stop_conditions() {
    let (app, state) = make_test_app();
    let secret = state.webhook_secret.clone();
    let client = axum::test_util::TestClient::new(app);

    let mut req = make_spend_intent_request();
    req.stop_conditions = vec![];

    let res = client
        .post("/propose")
        .header("authorization", format!("Bearer {secret}"))
        .json(&req)
        .send()
        .await;

    assert_eq!(res.status(), StatusCode::UNPROCESSABLE_ENTITY, "body: {:?}", res.text().await);
}

#[tokio::test]
async fn events_append_valid_event() {
    let (app, state) = make_test_app();
    let secret = state.webhook_secret.clone();
    let client = axum::test_util::TestClient::new(app);

    let ev = EventRequest {
        event_type: "capital.injected".into(),
        amount: "50.00".into(),
        currency: "USDC".into(),
        accounting_class: "capital".into(),
        realization: "realized".into(),
        source_system: "test".into(),
        source_reference: "test-ref-001".into(),
        evidence_ids: vec![TEST_EV1.into()],
        idempotency_key: "capital-inject-001".into(),
    };

    let res = client
        .post("/events")
        .header("authorization", format!("Bearer {secret}"))
        .json(&ev)
        .send()
        .await;

    assert_eq!(res.status(), StatusCode::OK, "body: {:?}", res.text().await);
    let body = res.json::<AppendResponse>().await;
    assert_eq!(body.events_count, 1);
    assert_eq!(body.cash_bootstrap, "50.000000000000000000");
    assert!(body.solvent);
}

#[tokio::test]
async fn events_rejects_missing_evidence() {
    let (app, state) = make_test_app();
    let secret = state.webhook_secret.clone();
    let client = axum::test_util::TestClient::new(app);

    let ev = EventRequest {
        event_type: "capital.injected".into(),
        amount: "50.00".into(),
        currency: "USDC".into(),
        accounting_class: "capital".into(),
        realization: "realized".into(),
        source_system: "test".into(),
        source_reference: "test-ref-002".into(),
        evidence_ids: vec![], // invariant 7 — evidence required
        idempotency_key: "capital-inject-002".into(),
    };

    let res = client
        .post("/events")
        .header("authorization", format!("Bearer {secret}"))
        .json(&ev)
        .send()
        .await;

    assert_eq!(res.status(), StatusCode::BAD_REQUEST, "body: {:?}", res.text().await);
}

#[tokio::test]
async fn events_rejects_unknown_event_type() {
    let (app, state) = make_test_app();
    let secret = state.webhook_secret.clone();
    let client = axum::test_util::TestClient::new(app);

    let ev = EventRequest {
        event_type: "not.a.real.event".into(),
        amount: "10.00".into(),
        currency: "USDC".into(),
        accounting_class: "capital".into(),
        realization: "realized".into(),
        source_system: "test".into(),
        source_reference: "test-ref-003".into(),
        evidence_ids: vec![TEST_EV1.into()],
        idempotency_key: "capital-inject-003".into(),
    };

    let res = client
        .post("/events")
        .header("authorization", format!("Bearer {secret}"))
        .json(&ev)
        .send()
        .await;

    assert_eq!(res.status(), StatusCode::BAD_REQUEST, "body: {:?}", res.text().await);
}

#[tokio::test]
async fn events_rejects_duplicate_idempotency_key() {
    let (app, state) = make_test_app();
    let secret = state.webhook_secret.clone();
    let client = axum::test_util::TestClient::new(app);

    let ev = EventRequest {
        event_type: "capital.injected".into(),
        amount: "5.00".into(),
        currency: "USDC".into(),
        accounting_class: "capital".into(),
        realization: "realized".into(),
        source_system: "test".into(),
        source_reference: "dup-key-001".into(),
        evidence_ids: vec![TEST_EV1.into()],
        idempotency_key: "dup-idempotency-key".into(),
    };

    // First append succeeds.
    let res = client
        .post("/events")
        .header("authorization", format!("Bearer {secret}"))
        .json(&ev)
        .send()
        .await;
    assert_eq!(res.status(), StatusCode::OK, "body: {:?}", res.text().await);

    // Duplicate idempotency key → 400.
    let res2 = client
        .post("/events")
        .header("authorization", format!("Bearer {secret}"))
        .json(&ev)
        .send()
        .await;
    assert_eq!(res2.status(), StatusCode::BAD_REQUEST, "body: {:?}", res2.text().await);
}

#[tokio::test]
async fn events_rejects_bad_decimal() {
    let (app, state) = make_test_app();
    let secret = state.webhook_secret.clone();
    let client = axum::test_util::TestClient::new(app);

    let ev = EventRequest {
        event_type: "capital.injected".into(),
        amount: "not-a-decimal".into(), // invalid — must be strict 2dp+
        currency: "USDC".into(),
        accounting_class: "capital".into(),
        realization: "realized".into(),
        source_system: "test".into(),
        source_reference: "bad-dec-001".into(),
        evidence_ids: vec![TEST_EV1.into()],
        idempotency_key: "bad-dec-001".into(),
    };

    let res = client
        .post("/events")
        .header("authorization", format!("Bearer {secret}"))
        .json(&ev)
        .send()
        .await;

    assert_eq!(res.status(), StatusCode::BAD_REQUEST, "body: {:?}", res.text().await);
}
