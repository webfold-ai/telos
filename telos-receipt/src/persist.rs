//! Persist a `DecisionReceipt` through memoryfold. This is the one real
//! defect margin's `apps/control-plane/src/receipt.rs` had: receipts only
//! ever lived in an in-memory `Vec` on `ControlPlane`, never written
//! anywhere durable. Two writes, deliberately: the `Drawer` carries the full
//! content-addressed receipt body, the `Decision` is a cheap searchable
//! pointer row (`kind = "policy-decision"`) so a room's decisions can be
//! listed without paying content-read cost for each one.

use crate::receipt::DecisionReceipt;
use memoryfold::room::core::{Decision, Drawer, RoomError, RoomStore};

pub fn persist_receipt(
    store: &mut RoomStore,
    room_id: &str,
    run_id: &str,
    receipt: &DecisionReceipt,
    at: u64,
) -> Result<(Drawer, Decision), RoomError> {
    let body = serde_json::to_string(receipt)
        .map_err(|e| RoomError::Io(std::io::Error::new(std::io::ErrorKind::InvalidData, e)))?;
    let drawer = store.put_drawer(
        room_id,
        &format!("decision-receipt:{}", receipt.receipt_id),
        &body,
        run_id,
        at,
    )?;
    let pointer = format!(
        "receipt={} hash={} action={}",
        receipt.receipt_id, receipt.canonical_hash, receipt.cedar_decision.decision
    );
    let decision = store.record_decision(room_id, "policy-decision", &pointer, at)?;
    Ok((drawer, decision))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::receipt::{canonical_hash_of, CedarDecisionView, Forecast};
    use memoryfold::room::core::RoomKind;
    use serde_json::json;
    use std::collections::HashMap;
    use uuid::Uuid;

    fn sample_receipt() -> DecisionReceipt {
        let mut r = DecisionReceipt {
            receipt_id: Uuid::new_v4(),
            action_id: Uuid::new_v4(),
            tenant_id: Uuid::new_v4(),
            cycle_id: "cycle-1".into(),
            emitted_at: "2026-09-19T00:00:00Z".into(),
            state_observed: json!({}),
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
            outputs: json!({}),
            external_verification: vec![],
            accounting_entries: vec![],
            next_action: "scale".into(),
            canonical_hash: String::new(),
        };
        r.canonical_hash = canonical_hash_of(&r);
        r
    }

    /// Phase 1 DoD: "a persisted receipt MUST be readable back byte-identical
    /// via RoomStore::drawer_body, verified by a round-trip test."
    #[test]
    fn receipt_round_trips_through_memoryfold() {
        let tmp = tempfile::tempdir().unwrap();
        let mut store = RoomStore::open(tmp.path().to_path_buf());
        store
            .create_room(
                "test-room".into(),
                "Test Room".into(),
                RoomKind::Bet,
                String::new(),
            )
            .unwrap();

        let receipt = sample_receipt();
        let (drawer, decision) =
            persist_receipt(&mut store, "test-room", "run-1", &receipt, 1).unwrap();

        assert_eq!(decision.kind, "policy-decision");

        let body = store.drawer_body(&drawer.id).unwrap();
        let round_tripped: DecisionReceipt = serde_json::from_str(&body).unwrap();
        assert_eq!(round_tripped.canonical_hash, receipt.canonical_hash);
        assert_eq!(canonical_hash_of(&round_tripped), receipt.canonical_hash);
    }
}
