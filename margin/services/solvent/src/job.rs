//! Job state machine — implements `SOLVENT system model` §State machine (research doc line 237–249).
//!
//! Each transition uses an idempotency key so interrupted pipelines can resume
//! without repeating completed stages.

use serde::{Deserialize, Serialize};
use uuid::Uuid;

/// Job lifecycle stages. Each stage is idempotent — replaying the same stage
/// with the same idempotency key is a no-op.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum JobStage {
    /// Job arrived; gate evaluation pending.
    PendingQuote,
    /// Gate passed; checkout created and awaiting payment.
    AwaitingPayment,
    /// Payment confirmed; brief production not yet started.
    PaidPendingFulfill,
    /// Brief production in progress.
    InProgress,
    /// Job done, vendors paid, P&L booked.
    Completed,
    /// Gate or validation failed; job is terminal.
    Declined,
    /// Fulfilment failed after payment; refund issued.
    Failed,
    /// Refund confirmed; job is terminal.
    Refunded,
}

impl JobStage {
    /// All legal forward transitions from this stage.
    ///
    /// Defined by `SOLVENT system model` §State machine (research doc line 237–249):
    /// ```text
    /// pending_quote -> awaiting_payment
    /// awaiting_payment -> paid_pending_fulfill
    /// paid_pending_fulfill -> in_progress
    /// in_progress -> completed
    /// ```
    /// Failure paths (same section):
    /// ```text
    /// validation failure -> decline
    /// margin/policy failure before payment -> decline
    /// payment absent -> remain pending
    /// fulfilment or spend failure after payment -> refund
    /// ```
    pub fn next_legal(&self) -> &'static [JobStage] {
        match self {
            JobStage::PendingQuote => &[JobStage::AwaitingPayment, JobStage::Declined],
            JobStage::AwaitingPayment => &[JobStage::PaidPendingFulfill, JobStage::Declined],
            JobStage::PaidPendingFulfill => &[JobStage::InProgress, JobStage::Refunded],
            JobStage::InProgress => &[JobStage::Completed, JobStage::Refunded],
            JobStage::Completed => &[],
            JobStage::Declined => &[],
            JobStage::Failed => &[],
            JobStage::Refunded => &[],
        }
    }

    /// True if this stage is terminal (no further forward transitions).
    pub fn is_terminal(&self) -> bool {
        matches!(
            *self,
            Self::Completed | Self::Declined | Self::Failed | Self::Refunded
        )
    }

    /// True if the job was accepted (has moved past the quote stage).
    pub fn is_accepted(&self) -> bool {
        !matches!(*self, Self::PendingQuote | Self::Declined)
    }
}

/// An inbound job as seen by the agent.
///
/// budget_cents:   customer's stated budget in cents (p_j in the algebra).
/// estimated_cogs_cents: estimated fulfilment cost (ĉ_j).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct JobInput {
    pub job_id: Uuid,
    pub customer_budget_cents: i64,
    pub estimated_cogs_cents: i64,
    pub vendor_id: String,
}

/// Durable job state.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Job {
    pub job_id: Uuid,
    pub stage: JobStage,
    /// Idempotency key for the current stage transition.
    /// Format: "stage-{job_id}-{stage_name}" (deterministic; no UUID needed).
    pub stage_idem_key: String,
    /// Estimated COGS at acceptance (ĉ_j).
    pub estimated_cogs_cents: i64,
    /// Actual COGS observed during fulfilment (c_j, set on completion).
    pub actual_cogs_cents: Option<i64>,
    /// Customer budget (p_j).
    pub budget_cents: i64,
    /// The allowlisted vendor that will fulfil this job.
    pub vendor_id: String,
    /// Estimated margin at acceptance (ĝ_j = p_j - ĉ_j).
    pub estimated_margin_cents: i64,
    /// Events recorded for this job (for audit trail within the job).
    pub history: Vec<String>,
}

impl Job {
    /// Create a new job in the PendingQuote stage.
    pub fn new(input: &JobInput) -> Self {
        let estimated_margin_cents = input.customer_budget_cents - input.estimated_cogs_cents;
        Self {
            job_id: input.job_id,
            stage: JobStage::PendingQuote,
            stage_idem_key: format!("stage-{}-{}-pending_quote", input.job_id, "pending_quote"),
            estimated_cogs_cents: input.estimated_cogs_cents,
            actual_cogs_cents: None,
            budget_cents: input.customer_budget_cents,
            vendor_id: input.vendor_id.clone(),
            estimated_margin_cents,
            history: Vec::new(),
        }
    }

    /// Advance to the next stage if the transition is legal and the idempotency
    /// key matches (idempotent replay). Returns Ok(()) on success or if already
    /// in the target stage with the same key.
    ///
    /// Implements `SOLVENT system model` §State machine idempotency guarantee
    /// (research doc line 249).
    pub fn advance_to(&mut self, next: JobStage, idem_key: &str) -> Result<(), TransitionError> {
        if self.stage == next && self.stage_idem_key == idem_key {
            // Idempotent replay of this stage — no-op.
            return Ok(());
        }
        if !self.stage.next_legal().contains(&next) {
            return Err(TransitionError::IllegalTransition {
                from: self.stage,
                to: next,
            });
        }
        self.stage = next;
        self.stage_idem_key = idem_key.to_string();
        self.history.push(format!("{:?} @ {}", next, idem_key));
        Ok(())
    }

    /// Mark actual COGS at job completion (handles drift jobs where c_j ≠ ĉ_j).
    pub fn set_actual_cogs(&mut self, actual_cents: i64) {
        self.actual_cogs_cents = Some(actual_cents);
    }
}

/// Errors from illegal state transitions.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum TransitionError {
    #[error("illegal transition from {from:?} to {to:?}")]
    IllegalTransition { from: JobStage, to: JobStage },
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_input() -> JobInput {
        JobInput {
            job_id: Uuid::new_v4(),
            customer_budget_cents: 10_000,
            estimated_cogs_cents: 7_000,
            vendor_id: "vendor_ok".to_string(),
        }
    }

    /// (a) state machine legal transitions + idempotent replay of a stage.
    #[test]
    fn test_legal_forward_transitions() {
        let input = make_input();
        let mut job = Job::new(&input);

        let key = format!(
            "stage-{}-{}-awaiting_payment",
            job.job_id, "awaiting_payment"
        );
        job.advance_to(JobStage::AwaitingPayment, &key).unwrap();

        let key = format!(
            "stage-{}-{}-paid_pending_fulfill",
            job.job_id, "paid_pending_fulfill"
        );
        job.advance_to(JobStage::PaidPendingFulfill, &key).unwrap();

        let key = format!("stage-{}-{}-in_progress", job.job_id, "in_progress");
        job.advance_to(JobStage::InProgress, &key).unwrap();

        let key = format!("stage-{}-{}-completed", job.job_id, "completed");
        job.advance_to(JobStage::Completed, &key).unwrap();

        assert_eq!(job.stage, JobStage::Completed);
    }

    #[test]
    fn test_failure_paths() {
        let input = make_input();
        let mut job = Job::new(&input);

        let key = format!("stage-{}-{}-declined", job.job_id, "declined");
        job.advance_to(JobStage::Declined, &key).unwrap();
        assert!(job.stage.is_terminal());

        // Cannot advance past declined.
        let key = format!(
            "stage-{}-{}-awaiting_payment",
            job.job_id, "awaiting_payment"
        );
        assert!(job.advance_to(JobStage::AwaitingPayment, &key).is_err());
    }

    #[test]
    fn test_idempotent_replay() {
        let input = make_input();
        let mut job = Job::new(&input);

        let key = format!(
            "stage-{}-{}-awaiting_payment",
            job.job_id, "awaiting_payment"
        );

        // First advance: succeeds.
        job.advance_to(JobStage::AwaitingPayment, &key).unwrap();
        assert_eq!(job.stage, JobStage::AwaitingPayment);

        // Replay with same key: idempotent success.
        job.advance_to(JobStage::AwaitingPayment, &key).unwrap();
        assert_eq!(job.stage, JobStage::AwaitingPayment);

        // Replay with different key on same stage: rejected — same→same is not a
        // legal transition.
        let key2 = format!(
            "stage-{}-{}-awaiting_payment-ALT",
            job.job_id, "awaiting_payment"
        );
        assert!(job.advance_to(JobStage::AwaitingPayment, &key2).is_err());
    }

    #[test]
    fn test_refund_path() {
        let input = make_input();
        let mut job = Job::new(&input);

        let key1 = format!(
            "stage-{}-{}-awaiting_payment",
            job.job_id, "awaiting_payment"
        );
        job.advance_to(JobStage::AwaitingPayment, &key1).unwrap();

        let key2 = format!(
            "stage-{}-{}-paid_pending_fulfill",
            job.job_id, "paid_pending_fulfill"
        );
        job.advance_to(JobStage::PaidPendingFulfill, &key2).unwrap();

        let key3 = format!("stage-{}-{}-refunded", job.job_id, "refunded");
        job.advance_to(JobStage::Refunded, &key3).unwrap();

        assert!(job.stage.is_terminal());
        assert_eq!(job.stage, JobStage::Refunded);
    }
}
