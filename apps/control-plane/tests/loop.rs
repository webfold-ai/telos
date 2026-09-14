//! Control-plane integration tests — written FIRST; they fail until the
//! control-plane lands. They pin the loop's contract:
//!
//! * nothing executes unless planner AND policy authorize;
//! * tool success ≠ verification — unverified executions are compensated;
//! * every executed/failed action gets a schema-shaped decision receipt
//!   with a keccak256 canonical hash;
//! * action ids are idempotent — reruns replay the original receipt;
//! * money is decimal strings end to end;
//! * refusals leave no receipt and move no money.

use margin_control_plane::{canonical_hash_of, ControlPlane, ExecutionReport, Executor, Outcome};
use margin_ledger::{AccountingClass, Currency, Dec, Event, EventType, Ledger, Realization};
use margin_policy::{AgentContext, Capability, PolicyEngine};
use margin_planner::SpendIntent;
use uuid::Uuid;

const TENANT: &str = "11111111-1111-1111-1111-111111111111";
const EV1: &str = "22222222-2222-4222-8222-222222222221";

fn d(s: &str) -> Dec {
    Dec::from_strict(s).unwrap()
}

fn agent() -> AgentContext {
    AgentContext {
        tenant_id: TENANT.into(),
        earned_budget_available: d("0.00"),
        bootstrap_budget_remaining: d("50.00"),
    }
}

fn intent() -> SpendIntent {
    SpendIntent {
        purpose: "research".into(),
        capability: Capability::circle_x402_pay(),
        estimated_cost_nominal: d("0.40"),
        cost_overrun_factor: d("1.10"),
        expected_revenue_low: d("1.00"),
        attribution_method: "holdout".into(),
        counterparty_screened: true,
        stop_conditions: vec!["stop if cost > 0.50".into()],
        rollback: Some("refund path via vendor credit".into()),
        evidence_ids: vec![EV1.parse().unwrap()],
    }
}

fn repo_root() -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// A passthrough executor that always succeeds and always verifies.
struct HappyExecutor {
    calls: usize,
}

impl Executor for HappyExecutor {
    fn execute(&mut self, proposal: &margin_policy::ActionProposal) -> ExecutionReport {
        self.calls += 1;
        ExecutionReport {
            capability: proposal.capability.name.clone(),
            cost_usdc: proposal.estimated_cost_worst_case,
            idempotency_key: format!("idem-{}", self.calls),
            external_reference: Some("0xdeadbeef".into()),
            status: "succeeded".into(),
        }
    }
    fn confirm(&self, _reference: &str) -> bool {
        true
    }
}

/// An executor that reports success + a reference, but the reference never
/// confirms — tool success ≠ verification.
struct LyingExecutor;

impl Executor for LyingExecutor {
    fn execute(&mut self, proposal: &margin_policy::ActionProposal) -> ExecutionReport {
        ExecutionReport {
            capability: proposal.capability.name.clone(),
            cost_usdc: proposal.estimated_cost_worst_case,
            idempotency_key: "idem-lying-1".into(),
            external_reference: Some("0xnotonchain".into()),
            status: "succeeded".into(),
        }
    }
    fn confirm(&self, _reference: &str) -> bool {
        false
    }
}

fn seeded_ledger() -> Ledger {
    let mut l = Ledger::new(TENANT.parse().unwrap());
    l.append(Event {
        event_id: Uuid::new_v4(),
        tenant_id: TENANT.parse().unwrap(),
        event_type: EventType::CapitalInjected,
        amount: d("50.00"),
        currency: Currency::USDC,
        accounting_class: AccountingClass::Capital,
        realization: Realization::Realized,
        source_system: "manual".into(),
        source_reference: "seed".into(),
        evidence_ids: vec![EV1.parse().unwrap()],
        idempotency_key: "seed-1".into(),
    })
    .unwrap();
    l
}

fn happy_plane() -> (ControlPlane<HappyExecutor>, Ledger) {
    let engine = PolicyEngine::from_repo(&repo_root()).expect("policy sources parse");
    (
        ControlPlane::new(agent(), engine, HappyExecutor { calls: 0 }),
        seeded_ledger(),
    )
}

// The headline test: happy path end-to-end.
#[test]
fn authorized_executed_verified_posted_receipted() {
    let (mut plane, mut ledger) = happy_plane();

    let out = plane.run_intent(intent(), "cycle-0001", &mut ledger).unwrap();
    match &out {
        Outcome::Executed {
            receipt,
            ledger_event_id,
        } => {
            assert_eq!(receipt.cycle_id, "cycle-0001");
            assert_eq!(receipt.next_action, "scale");
            assert_eq!(receipt.tools_invoked[0].status, "executed");
            assert_eq!(receipt.tools_invoked[0].cost_usdc, "0.44");
            // canonical hash validates
            assert_eq!(receipt.canonical_hash, canonical_hash_of(receipt));
            assert!(receipt.canonical_hash.starts_with("0x"));
            assert_eq!(receipt.canonical_hash.len(), 66);
            // accounting: the spend event is in the ledger at the id the receipt names
            assert_eq!(receipt.accounting_entries.len(), 1);
            let ev = ledger.get(*ledger_event_id).unwrap();
            assert_eq!(ev.event_type, EventType::PaymentSent);
            assert_eq!(ev.amount, d("0.44"));
            assert_eq!(ev.realization, Realization::Realized);
            assert_eq!(ledger.snapshot().cash_bootstrap, d("49.56"));
            assert_eq!(
                ledger.snapshot().total_debits,
                ledger.snapshot().total_credits
            );
            // VERIFY phase really ran: arc_tx + ledger_entry both recorded
            assert_eq!(receipt.external_verification.len(), 2);
            assert!(receipt
                .external_verification
                .iter()
                .any(|v| v.kind == "arc_tx"));
            assert!(receipt
                .external_verification
                .iter()
                .any(|v| v.kind == "ledger_entry"));
        }
        other => panic!("expected Executed, got {other:?}"),
    }
}

// Unverified execution is compensated: money moved, state never confirmed →
// the spend is posted then negated, receipt says rollback.
#[test]
fn unverified_execution_is_compensated() {
    let engine = PolicyEngine::from_repo(&repo_root()).unwrap();
    let mut plane = ControlPlane::new(agent(), engine, LyingExecutor);
    let mut ledger = seeded_ledger();

    let out = plane.run_intent(intent(), "cycle-0002", &mut ledger).unwrap();
    match out {
        Outcome::Failed { receipt, reason } => {
            assert!(reason.contains("not confirmed"), "{reason}");
            assert_eq!(receipt.next_action, "rollback");
            assert_eq!(receipt.tools_invoked[0].status, "failed");
            // ledger shows spend + compensation = net zero on treasury
            assert_eq!(ledger.snapshot().cash_bootstrap, d("50.00"));
            assert_eq!(
                ledger.snapshot().total_debits,
                ledger.snapshot().total_credits
            );
        }
        other => panic!("expected Failed, got {other:?}"),
    }
}

// Same action id never executes twice.
#[test]
fn action_id_is_idempotent() {
    let (mut plane, mut ledger) = happy_plane();

    let action = Uuid::new_v4();
    let out1 = plane
        .run_intent_for(action, intent(), "cycle-0003", &mut ledger)
        .unwrap();
    let out2 = plane
        .run_intent_for(action, intent(), "cycle-0003", &mut ledger)
        .unwrap();
    assert!(matches!(out1, Outcome::Executed { .. }));
    assert!(matches!(out2, Outcome::Executed { .. }));
    // executor called exactly once for two runs of the same action
    assert_eq!(plane.executor().calls, 1);
    // only one receipt exists
    assert_eq!(plane.receipts().len(), 1);
    // ledger has exactly one spend (plus the seed capital)
    assert_eq!(ledger.snapshot().cash_bootstrap, d("49.56"));
}

// Refusals (planner or policy) never touch the executor or ledger.
#[test]
fn refusals_move_no_money() {
    let (mut plane, mut ledger) = happy_plane();

    // planner refusal: reserve breach (settlement cap 50, worst 44 → 6 < 10)
    let mut i = intent();
    i.purpose = "settlement".into();
    i.estimated_cost_nominal = d("40.00");
    let out = plane.run_intent(i, "cycle-0004", &mut ledger).unwrap();
    match &out {
        Outcome::Refused { reason } => assert!(reason.contains("reserve"), "{reason}"),
        other => panic!("expected Refused, got {other:?}"),
    }
    assert_eq!(plane.executor().calls, 0, "refusal must not execute");
    assert_eq!(ledger.snapshot().cash_bootstrap, d("50.00"));
    assert!(plane.receipts().is_empty(), "refusal leaves no receipt");
}

#[test]
fn receipts_are_schema_shaped() {
    let (mut plane, mut ledger) = happy_plane();
    let out = plane.run_intent(intent(), "cycle-0006", &mut ledger).unwrap();
    let r = match out {
        Outcome::Executed { receipt, .. } => receipt,
        other => panic!("expected Executed, got {other:?}"),
    };
    assert!(!r.emitted_at.is_empty());
    assert!(!r.state_observed.is_null());
    assert!(!r.rule_versions.is_empty());
    assert!(matches!(r.cedar_decision.decision.as_str(), "ALLOW" | "DENY"));
    assert_eq!(r.cedar_decision.request_digest.len(), 64);
    assert!(!r.wallet_contract_checks.is_empty());
    assert!(!r.forecast.lower_bound.is_empty());
    assert_eq!(r.accounting_entries.len(), 1);
    // money fields are decimal strings
    assert!(r.tools_invoked[0].cost_usdc.contains('.'));
    assert!(r.forecast.mean.contains('.'));
    assert!(r.state_observed["available_budget"]
        .as_str()
        .unwrap()
        .contains('.'));
}

#[test]
fn canonical_hash_survives_roundtrip() {
    let (mut plane, mut ledger) = happy_plane();
    let out = plane.run_intent(intent(), "cycle-0007", &mut ledger).unwrap();
    let r = match out {
        Outcome::Executed { receipt, .. } => receipt,
        other => panic!("expected Executed, got {other:?}"),
    };
    // rehash the same receipt: same value
    assert_eq!(canonical_hash_of(&r), r.canonical_hash);
    // parse → serialize roundtrip preserves the hash
    let j = serde_json::to_value(&r).unwrap();
    let r2: margin_control_plane::DecisionReceipt = serde_json::from_value(j).unwrap();
    assert_eq!(r2.canonical_hash, r.canonical_hash);
}
