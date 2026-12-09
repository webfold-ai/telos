//! Planner tests — written FIRST (they fail until src/ lands).
//!
//! The planner's contract: given a SpendIntent, agent context, and the JDM
//! spend bands, produce an ActionProposal that the full policy stack (Cedar →
//! ZEN → P&L gate) would authorize — or refuse with a precise PlanError.
//! The planner NEVER authorizes; it only proposes. Refusals are planning-time
//! honesty so the policy engine never sees a proposal we already knew was dead.

use margin_ledger::Dec;
use telos_policy::{AgentContext, Capability, PolicyEngine};
use margin_planner::{PlanError, Planner, SpendIntent};

const TENANT: &str = "11111111-1111-1111-1111-111111111111";
const EV1: &str = "22222222-2222-4222-8222-222222222221";

fn d(s: &str) -> Dec {
    Dec::from_strict(s).unwrap()
}

/// Bootstrap 50, earned 0 → available = 40 (reserve 10 carved out).
fn agent() -> AgentContext {
    AgentContext {
        tenant_id: TENANT.into(),
        earned_budget_available: d("0.00"),
        bootstrap_budget_remaining: d("50.00"),
    }
}

fn intent() -> SpendIntent {
    SpendIntent {
        purpose: "research".into(), // band: 0.50 per action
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

// The headline test: a planned proposal actually passes the real policy stack.
#[test]
fn planned_proposal_is_authorizable_end_to_end() {
    let engine = PolicyEngine::margin().expect("policy sources parse");
    let planner = Planner::new(agent(), &engine);
    let proposal = planner.plan(intent()).expect("plannable");
    let decision = engine.authorize_blocking(&agent(), &proposal);
    assert!(decision.allowed, "planner produced a proposal the stack denies: {}", decision.reason);
    // Solvency arithmetic is honest, not aspirational. worst_case_cash_after
    // is the treasury AFTER the action: (bootstrap + earned) − worst-case cost.
    assert_eq!(proposal.estimated_cost_worst_case, d("0.44"));
    assert_eq!(proposal.lower_bound_profit, d("0.56"));
    assert_eq!(proposal.worst_case_cash_after, d("49.56"));
    assert_eq!(proposal.protected_reserve, d("10.00"));
}

// Solvency first: a plan that would breach the 10 USDC reserve never gets made.
#[test]
fn refuses_reserve_breach() {
    let engine = PolicyEngine::margin().unwrap();
    let planner = Planner::new(agent(), &engine);
    let mut i = intent();
    i.purpose = "settlement".into(); // cap 50.00 — so the reserve gate is what fires
    i.estimated_cost_nominal = d("40.00"); // worst 44.00 → treasury 6.00 < reserve 10
    match planner.plan(i) {
        Err(PlanError::ReserveBreach { would_leave }) => assert_eq!(would_leave, d("6.00")),
        other => panic!("expected ReserveBreach, got {other:?}"),
    }
}

// No negative- or zero-floor P&L proposals — the gate would deny anyway.
#[test]
fn refuses_nonpositive_lower_bound_profit() {
    let engine = PolicyEngine::margin().unwrap();
    let planner = Planner::new(agent(), &engine);
    let mut i = intent();
    i.expected_revenue_low = d("0.44"); // exactly break-even at worst case
    assert!(matches!(
        planner.plan(i),
        Err(PlanError::NoPositiveLowerBound { .. })
    ));
}

// Cedar allowlists attribution methods; don't emit what it will reject.
#[test]
fn refuses_unknown_attribution_method() {
    let engine = PolicyEngine::margin().unwrap();
    let planner = Planner::new(agent(), &engine);
    let mut i = intent();
    i.attribution_method = "vibes".into();
    assert!(matches!(
        planner.plan(i),
        Err(PlanError::AttributionMethodRejected { .. })
    ));
}

// JDM per-action cap is a planning constraint, not just an authorization one.
#[test]
fn refuses_spend_above_per_action_cap() {
    let engine = PolicyEngine::margin().unwrap();
    let planner = Planner::new(agent(), &engine);
    let mut i = intent();
    i.estimated_cost_nominal = d("0.60"); // worst 0.66 > 0.50 research cap
    assert!(matches!(
        planner.plan(i),
        Err(PlanError::SpendBandExceeded { .. })
    ));
}

// Cedar requires stop conditions + rollback for paid capabilities.
#[test]
fn refuses_missing_stop_conditions_or_rollback() {
    let engine = PolicyEngine::margin().unwrap();
    let planner = Planner::new(agent(), &engine);
    let mut i = intent();
    i.stop_conditions = vec![];
    assert!(matches!(planner.plan(i.clone()), Err(PlanError::NoStopConditions)));
    let mut i = intent();
    i.rollback = None;
    assert!(matches!(planner.plan(i), Err(PlanError::NoRollbackPlan)));
}

// A blank string is not a plan: whitespace rollback and blank-only stop conditions are refused.
#[test]
fn blank_rollback_or_stop_conditions_are_missing() {
    let engine = PolicyEngine::margin().unwrap();
    let planner = Planner::new(agent(), &engine);
    for blank in ["", "   ", "\t\n"] {
        let mut i = intent();
        i.rollback = Some(blank.into());
        assert!(matches!(planner.plan(i), Err(PlanError::NoRollbackPlan)), "{blank:?}");
    }
    let mut i = intent();
    i.stop_conditions = vec!["".into(), "  ".into()];
    assert!(matches!(planner.plan(i), Err(PlanError::NoStopConditions)));
    // a real plan still passes
    assert!(planner.plan(intent()).is_ok());
}

// Money rule: decimal arithmetic only, worst case = nominal × factor, 2dp HALF_UP.
#[test]
fn worst_case_cost_is_exact_decimal_arithmetic() {
    let engine = PolicyEngine::margin().unwrap();
    let planner = Planner::new(agent(), &engine);
    let mut i = intent();
    // settlement band (per-action cap 50.00) so the rounding proof below is
    // not confounded by the research band's 0.50 per-action cap.
    i.purpose = "settlement".into();
    i.estimated_cost_nominal = d("1.234");
    i.cost_overrun_factor = d("1.25");
    i.expected_revenue_low = d("5.00");
    let p = planner.plan(i).expect("plannable");
    // 1.5425 → 1.54 (2dp), canonical 18dp wire form — rounding provably happened.
    assert_eq!(
        p.estimated_cost_worst_case.to_canonical_string(),
        "1.540000000000000000"
    );
}
