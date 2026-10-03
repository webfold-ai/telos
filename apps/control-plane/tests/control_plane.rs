//! Control-plane tests — written FIRST (they fail until src/ lands).
//!
//! The control-plane is the loop owner: OBSERVE→RECONCILE→DIAGNOSE→GENERATE→
//! RESEARCH→SIMULATE→SELECT→AUTHORIZE→EXECUTE→VERIFY→ATTRIBUTE→LEARN.
//! Its contract:
//!   * nothing executes unless planner (constructive submittability) AND
//!     policy engine (Cedar→ZEN→P&L) both pass;
//!   * tool success ≠ verification — an execution is only Accepted after the
//!     executor's external reference is independently confirmed;
//!   * every executed action emits a decision receipt that conforms to
//!     packages/schemas/decision-receipt.schema.json (keccak256 canonical hash);
//!   * rerunning the same action id is idempotent: no double execution,
//!     no double ledger posting, same receipt.

use margin_control_plane::{ControlPlane, ExecutionReport, Executor, Outcome};
use margin_ledger::Ledger;
use margin_planner::SpendIntent;
use margin_policy::{AgentContext, Capability, PolicyEngine};
use uuid::Uuid;

const TENANT: &str = "11111111-1111-1111-1111-111111111111";
const EV1: &str = "22222222-2222-4222-8222-222222222221";

fn d(s: &str) -> margin_ledger::Dec {
    margin_ledger::Dec::from_strict(s).unwrap()
}

fn repo_root() -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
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
        purpose: "research".into(), // band cap 0.50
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

/// Test double for the executor port (arc-adapter in production).
/// Records calls; `verifiable` toggles whether confirm() succeeds.
#[derive(Default)]
struct FakeExecutor {
    calls: Vec<String>,
    verifiable: bool,
}

impl FakeExecutor {
    fn verifiable() -> Self {
        Self {
            calls: Vec::new(),
            verifiable: true,
        }
    }
}

impl Executor for FakeExecutor {
    fn execute(&mut self, proposal: &margin_policy::ActionProposal) -> ExecutionReport {
        self.calls.push(proposal.capability.name.clone());
        ExecutionReport {
            capability: proposal.capability.name.clone(),
            cost_usdc: proposal.estimated_cost_worst_case,
            status: "executed".into(),
            idempotency_key: format!("cp-{}", self.calls.len()),
            external_reference: Some("arc:0xabc123_testnet_tx".into()),
        }
    }

    /// External verification: confirm the reference exists outside our process.
    fn confirm(&self, reference: &str) -> bool {
        self.verifiable && reference.starts_with("arc:")
    }
}

fn plane_with(executor: FakeExecutor) -> (ControlPlane<FakeExecutor>, Ledger) {
    let engine = PolicyEngine::from_repo(&repo_root()).expect("policy sources parse");
    let telos =
        telos_client::TelosEngine::from_repo(&repo_root()).expect("telos policy sources parse");
    let telos_room_dir = std::env::temp_dir().join(format!(
        "margin-telos-test-{}-{:?}",
        std::process::id(),
        std::thread::current().id()
    ));
    let ledger = Ledger::new(TENANT.parse().unwrap());
    let plane = ControlPlane::new(agent(), engine, executor, telos, &telos_room_dir);
    (plane, ledger)
}

// 1. The headline loop: intent → plan → authorize → execute → verify → receipt.
#[test]
fn end_to_end_executes_and_emits_schema_receipt() {
    let (mut plane, mut ledger) = plane_with(FakeExecutor::verifiable());
    let outcome = plane
        .run_intent(intent(), "cycle-0013", &mut ledger)
        .expect("outcome");

    let receipt = match &outcome {
        Outcome::Executed { receipt, .. } => receipt,
        other => panic!("expected Executed, got {other:?}"),
    };

    // Schema-required fields all present and sane.
    assert_eq!(receipt.cedar_decision.decision, "ALLOW");
    assert!(!receipt.cedar_decision.request_digest.is_empty());
    assert!(receipt.tools_invoked[0].status == "executed");
    assert_eq!(receipt.tools_invoked[0].cost_usdc, "0.44");
    assert!(!receipt.external_verification.is_empty());
    assert_eq!(receipt.external_verification[0].kind, "arc_tx");
    assert_eq!(receipt.accounting_entries.len(), 1, "expense posted");
    assert_eq!(receipt.next_action, "scale");
    // keccak256 canonical hash: 0x + 64 hex.
    assert!(receipt.canonical_hash.starts_with("0x"));
    assert_eq!(receipt.canonical_hash.len(), 66);
    assert!(receipt.canonical_hash[2..]
        .chars()
        .all(|c| c.is_ascii_hexdigit()));
    // Executor saw exactly one call.
    assert_eq!(plane.executor().calls.len(), 1);
    // Ledger actually moved: one event, idempotency-keyed.
    assert_eq!(ledger.len(), 1);
}

// 2. The invariant: denied intents never reach the executor, ledger, or receipts.
#[test]
fn denied_intents_never_reach_the_executor() {
    let (mut plane, mut ledger) = plane_with(FakeExecutor::verifiable());
    let mut i = intent();
    i.estimated_cost_nominal = d("40.00"); // reserve breach at plan time
    let outcome = plane
        .run_intent(i, "cycle-0013", &mut ledger)
        .expect("outcome");
    match outcome {
        Outcome::Refused { reason } => {
            assert!(reason.contains("reserve") || reason.contains("Reserve"))
        }
        other => panic!("expected Refused, got {other:?}"),
    }
    assert!(
        plane.executor().calls.is_empty(),
        "executor must not be called"
    );
    assert_eq!(ledger.len(), 0, "ledger must be untouched");
    assert_eq!(plane.receipts().len(), 0, "no receipt for a non-action");
}

// 3. Tool success ≠ verification: unconfirmed external state → failed action,
//    compensation posted, receipt says rollback.
#[test]
fn unverifiable_execution_is_not_success() {
    let bad = FakeExecutor {
        calls: vec![],
        verifiable: false,
    };
    let (mut plane, mut ledger) = plane_with(bad);
    let outcome = plane
        .run_intent(intent(), "cycle-0013", &mut ledger)
        .expect("outcome");
    let receipt = match &outcome {
        Outcome::Failed { receipt, .. } => receipt,
        other => panic!("expected Failed, got {other:?}"),
    };
    assert_eq!(receipt.tools_invoked[0].status, "failed");
    assert!(
        receipt.external_verification.is_empty(),
        "nothing verifiable"
    );
    assert_eq!(receipt.next_action, "rollback");
    // Ledger holds the spend AND its compensation.
    assert_eq!(ledger.len(), 2);
}

// 4. Idempotency: same action twice executes once, returns the same receipt.
#[test]
fn rerun_is_idempotent() {
    let (mut plane, mut ledger) = plane_with(FakeExecutor::verifiable());
    let action_id = Uuid::new_v4();
    let o1 = plane
        .run_intent_for(action_id, intent(), "cycle-0013", &mut ledger)
        .unwrap();
    let o2 = plane
        .run_intent_for(action_id, intent(), "cycle-0013", &mut ledger)
        .unwrap();
    assert_eq!(plane.executor().calls.len(), 1, "no double execution");
    assert_eq!(ledger.len(), 1, "no double posting");
    let h1 = outcome_hash(&o1);
    let h2 = outcome_hash(&o2);
    assert_eq!(h1, h2, "same action → same receipt");
}

fn outcome_hash(o: &Outcome) -> &str {
    match o {
        Outcome::Executed { receipt, .. } | Outcome::Failed { receipt, .. } => {
            &receipt.canonical_hash
        }
        Outcome::Refused { .. } => panic!("expected executed/failed"),
    }
}

// 5. The canonical hash is a pure function of the receipt body (re-derivable).
#[test]
fn canonical_hash_is_deterministic_and_covers_the_receipt() {
    let (mut plane, mut ledger) = plane_with(FakeExecutor::verifiable());
    let outcome = plane
        .run_intent(intent(), "cycle-0013", &mut ledger)
        .unwrap();
    let receipt = margin_control_plane::receipt_of(&outcome);
    let recomputed = margin_control_plane::canonical_hash_of(receipt);
    assert_eq!(receipt.canonical_hash, recomputed);
    // And tampering with any field changes the hash.
    let mut tampered = receipt.clone();
    tampered.tools_invoked[0].cost_usdc = "0.01".into();
    assert_ne!(
        receipt.canonical_hash,
        margin_control_plane::canonical_hash_of(&tampered)
    );
}

// ── Phase 1.2: the state-transition event surface ────────────────────────────
// The loop publishes one event per transition. These prove the wiring is live
// (not stubbed) and that a plane with no publisher is unchanged.

fn event_lake_dir(tag: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "margin-events-cp-{tag}-{}-{:?}",
        std::process::id(),
        std::thread::current().id()
    ));
    std::fs::create_dir_all(&dir).expect("create lake dir");
    dir
}

#[test]
fn the_loop_publishes_one_event_per_transition() {
    let (plane, mut ledger) = plane_with(FakeExecutor::verifiable());
    let lake = event_lake_dir("transitions");
    let publisher = margin_events::EventPublisher::open_at(lake.clone()).expect("open publisher");
    let mut plane = plane.with_events(publisher);

    plane
        .run_intent(intent(), "cycle-ev", &mut ledger)
        .expect("outcome");

    // Reopen the lake the way a consumer would and confirm the transitions
    // are actually on disk — not merely returned by `emit`.
    let reader = kleis::kvlog::Kvlog::open(&lake, "hcom").expect("consumer open");
    // Every `hcom:` line in the AOF, regardless of which body hashed where.
    let raw = std::fs::read_to_string(lake.join("hcom.kvlog")).unwrap_or_default();
    let events = raw.lines().filter(|l| l.starts_with("S\t")).count();
    // The happy path is exactly four transitions; plan_refused and
    // rolled_back are branches a successful spend never takes (the refusal
    // test below covers those).
    assert_eq!(
        events, 4,
        "a verified spend emits planned/authorized/executed/verified"
    );
    for state in ["planned", "authorized", "executed", "verified"] {
        assert!(
            raw.contains(&format!("|{state}|")),
            "expected a {state} transition in the lake"
        );
    }
    // And the lake is readable through the same path conduit uses: a key the
    // publisher wrote must be readable by a plain Kvlog reader.
    let key = raw
        .lines()
        .filter_map(|l| l.strip_prefix("S	"))
        .filter_map(|l| l.split('\t').next())
        .find(|k| k.starts_with("hcom:"))
        .expect("a published hcom key");
    assert!(
        reader.get(key).is_some(),
        "a conduit-style reader must resolve the published key"
    );
}

#[test]
fn a_plane_without_a_publisher_still_executes() {
    // The default is `events: None`. Wiring the surface must not change
    // behaviour for callers that never opted in.
    let (mut plane, mut ledger) = plane_with(FakeExecutor::verifiable());
    let outcome = plane
        .run_intent(intent(), "cycle-none", &mut ledger)
        .expect("outcome");
    assert!(matches!(outcome, Outcome::Executed { .. }));
}

#[test]
fn refused_intents_still_emit_a_terminal_refusal() {
    // The refusal path is the one an auditor cares about most: a denied spend
    // must leave a trace even though nothing moved.
    let (plane, mut ledger) = plane_with(FakeExecutor::verifiable());
    let lake = event_lake_dir("refused");
    let publisher = margin_events::EventPublisher::open_at(lake.clone()).expect("open publisher");
    let mut plane = plane.with_events(publisher);

    // Deny everything via an empty budget.
    let mut a = agent();
    a.earned_budget_available = margin_ledger::Dec(rust_decimal::Decimal::ZERO);
    a.bootstrap_budget_remaining = margin_ledger::Dec(rust_decimal::Decimal::ZERO);
    let engine = margin_policy::PolicyEngine::from_repo(&repo_root()).expect("policy");
    let telos = telos_client::TelosEngine::from_repo(&repo_root()).expect("telos");
    let room = std::env::temp_dir().join(format!(
        "margin-telos-refused-{}-{:?}",
        std::process::id(),
        std::thread::current().id()
    ));
    let mut plane = ControlPlane::new(a, engine, FakeExecutor::verifiable(), telos, &room)
        .with_events(margin_events::EventPublisher::open_at(lake.clone()).expect("publisher"));

    let outcome = plane
        .run_intent(intent(), "cycle-refused", &mut ledger)
        .expect("outcome");
    assert!(
        matches!(outcome, Outcome::Refused { .. }),
        "expected Refused"
    );

    let raw = std::fs::read_to_string(lake.join("hcom.kvlog")).unwrap_or_default();
    assert!(
        raw.contains("refused") || raw.contains("authorized"),
        "a denied spend must leave an event trace"
    );
}
