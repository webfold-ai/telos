//! The seven ledger invariants, written FIRST (they fail until src/ lands).
//! Mirrors services/ledger/README.md and telos-receipt/schemas/economic-event.schema.json.

use margin_ledger::{Dec, Event, EventType, Ledger, LedgerError, Realization};

const TENANT: &str = "11111111-1111-1111-1111-111111111111";
const EV1: &str = "22222222-2222-4222-8222-222222222221";

fn d(s: &str) -> Dec {
    Dec::from_strict(s).unwrap()
}

fn ev(event_type: &str, amount: &str) -> Event {
    Event {
        event_id: uuid::Uuid::new_v4(),
        tenant_id: TENANT.parse().unwrap(),
        event_type: event_type.parse::<EventType>().unwrap(),
        amount: d(amount),
        currency: margin_ledger::Currency::USDC,
        accounting_class: margin_ledger::AccountingClass::Asset,
        realization: Realization::Realized,
        source_system: "arc".into(),
        source_reference: format!("0x5a1f{}", "0".repeat(60)),
        evidence_ids: vec![EV1.parse().unwrap()],
        idempotency_key: format!("idem-{}", uuid::Uuid::new_v4()),
    }
}

// Invariant 1 — decimal strings only, never floats.
#[test]
fn invariant_1_decimal_strings_only() {
    assert!(Dec::from_strict("50.00").is_ok(), "two-dp string accepted");
    assert!(
        Dec::from_strict("-3.123456789012345678").is_ok(),
        "18dp accepted"
    );
    for bad in [
        "50", "50.0", "1e2", "1.5E3", "abc", "", " 5.00", "5.00 ", "0x10", "5,00",
    ] {
        assert!(Dec::from_strict(bad).is_err(), "must reject {bad:?}");
    }
    // Output is always a normalized 18dp decimal string — never a float repr.
    let s = Dec::from_strict("1.10").unwrap().to_canonical_string();
    assert_eq!(s, "1.100000000000000000", "normalized");
    assert!(!s.contains('e') && !s.contains('E'));
}

// Invariant 2 — realization classes are distinct; a forecast event can never
// post into realized P&L or cash/earned accounts.
#[test]
fn invariant_2_forecast_never_counts_as_realized() {
    let mut l = Ledger::new(TENANT.parse().unwrap());
    let mut forecast = ev("invoice.issued", "1000.00");
    forecast.realization = Realization::Forecast;
    l.append(forecast).unwrap();

    let snap = l.snapshot();
    assert_eq!(
        snap.realized_pnl,
        d("0.00"),
        "forecast must not touch realized P&L"
    );
    assert_eq!(snap.cash_bootstrap, d("0.00"));
    assert_eq!(
        snap.cash_earned,
        d("0.00"),
        "earned budget unchanged by forecast"
    );

    // And a forecast event posted AS realized is rejected outright:
    let mut lie = ev("payment.settled", "1000.00");
    lie.realization = Realization::Forecast;
    assert!(matches!(
        l.append(lie),
        Err(LedgerError::ForecastPostedAsSettled)
    ));
}

// Invariant 3 — append-only; corrections are compensating entries, never edits.
#[test]
fn invariant_3_append_only_compensating_corrections() {
    let mut l = Ledger::new(TENANT.parse().unwrap());
    l.append(ev("capital.injected", "50.00")).unwrap();
    let original = ev("payment.sent", "25.00");
    let orig_id = original.event_id;
    l.append(original).unwrap();
    let n0 = l.len();

    let comp_id = l.compensate(orig_id, "wrong recipient, reversing").unwrap();
    assert_eq!(l.len(), n0 + 1, "compensation APPENDS");
    let orig = l
        .get(orig_id)
        .expect("original still present, never edited");
    assert_eq!(orig.amount, d("25.00"), "original untouched");
    let comp = l.get(comp_id).unwrap();
    assert_eq!(comp.amount, d("-25.00"), "compensating entry negates");
    // treasury restored: 50 − 25 + 25
    assert_eq!(l.snapshot().cash_bootstrap, d("50.00"));
    assert_eq!(l.snapshot().total_debits, l.snapshot().total_credits);
}

// Invariant 4 — payment.settled / payment.sent carry an Arc tx hash reference.
#[test]
fn invariant_4_payment_events_carry_arc_reference() {
    let mut l = Ledger::new(TENANT.parse().unwrap());
    let mut e = ev("payment.settled", "10.00");
    e.source_reference = "not-a-hash".into();
    assert!(matches!(l.append(e), Err(LedgerError::MissingArcReference)));

    let mut e2 = ev("payment.settled", "10.00");
    e2.source_system = "manual".into();
    assert!(matches!(
        l.append(e2),
        Err(LedgerError::MissingArcReference)
    ));
}

// Invariant 5 — Σ debits == Σ credits per tenant/currency at every boundary.
#[test]
fn invariant_5_double_entry_balances() {
    let mut l = Ledger::new(TENANT.parse().unwrap());
    l.append(ev("capital.injected", "50.00")).unwrap();
    l.append(ev("payment.settled", "120.00")).unwrap();
    l.append(ev("fee.paid", "7.25")).unwrap();
    let snap = l.snapshot();
    assert_eq!(
        snap.total_debits, snap.total_credits,
        "trial balance must close"
    );
}

// Invariant 6 — bootstrap and earned are separate; earned credits only from
// realized profit (and validated savings), never forecasts.
#[test]
fn invariant_6_earned_budget_only_from_realized_profit() {
    let mut l = Ledger::new(TENANT.parse().unwrap());
    l.append(ev("capital.injected", "50.00")).unwrap();
    assert_eq!(l.snapshot().cash_bootstrap, d("50.00"));
    assert_eq!(l.snapshot().cash_earned, d("0.00"));

    // realized revenue → earned budget credited
    l.append(ev("yield.realized", "12.50")).unwrap();
    assert_eq!(l.snapshot().cash_earned, d("12.50"));

    // validated baseline removal → earned budget credited
    l.append(ev("cost.baseline_removed", "3.00")).unwrap();
    assert_eq!(l.snapshot().cash_earned, d("15.50"));

    // a forecast revenue must NOT credit earned:
    let mut f = ev("invoice.issued", "500.00");
    f.realization = Realization::Forecast;
    l.append(f).unwrap();
    assert_eq!(l.snapshot().cash_earned, d("15.50"));
}

// Invariant 7 — every event references evidence; no evidence = invalid.
#[test]
fn invariant_7_evidence_required() {
    let mut l = Ledger::new(TENANT.parse().unwrap());
    let mut e = ev("fee.paid", "2.00");
    e.evidence_ids = vec![];
    assert!(matches!(l.append(e), Err(LedgerError::NoEvidence)));
}

// Bonus invariant — idempotency: replaying the same key never double-posts.
#[test]
fn idempotent_append() {
    let mut l = Ledger::new(TENANT.parse().unwrap());
    let mut e = ev("payment.settled", "10.00");
    e.idempotency_key = "same-key-123".into();
    l.append(e.clone()).unwrap();
    assert!(matches!(
        l.append(e),
        Err(LedgerError::DuplicateIdempotencyKey)
    ));
    assert_eq!(l.len(), 1);
}

// Bootstrap + reserve rule: after any action, reserve ≥ 10 USDC must survive.
#[test]
fn protected_reserve_survives_spends() {
    let mut l = Ledger::new(TENANT.parse().unwrap());
    l.append(ev("capital.injected", "50.00")).unwrap();
    // spending 41 leaves 9 < 10 → the ledger must refuse to post the spend
    let r = l.append(ev("payment.sent", "41.00"));
    assert!(matches!(r, Err(LedgerError::ProtectedReserveBreach { .. })));
    // spending 40 leaves 10 = reserve floor → allowed
    l.append(ev("payment.sent", "40.00")).unwrap();
    assert_eq!(l.snapshot().cash_bootstrap, d("10.00"));
    assert!(l.snapshot().solvent);
}
