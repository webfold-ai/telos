//! LIVE Arc testnet end-to-end smoke test — moves REAL (testnet) USDC.
//! Not run by default; invoke explicitly:
//!   cargo test -p margin-arc-adapter --test live_circle -- --ignored --nocapture
//!
//! Proves the whole settlement path against Circle production APIs:
//!   solvency gate → build intent → broadcast (Circle MPC signs)
//!   → independent verification (re-read tx list, match hash/parties/amount)
//!   → Accepted receipt eligible for ledger booking.
//!
//! Wallets (Arc testnet, Circle Agent Wallets — keys never touch this repo):
//!   - operating (funded): 0xe6928a87bd3ac95ff4ed9a78128176f662f5bcad
//!   - treasury:            0x677ff0dd1e3187e6f4359e604145b5a8c2f9e2cd

use margin_arc_adapter::{ArcAdapter, SolvencySnapshot, TestnetChainClient, Wallet, ARC_TESTNET_CHAIN_ID};
use margin_ledger::Dec;

const OPERATING: &str = "0xe6928a87bd3ac95ff4ed9a78128176f662f5bcad";
const TREASURY: &str = "0x677ff0dd1e3187e6f4359e604145b5a8c2f9e2cd";

#[test]
#[ignore = "moves real testnet USDC via Circle"]
fn live_send_verify_settle() {
    let client = TestnetChainClient::new(ARC_TESTNET_CHAIN_ID);

    // Pre-flight: real on-chain balance through the same read path the
    // supervisor will use.
    let bal = client.preflight_balance(OPERATING).expect("balance read");
    println!("operating wallet native USDC balance: {bal}");
    assert!(
        bal.parse::<f64>().unwrap_or(0.0) >= 0.02,
        "operating wallet needs >= 0.02 USDC for the smoke test, has {bal}"
    );

    let wallet = Wallet::testnet(OPERATING, "circle-mpc-agent-wallet");
    let mut adapter = ArcAdapter::new(wallet, client, ARC_TESTNET_CHAIN_ID).expect("adapter init");

    // Solvency snapshot: spendable covers the send, reserve enforced and
    // surviving, P&L lower-bound positive. In production the ledger/planner
    // produces this; here we assert the gate passes with healthy inputs.
    let solvency = SolvencySnapshot {
        spendable_usdc: Dec::from_strict("50.00").unwrap(),
        pnl_lower_bound_usdc: Dec::from_strict("1.00").unwrap(),
        reserve_enforced: true,
    };

    let tx = adapter
        .send(
            TREASURY.to_string(),
            Dec::from_strict("0.01").unwrap(),
            &solvency,
        )
        .expect("send (solvency gate + broadcast)");
    println!(
        "broadcast OK: digest {} nonce {} amount {}",
        tx.action_digest, tx.nonce, tx.amount_usdc
    );

    // Independent verification: re-read from Circle, match hash/parties/amount.
    let receipt = adapter.verify_settlement(&tx).expect("verify settlement");
    println!(
        "verified on-chain: tx {} from {} to {} amount {} status {:?}",
        receipt.tx_hash.0, receipt.from, receipt.to, receipt.amount_usdc, receipt.status
    );
    assert_eq!(receipt.from, OPERATING);
    assert_eq!(receipt.to, TREASURY);
    assert_eq!(receipt.amount_usdc, "0.01");
    assert_eq!(
        receipt.status,
        margin_arc_adapter::SettlementStatus::Accepted,
        "on-chain state must be COMPLETE before booking"
    );

    // The receipt must be bookable: Accepted → ledger event conversion works.
    let ev = adapter
        .to_ledger_event(&receipt, uuid::Uuid::new_v4())
        .expect("Accepted receipt converts to ledger event");
    println!(
        "ledger event ready: {} type {:?}",
        ev.event_id, ev.event_type
    );
}
