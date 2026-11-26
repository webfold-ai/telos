//! Journal persistence: hash-chained JSONL replay, tamper detection,
//! restart semantics. Complements tests/invariants.rs (which stays
//! journal-free / in-memory).

use margin_ledger::{Currency, Dec, Event, Ledger, LedgerError, Realization};

const TENANT: &str = "11111111-1111-1111-1111-111111111111";
const EV1: &str = "22222222-2222-4222-8222-222222222221";

fn d(s: &str) -> Dec {
    Dec::from_strict(s).unwrap()
}

fn ev(event_type: &str, amount: &str) -> Event {
    Event {
        event_id: uuid::Uuid::new_v4(),
        tenant_id: TENANT.parse().unwrap(),
        event_type: event_type.parse().unwrap(),
        amount: d(amount),
        currency: Currency::USDC,
        accounting_class: margin_ledger::AccountingClass::Asset,
        realization: Realization::Realized,
        source_system: "arc".into(),
        source_reference: format!("0x5a1f{}", "0".repeat(60)),
        evidence_ids: vec![EV1.parse().unwrap()],
        idempotency_key: format!("idem-{}", uuid::Uuid::new_v4()),
    }
}

// A journaled ledger reopened from disk replays to identical state:
// balances, event count, trial balance, and the idempotency index.
#[test]
fn journal_roundtrip_preserves_state() {
    let dir = std::env::temp_dir().join(format!("margin-journal-{}", uuid::Uuid::new_v4()));
    let path = dir.join("ledger.jsonl");

    let mut l = Ledger::open_journaled(TENANT.parse().unwrap(), &path).unwrap();
    l.append(ev("capital.injected", "50.00")).unwrap();
    l.append(ev("payment.settled", "17.25")).unwrap();
    l.append(ev("fee.paid", "2.50")).unwrap();
    let snap_before = l.snapshot();

    // Reopen from disk — full replay + chain verification.
    let l2 = Ledger::open_journaled(TENANT.parse().unwrap(), &path).unwrap();
    let snap_after = l2.snapshot();
    assert_eq!(snap_before.events, snap_after.events, "event count");
    assert_eq!(snap_before.cash_bootstrap, snap_after.cash_bootstrap);
    assert_eq!(snap_before.total_debits, snap_after.total_debits);
    assert_eq!(snap_after.total_debits, snap_after.total_credits);
    assert_eq!(l2.journal_head(), l.journal_head(), "chain head continues");
    let _ = std::fs::remove_dir_all(&dir);
}

// Restart safety: after replay, re-sending the SAME idempotency key is
// rejected — bootstrap capital can never double-book across restarts.
#[test]
fn journal_replay_blocks_duplicate_idempotency() {
    let dir = std::env::temp_dir().join(format!("margin-journal-{}", uuid::Uuid::new_v4()));
    let path = dir.join("ledger.jsonl");

    let mut l = Ledger::open_journaled(TENANT.parse().unwrap(), &path).unwrap();
    let bootstrap_key = format!("capital-bootstrap-{}", TENANT);
    let mut e = ev("capital.injected", "100.00");
    e.idempotency_key = bootstrap_key.clone();
    l.append(e).unwrap();

    let mut l2 = Ledger::open_journaled(TENANT.parse().unwrap(), &path).unwrap();
    let mut replay = ev("capital.injected", "100.00");
    replay.idempotency_key = bootstrap_key;
    assert!(matches!(
        l2.append(replay),
        Err(LedgerError::DuplicateIdempotencyKey)
    ));
    assert_eq!(
        l2.snapshot().cash_bootstrap,
        d("100.00"),
        "no double-booking"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

// Any byte-level tamper with a journaled event breaks the chain and the
// ledger refuses to open. Flip one character inside an amount.
#[test]
fn journal_tamper_detection() {
    let dir = std::env::temp_dir().join(format!("margin-journal-{}", uuid::Uuid::new_v4()));
    let path = dir.join("ledger.jsonl");

    let mut l = Ledger::open_journaled(TENANT.parse().unwrap(), &path).unwrap();
    l.append(ev("capital.injected", "50.00")).unwrap();
    l.append(ev("payment.settled", "17.25")).unwrap();

    let raw = std::fs::read_to_string(&path).unwrap();
    let tampered = raw.replace("17.25", "99.99");
    assert_ne!(raw, tampered, "tamper must change bytes");
    std::fs::write(&path, tampered).unwrap();

    let result = Ledger::open_journaled(TENANT.parse().unwrap(), &path);
    assert!(
        matches!(result, Err(LedgerError::ChainMismatch { line: 2 })),
        "tampered line 2 must fail the chain, got {result:?}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

// A never-before-seen journal path is a valid genesis: opens empty, first
// append commits, and the file exists on disk immediately (disk-first).
#[test]
fn journal_fresh_path_is_genesis() {
    let dir = std::env::temp_dir().join(format!("margin-journal-{}", uuid::Uuid::new_v4()));
    let path = dir.join("nested/ledger.jsonl"); // parent dirs auto-created

    let mut l = Ledger::open_journaled(TENANT.parse().unwrap(), &path).unwrap();
    assert_eq!(l.snapshot().events, 0, "genesis is empty");
    l.append(ev("capital.injected", "10.00")).unwrap();
    assert!(path.exists(), "journal committed to disk synchronously");
    assert_eq!(std::fs::read_to_string(&path).unwrap().lines().count(), 1);

    let l2 = Ledger::open_journaled(TENANT.parse().unwrap(), &path).unwrap();
    assert_eq!(l2.snapshot().cash_bootstrap, d("10.00"));
    let _ = std::fs::remove_dir_all(&dir);
}

// Per-currency trial balance (invariant 5, strengthened): mixing currencies
// keeps each currency's debits == credits independently.
#[test]
fn journal_per_currency_trial_balance() {
    let mut l = Ledger::new(TENANT.parse().unwrap());
    let mut usdc = ev("capital.injected", "50.00");
    usdc.currency = Currency::USDC;
    l.append(usdc).unwrap();
    let mut eurc = ev("capital.injected", "30.00");
    eurc.currency = Currency::EURC;
    l.append(eurc).unwrap();
    let by_cur = l.trial_balance_by_currency();
    assert_eq!(by_cur.get(&Currency::USDC), Some(&(d("50.00"), d("50.00"))));
    assert_eq!(by_cur.get(&Currency::EURC), Some(&(d("30.00"), d("30.00"))));
}
