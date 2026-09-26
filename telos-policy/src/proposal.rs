//! The agent principal and the action proposal under authorization.

use crate::dec::Dec;
use crate::types::{dec, Capability};

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct AgentContext {
    pub tenant_id: String,
    pub earned_budget_available: Dec,
    pub bootstrap_budget_remaining: Dec,
}

impl AgentContext {
    /// Spendable now: bootstrap remaining after the protected reserve is
    /// carved out, plus any earned budget already unlocked.
    pub fn available_budget(&self) -> Dec {
        let reserve = dec("10.00");
        let bootstrap_spendable = if self.bootstrap_budget_remaining > reserve {
            self.bootstrap_budget_remaining - reserve
        } else {
            Dec::ZERO
        };
        self.earned_budget_available + bootstrap_spendable
    }

    /// A caller with no real budget concept (e.g. syndesi's tool-call gate).
    /// Zero available budget is fine paired with `ActionProposal::zero_cost`,
    /// whose `estimated_cost_worst_case` is also zero (0 > 0 is false).
    pub fn no_budget(tenant_id: impl Into<String>) -> Self {
        Self {
            tenant_id: tenant_id.into(),
            earned_budget_available: Dec::ZERO,
            bootstrap_budget_remaining: Dec::ZERO,
        }
    }
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct ActionProposal {
    pub capability: Capability,
    pub purpose: String,
    pub estimated_cost_worst_case: Dec,
    pub lower_bound_profit: Dec,
    pub maximum_loss: Dec,
    pub protected_reserve: Dec,
    pub worst_case_cash_after: Dec,
    pub attribution_method: String,
    pub has_stop_conditions: bool,
    pub has_rollback: bool,
    pub counterparty_screened: bool,
    pub evidence_ids: Vec<String>,
}

impl ActionProposal {
    /// A trivially-passing proposal for callers with no real money/P&L
    /// concept (e.g. syndesi's tool-call gate under `UNLIMITED_JDM` +
    /// `DEFAULT_PERMIT_CEDAR`, which don't reference these fields at all).
    /// The P&L gate still runs unconditionally (it's generic Rust, not
    /// caller-configurable) — these defaults are chosen to always satisfy
    /// it (cost 0, profit > 0, reserve 0, screened, evidence attached), not
    /// to bypass it. Set `purpose`/`capability` to the caller's real values.
    pub fn zero_cost(purpose: impl Into<String>) -> Self {
        let purpose = purpose.into();
        Self {
            capability: Capability::read_only(&purpose),
            purpose,
            estimated_cost_worst_case: Dec::ZERO,
            lower_bound_profit: dec("0.01"),
            maximum_loss: Dec::ZERO,
            protected_reserve: Dec::ZERO,
            worst_case_cash_after: Dec::ZERO,
            attribution_method: "n/a".into(),
            has_stop_conditions: true,
            has_rollback: true,
            counterparty_screened: true,
            evidence_ids: vec!["non-money-caller".into()],
        }
    }
}

/// A coding-agent tool call under authorization — the `resource.name` + raw-string/`signature`
/// context-bag shape `default-permit.cedar`'s own header documents, and the "NOT YET WIRED" half
/// that closes: `PolicyEngine::authorize_tool_call` builds a real `cedar_policy::Context` from
/// this instead of `eval_cedar`'s hardcoded margin P&L fields.
///
/// A SEPARATE type from `ActionProposal`, not a 5th caller shape squeezed into it, for two
/// concrete reasons: (1) `Capability::read_only(name)` prefixes `"local.{name}"` — reusing it
/// would make `resource.name` read `"local.shell_command"`, not `"shell_command"`, silently
/// breaking every ported Cedar rule's `resource.name == "shell_command"` check; (2)
/// `ActionProposal`'s fields (cost/profit/attribution/rollback/…) have no meaning for a tool call
/// and forcing `zero_cost`-style defaults through them just to reach Cedar is indirection with no
/// payoff, since `authorize_tool_call` skips the ZEN/P&L layers entirely (a tool call has no $
/// concept — see this struct's own construction, no analog to `estimated_cost_worst_case` exists).
#[derive(Debug, Clone)]
pub struct ToolCallProposal {
    pub(crate) resource_name: &'static str,
    pub(crate) command: Option<String>,
    pub(crate) path: Option<String>,
    pub(crate) url: Option<String>,
    pub(crate) signature_categories: Vec<String>,
    pub(crate) signature_severity: i64,
}

impl ToolCallProposal {
    pub fn shell_command(command: impl Into<String>) -> Self {
        Self {
            resource_name: "shell_command",
            command: Some(command.into()),
            path: None,
            url: None,
            signature_categories: Vec::new(),
            signature_severity: 0,
        }
    }

    pub fn file_read(path: impl Into<String>) -> Self {
        Self::file_op("file_read", path)
    }
    pub fn file_write(path: impl Into<String>) -> Self {
        Self::file_op("file_write", path)
    }
    pub fn file_edit(path: impl Into<String>) -> Self {
        Self::file_op("file_edit", path)
    }
    pub fn file_delete(path: impl Into<String>) -> Self {
        Self::file_op("file_delete", path)
    }
    pub fn file_operation_result(path: impl Into<String>) -> Self {
        Self::file_op("file_operation_result", path)
    }

    fn file_op(resource_name: &'static str, path: impl Into<String>) -> Self {
        Self {
            resource_name,
            command: None,
            path: Some(path.into()),
            url: None,
            signature_categories: Vec::new(),
            signature_severity: 0,
        }
    }

    pub fn web_fetch(url: impl Into<String>) -> Self {
        Self {
            resource_name: "web_fetch",
            command: None,
            path: None,
            url: Some(url.into()),
            signature_categories: Vec::new(),
            signature_severity: 0,
        }
    }

    pub fn web_fetch_output(url: impl Into<String>) -> Self {
        Self {
            resource_name: "web_fetch_output",
            command: None,
            path: None,
            url: Some(url.into()),
            signature_categories: Vec::new(),
            signature_severity: 0,
        }
    }

    /// The ported `_prompt`-suffixed Cedar rules (`forbid-prompt-injection`, etc.) check only
    /// `context.signature.*` — Sondera's own `Prompt` action carries no raw-text context field
    /// these rules reference, so there is no raw string to accept here; call `.with_signature`
    /// with the result of scanning the prompt text yourself.
    pub fn prompt() -> Self {
        Self {
            resource_name: "prompt",
            command: None,
            path: None,
            url: None,
            signature_categories: Vec::new(),
            signature_severity: 0,
        }
    }

    /// Attach YARA-class signature findings (e.g. from `telos_signature::scan(text)`) — the
    /// `context.signature.categories`/`.severity` the 36 sangsec-backed ported rules check.
    #[must_use]
    pub fn with_signature(mut self, categories: Vec<String>, severity: i64) -> Self {
        self.signature_categories = categories;
        self.signature_severity = severity;
        self
    }
}
