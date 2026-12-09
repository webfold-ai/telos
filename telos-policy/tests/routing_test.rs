//! Integration test for `policy::routing::execute_psp` against a live mock PSP.
//!
//! Uses a tiny TCP listener spawned on localhost (one-shot, no extra deps
//! beyond std + tokio) to simulate a PSP that responds with HTTP 200 +
//! `{"status":"authorized"}`. The test verifies the substrate path:
//!
//! 1. cedar::evaluate permits the proposal;
//! 2. transport::http_client posts the bearer token;
//! 3. the response body bytes round-trip back to the caller.
//!
//! This is the Layer-4 PSP-call path described in
//! `~/projects/tasmanian-cloud-wallet-audit/NUMSCRIPT-HYPERSWITCH-OPINION.md`.

use std::sync::Arc;
use telos_policy::policy::routing::{execute_psp, ExecuteError};
use telos_policy::{ActionProposal, AgentContext, PolicyEngine};
use rust_decimal::Decimal;
use std::str::FromStr;
use telos_policy::Dec;

#[tokio::test(flavor = "current_thread")]
async fn execute_psp_round_trip() {
    // One-shot mock PSP: a TCP listener that returns a fixed HTTP 200 response.
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let psp_body = b"{\"status\":\"authorized\",\"amount\":\"42.00\"}".to_vec();
    let psp_response_body = Arc::new(psp_body.clone());
    let server = tokio::spawn(async move {
        let (mut sock, _) = listener.accept().await.unwrap();
        // Drain request headers (no body in this test).
        let mut buf = vec![0u8; 4096];
        let _ = tokio::io::AsyncReadExt::read(&mut sock, &mut buf).await;
        let body = psp_response_body.clone();
        let body_len = body.len();
        let resp = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {body_len}\r\nConnection: close\r\n\r\n"
        );
        use tokio::io::AsyncWriteExt;
        sock.write_all(resp.as_bytes()).await.unwrap();
        sock.write_all(&body).await.unwrap();
        sock.shutdown().await.unwrap();
    });

    // Build the engine from the repo's real Cedar + JDM fixtures.
    let repo_root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let engine = PolicyEngine::from_repo(repo_root).expect("real cedar + JDM fixtures");
    let agent = AgentContext {
        tenant_id: "tenant-test".into(),
        earned_budget_available: Dec(Decimal::from_str("100.00").unwrap()),
        bootstrap_budget_remaining: Dec(Decimal::from_str("100.00").unwrap()),
    };
    let proposal = ActionProposal {
        capability: telos_policy::Capability::read_only("test"),
        purpose: "research".into(),
        estimated_cost_worst_case: telos_policy::Dec::from_strict("0.30").unwrap(),
        lower_bound_profit: telos_policy::Dec::from_strict("1.00").unwrap(),
        maximum_loss: telos_policy::Dec::from_strict("1.00").unwrap(),
        protected_reserve: telos_policy::Dec::from_strict("0.00").unwrap(),
        worst_case_cash_after: telos_policy::Dec::from_strict("100.00").unwrap(),
        attribution_method: "holdout".into(),
        has_stop_conditions: true,
        has_rollback: true,
        counterparty_screened: true,
        evidence_ids: vec!["routing_test_smoke".into()],
    };
    let client = transport::http_client::Client::new();
    let url = format!("http://{addr}/v1/payments");
    let result = execute_psp(
        &engine,
        &agent,
        &proposal,
        &client,
        &url,
        "test-key",
        b"{}".to_vec(),
    )
    .await
    .expect("cedar permitted + mock PSP reachable");
    assert_eq!(result, psp_body, "response body must round-trip");
    server.await.unwrap();
}

#[tokio::test(flavor = "current_thread")]
async fn execute_psp_denied_surfaces_decision() {
    // No live PSP needed — the Cedar reject short-circuits before the HTTP call.
    let repo_root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let engine = PolicyEngine::from_repo(repo_root).expect("real cedar + JDM fixtures");
    // bootstrap_budget_remaining = 0 means available_budget = 0, which fails
    // the P&L gate before any PSP call.
    let agent = AgentContext {
        tenant_id: "tenant-no-budget".into(),
        earned_budget_available: Dec(Decimal::ZERO),
        bootstrap_budget_remaining: Dec(Decimal::ZERO),
    };
    let proposal = ActionProposal::zero_cost("execute_psp_budget_test");
    let client = transport::http_client::Client::new();
    let err = execute_psp(
        &engine,
        &agent,
        &proposal,
        &client,
        "http://127.0.0.1:1/", // unreachable; never called
        "key",
        b"{}".to_vec(),
    )
    .await
    .expect_err("budget exhaustion must deny");
    assert!(
        matches!(err, ExecuteError::Denied(_)),
        "got {:?}, want ExecuteError::Denied",
        err
    );
}
