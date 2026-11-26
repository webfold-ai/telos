//! Failing tests FIRST (skill: "Write the failing test FIRST"). These encode
//! the brief's invariants for the Arc adapter:
//! - live keys refused at the boundary
//! - mainnet chain ids refused
//! - protected 10 USDC reserve cannot be breached
//! - spend blocked when lower-bound P&L ≤ 0
//! - tool success ≠ verification: only chain-verified Accepted receipts book
//! - settled ledger events always carry the Arc tx hash (ledger invariant 4)
//! - same tx hash can never double-book (idempotency)
//! - decimal strings only

use margin_arc_adapter::chain::MockChain;
use margin_arc_adapter::{
    protected_reserve_usdc, ArcAdapter, ArcError, SettlementStatus, SolvencySnapshot, TxHash,
    ARC_TESTNET_CHAIN_ID,
};
use margin_ledger::decimal::Dec;
use margin_ledger::ledger::Ledger;
use margin_ledger::LedgerError;

fn dec(s: &str) -> Dec {
    Dec::from_strict(s).unwrap()
}

fn solvent(spendable: &str, pnl_lb: &str) -> SolvencySnapshot {
    SolvencySnapshot {
        spendable_usdc: dec(spendable),
        pnl_lower_bound_usdc: dec(pnl_lb),
        reserve_enforced: true,
    }
}

fn adapter() -> ArcAdapter<MockChain> {
    ArcAdapter::new(
        margin_arc_adapter::Wallet::testnet("0xArcTestWallet000000000000000000", "kt-test-001"),
        MockChain::new(ARC_TESTNET_CHAIN_ID),
        ARC_TESTNET_CHAIN_ID,
    )
    .unwrap()
}

#[test]
fn live_keys_are_refused_at_construction() {
    let err = ArcAdapter::new(
        margin_arc_adapter::Wallet {
            address: "0xlive".into(),
            key: margin_arc_adapter::wallet::SpendingKey::live("km-live-001"),
        },
        MockChain::new(ARC_TESTNET_CHAIN_ID),
        ARC_TESTNET_CHAIN_ID,
    )
    .unwrap_err();
    assert!(matches!(err, ArcError::LiveKeyRefused(_)));
}

#[test]
fn mainnet_chain_id_is_refused() {
    let err = ArcAdapter::new(
        margin_arc_adapter::Wallet::testnet("0xa", "kt-test-001"),
        MockChain::new(1),
        1, // Ethereum mainnet
    )
    .unwrap_err();
    assert!(matches!(err, ArcError::MainnetRefused(1)));
}

#[test]
fn send_gates_on_protected_reserve() {
    let mut a = adapter();
    // 12 USDC spendable, spending 3 would leave 9 < 10 reserve.
    let err = a
        .send("0xvendor".into(), dec("3.00"), &solvent("12.00", "5.00"))
        .unwrap_err();
    match err {
        ArcError::SolvencyGate {
            projected_reserve,
            projected_pnl_lower_bound,
        } => {
            assert_eq!(projected_reserve, dec("9.00"));
            assert_eq!(projected_pnl_lower_bound, dec("5.00"));
        }
        other => panic!("expected SolvencyGate, got {:?}", other),
    }
}

#[test]
fn send_gates_on_pnl_lower_bound() {
    let mut a = adapter();
    // Reserve fine (30−10=20 ≥ 10) but lower-bound P&L is zero → refuse.
    let err = a
        .send("0xvendor".into(), dec("20.00"), &solvent("30.00", "0.00"))
        .unwrap_err();
    assert!(matches!(err, ArcError::SolvencyGate { .. }));
    // And negative P&L lower bound → refuse.
    let err = a
        .send("0xvendor".into(), dec("20.00"), &solvent("30.00", "-1.00"))
        .unwrap_err();
    assert!(matches!(err, ArcError::SolvencyGate { .. }));
}

#[test]
fn send_refuses_over_spendable() {
    let mut a = adapter();
    let err = a
        .send("0xvendor".into(), dec("99.00"), &solvent("30.00", "5.00"))
        .unwrap_err();
    assert!(matches!(
        err,
        ArcError::InsufficientSpendable { requested, spendable }
            if requested == dec("99.00") && spendable == dec("30.00")
    ));
}

#[test]
fn send_happy_path_builds_digest_bound_tx() {
    let mut a = adapter();
    let tx = a
        .send("0xvendor".into(), dec("8.00"), &solvent("50.00", "5.00"))
        .unwrap();
    assert_eq!(tx.chain_id, ARC_TESTNET_CHAIN_ID);
    assert_eq!(tx.amount_usdc, "8.000000000000000000");
    assert!(tx.action_digest.starts_with("0x"));
    // Digest binds to the exact intent: changing the amount changes it.
    let mut tampered = tx.clone();
    tampered.amount_usdc = "9.000000000000000000".into();
    assert_ne!(tx.compute_digest(), tampered.compute_digest());
}

#[test]
fn pending_receipts_never_book() {
    let a = adapter();
    // A receipt still Pending must not convert to a ledger event.
    let pending = VerifiedPending::make();
    let err = a
        .to_ledger_event(&pending.0, uuid::Uuid::new_v4())
        .unwrap_err();
    assert!(matches!(err, ArcError::UnverifiedReceipt(_)));
}

/// Helper: build a Pending receipt directly (bypassing send) to assert the
/// conversion gate alone.
struct VerifiedPending(margin_arc_adapter::VerifiedReceipt);

impl VerifiedPending {
    fn make() -> Self {
        VerifiedPending(margin_arc_adapter::VerifiedReceipt {
            tx_hash: TxHash::from_hex(
                "0x1111111111111111111111111111111111111111111111111111111111111111",
            )
            .unwrap(),
            chain_id: ARC_TESTNET_CHAIN_ID,
            from: "0xArcTestWallet000000000000000000".into(),
            to: "0xvendor".into(),
            amount_usdc: "8.000000000000000000".into(),
            status: SettlementStatus::Pending,
        })
    }
}

#[test]
fn accepted_receipts_book_with_arc_hash_and_idempotency() {
    let mut a = adapter();
    let tx = a
        .send("0xvendor".into(), dec("8.00"), &solvent("50.00", "5.00"))
        .unwrap();
    // Simulate chain confirmation: flip the stored receipt to Accepted.
    if let Some(mock) = chain_of(&a) {
        mock.confirm_all();
    }
    let receipt = a.verify_settlement(&tx).unwrap();
    assert_eq!(receipt.status, SettlementStatus::Accepted);

    let tenant = uuid::Uuid::new_v4();
    let event = a.to_ledger_event(&receipt, tenant).unwrap();
    assert_eq!(event.source_system, "arc");
    assert!(event.source_reference.starts_with("0x"));
    assert_eq!(event.event_type.as_str(), "payment.settled");

    // Ledger accepts it, and replaying the same hash double-books nothing.
    let mut ledger = Ledger::new(tenant);
    ledger.append(event.clone()).unwrap();
    let err = ledger.append(event).unwrap_err();
    assert!(matches!(err, LedgerError::DuplicateIdempotencyKey));
}

#[test]
fn reverted_txs_surface_rejected_not_settled() {
    let mut a = adapter();
    let tx = a
        .send("0xvendor".into(), dec("8.00"), &solvent("50.00", "5.00"))
        .unwrap();
    if let Some(mock) = chain_of(&a) {
        mock.revert(&tx.action_digest, "reverted: insufficient gas");
    }
    let receipt = a.verify_settlement(&tx).unwrap();
    assert!(matches!(receipt.status, SettlementStatus::Rejected(_)));
    // And it must not convert to a ledger event.
    assert!(a.to_ledger_event(&receipt, uuid::Uuid::new_v4()).is_err());
}

#[test]
fn broadcast_failure_injection_is_an_error_not_a_success() {
    let mut a = adapter();
    if let Some(mock) = chain_of(&a) {
        mock.fail_broadcasts
            .store(true, std::sync::atomic::Ordering::SeqCst);
    }
    let err = a
        .send("0xvendor".into(), dec("8.00"), &solvent("50.00", "5.00"))
        .unwrap_err();
    assert!(matches!(err, ArcError::BroadcastFailed(_)));
}

#[test]
fn reserve_constant_is_ten_usdc_decimal() {
    assert_eq!(
        protected_reserve_usdc().to_canonical_string(),
        "10.000000000000000000"
    );
}

// The adapter owns its chain; expose it via the public accessor.
fn chain_of(a: &ArcAdapter<MockChain>) -> Option<&MockChain> {
    Some(a.chain())
}
