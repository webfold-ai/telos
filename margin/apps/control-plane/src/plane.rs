//! The control-plane loop: AUTHORIZE → EXECUTE → VERIFY → post → receipt.

use crate::helpers::{keccak_hex, now_iso, now_unix};
use crate::port::{ExecutionReport, Executor, Outcome};
use crate::receipt::{
    canonical_hash_of, CedarDecisionView, DecisionReceipt, ExternalVerification, Forecast,
};
use margin_events::EventPublisher;
use margin_ledger::{AccountingClass, Currency, Dec, Event, EventType, Ledger, Realization};
use margin_planner::{PlanError, Planner, SpendIntent};
use margin_policy::{ActionProposal, AgentContext, Decision, PolicyEngine};
use crate::room_receipts::RoomReceiptStore;
use iotadb::memory::room::core::{RoomKind, RoomStore};
use serde_json::Value;
use std::collections::HashMap;
use telos_client::{TelosActionProposal, TelosAgentContext, TelosEngine};
use uuid::Uuid;

/// Every Telos decision/receipt for this control plane lands in one room.
/// A durable, cross-process store (unlike `self.receipts`, which is this
/// process's in-memory idempotency index) -- see docs/specs/
/// agent-completion-governance-intent.md (Ptyktos/syndesi).
const TELOS_ROOM_ID: &str = "margin-control-plane";

fn ensure_telos_room(store: &mut RoomStore) {
    if store.load_room(TELOS_ROOM_ID).is_err() {
        let _ = store.create_room(
            TELOS_ROOM_ID.to_string(),
            "Margin Control Plane".to_string(),
            RoomKind::Bet,
            String::new(),
        );
    }
}

/// `margin_ledger::Dec` and `telos_policy::Dec` are structurally identical
/// (Telos's copy was moved verbatim from `services/ledger/src/decimal.rs`)
/// but nominally distinct Rust types, one per crate -- convert via the
/// canonical decimal string both already agree on.
fn to_telos_dec(d: Dec) -> telos_client::TelosDec {
    telos_client::TelosDec::from_strict(&d.to_canonical_string())
        .unwrap_or(telos_client::TelosDec::ZERO)
}

fn to_telos_agent(agent: &AgentContext) -> TelosAgentContext {
    TelosAgentContext {
        tenant_id: agent.tenant_id.clone(),
        earned_budget_available: to_telos_dec(agent.earned_budget_available),
        bootstrap_budget_remaining: to_telos_dec(agent.bootstrap_budget_remaining),
    }
}

fn to_telos_capability(cap: &margin_policy::Capability) -> telos_client::TelosCapability {
    telos_client::TelosCapability {
        name: cap.name.clone(),
        side_effects: cap.side_effects.clone(),
        max_unit_cost: to_telos_dec(cap.max_unit_cost),
    }
}

fn to_telos_proposal(proposal: &ActionProposal) -> TelosActionProposal {
    TelosActionProposal {
        capability: to_telos_capability(&proposal.capability),
        purpose: proposal.purpose.clone(),
        estimated_cost_worst_case: to_telos_dec(proposal.estimated_cost_worst_case),
        lower_bound_profit: to_telos_dec(proposal.lower_bound_profit),
        maximum_loss: to_telos_dec(proposal.maximum_loss),
        protected_reserve: to_telos_dec(proposal.protected_reserve),
        worst_case_cash_after: to_telos_dec(proposal.worst_case_cash_after),
        attribution_method: proposal.attribution_method.clone(),
        has_stop_conditions: proposal.has_stop_conditions,
        has_rollback: proposal.has_rollback,
        counterparty_screened: proposal.counterparty_screened,
        evidence_ids: proposal
            .evidence_ids
            .iter()
            .map(|id| id.to_string())
            .collect(),
    }
}

/// The control plane: owns agent context, the policy engine, the executor
/// port, and the append-only receipt log.
pub struct ControlPlane<E: Executor> {
    agent: AgentContext,
    engine: PolicyEngine,
    executor: E,
    receipts: Vec<DecisionReceipt>,
    /// action_id → receipt index; the idempotency boundary.
    seen_actions: HashMap<Uuid, usize>,
    /// Telos: an additional gate after margin's own Cedar→ZEN→P&L stack
    /// (strictly additive, never loosens what the stack above already
    /// decided), and durable receipt persistence through `telos_room` --
    /// `self.receipts` stays this process's in-memory idempotency index,
    /// it was never the durable store.
    telos: TelosEngine,
    telos_room: RoomStore,
    /// Optional state-transition publisher. `None` (the default) keeps the
    /// plane's behaviour unchanged: a missing or unwritable lake degrades the
    /// event feed, it never blocks or fails an action.
    events: Option<EventPublisher>,
}

impl<E: Executor> ControlPlane<E> {
    /// `telos_room_dir` is where Telos's decision receipts for this control
    /// plane persist across process restarts -- a real directory, not
    /// scratch space; callers should point it at durable local storage.
    pub fn new(
        agent: AgentContext,
        engine: PolicyEngine,
        executor: E,
        telos: TelosEngine,
        telos_room_dir: &std::path::Path,
    ) -> Self {
        let mut telos_room = RoomStore::open(telos_room_dir.to_path_buf());
        ensure_telos_room(&mut telos_room);
        Self {
            agent,
            engine,
            executor,
            receipts: Vec::new(),
            seen_actions: HashMap::new(),
            events: None,
            telos,
            telos_room,
        }
    }

    /// Attach a state-transition publisher. Returns self for chaining.
    pub fn with_events(mut self, publisher: EventPublisher) -> Self {
        self.events = Some(publisher);
        self
    }

    /// Record one state transition. Never fails the action: an event-surface
    /// problem is a feed problem, not an execution problem. Returns whether the
    /// event landed, so tests can assert on it.
    fn emit(&self, action_id: Uuid, state: &str, body: serde_json::Value) -> bool {
        match &self.events {
            None => false,
            Some(p) => p.publish(&action_id.to_string(), state, &body).is_ok(),
        }
    }

    /// Read-only executor access (tests/inspection).
    pub fn executor(&self) -> &E {
        &self.executor
    }

    /// All receipts emitted so far (append-only log).
    pub fn receipts(&self) -> &[DecisionReceipt] {
        &self.receipts
    }

    /// Run one intent through the full loop with a fresh action id.
    pub fn run_intent(
        &mut self,
        intent: SpendIntent,
        cycle_id: &str,
        ledger: &mut Ledger,
    ) -> Result<Outcome, String> {
        self.run_intent_for(Uuid::new_v4(), intent, cycle_id, ledger)
    }

    /// Run one intent under an explicit action id (idempotent: reruns replay
    /// the original receipt, never re-execute).
    pub fn run_intent_for(
        &mut self,
        action_id: Uuid,
        intent: SpendIntent,
        cycle_id: &str,
        ledger: &mut Ledger,
    ) -> Result<Outcome, String> {
        // Idempotency first: replay, don't re-execute.
        if let Some(&idx) = self.seen_actions.get(&action_id) {
            return Ok(replay(&self.receipts[idx]));
        }
        self.emit(
            action_id,
            "planned",
            serde_json::json!({ "cycle_id": cycle_id }),
        );

        // ---- GENERATE + SELECT: plan (constructively submittable) ----
        let proposal = match Planner::new(self.agent.clone(), &self.engine).plan(intent) {
            Ok(p) => p,
            Err(e) => {
                self.emit(
                    action_id,
                    "plan_refused",
                    serde_json::json!({ "reason": plan_error_reason(&e) }),
                );
                return Ok(Outcome::Refused {
                    reason: plan_error_reason(&e),
                });
            }
        };

        // ---- AUTHORIZE: Cedar → ZEN → P&L (default deny) ----
        let decision = self.engine.authorize(&self.agent, &proposal);
        self.emit(
            action_id,
            "authorized",
            serde_json::json!({
                "allowed": decision.allowed,
                "layer": format!("{:?}", decision.layer),
            }),
        );
        if !decision.allowed {
            return Ok(Outcome::Refused {
                reason: format!("[{:?}] {}", decision.layer, decision.reason),
            });
        }

        // ---- Telos: an additional gate, strictly after margin's own stack
        // already allowed (can only turn this specific allow into a deny,
        // never the reverse -- same posture as syndesi's integration).
        // Phase 1's `telos_policy::Decision` is a plain allow/deny (no
        // AskHuman case exists yet -- that's telos-core's Phase 2 shape),
        // so there is no interactive-approval path to convert here: margin's
        // "never ask a human per-action, only the emergency stop" posture
        // (per the intent doc's own non-goal, and margin's real
        // `supervisor::stop_flag()` primitive) is already satisfied by Telos
        // having nothing but allow/deny to offer in this phase.
        let telos_agent = to_telos_agent(&self.agent);
        let telos_proposal = to_telos_proposal(&proposal);
        let telos_decision = tokio::runtime::Builder::new_current_thread()
            .build()
            .expect("telos gate needs a one-shot runtime")
            .block_on(self.telos.gate(&telos_agent, &telos_proposal));
        if !telos_decision.allowed {
            return Ok(Outcome::Refused {
                reason: format!(
                    "[telos:{:?}] {}",
                    telos_decision.layer, telos_decision.reason
                ),
            });
        }

        let tenant: Uuid = self
            .agent
            .tenant_id
            .parse()
            .map_err(|_| "tenant_id is not a UUID".to_string())?;

        // ---- EXECUTE (only now may anything move) ----
        let report = self.executor.execute(&proposal);
        self.emit(
            action_id,
            "executed",
            serde_json::json!({
                "external_reference": report.external_reference,
                "cost_usdc": report.cost_usdc.to_string(),
            }),
        );

        // ---- VERIFY: tool success ≠ verification ----
        let verified_ref: Option<String> = report
            .external_reference
            .as_deref()
            .filter(|r| self.executor.confirm(r))
            .map(str::to_string);

        let outcome = match verified_ref {
            Some(reference) => self.execute_verified(
                action_id, tenant, cycle_id, &proposal, &report, &decision, &reference, ledger,
            )?,
            None => self.fail_unverified(
                action_id, tenant, cycle_id, &proposal, &report, &decision, ledger,
            )?,
        };

        self.emit(
            action_id,
            match &outcome {
                Outcome::Executed { .. } => "verified",
                Outcome::Failed { .. } => "rolled_back",
                Outcome::Refused { .. } => "refused",
            },
            serde_json::json!({ "terminal": true }),
        );

        self.seen_actions.insert(action_id, self.receipts.len() - 1);
        Ok(outcome)
    }

    /// Verified path: post the realized spend, emit a "scale" receipt.
    #[allow(clippy::too_many_arguments)]
    fn execute_verified(
        &mut self,
        action_id: Uuid,
        tenant: Uuid,
        trial_cycle_id: &str,
        proposal: &ActionProposal,
        report: &ExecutionReport,
        decision: &Decision,
        reference: &str,
        ledger: &mut Ledger,
    ) -> Result<Outcome, String> {
        let event_id = Uuid::new_v4();
        let spend = spend_event(
            event_id,
            tenant,
            report,
            proposal,
            reference,
            &format!("cp:{}", report.idempotency_key),
        );
        if let Err(e) = ledger.append(spend) {
            let reason = format!("ledger rejected spend: {e:?}");
            let receipt = self.build_receipt(
                action_id,
                trial_cycle_id,
                proposal,
                report,
                decision,
                &[],
                None,
                "rollback",
                Some(reason.clone()),
            );
            return Ok(Outcome::Failed { receipt, reason });
        }
        let verification = vec![
            ExternalVerification {
                kind: "arc_tx".into(),
                reference: reference.to_string(),
                checked_at: now_iso(),
            },
            ExternalVerification {
                kind: "ledger_entry".into(),
                reference: event_id.to_string(),
                checked_at: now_iso(),
            },
        ];
        let receipt = self.build_receipt(
            action_id,
            trial_cycle_id,
            proposal,
            report,
            decision,
            &verification,
            Some(event_id),
            "scale",
            None,
        );
        Ok(Outcome::Executed {
            receipt,
            ledger_event_id: event_id,
        })
    }

    /// Unverified path: money moved but external state never confirmed →
    /// post then compensate (net zero), emit a "rollback" receipt.
    #[allow(clippy::too_many_arguments)]
    fn fail_unverified(
        &mut self,
        action_id: Uuid,
        tenant: Uuid,
        cycle_id: &str,
        proposal: &ActionProposal,
        report: &ExecutionReport,
        decision: &Decision,
        ledger: &mut Ledger,
    ) -> Result<Outcome, String> {
        let mut failure_reason = "external reference not confirmed".to_string();
        if report.cost_usdc > Dec::ZERO {
            let spend_id = Uuid::new_v4();
            // Deterministic synthetic Arc-style reference for the internal
            // bookkeeping leg (the tx WAS attempted; derived from action id).
            let synthetic_ref = format!("0x{}", keccak_hex(action_id.as_bytes()));
            let spend = spend_event(
                spend_id,
                tenant,
                report,
                proposal,
                &synthetic_ref,
                &format!("cp:{}", report.idempotency_key),
            );
            match ledger.append(spend) {
                Ok(()) => {
                    if let Err(e) = ledger.compensate(spend_id, "unverified execution") {
                        failure_reason = format!("{failure_reason}; compensation failed: {e:?}");
                    }
                }
                Err(e) => {
                    failure_reason = format!("{failure_reason}; ledger rejected spend: {e:?}")
                }
            }
        }
        let receipt = self.build_receipt(
            action_id,
            cycle_id,
            proposal,
            report,
            decision,
            &[],
            None,
            "rollback",
            Some(failure_reason.clone()),
        );
        Ok(Outcome::Failed {
            receipt,
            reason: failure_reason,
        })
    }

    /// Assemble the schema-conformant receipt and push onto the log.
    #[allow(clippy::too_many_arguments)]
    fn build_receipt(
        &mut self,
        action_id: Uuid,
        cycle_id: &str,
        proposal: &ActionProposal,
        report: &ExecutionReport,
        decision: &Decision,
        verification: &[ExternalVerification],
        ledger_event_id: Option<Uuid>,
        next_action: &str,
        failure_reason: Option<String>,
    ) -> DecisionReceipt {
        let tenant: Uuid = self.agent.tenant_id.parse().unwrap_or_else(|_| Uuid::nil());
        let mut rule_versions: HashMap<String, String> = HashMap::new();
        rule_versions.insert("constraint_engine_version".into(), "0.1.0".into());
        for (k, v) in &decision.policy_versions {
            rule_versions.insert(k.clone(), v.clone());
        }
        if let Some(zen) = rule_versions.remove("zen") {
            rule_versions.insert("jdm_ruleset_version".into(), zen);
        }
        let request_digest = request_digest_of(proposal, &self.agent.tenant_id);
        let verified = !verification.is_empty();
        let mut outputs = serde_json::json!({
            "capability": report.capability,
            "external_reference": report.external_reference,
            "verified": verified,
        });
        if let Some(reason) = &failure_reason {
            outputs["failure_reason"] = Value::String(reason.clone());
        }
        let mut receipt = DecisionReceipt {
            receipt_id: Uuid::new_v4(),
            action_id,
            tenant_id: tenant,
            cycle_id: cycle_id.to_string(),
            emitted_at: now_iso(),
            state_observed: serde_json::json!({
                "bootstrap_budget_remaining": self.agent.bootstrap_budget_remaining.to_string(),
                "earned_budget_available": self.agent.earned_budget_available.to_string(),
                "available_budget": self.agent.available_budget().to_string(),
            }),
            alternatives_considered: vec![],
            forecast: Forecast {
                mean: proposal.lower_bound_profit.to_string(),
                lower_bound: proposal.lower_bound_profit.to_string(),
                upper_bound: proposal.maximum_loss.to_string(),
            },
            rule_versions,
            cedar_decision: CedarDecisionView {
                decision: "ALLOW".into(),
                request_digest,
                determining_policies: vec!["margin::agent_safe_spend".into()],
            },
            wallet_contract_checks: vec![serde_json::json!({
                "check": "protected_reserve",
                "passed": true,
            })],
            tools_invoked: vec![report.to_tool_invoked(if verified {
                "executed"
            } else {
                "failed"
            })],
            outputs,
            external_verification: verification.to_vec(),
            accounting_entries: ledger_event_id
                .map(|id| vec![id.to_string()])
                .unwrap_or_default(),
            next_action: next_action.to_string(),
            canonical_hash: String::new(),
        };
        receipt.canonical_hash = canonical_hash_of(&receipt);
        self.receipts.push(receipt.clone());

        // Durable persistence -- the one real defect this receipt shape had
        // (apps/control-plane's receipt lived only in the in-memory Vec
        // above, never written anywhere durable). Best-effort: a
        // persistence failure must not corrupt or block the in-process
        // idempotency index above it, which is why `self.receipts.push`
        // happens first and unconditionally.
        match serde_json::to_value(&receipt)
            .and_then(serde_json::from_value::<telos_client::TelosDecisionReceipt>)
        {
            Ok(telos_receipt) => {
                // `persist_receipt` is async; this loop is sync, so it takes the same one-shot runtime
                // bridge as `gate` above.
                let persisted = tokio::runtime::Builder::new_current_thread()
                    .build()
                    .expect("telos receipt persistence needs a one-shot runtime")
                    .block_on(self.telos.persist_receipt(
                        &mut RoomReceiptStore::new(&mut self.telos_room),
                        TELOS_ROOM_ID,
                        &action_id.to_string(),
                        &telos_receipt,
                        now_unix(),
                    ));
                if let Err(e) = persisted {
                    eprintln!("telos: receipt {action_id} persist failed: {e:?}");
                }
            }
            Err(e) => eprintln!("telos: receipt {action_id} shape conversion failed: {e}"),
        }

        receipt
    }
}

/// Replay the outcome recorded for an already-seen action.
fn replay(r: &DecisionReceipt) -> Outcome {
    if r.next_action == "rollback" {
        Outcome::Failed {
            receipt: r.clone(),
            reason: "replay of failed action".into(),
        }
    } else {
        Outcome::Executed {
            receipt: r.clone(),
            ledger_event_id: r
                .accounting_entries
                .first()
                .and_then(|s| s.parse().ok())
                .unwrap_or_default(),
        }
    }
}

/// Realized spend event (payment.sent: Expense / CashBootstrap), Arc-ref'd.
#[allow(clippy::too_many_arguments)]
fn spend_event(
    event_id: Uuid,
    tenant_id: Uuid,
    reserve_report: &ExecutionReport,
    proposal: &ActionProposal,
    reference: &str,
    idempotency_key: &str,
) -> Event {
    Event {
        event_id,
        tenant_id,
        event_type: EventType::PaymentSent,
        amount: reserve_report.cost_usdc,
        currency: Currency::USDC,
        accounting_class: AccountingClass::Expense,
        // Committed, not Realized: the tx is confirmed on Arc but the local
        // ledger mirror may not yet carry the reconciled capital injection.
        // RECONCILE promotes committed legs to realized once external state
        // is mirrored in. Only Forecast is banned on payment.sent (ledger
        // invariant 2), and the protected-reserve gate judges Realized
        // outflows — solvency was already enforced at plan time against
        // observed external treasury (see Planner).
        realization: Realization::Committed,
        source_system: "arc".into(),
        source_reference: reference.trim_start_matches("arc:").to_string(),
        evidence_ids: proposal
            .evidence_ids
            .iter()
            .filter_map(|s| s.parse().ok())
            .collect(),
        idempotency_key: idempotency_key.to_string(),
    }
}

/// Human-readable refusal reason from a PlanError.
fn plan_error_reason(e: &PlanError) -> String {
    match e {
        PlanError::AttributionMethodRejected { method } => {
            format!("attribution method '{method}' rejected by Cedar allowlist")
        }
        PlanError::NoStopConditions => "side-effecting capability requires stop conditions".into(),
        PlanError::NoRollbackPlan => "side-effecting capability requires a rollback plan".into(),
        PlanError::NoBand { purpose } => format!("no JDM spend band for purpose '{purpose}'"),
        PlanError::SpendBandExceeded { worst, cap, purpose } => format!(
            "worst-case cost {worst} exceeds JDM cap {cap} for purpose '{purpose}'"
        ),
        PlanError::ReserveBreach { would_leave } => format!(
            "treasury after action {would_leave} would breach protected reserve 10.00 — solvency gate refused"
        ),
        PlanError::NoPositiveLowerBound { lower_bound } => format!(
            "lower-bound profit {lower_bound} not strictly positive — P&L gate refused"
        ),
    }
}

/// keccak256 over canonical proposal JSON + tenant, hex.
fn request_digest_of(proposal: &ActionProposal, tenant_id: &str) -> String {
    let mut v = serde_json::to_value(proposal).unwrap_or_default();
    if let Some(o) = v.as_object_mut() {
        o.insert("tenant_id".into(), Value::String(tenant_id.to_string()));
    }
    keccak_hex(crate::receipt::serialize_canonical(&v).as_bytes())
}
