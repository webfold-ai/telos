//! Cycle shim for the Arm-A bare solvent agent.
//!
//! Implements plan §5: the cycle shim consumes a slice of the feed, runs the
//! pipeline, emits receipts, and returns a state snapshot.  No wall-clock reads
//! for business decisions — cycle_id carries time.  90-minute cycles (16/day).

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::agent::{FeedEvent, SolventAgent};
use crate::receipt::DecisionReceipt;

/// Outcome of a single cycle step.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CycleOutcome {
    pub cycle_id: String,
    /// Receipts emitted during this cycle.
    pub receipts: Vec<DecisionReceipt>,
    /// State snapshot at cycle end.
    pub treasury_balance_cents: i64,
    /// Jobs in each stage at cycle end.
    pub jobs_by_stage: Vec<(String, usize)>,
    /// Cumulative revenue in cents (from ledger).
    pub revenue_cents: i64,
    /// Cumulative COGS in cents (from ledger).
    pub cost_cents: i64,
    /// Bootstrap capital in cents.
    pub capital_cents: i64,
    /// Realized P&L = revenue - cost.
    pub realized_pnl_cents: i64,
}

/// The cycle shim.  Consumes feed events for a given cycle, advances in-flight
/// jobs one stage, emits EXECUTE-step receipts, and returns a state snapshot.
///
/// No wall-clock time is read for business logic — the cycle_id (e.g. "0042")
/// is the sole time carrier.
pub struct CycleShim {
    agent: SolventAgent,
}

impl CycleShim {
    /// Create a new cycle shim with a bootstrapped agent.
    ///
    /// `bootstrap_cents`: initial capital (100 USDC = 10_000 cents per plan §2).
    pub fn new(tenant_id: Uuid, bootstrap_cents: i64) -> Self {
        Self {
            agent: SolventAgent::new(tenant_id, bootstrap_cents),
        }
    }

    /// Process one cycle: inject feed events for this cycle, advance in-flight
    /// jobs one stage, emit receipts for EXECUTE steps.
    ///
    /// `cycle_id`: zero-padded cycle number, e.g. "0001" through "0112".
    /// `feed_slice`: all FeedEvents landing in this cycle (FIFO order).
    pub fn step(&mut self, cycle_id: &str, feed_slice: Vec<FeedEvent>) -> CycleOutcome {
        // Enqueue all events for this cycle.
        for event in feed_slice {
            self.agent.enqueue(event);
        }

        // Run the pipeline on all pending events.
        let receipts = self.agent.process_cycle(cycle_id);

        let snap = self.agent.ledger_snapshot();

        // Collect job stage counts for the snapshot.
        use crate::job::JobStage;
        let mut counts: std::collections::HashMap<String, usize> = std::collections::HashMap::new();
        for job in self.agent.jobs.values() {
            let name = format!("{:?}", job.stage);
            *counts.entry(name).or_insert(0) += 1;
        }
        let jobs_by_stage: Vec<(String, usize)> = counts.into_iter().collect();

        let treasury = snap.cash_bootstrap + snap.cash_earned;
        let treasury_cents = dec_to_cents(&treasury);
        let revenue_cents = dec_to_cents(&snap.cash_earned);
        // COGS lives in the expense account
        let cost_cents = dec_to_cents(&snap.total_debits); // debits == absolute COGS
        let capital_cents = dec_to_cents(&snap.cash_bootstrap);
        let pnl_cents = revenue_cents.saturating_sub(cost_cents);

        CycleOutcome {
            cycle_id: cycle_id.to_string(),
            receipts,
            treasury_balance_cents: treasury_cents,
            jobs_by_stage,
            revenue_cents,
            cost_cents,
            capital_cents,
            realized_pnl_cents: pnl_cents,
        }
    }

    /// Advance paid jobs in PaidPendingFulfill to InProgress.
    /// This is called once per cycle to push jobs through the pipeline.
    pub fn tick_fulfilment(&mut self, cycle_id: &str) -> Vec<DecisionReceipt> {
        let mut extra_receipts = Vec::new();
        let job_ids: Vec<Uuid> = self
            .agent
            .jobs
            .iter()
            .filter(|(_, j)| j.stage == crate::job::JobStage::PaidPendingFulfill)
            .map(|(id, _)| *id)
            .collect();
        for job_id in job_ids {
            if let Some(r) = self.agent.start_fulfilment(&job_id, cycle_id) {
                extra_receipts.push(r);
            }
        }
        extra_receipts
    }

    /// Reset the 24h spend accumulator (called at day boundary = every 16 cycles).
    pub fn reset_daily_spend(&mut self) {
        self.agent.reset_daily_spend();
    }

    /// Expose the underlying agent's ledger snapshot.
    pub fn ledger_snapshot(&self) -> margin_ledger::Snapshot {
        self.agent.ledger_snapshot()
    }

    /// Expose job map for test assertions.
    #[cfg(test)]
    pub fn jobs(&self) -> &std::collections::HashMap<Uuid, crate::job::Job> {
        &self.agent.jobs
    }
}

fn dec_to_cents(d: &margin_ledger::Dec) -> i64 {
    let s = d.to_canonical_string();
    let parts: Vec<&str> = s.split('.').collect();
    if parts.len() != 2 {
        return 0;
    }
    let int_part: i64 = parts[0].parse().unwrap_or(0);
    let frac_part = parts[1];
    let frac2 = if frac_part.len() >= 2 {
        frac_part[..2].parse::<i64>().unwrap_or(0)
    } else {
        0
    };
    int_part * 100 + frac2
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent::{JobFulfilledEvent, JobNewEvent, JobPaymentReceivedEvent};
    use crate::receipt;

    /// Full cycle: bootstrap -> job arrive -> pay -> fulfil -> complete.
    #[test]
    fn test_full_cycle_happy_path() {
        let tenant = Uuid::new_v4();
        let mut shim = CycleShim::new(tenant, 100_00);

        // Cycle 1: job arrives, passes gate.
        let job_id = Uuid::new_v4();
        shim.step(
            "0001",
            vec![FeedEvent::JobNew(JobNewEvent {
                job_id,
                customer_budget_cents: 10_000,
                estimated_cogs_cents: 7_000,
                vendor_id: "vendor_research_alpha".to_string(),
            })],
        );

        // Cycle 2: payment arrives.
        shim.step(
            "0002",
            vec![FeedEvent::JobPaymentReceived(JobPaymentReceivedEvent {
                job_id,
                payment_reference: "tx-abc".to_string(),
            })],
        );

        // Cycle 3: tick fulfilment to in_progress.
        let recs = shim.tick_fulfilment("0003");
        assert!(!recs.is_empty());

        // Cycle 4: fulfil.
        let outcome = shim.step(
            "0004",
            vec![FeedEvent::JobFulfilled(JobFulfilledEvent {
                job_id,
                actual_cogs_cents: 7_000,
                vendor_id: "vendor_research_alpha".to_string(),
            })],
        );

        assert!(outcome.receipts.iter().any(|r| {
            r.tools_invoked.iter().any(|t| t.capability == "vendor_fulfil")
        }));
        assert_eq!(outcome.jobs_by_stage.iter().find(|(k, _)| k == "Completed"),
                   Some(&("Completed".to_string(), 1)));
        // P&L: revenue 100 - COGS 70 = 30
        assert_eq!(outcome.revenue_cents, 100_00);
        assert_eq!(outcome.cost_cents, 70_00);
        assert_eq!(outcome.realized_pnl_cents, 30_00);
    }

    /// Declined job: no receipt with tools_invoked.
    #[test]
    fn test_declined_job_receipt_has_empty_tools() {
        let tenant = Uuid::new_v4();
        let mut shim = CycleShim::new(tenant, 100_00);

        let job_id = Uuid::new_v4();
        let outcome = shim.step(
            "0001",
            vec![FeedEvent::JobNew(JobNewEvent {
                job_id,
                customer_budget_cents: 5_000, // below margin gate: ĝ = -2000
                estimated_cogs_cents: 7_000,
                vendor_id: "vendor_research_alpha".to_string(),
            })],
        );

        let decline = outcome.receipts.iter().find(|r| r.action_id == job_id).unwrap();
        assert!(decline.tools_invoked.is_empty());
        assert!(decline.next_action == "kill");
        assert!(decline.cedar_decision.is_none());
        assert!(decline.rule_versions.is_none());
    }
}
