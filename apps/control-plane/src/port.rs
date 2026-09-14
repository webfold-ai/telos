//! The Executor port: the only gateway for money movement.

use crate::receipt::ToolInvoked;
use margin_ledger::Dec;
use margin_policy::ActionProposal;
use serde::{Deserialize, Serialize};

/// What one execution produced.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExecutionReport {
    pub capability: String,
    /// Exact spend (rust_decimal, serialized as string).
    pub cost_usdc: Dec,
    pub status: String,
    pub idempotency_key: String,
    /// External reference (Arc tx hash, `0x…`) if the tool reported one.
    pub external_reference: Option<String>,
}

impl ExecutionReport {
    /// Schema-shaped `tools_invoked` entry for this execution.
    pub fn to_tool_invoked(&self, status: &str) -> ToolInvoked {
        ToolInvoked {
            capability: self.capability.clone(),
            // Receipt wire form: 2dp decimal string (planner's rounding band).
            cost_usdc: format!("{:.2}", self.cost_usdc.0),
            status: status.to_string(),
            idempotency_key: Some(self.idempotency_key.clone()),
        }
    }
}

/// The execution port. Production: arc-adapter (testnet keys only).
/// The control-plane calls `execute` only after full authorization, and
/// treats the result as *unverified* until `confirm` passes.
pub trait Executor {
    /// Attempt the authorized proposal. Must be idempotent per
    /// `idempotency_key`.
    fn execute(&mut self, proposal: &ActionProposal) -> ExecutionReport;
    /// Independently confirm the external reference exists (chain client,
    /// analytics, etc.). Tool success ≠ verification.
    fn confirm(&self, reference: &str) -> bool;
}

/// Result of one pass through the loop.
#[derive(Debug, Clone)]
pub enum Outcome {
    /// Authorized, executed, externally verified, posted, receipted.
    Executed {
        receipt: crate::receipt::DecisionReceipt,
        ledger_event_id: uuid::Uuid,
    },
    /// Money moved but could NOT be externally verified — compensated to net
    /// zero; receipt says rollback. Tool success ≠ verification.
    Failed {
        receipt: crate::receipt::DecisionReceipt,
        reason: String,
    },
    /// Refused before execution (planner or policy). No receipt — a
    /// non-action leaves no artifact.
    Refused {
        reason: String,
    },
}
