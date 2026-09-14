//! The control-plane loop: AUTHORIZE → EXECUTE → VERIFY → post → receipt.

use crate::helpers::{keccak_hex, now_iso};
use crate::port::{ExecutionReport, Executor, Outcome};
use crate::receipt::{
    canonical_hash_of, CedarDecisionView, DecisionReceipt, ExternalVerification, Forecast,
};
use margin_ledger::{AccountingClass, Currency, Dec, Event, EventType, Ledger, Realization};
use margin_policy::{ActionProposal, AgentContext, Decision, PolicyEngine};
use margin_planner::{PlanError, Planner, SpendIntent};
use serde_json::Value;
use std::collections::HashMap;
use uuid::Uuid;

/// The control plane: owns agent context, the policy engine, the executor
/// port, and the append-only receipt log.
pub struct ControlPlane<E: Executor> {
    agent: AgentContext,
    engine: PolicyEngine,
    executor: E,
    receipts: Vec<DecisionReceipt>,
    /// action_id → receipt index; the idempotency boundary.
    seen_actions: HashMap<Uuid, usize>,
}

impl<E: Executor> ControlPlane<E> {
    pub fn new(agent: AgentContext, engine: PolicyEngine, executor: E) -> Self {
        Self {
            agent,
            engine,
            executor,
            receipts: Vec::new(),
            seen_actions: HashMap::new(),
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

        // ---- GENERATE + SELECT: plan (constructively submittable) ----
        let proposal = match Planner::new(self.agent.clone(), &self.engine).plan(intent) {
            Ok(p) => p,
            Err(e) => return Ok(Outcome::Refused { reason: plan_error_reason(&e) }),
        };

        // ---- AUTHORIZE: Cedar → ZEN → P&L (default deny) ----
        let decision = self.engine.authorize(&self.agent, &proposal);
        if !decision.allowed {
            return Ok(Outcome::Refused {
                reason: format!("[{:?}] {}", decision.layer, decision.reason),
            });
        }

        let tenant: Uuid = self
            .agent
            .tenant_id
            .parse()
            .map_err(|_| "tenant_id is not a UUID".to_string())?;

        // ---- EXECUTE (only now may anything move) ----
        let report = self.executor.execute(&proposal);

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
                action_id, trial_cycle_id, proposal, report, decision, &[], None, "rollback",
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
            action_id, trial_cycle_id, proposal, report, decision, &verification, Some(event_id),
            "scale", None,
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
                Err(e) => failure_reason = format!("{failure_reason}; ledger rejected spend: {e:?}"),
            }
        }
        let receipt = self.build_receipt(
            action_id, cycle_id, proposal, report, decision, &[], None, "rollback",
            Some(failure_reason.clone()),
        );
        Ok(Outcome::Failed { receipt, reason: failure_reason })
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
        let tenant: Uuid = self
            .agent
            .tenant_id
            .parse()
            .unwrap_or_else(|_| Uuid::nil());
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
