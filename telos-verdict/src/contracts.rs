//! The six versioned records TASKS.md's T0 asks for. Each carries
//! task/session/tenant IDs, freshness/provenance, and timing where TASKS.md
//! requires it. See `crate` docs for the three-way "Verdict" name collision
//! before touching any type here that mentions a verdict/decision.

use serde::{Deserialize, Serialize};

// ─────────────────────────────────────────────────────────────────────────
// Observation
// ─────────────────────────────────────────────────────────────────────────

/// A sourced fact crossing into the system -- an MCP tool result, a file
/// read, a screen observation, a retrieved memory record. Field shape
/// matches the observation contract used across the stack (id/source/text/confidence/
/// created_at/expires_at) plus the session/tenant IDs TASKS.md's T0 spec
/// requires and the older version doesn't carry.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Observation {
    pub id: String,
    pub session_id: String,
    pub tenant_id: String,
    pub source: String,
    pub text: String,
    /// 0.0-1.0. For a deterministic source (an MCP call that succeeded) this
    /// is 1.0, not a guess -- confidence is for genuinely uncertain sources
    /// (a model-derived observation, a stale cache hit).
    pub confidence: f32,
    pub created_at: i64,
    pub expires_at: Option<i64>,
    pub provenance: String,
}

impl Observation {
    /// Build a real `Observation` from a real Conduit federated-MCP dispatch
    /// result (`conduit::federation::call_federated`'s return type). `None`
    /// (catalog miss) is a programmer error to call this with -- construct
    /// an `ActionReceipt` with `EffectStatus::Unsupported` instead; this
    /// constructor is for calls that actually reached an upstream.
    pub fn from_mcp_call(
        id: impl Into<String>,
        session_id: impl Into<String>,
        tenant_id: impl Into<String>,
        tool_name: &str,
        result: &Result<String, String>,
        created_at: i64,
    ) -> Self {
        let (text, confidence) = match result {
            Ok(body) => (body.clone(), 1.0),
            Err(e) => (format!("MCP call failed: {e}"), 0.0),
        };
        Observation {
            id: id.into(),
            session_id: session_id.into(),
            tenant_id: tenant_id.into(),
            source: format!("mcp:{tool_name}"),
            text,
            confidence,
            created_at,
            expires_at: None,
            provenance: "conduit::federation::call_federated".to_string(),
        }
    }
}

// ─────────────────────────────────────────────────────────────────────────
// CandidateAction -- wraps agent_loop::action::CodeAction, does not reinvent it
// ─────────────────────────────────────────────────────────────────────────

/// Serializable mirror of `agent_loop::action::CodeAction` (which does not
/// derive `Serialize`/`Deserialize` itself). Variant/field shape is a 1:1
/// copy, verified against the `agent-loop` crate action.rs directly --
/// this is the real candidate-action vocabulary already shipped and
/// consumed by the host, not a new one.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ActionSpec {
    Read {
        paths: Vec<String>,
    },
    Write {
        path: String,
        content: String,
    },
    Edit {
        path: String,
        old_string: String,
        new_string: String,
    },
    Glob {
        pattern: String,
        root: String,
    },
    Grep {
        pattern: String,
        include: Option<String>,
        root: String,
    },
    Bash {
        command: String,
    },
    Think {
        thought: String,
    },
}

impl From<&agent_loop::action::CodeAction> for ActionSpec {
    fn from(a: &agent_loop::action::CodeAction) -> Self {
        use agent_loop::action::CodeAction as CA;
        match a.clone() {
            CA::Read { paths } => ActionSpec::Read { paths },
            CA::Write { path, content } => ActionSpec::Write { path, content },
            CA::Edit {
                path,
                old_string,
                new_string,
            } => ActionSpec::Edit {
                path,
                old_string,
                new_string,
            },
            CA::Glob { pattern, root } => ActionSpec::Glob { pattern, root },
            CA::Grep {
                pattern,
                include,
                root,
            } => ActionSpec::Grep {
                pattern,
                include,
                root,
            },
            CA::Bash { command } => ActionSpec::Bash { command },
            CA::Think { thought } => ActionSpec::Think { thought },
        }
    }
}

impl From<ActionSpec> for agent_loop::action::CodeAction {
    fn from(a: ActionSpec) -> Self {
        use agent_loop::action::CodeAction as CA;
        match a {
            ActionSpec::Read { paths } => CA::Read { paths },
            ActionSpec::Write { path, content } => CA::Write { path, content },
            ActionSpec::Edit {
                path,
                old_string,
                new_string,
            } => CA::Edit {
                path,
                old_string,
                new_string,
            },
            ActionSpec::Glob { pattern, root } => CA::Glob { pattern, root },
            ActionSpec::Grep {
                pattern,
                include,
                root,
            } => CA::Grep {
                pattern,
                include,
                root,
            },
            ActionSpec::Bash { command } => CA::Bash { command },
            ActionSpec::Think { thought } => CA::Think { thought },
        }
    }
}

/// Where a candidate action came from -- SPEC-AGENT-DETERMINISM.md's own
/// escalation order (derive, then interpose, then a typed Verdict::Choice,
/// then a full model call), §§11.3-11.5.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ActionSource {
    /// `auto::derive` -- the answer followed necessarily from stated facts (§11.3).
    Derived,
    /// `auto::interpose` -- confirmed/corrected against a model at the tool boundary (§11.4).
    Interposed,
    /// This crate's `verdict::Choice` typed N-way decision.
    VerdictChoice,
    /// A full model call proposed it -- the floor, not the target.
    ModelProposed,
}

/// A bounded action under consideration. Wraps [`ActionSpec`] (the real
/// action vocabulary) with the provenance/precondition fields the raw enum
/// doesn't carry.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CandidateAction {
    pub id: String,
    pub session_id: String,
    pub tenant_id: String,
    pub action: ActionSpec,
    pub preconditions: Vec<String>,
    pub rationale: String,
    pub source: ActionSource,
}

impl CandidateAction {
    /// The real `agent_loop::action::CodeAction` this candidate maps onto --
    /// what `agent_loop::gate::dispatch_action` actually takes.
    pub fn to_code_action(&self) -> agent_loop::action::CodeAction {
        self.action.clone().into()
    }
}

// ─────────────────────────────────────────────────────────────────────────
// ContextBundle
// ─────────────────────────────────────────────────────────────────────────

/// One retrieved-and-selected piece of evidence inside a [`ContextBundle`],
/// carrying why it was selected (T3's own requirement: "why each record was
/// selected").
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct EvidenceItem {
    pub observation: Observation,
    pub source_id: String,
    pub version: u32,
    pub why_selected: String,
}

/// What T3's context-query adapter returns: bounded, ranked, source-backed
/// evidence for a task -- never instructions (retrieved text is data, not
/// authority, per TASKS.md T3).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ContextBundle {
    pub task_id: String,
    pub session_id: String,
    pub query: String,
    pub evidence: Vec<EvidenceItem>,
    pub token_budget: u32,
    pub tokens_used: u32,
}

// ─────────────────────────────────────────────────────────────────────────
// ActionReceipt -- wraps agent_loop::action::ActionResult / conduit's McpDispatch shape
// ─────────────────────────────────────────────────────────────────────────

/// The three-state shape `agent_loop::dispatch::McpDispatch::call` and
/// `conduit::agent_loop_dispatch::ConduitDispatch` already use
/// (`Option<Result<String, String>>`): catalog miss = unsupported, not a
/// fourth invented state. Any new dispatch path in this plan MUST map onto
/// this shape rather than adding a parallel one.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum EffectStatus {
    /// `None` -- no such tool in the catalog. Not an error; the caller falls
    /// through to its own native/local handling.
    Unsupported,
    /// `Some(Err(_))` -- the call reached an upstream and failed.
    Failed,
    /// `Some(Ok(_))` -- the call succeeded.
    Succeeded,
}

impl EffectStatus {
    pub fn from_dispatch<E>(result: &Option<Result<String, E>>) -> Self {
        match result {
            None => EffectStatus::Unsupported,
            Some(Err(_)) => EffectStatus::Failed,
            Some(Ok(_)) => EffectStatus::Succeeded,
        }
    }
}

/// What happened when a [`CandidateAction`] actually ran. Wraps the real,
/// already-shipped `agent_loop::action::ActionResult` (`{ok, data, error}`)
/// with the timing/provenance/session fields it doesn't carry.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ActionReceipt {
    pub id: String,
    pub session_id: String,
    pub tenant_id: String,
    pub action_id: String,
    pub effect_status: EffectStatus,
    pub data: String,
    pub error: Option<String>,
    pub preconditions_checked: Vec<String>,
    pub postconditions_checked: Vec<String>,
    pub started_at: i64,
    pub finished_at: i64,
    pub model_calls: u32,
    pub provenance: String,
}

impl ActionReceipt {
    /// Build a real `ActionReceipt` from a real Conduit federated-dispatch
    /// call (`Option<Result<String, McpError>>`-shaped; generic over the
    /// error type so it also accepts `ConduitDispatch`'s `String` errors).
    pub fn from_dispatch<E: std::fmt::Display>(
        id: impl Into<String>,
        action_id: impl Into<String>,
        result: &Option<Result<String, E>>,
        started_at: i64,
        finished_at: i64,
    ) -> Self {
        let effect_status = EffectStatus::from_dispatch(result);
        let (data, error) = match result {
            None => (
                String::new(),
                Some("no such tool in the federated catalog".to_string()),
            ),
            Some(Ok(body)) => (body.clone(), None),
            Some(Err(e)) => (String::new(), Some(e.to_string())),
        };
        ActionReceipt {
            id: id.into(),
            session_id: String::new(),
            tenant_id: String::new(),
            action_id: action_id.into(),
            effect_status,
            data,
            error,
            preconditions_checked: Vec::new(),
            postconditions_checked: Vec::new(),
            started_at,
            finished_at,
            model_calls: 0,
            provenance: "conduit::federation::call_federated".to_string(),
        }
    }
}

// ─────────────────────────────────────────────────────────────────────────
// Capability -- wraps autofold::artifact::Artifact/Registry + ratchet.rs
// ─────────────────────────────────────────────────────────────────────────

/// Serializable mirror of `autofold::contract::Verdict`
/// (`Pass / Fail{reasons} / Inconclusive{reason}`). NOT the same type as
/// `verdict::Verdict<T>` (Act/Review/Escalate) -- see crate docs. Mirrored
/// rather than imported so this crate doesn't need a direct `autofold`
/// dependency just to describe a capability's contract-check outcome.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ContractVerdict {
    Pass,
    Fail { reasons: Vec<String> },
    Inconclusive { reason: String },
}

/// A validated, promotable, reusable capability -- `autofold::
/// artifact::Artifact::seal` only succeeds on `Verdict::Pass`, so a
/// `Capability` with `contract_verdict != Pass` should not exist in a real
/// registry; this type can still represent one in transit (e.g. a rejected
/// recompile attempt, per `ratchet.rs`'s `rejected_recompile_count`) for
/// audit/eval purposes.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Capability {
    pub id: String,
    pub name: String,
    /// BLAKE3 content hash, matching `Artifact::content_hash`'s real scheme.
    pub content_hash: String,
    pub contract_verdict: ContractVerdict,
    pub version: u32,
    pub promoted_at: i64,
    /// How many recompile attempts were rejected (contract failed, prior
    /// version stayed active) before this version -- `ratchet.rs`'s real
    /// rejection counter, not a new metric.
    pub rejected_recompile_count: u32,
}

// ─────────────────────────────────────────────────────────────────────────
// EvaluationRow -- structurally enforces the workspace's own "three columns" rule
// ─────────────────────────────────────────────────────────────────────────

/// Which decision system produced a row -- README's bar #6's comparison set.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Selector {
    BaselineAgent,
    DeterministicRule,
    Verdict,
    Laya,
}

/// One evaluation result. Field shape is a direct, structural enforcement of
/// this workspace's own global rule ("every claim carries three columns:
/// quality, speed, baseline on the same held-out data. A number without a
/// baseline is a wish.") -- `baseline_quality`/`baseline_speed_ms` are not
/// optional, so a row cannot be constructed without them.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct EvaluationRow {
    pub task_id: String,
    pub selector: Selector,
    pub quality: f64,
    pub speed_ms: f64,
    pub baseline_selector: Selector,
    pub baseline_quality: f64,
    pub baseline_speed_ms: f64,
    pub model_calls: u32,
    pub input_tokens: Option<u64>,
    pub output_tokens: Option<u64>,
    pub reasoning_tokens: Option<u64>,
    pub retrieval_overhead_ms: Option<f64>,
    pub ram_bytes: Option<u64>,
    /// CLAUDE.md's own rule: "Synthetic numbers are labeled SYNTHETIC."
    /// `true` means every numeric field above is synthetic/placeholder, not
    /// measured -- callers MUST check this before reporting a row as evidence.
    pub synthetic: bool,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn action_spec_round_trips_through_code_action() {
        let original = agent_loop::action::CodeAction::Edit {
            path: "src/lib.rs".to_string(),
            old_string: "foo".to_string(),
            new_string: "bar".to_string(),
        };
        let spec = ActionSpec::from(&original);
        let back: agent_loop::action::CodeAction = spec.into();
        assert_eq!(original, back);
    }

    #[test]
    fn effect_status_matches_the_real_three_state_dispatch_shape() {
        let unsupported: Option<Result<String, String>> = None;
        let failed: Option<Result<String, String>> = Some(Err("boom".to_string()));
        let succeeded: Option<Result<String, String>> = Some(Ok("ok".to_string()));
        assert_eq!(
            EffectStatus::from_dispatch(&unsupported),
            EffectStatus::Unsupported
        );
        assert_eq!(EffectStatus::from_dispatch(&failed), EffectStatus::Failed);
        assert_eq!(
            EffectStatus::from_dispatch(&succeeded),
            EffectStatus::Succeeded
        );
    }

    #[test]
    fn evaluation_row_cannot_omit_a_baseline() {
        // Compile-time enforcement: this test exists to document the
        // invariant, since Rust has no way to assert "a field is
        // non-optional" at runtime beyond it simply not being an Option.
        let row = EvaluationRow {
            task_id: "t1".to_string(),
            selector: Selector::Verdict,
            quality: 0.9,
            speed_ms: 5.0,
            baseline_selector: Selector::BaselineAgent,
            baseline_quality: 0.85,
            baseline_speed_ms: 400.0,
            model_calls: 0,
            input_tokens: None,
            output_tokens: None,
            reasoning_tokens: None,
            retrieval_overhead_ms: None,
            ram_bytes: None,
            synthetic: true,
        };
        assert!(
            row.synthetic,
            "this row is illustrative, not measured -- must say so"
        );
    }
}
