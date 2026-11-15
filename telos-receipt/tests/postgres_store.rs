//! Round-trip against a real Postgres. Requires `--features postgres` and
//! `TELOS_TEST_DATABASE_URL`; with the feature on and the variable unset the
//! test fails loudly, it is never skipped.
#![cfg(feature = "postgres")]

use sqlx::postgres::PgPoolOptions;
use std::collections::HashMap;
use telos_receipt::{
    canonical_hash_of, persist_receipt, CedarDecisionView, DecisionReceipt, Forecast,
    PgReceiptStore, ReceiptStore,
};
use uuid::Uuid;

fn sample_receipt() -> DecisionReceipt {
    let mut r = DecisionReceipt {
        receipt_id: Uuid::new_v4(),
        action_id: Uuid::new_v4(),
        tenant_id: Uuid::new_v4(),
        cycle_id: "cycle-1".into(),
        emitted_at: "2026-09-19T00:00:00Z".into(),
        state_observed: serde_json::json!({}),
        alternatives_considered: vec![],
        forecast: Forecast {
            mean: "1.00".into(),
            lower_bound: "0.50".into(),
            upper_bound: "1.50".into(),
        },
        rule_versions: HashMap::new(),
        cedar_decision: CedarDecisionView {
            decision: "ALLOW".into(),
            request_digest: "deadbeef".into(),
            determining_policies: vec![],
        },
        wallet_contract_checks: vec![],
        tools_invoked: vec![],
        outputs: serde_json::json!({}),
        external_verification: vec![],
        accounting_entries: vec![],
        next_action: "scale".into(),
        canonical_hash: String::new(),
    };
    r.canonical_hash = canonical_hash_of(&r);
    r
}

async fn connect() -> PgReceiptStore {
    let url = std::env::var("TELOS_TEST_DATABASE_URL").expect(
        "TELOS_TEST_DATABASE_URL must point at a scratch Postgres for the postgres feature tests",
    );
    let pool = PgPoolOptions::new()
        .max_connections(2)
        .connect(&url)
        .await
        .unwrap();
    let store = PgReceiptStore::new(pool);
    store.migrate().await.unwrap();
    store
}

#[tokio::test]
async fn receipt_round_trips_through_postgres_and_survives_reconnect() {
    let mut store = connect().await;
    let room = format!("room-{}", Uuid::new_v4());
    let receipt = sample_receipt();
    let (drawer, decision) = persist_receipt(&mut store, &room, "run-1", &receipt, 1)
        .await
        .unwrap();
    assert_eq!(decision.kind, "policy-decision");

    // A fresh pool and store: what was written is durable, not held in the first handle.
    let reopened = connect().await;
    let body = reopened.drawer_body(&drawer.id).await.unwrap();
    assert_eq!(body, serde_json::to_string(&receipt).unwrap());
    let back: DecisionReceipt = serde_json::from_str(&body).unwrap();
    assert_eq!(canonical_hash_of(&back), receipt.canonical_hash);
    assert_eq!(reopened.decisions(&room).await.unwrap(), vec![decision]);

    // Same body filed again is idempotent.
    let (again, _) = persist_receipt(&mut store, &room, "run-1", &receipt, 2)
        .await
        .unwrap();
    assert_eq!(again.id, drawer.id);
}

#[tokio::test]
async fn postgres_store_refuses_non_plain_room_ids() {
    let mut store = connect().await;
    let receipt = sample_receipt();
    assert!(persist_receipt(&mut store, "../x", "run-1", &receipt, 1)
        .await
        .is_err());
}
