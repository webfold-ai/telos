//! `Executor` implementation for `ArcAdapter<CircleCliClient>`.
//!
//! This is the production execution path. The control-plane calls `execute`
//! only after the planner (constructive submittability) AND the policy engine
//! (Cedar→ZEN→P&L) have both passed. The result is *unverified* until
//! `confirm` re-reads the on-chain receipt — tool success ≠ verification.
//!
//! The `ArcAdapter` enforces:
//!   - Solvency gate: spendable ≥ estimated worst-case cost + protected reserve.
//!   - Live-key refusal: testnet keys only; any live key is rejected at the
//!     adapter boundary before signing.
//!   - External verification: `confirm` calls `ArcAdapter::confirm_by_hash`
//!     which re-queries the Circle CLI for the on-chain tx and only returns
//!     `true` when the tx is COMPLETE/CONFIRMED (not just broadcast).

use margin_arc_adapter::{ArcAdapter, CircleCliClient, SolvencySnapshot};
use margin_policy::ActionProposal;

use crate::port::{Executor, ExecutionReport};

/// Build a `SolvencySnapshot` from the planner-computed fields in the proposal.
/// The planner already computed `worst_case_cash_after` and `lower_bound_profit`;
/// we re-enforce the reserve gate here to ensure the adapter's gate is always
/// checked before any tx is signed.
fn build_solvency(proposal: &ActionProposal) -> SolvencySnapshot {
    SolvencySnapshot {
        spendable_usdc: proposal.worst_case_cash_after,
        pnl_lower_bound_usdc: proposal.lower_bound_profit,
        // The protected reserve must always be respected.
        reserve_enforced: true,
    }
}

/// Extract the recipient address and USDC amount from an authorized proposal.
///
/// Proposals from `margin_planner` carry the recipient in `purpose` as
/// `"pay <amount> to <recipient>"`. The `estimated_cost_worst_case` is the
/// spend ceiling already authorized by the policy engine — we send exactly that
/// amount (the policy already verified solvency at that ceiling).
fn extract_payee(proposal: &ActionProposal) -> (String, margin_ledger::Dec) {
    // Try "pay <amount> to <recipient>" shape first.
    if let Some(rest) = proposal.purpose.strip_prefix("pay ") {
        let parts: Vec<&str> = rest.splitn(2, " to ").collect();
        if parts.len() == 2 {
            return (parts[1].trim().to_string(), proposal.estimated_cost_worst_case);
        }
    }
    // Fallback: purpose is the recipient, worst-case cost is the amount.
    (proposal.purpose.clone(), proposal.estimated_cost_worst_case)
}

impl Executor for ArcAdapter<CircleCliClient> {
    fn execute(&mut self, proposal: &ActionProposal) -> ExecutionReport {
        let (recipient, amount) = extract_payee(proposal);
        let solvency = build_solvency(proposal);

        let tx = match self.send(recipient.clone(), amount, &solvency) {
            Ok(t) => t,
            Err(e) => {
                return ExecutionReport {
                    capability: proposal.capability.name.clone(),
                    cost_usdc: amount,
                    status: format!("arc-refused: {e}"),
                    idempotency_key: format!("arc:err:{}", uuid::Uuid::new_v4()),
                    external_reference: None,
                };
            }
        };

        // The action digest is the idempotency key; the Arc tx hash is the
        // external reference we will verify in `confirm`.
        ExecutionReport {
            capability: proposal.capability.name.clone(),
            cost_usdc: amount,
            status: "broadcast".to_string(),
            idempotency_key: format!("arc:{}", tx.action_digest),
            external_reference: Some(tx.action_digest),
        }
    }

    fn confirm(&self, reference: &str) -> bool {
        // `reference` is the Arc tx action-digest string returned as
        // `external_reference` from `execute`.  Strip any prefix.
        let hash = reference.strip_prefix("arc:").unwrap_or(reference);
        // `confirm_by_hash` re-reads the on-chain receipt via `circle transaction
        // list` and returns `true` only for COMPLETE/CONFIRMED txs.
        self.confirm_by_hash(hash)
    }
}
