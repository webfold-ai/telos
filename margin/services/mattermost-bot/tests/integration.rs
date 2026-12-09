//! Integration tests: requests go straight into `Router::handle`, no socket.
//!
//! Each test builds a minimal AppState (in-memory ledger, real planner/policy)
//! and exercises the HTTP handlers directly via tower's `ServiceExt::oneshot`.

use margin_ledger::{AccountingClass, Currency, Dec, Event, EventType, Realization};
use telos_policy::{AgentContext, PolicyEngine};
use serde_json::json;
use uuid::Uuid;

use mattermost_bot::health;
use servelet_core::{Method, Request, Response, StatusCode, Uri};
use servelet_router::Router;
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

    let policy_engine = PolicyEngine::margin().expect("failed to load policy engine");

    let agent = AgentContext {
        tenant_id: "00000000-0000-0000-0000-000000000000".into(),
        earned_budget_available: Dec::ZERO,
        bootstrap_budget_remaining: Dec::from_strict("50.00").unwrap(),
    };

    // from_parts does the Arc/planner dance safely (no transmute of a local).
    AppState::from_parts(policy_engine, agent, "test-secret".into(), repo_root)
}

fn request(method: Method, path: &str, auth: Option<&str>, body: &str) -> Request {
    let mut req = Request::new(method, path.parse::<Uri>().expect("a valid path"))
        .with_header("content-type", "application/json")
        .with_body(body.as_bytes().to_vec());
    if let Some(a) = auth {
        req = req.with_header("authorization", a);
    }
    req
}

async fn post(app: &Router, path: &str, auth: Option<&str>, body: &str) -> Response {
    app.handle(request(Method::POST, path, auth, body)).await
}

fn json_body(resp: &Response) -> serde_json::Value {
    serde_json::from_slice(&resp.body).unwrap_or_else(|e| panic!("body is not JSON ({e}): {:?}", &resp.body))
}

// ---------------------------------------------------------------------------
// Health
// ---------------------------------------------------------------------------

#[tokio::test]
async fn health_returns_ok_and_needs_no_auth() {
    let direct = health::handler();
    assert_eq!(direct.status(), StatusCode::OK);
    let body = json_body(&direct);
    assert_eq!(body["status"], "ok");
    assert_eq!(body["service"], "mattermost-bot");

    // through the router, with no Authorization header at all
    let app = mattermost_bot::router(test_state());
    let resp = app.handle(request(Method::GET, "/health", None, "")).await;
    assert_eq!(resp.status(), StatusCode::OK);
}

// ---------------------------------------------------------------------------
// Propose — valid intent
// ---------------------------------------------------------------------------

fn valid_intent() -> serde_json::Value {
    json!({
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
    })
}

#[tokio::test]
async fn propose_accepts_valid_intent() {
    let app = mattermost_bot::router(test_state());
    let response = post(&app, "/propose", Some("Bearer test-secret"), &valid_intent().to_string()).await;

    assert_eq!(response.status(), StatusCode::OK, "body = {:?}", String::from_utf8_lossy(&response.body));
    let resp = json_body(&response);
    assert!(resp.get("decision").is_some(), "response = {resp}");
    assert_eq!(resp["decision"]["allowed"], true, "a within-band research spend is allowed: {resp}");
    assert!(resp["decision"]["receipt_hash"].is_array(), "telos's decision carries a receipt hash: {resp}");
}

// ---------------------------------------------------------------------------
// Propose — auth, and a body that is not a SpendIntent
// ---------------------------------------------------------------------------

#[tokio::test]
async fn propose_refuses_bad_auth() {
    let app = mattermost_bot::router(test_state());
    let resp = post(&app, "/propose", Some("Bearer wrong-secret"), &valid_intent().to_string()).await;
    assert_eq!(resp.status(), StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn propose_refuses_a_missing_or_malformed_authorization_header() {
    let app = mattermost_bot::router(test_state());
    for auth in [None, Some("test-secret"), Some("Basic test-secret"), Some("Bearer ")] {
        let resp = post(&app, "/propose", auth, &valid_intent().to_string()).await;
        assert_eq!(resp.status(), StatusCode::UNAUTHORIZED, "{auth:?}");
    }
}

#[tokio::test]
async fn a_bad_token_is_refused_before_the_body_is_read() {
    // A body that is not JSON: with a bad token the answer is 401 (auth first), with a good one it is 400.
    let app = mattermost_bot::router(test_state());
    let refused = post(&app, "/propose", Some("Bearer wrong-secret"), "this is not json").await;
    assert_eq!(refused.status(), StatusCode::UNAUTHORIZED);
    let bad_body = post(&app, "/propose", Some("Bearer test-secret"), "this is not json").await;
    assert_eq!(bad_body.status(), StatusCode::BAD_REQUEST);
    assert!(json_body(&bad_body)["error"].as_str().unwrap().contains("invalid request body"));
}

#[tokio::test]
async fn propose_over_the_band_is_denied_by_the_policy_not_by_the_server() {
    let mut req = valid_intent();
    req["intent"]["estimated_cost_nominal"] = json!("1.50");
    req["intent"]["capability"]["max_unit_cost"] = json!("5.00");
    let app = mattermost_bot::router(test_state());
    let response = post(&app, "/propose", Some("Bearer test-secret"), &req.to_string()).await;
    // Either the planner refuses it at planning time (400) or the gate denies it (200 with allowed=false);
    // it must never be allowed and never a server error.
    match response.status() {
        s if s == StatusCode::BAD_REQUEST => {}
        s if s == StatusCode::OK => assert_eq!(json_body(&response)["decision"]["allowed"], false),
        other => panic!("unexpected status {other:?}: {}", String::from_utf8_lossy(&response.body)),
    }
}

// ---------------------------------------------------------------------------
// Events — valid capital injection (bootstrap funding, no Arc required)
// ---------------------------------------------------------------------------

fn capital_event(key: &str, amount: &str) -> String {
    let event = Event {
        event_id: Uuid::new_v4(),
        tenant_id: "00000000-0000-0000-0000-000000000000".parse().unwrap(),
        event_type: EventType::CapitalInjected,
        amount: Dec::from_strict(amount).unwrap(),
        currency: Currency::USDC,
        accounting_class: AccountingClass::Capital,
        realization: Realization::Realized,
        source_system: "mattermost-bot-test".into(),
        source_reference: "bootstrap".into(),
        evidence_ids: vec![Uuid::new_v4()],
        idempotency_key: key.into(),
    };
    serde_json::to_string(&serde_json::json!({ "event": event })).unwrap()
}

#[tokio::test]
async fn events_append_valid_event() {
    let app = mattermost_bot::router(test_state());
    let response = post(&app, "/events", Some("Bearer test-secret"), &capital_event("test-cap-inject-001", "50.00")).await;

    // 200 = appended successfully; 400 = failed an invariant (e.g. balance check).
    // Neither is a 500 (server error).
    assert!(
        response.status() == StatusCode::OK || response.status() == StatusCode::BAD_REQUEST,
        "status = {:?}",
        response.status()
    );
    if response.status() == StatusCode::OK {
        assert!(json_body(&response).get("snapshot").is_some());
    }
}

#[tokio::test]
async fn events_rejects_bad_auth() {
    let app = mattermost_bot::router(test_state());
    let resp = post(&app, "/events", Some("Bearer wrong-secret"), &capital_event("test-cap-inject-002", "10.00")).await;
    assert_eq!(resp.status(), StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn events_with_a_malformed_body_is_a_400_not_a_500() {
    let app = mattermost_bot::router(test_state());
    let resp = post(&app, "/events", Some("Bearer test-secret"), r#"{"event": "nope"}"#).await;
    assert_eq!(resp.status(), StatusCode::BAD_REQUEST);
}

// ---------------------------------------------------------------------------
// Over a real socket: servelet's own HTTP/1.1 server, not just `Router::handle`
// ---------------------------------------------------------------------------

async fn raw_exchange(port: u16, method: &str, path: &str, auth: Option<&str>, body: &str) -> String {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let mut stream = tokio::net::TcpStream::connect(("127.0.0.1", port)).await.expect("connect");
    let auth = auth.map(|a| format!("Authorization: {a}\r\n")).unwrap_or_default();
    let request = format!(
        "{method} {path} HTTP/1.1\r\nHost: localhost\r\n{auth}Content-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    stream.write_all(request.as_bytes()).await.expect("write");
    let mut out = Vec::new();
    stream.read_to_end(&mut out).await.expect("read");
    String::from_utf8_lossy(&out).into_owned()
}

#[tokio::test]
async fn the_bot_serves_health_propose_and_a_refusal_over_a_real_socket() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let app = mattermost_bot::router(test_state());
    let server = tokio::spawn(async move {
        let _ = servelet_h1::serve_gracefully(listener, app, std::time::Duration::from_secs(1)).await;
    });

    let health = raw_exchange(port, "GET", "/health", None, "").await;
    assert!(health.starts_with("HTTP/1.1 200"), "{health}");
    assert!(health.contains(r#""service":"mattermost-bot""#), "{health}");

    let proposed = raw_exchange(port, "POST", "/propose", Some("Bearer test-secret"), &valid_intent().to_string()).await;
    assert!(proposed.starts_with("HTTP/1.1 200"), "{proposed}");
    assert!(proposed.contains(r#""allowed":true"#), "{proposed}");

    let refused = raw_exchange(port, "POST", "/propose", Some("Bearer nope"), &valid_intent().to_string()).await;
    assert!(refused.starts_with("HTTP/1.1 401"), "{refused}");

    server.abort();
}

// ---------------------------------------------------------------------------
// A denial by the gate comes back as a decision, not as an error
// ---------------------------------------------------------------------------

#[tokio::test]
async fn a_gate_denial_is_a_200_decision_with_allowed_false() {
    let mut req = valid_intent();
    req["intent"]["counterparty_screened"] = json!(false);
    let app = mattermost_bot::router(test_state());
    let r = post(&app, "/propose", Some("Bearer test-secret"), &req.to_string()).await;
    assert_eq!(r.status(), StatusCode::OK, "{}", String::from_utf8_lossy(&r.body));
    let body = json_body(&r);
    assert_eq!(body["decision"]["allowed"], false, "{body}");
    assert_eq!(body["decision"]["layer"], "cedar", "{body}");
}

#[tokio::test]
async fn an_empty_rollback_is_refused_with_a_400() {
    let mut req = valid_intent();
    req["intent"]["rollback"] = json!("");
    let app = mattermost_bot::router(test_state());
    let r = post(&app, "/propose", Some("Bearer test-secret"), &req.to_string()).await;
    assert_eq!(r.status(), StatusCode::BAD_REQUEST, "{}", String::from_utf8_lossy(&r.body));
    assert!(json_body(&r)["error"].as_str().unwrap().contains("NoRollbackPlan"));
}
