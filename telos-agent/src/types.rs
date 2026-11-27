//! I-W01-T0 — the types-only interface snapshot. FROZEN.
//!
//! These types are the wave contract (`docs/waves/w01-real-model-loop.md`):
//! after the T0 commit any change here is a wave violation. Additive payload
//! *fields* may only arrive through an explicit schema-version bump (W04 does
//! v0 → v1); the frozen surface is:
//!
//! - [`ApprovalMode`] (`Sovereign | Guarded | Plan`)
//! - [`Event`] / [`EventKind`] + payload structs (serde, explicit `v` field)
//! - [`ToolSpec`] (name, description, params schema, toolset)
//! - [`TurnInput`] (the one input union) and the [`Host`] boundary trait
//! - the tool-result append format ([`ToolResult::wire`]) and the CLI exit
//!   codes ([`exit`])
//!
//! No behavior lives here: derives, constructors and conversions only.

use serde::{Deserialize, Serialize};

/// Schema version of the session event log (`docs/ROADMAP.md` W01: the event
/// schema, the tool-result append format and the CLI exit codes are frozen
/// first and change only by explicit decision).
///
/// Version history (W04 bump, additive — v0 logs replay under v1 unchanged):
/// - **v0** (W01): `Event { v, seq, kind }`; `request` timing; JSONL replay.
/// - **v1** (W04): additive recovery fields — [`ResumeEvent`] (cross-run gap
///   reconstruction, `docs/DIAGNOSTICS.md` §1), [`InboxClaimed`] (write-ahead
///   inbox claim identity), and [`ForkedEvent`] (lineage); plus
///   [`SessionOutcome::Cancelled`]. No v0 field is removed or reinterpreted,
///   so a v0 line is read as v1 with only the version stamp upgraded.
pub const EVENT_SCHEMA_VERSION: u32 = 1;

/// CLI exit codes (frozen contract, consumed by `intent agent`).
///
/// - `0` — the run completed (`SessionFinished::Complete`), stdout carries the
///   final assistant message.
/// - `1` — the run failed (provider failure after retries, log failure, tool
///   pipeline failure); diagnostics on stderr.
/// - `2` — usage error (bad arguments, unreadable fixture/config).
/// - `130` — the run was cancelled by the user (`SessionOutcome::Cancelled`).
///   A user cancel is **not** a failure: Unix `128 + SIGINT`, no error
///   diagnostic, and the log still records `turn_finished reason=cancelled` /
///   `session_finished outcome=cancelled`, so the run is auditable.
pub mod exit {
    pub const OK: i32 = 0;
    pub const FAILURE: i32 = 1;
    pub const USAGE: i32 = 2;
    pub const CANCELLED: i32 = 130;
}

/// Approval modes, asserted at the execution boundary (the single dispatch
/// seam) — never inside the model loop.
///
/// [`ApprovalMode::Guarded`] is the default: it leads the enum and
/// [`ApprovalMode::default`] returns it, so an invocation that names no mode
/// lands on it through [`crate::approvals::mode_for_invocation`].
/// [`ApprovalMode::Sovereign`] is reachable only through an explicit
/// per-invocation choice ([`crate::approvals::NamedMode`]), which is not
/// recorded anywhere: it is no field of an event payload and no field of the
/// runtime `ModeProfile`, so a mode an earlier run chose has no representation
/// to be read back from. A session returning after a death re-enters `Guarded`
/// unless the resuming invocation names a mode, so no crash widens authority
/// (`docs/reviews/opencode-lifecycle-postmortem.md:178-181`).
///
/// The variant set and the three wire names are unchanged, so a v1 log reads
/// as it did.
///
/// - [`ApprovalMode::Guarded`] — default; read-only tools run, and a tool that
///   mutates state requires an approval this boundary does not have; it is
///   denied with a reason (data, not control flow).
/// - [`ApprovalMode::Sovereign`] — tools execute without prompting.
/// - [`ApprovalMode::Plan`] — no tool executes; every call is denied with a
///   plan-mode reason so the model can still produce a plan.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ApprovalMode {
    #[default]
    Guarded,
    Sovereign,
    Plan,
}

/// Which tool profile a session exposes. Modes are profiles of the one loop.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Toolset {
    Coding,
    Companion,
}

/// One tool as offered to the model. `params` is a canonical JSON-Schema
/// object; registration canonicalizes and sorts once (W05 folds this into the
/// frozen runtime snapshot) so the wire bytes are cache-stable.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ToolSpec {
    pub name: String,
    pub description: String,
    pub params: serde_json::Value,
    pub toolset: Toolset,
}

/// How dangerous a tool is. The approvals boundary decides on this plus the
/// mode; read-only tools run in every mode except [`ApprovalMode::Plan`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Danger {
    ReadOnly,
    Mutating,
}

/// A `tool_use` block from a model turn, exactly as it crosses into Intent.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ToolCall {
    pub call_id: String,
    pub name: String,
    pub args: serde_json::Value,
}

/// The single result for one [`ToolCall`] — the never-orphan invariant is that
/// every `tool_use` receives exactly one of these, across denial, retry and
/// cancellation.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ToolResult {
    pub call_id: String,
    pub ok: bool,
    pub output: String,
    pub error: Option<String>,
}

impl ToolResult {
    /// FROZEN tool-result append format: the message appended to the
    /// conversation for the next model call. Provider adapters translate this
    /// shape; the loop never formats tool output itself.
    pub fn wire(&self) -> serde_json::Value {
        let content = if self.ok {
            self.output.clone()
        } else {
            format!(
                "error: {}",
                self.error.as_deref().unwrap_or("unknown error")
            )
        };
        serde_json::json!({
            "role": "tool",
            "tool_call_id": self.call_id,
            "content": content,
        })
    }

    /// Construct the canonical result for a call that never executed (denied,
    /// cancelled, unknown tool). Still exactly one result per call.
    pub fn denied(call_id: &str, reason: &str) -> Self {
        Self {
            call_id: call_id.to_string(),
            ok: false,
            output: String::new(),
            error: Some(reason.to_string()),
        }
    }
}

/// The one input union (`docs/ARCHITECTURE.md` §11): a user message, a steer,
/// a child-session event, a model switch, a cancellation and a scheduled tick
/// all take the same path into the loop. Defined in `telos_core::turn` and
/// re-exported here so `telos_agent::types::TurnInput` is unchanged.
pub use telos_core::turn::TurnInput;

/// The one log-level vocabulary: `[log] level`'s own enum, defined in
/// `telos_core::settings::model` and re-exported here so a surface reaches the
/// level ladder through the agent's frozen type path. Its `Default` is the
/// schema default (`info`), so a run that names no level reads the configured
/// one rather than a second, drifting copy of it.
pub use telos_core::settings::model::LogLevel;

// ═══════════════════════════════════════════════
// Event schema v0 — payload structs
// ═══════════════════════════════════════════════

/// First event of every log: identifies the session configuration.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionStarted {
    pub session_id: String,
    pub model: String,
    pub approval: ApprovalMode,
    pub toolset: Toolset,
    /// The session's recorded name, set once at open from the operator's
    /// `--title`. `None` when none was named. Absence is omitted on the wire,
    /// so a `None` writes the same bytes a pre-field log carried and a log
    /// written before this field replays unchanged (`#[serde(default)]`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TurnStarted {
    pub turn: u64,
    pub input: TurnInput,
}

/// One assembled assistant message (reasoning already collapsed; deltas are a
/// provider concern and never enter the log).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AssistantMessage {
    pub turn: u64,
    pub content: String,
    /// First-class reasoning metadata; `None` when the provider emitted none.
    /// Absence is omitted on the wire and is never serialized as an empty body.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reasoning: Option<Reasoning>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ToolCallRequested {
    pub turn: u64,
    pub call_id: String,
    pub name: String,
    pub args: serde_json::Value,
}

/// The never-orphan event: exactly one per [`ToolCallRequested`] `call_id`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ToolResultAppended {
    pub turn: u64,
    pub call_id: String,
    pub ok: bool,
    pub output: String,
    pub error: Option<String>,
}

/// The reserved `call_id` namespace a LOOP-synthesised call is minted in.
///
/// A model mints ids from its own provider's scheme; the loop mints none. So an
/// id in this namespace is one the model cannot have chosen, and a reader tells
/// a settled exchange the model made from one the loop invented by the string
/// alone — with no schema change, so a v1 log replays unchanged.
pub const SYNTHETIC_CALL_ID_PREFIX: &str = "malformed-";

/// The reserved tool name a loop-synthesised [`ToolCallRequested`] carries. It
/// names no tool in any registry, so it cannot be read as a call the model made of
/// something it was offered.
pub const MALFORMED_CALL_TOOL_NAME: &str = "malformed_call";

/// The code prefix on a loop-synthesised result's `error`, so a reader learns why
/// the call failed without parsing prose.
pub const MALFORMED_CALL_ERROR_CODE: &str = "malformed_call";

/// Mint the `call_id` for one settled malformed call: the turn, the model call
/// that could not be assembled, and the turn's recovery ordinal. Fresh per
/// settlement, so no two synthetic calls share an id and none can collide with a
/// call the model made.
pub fn malformed_call_id(turn: u64, call: u64, recovery: u64) -> String {
    format!("{SYNTHETIC_CALL_ID_PREFIX}{turn}-{call}-{recovery}")
}

impl ToolResultAppended {
    /// Whether this row is a result the LOOP synthesised, not one a dispatch of a
    /// call the model asked for returned.
    ///
    /// Synthetic rows are filed under [`SYNTHETIC_CALL_ID_PREFIX`], so a consumer
    /// asks here instead of pattern-matching ids: an effect ledger or a scoreboard
    /// must not credit the model with an effect it never asked for, and must not
    /// have to know how the loop settled it.
    pub fn is_synthetic(&self) -> bool {
        self.call_id.starts_with(SYNTHETIC_CALL_ID_PREFIX)
    }
}

/// Why the seam refused a dispatch for want of the current deployment's
/// authority (W44). One arm per [`crate::host::AuthorityRefusal`], so the cause
/// a consumer reads is a closed set with no free-form string to pattern-match:
/// [`ApprovalDenied::reason`] is prose for a human and [`Self`] is the value a
/// surface branches on.
///
/// The arms mirror the refusal enum rather than re-naming it, and the mapping is
/// total — [`crate::seam`] is the only producer, so no cause is invented and none
/// is lost. `AxisRefused` carries [`telos_core::selection::Axis::label`] and the
/// verdict's `Debug` spelling, because neither [`Axis`](telos_core::selection::Axis)
/// nor [`AxisVerdict`](telos_core::selection::AxisVerdict) serializes.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AuthorityCause {
    /// The host names no current deployment.
    NoCurrentDeployment,
    /// A deployment is current and nothing authorised it.
    NoAuthority,
    /// The authority came from planning, which is never executable authority.
    PlanningEvidence,
    /// The authority was issued against a different epoch than the current one.
    EpochMismatch { authority: u64, current: u64 },
    /// The authority was issued against a different contract identity.
    ContractMismatch { authority: String, current: String },
    /// A hard axis is not an effective `Pass`.
    AxisRefused { axis: String, verdict: String },
}

/// A denial is data with a reason; the accompanying
/// [`EventKind::ToolResultAppended`] still carries the model-visible result.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ApprovalDenied {
    pub turn: u64,
    pub call_id: String,
    pub name: String,
    mode: ApprovalMode,
    pub reason: String,
    /// The typed cause, when the denial came from a gate that names one. Absent
    /// for a policy or approver denial, which names no cause beyond its rule, and
    /// absent on every row written before W44: the field defaults, so a v1 log
    /// without it replays unchanged.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cause: Option<AuthorityCause>,
}

impl ApprovalDenied {
    pub fn new(
        turn: u64,
        call_id: &str,
        name: &str,
        mode: ApprovalMode,
        reason: &str,
        cause: Option<AuthorityCause>,
    ) -> Self {
        Self {
            turn,
            call_id: call_id.to_string(),
            name: name.to_string(),
            mode,
            reason: reason.to_string(),
            cause,
        }
    }

    pub fn mode(&self) -> ApprovalMode {
        self.mode
    }
}

/// A retryable provider failure was classified and the request retried; the
/// partial stream is discarded before the retry (loop-visibility for the
/// single retry classifier).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct StreamRetry {
    pub turn: u64,
    pub attempt: u64,
    pub code: String,
}

/// Why a turn ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TurnFinish {
    Complete,
    Cancelled,
    Error,
    Cap,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TurnFinished {
    pub turn: u64,
    pub reason: TurnFinish,
}

/// How a session ended. `Cancelled` is the W04 `v0 → v1` mapping for a user
/// cancel: it MUST NOT surface as a failure (`docs/waves/w01-closure.md`,
/// deferred cancel→exit-code item). The CLI maps it to [`exit::CANCELLED`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SessionOutcome {
    Complete,
    Error,
    Cancelled,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionFinished {
    pub turns: u64,
    pub outcome: SessionOutcome,
}

/// Typed censor cause for durable truncation events.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CensorReason {
    WallClockDeadline,
    ModelCallCeiling,
    ManualCancel,
}

/// Durable censor event carrying the truncated turn and typed reason.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Censored {
    pub turn: u64,
    pub reason: CensorReason,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ErrorRaised {
    pub turn: u64,
    pub code: String,
    pub message: String,
}

/// Credential provenance (`provider=X source=Y`): the source used per request
/// is logged, and reading another application's credential store is explicit
/// opt-in.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProvenanceLogged {
    pub provider: String,
    pub source: String,
}

impl ProvenanceLogged {
    /// The normative spelling of the provenance line.
    pub fn line(&self) -> String {
        format!("provider={} source={}", self.provider, self.source)
    }
}

/// One model request's provider-measured timing (`docs/DIAGNOSTICS.md` §1/§2:
/// the `request` row). `ttft_ms` is request-send → first streamed token;
/// `stream_ms` is the total stream time. `None` is "unknown" — a missing
/// measurement MUST NOT be recorded as zero (DIAGNOSTICS §2.5).
///
/// Additive event KIND at W01 (the loop relays the provider's typed timing);
/// adding or changing payload *fields* still requires the W04 schema bump.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RequestEvent {
    pub turn: u64,
    /// The 1-based model-call ordinal within the turn. It is the read side's
    /// `(session, turn, attempt)` key, so it MUST be unique per model call
    /// (a multi-call tool turn would otherwise collide and replace its rows).
    /// Retries for one call keep the same `attempt`; `retries` counts them.
    pub attempt: u64,
    /// W20b additive fields (schema v1.1, additive on the wire):
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub provider: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    /// `sha256` over the ordered prompt block ids (W05 `prefix_hash`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub request_hash: Option<String>,
    /// Time the request waited before dispatch; absent when unmeasured
    /// (never a fabricated zero).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub queue_ms: Option<u64>,
    /// The request's declared prompt total (the pinned-tokenizer partition
    /// sum); absent makes the composition-sum check unable to fire.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prompt_tokens: Option<u64>,
    /// Retry count for this model call (0 on the first try).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub retries: Option<u64>,
    /// Why the attempt was abandoned without a response (typed provider/abort
    /// class); absent on a successful attempt.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub abort: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ttft_ms: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stream_ms: Option<u64>,
}

impl RequestEvent {
    /// A minimal timing-only request row (legacy/tests). The W20b fields stay
    /// absent — unknown, never zero.
    pub fn timing(turn: u64, attempt: u64, ttft_ms: Option<u64>, stream_ms: Option<u64>) -> Self {
        Self {
            turn,
            attempt,
            session: None,
            provider: None,
            model: None,
            request_hash: None,
            queue_ms: None,
            prompt_tokens: None,
            retries: None,
            abort: None,
            ttft_ms,
            stream_ms,
        }
    }
}

// ════════════════════════════════════════════════
// Additive payloads live in `crate::payloads` so this frozen interface file
// stays inside the 1200-line budget (gates.py `budget`). The `pub use` keeps
// every `telos_agent::types::*` path exactly as before.
// ════════════════════════════════════════════════
pub use crate::payloads::{
    EditEvent, FeedbackEvent, FeedbackSource, FleetLeaseEvent, FleetLeaseOutcome,
    FleetReceiptEvent, FleetRecordKind, FleetTaskEvent, ForkedEvent, GapDetector, GuardTripEvent,
    IdleClass, InboxClaimed, JobEvent, JobOp, NoteEvent, OutcomeClass, OutcomeEvent, OutcomePhase,
    PlanProposedEvent, Reasoning, ResumeEvent, SplitTag, SplitViolation, TaskCloseEvent, TaskId,
    TaskOpenEvent,
};

/// W20b: the loop-emission payloads (additive schema v1.1 kinds). Re-exported
/// here so the frozen `telos_agent::types::*` paths stay unchanged.
pub use crate::emission::events::{Cost, PromptBlockEvent, ResponseEvent};
pub use crate::emission::EmissionConfig;

// ═══════════════════════════════════════════════
// Event schema v1 — additive W26 stream payloads
// ═══════════════════════════════════════════════
//
// W26 adds the stream lifecycle *kinds* on top of W04's v1 record. The addition
// is additive on the wire: a v1 log without these kinds replays unchanged, and
// no W04 payload is reinterpreted. Streams are derived state — resume and fork
// reconstruct them by folding these events (`docs/ARCHITECTURE.md` §11).

/// Which kind of child a stream drives (`docs/study/design-synthesis-2026-09-25.md` §3).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StreamKind {
    Subagent,
    Task,
    EvalTrial,
}

/// The lifecycle state of a stream. `Orphaned` is a *recovery* verdict assigned
/// by resume/fork when a crash left a non-terminal stream; it is never a
/// completion and MUST NOT be reported as terminal.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StreamState {
    Queued,
    Running,
    Done,
    Failed,
    Cancelled,
    Orphaned,
}

impl StreamState {
    /// Terminal exactly at `Done`/`Failed`/`Cancelled`. `Orphaned` and the
    /// pre-terminal states are not terminal: exactly one terminal event per
    /// stream is the invariant that a resume must preserve.
    pub const fn is_terminal(self) -> bool {
        matches!(self, Self::Done | Self::Failed | Self::Cancelled)
    }
}

/// The four notification classes a child event can map to
/// (`docs/study/design-synthesis-2026-09-25.md` §3; `docs/DIAGNOSTICS.md` §1).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NotificationClass {
    /// Progress: observed, never injected.
    Silent,
    /// A done/failure summary, coalesced into one digest per window/boundary.
    Digest,
    /// A permission or budget *decision*: injected as a steer.
    Steer,
    /// A user or budget *breach*: surfaces immediately.
    Interrupt,
}

/// A stream was dispatched (`docs/DIAGNOSTICS.md` §1 `stream_dispatch`). The
/// `expect_us` is the optional W24 estimate for the child's duration; absence
/// is unknown, never zero.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StreamDispatch {
    pub stream: String,
    pub kind: StreamKind,
    /// The stream that dispatched this one. The main stream is named by
    /// `session` (a stream has no stream parent).
    pub parent: String,
    pub session: String,
    /// The dispatched stream's OWN session id — the session `spawn` created for
    /// this child (`tools::subagent::child_session_id`, recorded as the child's
    /// `session_started.session_id`), which is not `session`: `session` names
    /// the session that owns this stream record and `parent` the one that
    /// dispatched it. An address a child is reachable at is this id.
    ///
    /// `None` is unknown, never the parent's: a v1 record written before this
    /// field existed carries no child session, and a surface then refuses the
    /// address rather than pointing a steer or a cancel at the parent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub child_session: Option<String>,
    pub prompt: String,
    pub model: String,
    pub tools: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub budget: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expect_us: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub worktree: Option<String>,
}

/// A stream changed lifecycle state (`docs/DIAGNOSTICS.md` §1 `stream_state`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StreamStateEvent {
    pub stream: String,
    pub state: StreamState,
    pub parent: String,
    pub session: String,
}

/// A stream reached its single terminal result (`docs/DIAGNOSTICS.md` §1
/// `stream_result`). Exactly one per stream.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StreamResultEvent {
    pub stream: String,
    pub ok: bool,
    pub output: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    pub parent: String,
    pub session: String,
}

/// A stream was cancelled (`docs/DIAGNOSTICS.md` §1 `stream_cancel`). Cancel is
/// accepted-then-settled: this event records the acceptance, and the stream's
/// single terminal `stream_result` still follows (`docs/ARCHITECTURE.md` §11).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StreamCancelEvent {
    pub stream: String,
    pub reason: String,
    pub parent: String,
    pub session: String,
}

/// D8: `task_wait` charged to the parent's deadline. `behind` lists the streams
/// still outstanding when the wait returned; `waited_us` is the monotonic time
/// the parent spent blocked (`docs/EVOLVER.md` D8).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StreamWaitEvent {
    pub behind: Vec<String>,
    pub waited_us: i64,
    pub parent: String,
    pub session: String,
}

/// A coalesced child summary (`docs/DIAGNOSTICS.md` §1 `digest`). `count` is the
/// number of child events folded into this one line; the span is monotonic.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DigestEvent {
    pub parent: String,
    pub session: String,
    pub class: NotificationClass,
    pub count: u32,
    pub first_mono_us: i64,
    pub last_mono_us: i64,
}

// ═══════════════════════════════════════════════
// Resume authorization — INT-LC-T3's durable author row
// ═══════════════════════════════════════════════

/// A named actor authorized driving ONE write-ahead inbox claim
/// (`docs/reviews/opencode-lifecycle-postmortem.md` §3 rule 2). Recovery is not
/// continuation: a claim inherited unacked from a dead process is a proposal,
/// and only a recorded authorization releases it.
///
/// `claim_seq` is the `seq` of the `inbox_claimed` row this names, and it is
/// what keeps the authorization attached to the claim a turn would actually
/// consume. `eventlog::pair_claims` pairs a `TurnStarted` with a claim
/// POSITIONALLY over inputs, never by claim id: with two unacked claims
/// carrying the same text the next matching ack settles the earlier one. An
/// authorization keyed on the claim id alone would release the later claim —
/// one the turn never consumes — so both fields are required and the reader
/// re-checks the position against the record.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ResumeAuthorized {
    /// The write-ahead claim id this authorization names.
    pub claim_id: String,
    /// The `seq` of the `inbox_claimed` row named by `claim_id`.
    pub claim_seq: u64,
    /// Who authorized it — the invocation or the named policy. Never empty.
    pub author: String,
    /// The reason recorded with the decision.
    pub reason: String,
}

// ═══════════════════════════════════════════════
// Event schema v1 — additive W05 prefix-compaction payloads
// ═══════════════════════════════════════════════
//
// W05 adds three *kinds* on top of v1 (additive on the wire, like W26): a v1
// log without them replays unchanged and no existing payload is
// reinterpreted. The payloads live beside the prompt machinery that produces
// them (`crate::prompt::events`) and are re-exported here so the frozen
// `telos_agent::types::*` paths are unchanged for W20.
pub use crate::prompt::events::{
    CompactionEvent, CompactionStrategy, CompactionTrigger, CurationSkipReason,
    MemoryCurationSkipped, ToolRetentionEvent,
};

/// A foreign harness's session, imported with its provenance intact.
///
/// **Additive kind (schema v1, no version bump).** A session that happened under pi, Claude Code or
/// opencode did not happen under telos's supervision, so its turns are not telos events and must
/// not be replayed as if they were. This event says what was imported, from which bytes, and how
/// many records it carried — the digest chain then commits to that claim like any other, while the
/// foreign words stay in the canonical transcript (`telos-session`), referenced by `source_sha256`
/// and `canonical_sha256`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ForeignSessionImported {
    /// `pi` | `claude-code` | `opencode`
    pub source: String,
    /// The file (or opencode session directory) the records came from.
    pub source_path: String,
    /// sha256 of the exact bytes read — the provenance the chain commits to.
    pub source_sha256: String,
    /// The session id in the source harness's own id space.
    pub session: String,
    /// How many canonical records the import produced.
    pub records: u64,
    /// The first and last record timestamps, when the store carries them.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub first_ts: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub last_ts: String,
    /// sha256 of the canonical transcript this event points at.
    pub canonical_sha256: String,
}

/// The event union. Internally tagged (`type`), carried inside [`Event`] with
/// the explicit schema version `v` and the sequence number `seq`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum EventKind {
    SessionStarted(SessionStarted),
    TurnStarted(TurnStarted),
    AssistantMessage(AssistantMessage),
    ToolCallRequested(ToolCallRequested),
    ToolResultAppended(ToolResultAppended),
    ApprovalDenied(ApprovalDenied),
    StreamRetry(StreamRetry),
    TurnFinished(TurnFinished),
    SessionFinished(SessionFinished),
    ErrorRaised(ErrorRaised),
    ProvenanceLogged(ProvenanceLogged),
    Request(Box<RequestEvent>),
    Resume(ResumeEvent),
    InboxClaimed(InboxClaimed),
    /// INT-LC-T3: a named author released one recovered claim for a drive
    /// (`docs/reviews/opencode-lifecycle-postmortem.md` §3 rule 2). **Additive
    /// kind (schema v1, no version bump):** a v1 log without it replays
    /// unchanged and no existing payload is reinterpreted. Boxed so the additive
    /// payload does not enlarge every `Event` value (the W26/W31 pattern).
    ResumeAuthorized(Box<ResumeAuthorized>),
    Forked(ForkedEvent),
    /// W24: opens every run with the clock origins and the named monotonic
    /// source (`docs/DIAGNOSTICS.md` §1 `clock_anchor`). MUST be the first event.
    ClockAnchor(telos_core::clock::ClockAnchor),
    /// W24: a recorded clock discontinuity (`docs/DIAGNOSTICS.md` §1
    /// `clock_step`). Emitting it MUST NOT reorder the log.
    ClockStep(telos_core::clock::ClockStep),
    /// W24: the paired task boundary open (`docs/study/comparison-protocol.md`
    /// §2.1). The common `task_id` field carries the same identity.
    TaskOpen(TaskOpenEvent),
    /// W24: the paired task boundary close.
    TaskClose(TaskCloseEvent),
    /// W26: a child stream was dispatched (through the single seam). Boxed so
    /// the additive payload does not enlarge every `Event` value.
    StreamDispatch(Box<StreamDispatch>),
    /// W26: a child stream changed lifecycle state.
    StreamState(StreamStateEvent),
    /// W26: a child stream reached its single terminal result.
    StreamResult(StreamResultEvent),
    /// W26: a child stream's cancellation was accepted.
    StreamCancel(StreamCancelEvent),
    /// W26/D8: a `task_wait` was charged to the parent's deadline.
    StreamWait(StreamWaitEvent),
    /// W26/T4: a coalesced child summary.
    Digest(DigestEvent),
    /// W25: a model switch admitted at a step boundary (one admission path),
    /// carrying old/new/reason and the labelled counterfactual break price when
    /// the prefix changed (`docs/DIAGNOSTICS.md` §1 `model_switch`).
    ///
    /// **W25 additive kind (schema v1.1, no version bump).** Additive on the
    /// wire like W24's clock triad and W26's stream kinds: a v1 log without it
    /// replays unchanged and no existing payload is reinterpreted. The version
    /// stamp is shared by the whole union, so an additive kind does not bump it.
    ModelSwitch(crate::model_switch::ModelSwitchEvent),
    /// W05: a compaction boundary marker (the single sanctioned cache break).
    Compaction(CompactionEvent),
    /// W05: the memory-curation pass was absent or over budget.
    MemoryCurationSkipped(MemoryCurationSkipped),
    /// W05: a mid-turn tool-set change was observed with the prefix retained.
    ToolRetention(ToolRetentionEvent),
    /// A foreign harness session was imported (see [`ForeignSessionImported`]): the
    /// provenance row, not the foreign turns themselves.
    ForeignSessionImported(ForeignSessionImported),
    /// W27/T1: a generic `Started`/`Finished` outcome row for a component with
    /// no specific event kind.
    Outcome(OutcomeEvent),
    /// W27/T1: a measured feedback signal with its disjoint split tag.
    Feedback(FeedbackEvent),
    /// W27/T5: a guard-trip cut-in carrying `rule`/`target`/`grant_window`.
    GuardTrip(GuardTripEvent),
    /// W27/T5: a plan cut-in carrying `rule`/`target`/`grant_window`.
    PlanProposed(PlanProposedEvent),
    /// W27/T6: a declared duration estimate (`docs/DIAGNOSTICS.md` §1
    /// `estimate`). Reuses the W24 calibration [`telos_core::calibration::Estimate`].
    Estimate(telos_core::calibration::Estimate),
    /// W27/T6: a measured actual (`docs/DIAGNOSTICS.md` §1 `actual`). Reuses the
    /// W24 calibration [`telos_core::calibration::Actual`]; a missing estimate
    /// pairs as unknown, never zero.
    Actual(telos_core::calibration::Actual),
    /// W31/T7: a `notes` tool operation over the append-only note store
    /// (`design/documents-design.md` §6.3). **Additive kind (schema v1, no
    /// version bump):** a v1 log without it replays unchanged. Boxed so the
    /// additive payload does not enlarge every `Event` value (the W26 pattern).
    Note(Box<NoteEvent>),
    /// W31/T6: an editor save with before/after content hashes. **Additive kind
    /// (schema v1, no version bump):** a v1 log without it replays unchanged.
    Edit(EditEvent),
    /// W20b/T3: one attributed prompt block (`docs/DIAGNOSTICS.md` §1
    /// `prompt_block`). Additive schema v1.1 kind. Boxed so the payload does
    /// not enlarge every `Event` value.
    PromptBlock(Box<PromptBlockEvent>),
    /// W20b/T4: one `response` row with provider-reported usage and cost.
    /// Additive schema v1.1 kind.
    Response(Box<ResponseEvent>),
    /// W09/T3: one scheduler job lifecycle row (`submit`/`remove`/`start`/
    /// `finish`/`requeue`). **Additive kind (schema v1, no version bump):** a
    /// v1 log without it replays unchanged. Boxed so the additive payload does
    /// not enlarge every `Event` value (the W26 pattern).
    Job(Box<JobEvent>),
    /// INTENT-SUP-W2-T1: a fleet supervisor launch request — the task, the
    /// lease generation reserved for it and the paths that generation owns.
    /// Written BEFORE the launch is called, so the durable record shows the
    /// reservation existing before any writer did. **Additive kind (schema v1,
    /// no version bump):** a v1 log without it replays unchanged. Boxed so the
    /// payload does not enlarge every `Event` value (the W26/W31 pattern).
    FleetTask(Box<FleetTaskEvent>),
    /// INTENT-SUP-W2-T1: the outcome of that launch — `taken` or `refused` with
    /// the closed-set cause. Additive schema v1, boxed (see [`EventKind::FleetTask`]).
    FleetLease(Box<FleetLeaseEvent>),
    /// INTENT-SUP-W2-T1: a launch's receipt or its blocker. Additive schema v1,
    /// boxed (see [`EventKind::FleetTask`]).
    FleetReceipt(Box<FleetReceiptEvent>),
    Memory(Box<crate::memory::events::MemoryEvent>),
    MemoryUse(Box<crate::memory::events::MemoryUseEvent>),
    MemoryCurated(Box<crate::memory::events::MemoryCuratedEvent>),
    MemoryHygiene(Box<crate::memory::events::MemoryHygieneEvent>),
    /// W25: an eval marker recording an eval job holder `{pid, job_id, opened_at}`
    /// on a long-lived shared record.
    EvalMarker(crate::model_switch::EvalMarkerEvent),
    /// W25: receipt of reclaiming a stale eval marker from a dead process.
    EvalReclaim(crate::model_switch::EvalReclaimEvent),
    /// W25: clean release of an eval marker on a shared record.
    EvalClosed(crate::model_switch::EvalClosedEvent),
    /// D12: durable censor event carrying turn and typed cause.
    #[serde(rename = "censor")]
    Censored(Censored),
}

impl EventKind {
    /// The `type` tag this event serializes with.
    pub fn tag(&self) -> &'static str {
        match self {
            EventKind::SessionStarted(_) => "session_started",
            EventKind::TurnStarted(_) => "turn_started",
            EventKind::AssistantMessage(_) => "assistant_message",
            EventKind::ToolCallRequested(_) => "tool_call_requested",
            EventKind::ToolResultAppended(_) => "tool_result_appended",
            EventKind::ApprovalDenied(_) => "approval_denied",
            EventKind::StreamRetry(_) => "stream_retry",
            EventKind::TurnFinished(_) => "turn_finished",
            EventKind::SessionFinished(_) => "session_finished",
            EventKind::ErrorRaised(_) => "error_raised",
            EventKind::ProvenanceLogged(_) => "provenance_logged",
            EventKind::Request(_) => "request",
            EventKind::Resume(_) => "resume",
            EventKind::InboxClaimed(_) => "inbox_claimed",
            EventKind::ResumeAuthorized(_) => "resume_authorized",
            EventKind::Forked(_) => "forked",
            EventKind::ClockAnchor(_) => "clock_anchor",
            EventKind::ClockStep(_) => "clock_step",
            EventKind::TaskOpen(_) => "task_open",
            EventKind::TaskClose(_) => "task_close",
            EventKind::StreamDispatch(_) => "stream_dispatch",
            EventKind::StreamState(_) => "stream_state",
            EventKind::StreamResult(_) => "stream_result",
            EventKind::StreamCancel(_) => "stream_cancel",
            EventKind::StreamWait(_) => "stream_wait",
            EventKind::Digest(_) => "digest",
            EventKind::ModelSwitch(_) => "model_switch",
            EventKind::Compaction(_) => "compaction",
            EventKind::MemoryCurationSkipped(_) => "memory_curation_skipped",
            EventKind::ToolRetention(_) => "tool_retention",
            EventKind::ForeignSessionImported(_) => "foreign_session_imported",
            EventKind::Outcome(_) => "outcome",
            EventKind::Feedback(_) => "feedback",
            EventKind::GuardTrip(_) => "guard_trip",
            EventKind::PlanProposed(_) => "plan_proposed",
            EventKind::Estimate(_) => "estimate",
            EventKind::Actual(_) => "actual",
            EventKind::Note(_) => "note",
            EventKind::Edit(_) => "edit",
            EventKind::PromptBlock(_) => "prompt_block",
            EventKind::Response(_) => "response",
            EventKind::Job(_) => "job",
            EventKind::FleetTask(_) => "fleet_task",
            EventKind::FleetLease(_) => "fleet_lease",
            EventKind::FleetReceipt(_) => "fleet_receipt",
            EventKind::Memory(_) => "memory",
            EventKind::MemoryUse(_) => "memory_use",
            EventKind::MemoryCurated(_) => "memory_curated",
            EventKind::MemoryHygiene(_) => "memory_hygiene",
            EventKind::EvalMarker(_) => "eval_marker",
            EventKind::EvalReclaim(_) => "eval_reclaim",
            EventKind::EvalClosed(_) => "eval_closed",
            EventKind::Censored(_) => "censor",
        }
    }
}

/// One durable session event: versioned, sequenced, typed. JSONL logs carry
/// one `Event` per line; `v` is [`EVENT_SCHEMA_VERSION`] on write and is
/// checked on replay.
///
/// **W24 additive clock triad (schema v1.1, no version bump).** The three clock
/// quantities are *sampled together* and attached to every event by the append
/// seam (`docs/ARCHITECTURE.md` §10). When a measurement is missing the field
/// is `None` and is omitted from the wire — never serialized as `0` (unknown ≠
/// zero, `docs/DIAGNOSTICS.md` §2.5). A v0/v1 line without them replays
/// unchanged.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Event {
    pub v: u32,
    pub seq: u64,
    /// W24/common: per-run anchored monotonic microseconds. The ONLY source of
    /// in-run durations.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mono_us: Option<i64>,
    /// W24/common: boot-relative monotonic microseconds (cross-run active time
    /// within one `boot_id`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub boot_us: Option<i64>,
    /// W24/common: wall clock milliseconds; display and offline reconstruction
    /// only, never an in-run duration.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wall_unix_ms: Option<i64>,
    /// W24/common: the open task's identity. `None` means no task is open (not
    /// task zero). W27's `Started`/`Finished` pairs carry the same id so per-task
    /// coverage is assertable (`docs/study/comparison-protocol.md` §5.3).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub task_id: Option<TaskId>,
    #[serde(flatten)]
    pub kind: EventKind,
}

impl Event {
    pub fn new(seq: u64, kind: EventKind) -> Self {
        Self {
            v: EVENT_SCHEMA_VERSION,
            seq,
            mono_us: None,
            boot_us: None,
            wall_unix_ms: None,
            task_id: None,
            kind,
        }
    }

    /// Attach the sampled clock triad (the append seam's normal path).
    pub fn with_clock(seq: u64, kind: EventKind, triad: telos_core::clock::ClockTriad) -> Self {
        Self::with_context(seq, kind, Some(triad), None)
    }

    /// Attach the sampled triad and the open task identity.
    pub fn with_context(
        seq: u64,
        kind: EventKind,
        triad: Option<telos_core::clock::ClockTriad>,
        task_id: Option<TaskId>,
    ) -> Self {
        Self {
            v: EVENT_SCHEMA_VERSION,
            seq,
            mono_us: triad.map(|t| t.mono_us),
            boot_us: triad.map(|t| t.boot_us),
            wall_unix_ms: triad.map(|t| t.wall_unix_ms),
            task_id,
            kind,
        }
    }

    /// The triad, if this event was sampled with one. `None` is unknown, not
    /// zero: callers MUST NOT substitute `0`.
    pub fn triad(&self) -> Option<telos_core::clock::ClockTriad> {
        match (self.mono_us, self.boot_us, self.wall_unix_ms) {
            (Some(mono_us), Some(boot_us), Some(wall_unix_ms)) => Some(
                telos_core::clock::ClockTriad::new(mono_us, boot_us, wall_unix_ms),
            ),
            _ => None,
        }
    }
}

// ═══════════════════════════════════════════════
// Errors and the host boundary
// ═══════════════════════════════════════════════

/// Typed errors for library paths (no `unwrap`/`expect` on library paths;
/// errors are surfaced, never stringly typed at the boundary).
#[derive(Debug)]
pub enum AgentError {
    /// Bad invocation or configuration (CLI maps this to `exit::USAGE`).
    Usage(String),
    /// Provider failed and the single retry classifier says stop.
    Provider { code: String, message: String },
    /// The durable log could not be written or is corrupt beyond a torn tail.
    Log(String),
    /// I/O underneath the harness.
    Io(String),
    /// Cancellation reached a hard boundary.
    Cancelled(String),
    /// A tool call referenced a tool not in the session's toolset.
    UnknownTool { name: String },
}

// `AgentError`'s Display / Error / From<io::Error> impls live in `agent_error.rs`
// (kept out of this frozen wire-types file for the 1200-line cap).

/// The host boundary: everything the one loop needs from its embedding.
///
/// The loop reaches the world exclusively through this trait, and every tool
/// call crosses the single dispatch seam (`validate → policy → execute →
/// record`), which is the free function `dispatch` built on this trait in T2.
/// [`Host::execute`] is the raw executor BELOW the seam — only the seam may
/// call it; the single-dispatch gate confines every `ToolRunner` call to the one
/// private funnel `run_tool_once` in `host.rs` (counted, not file-whitelisted).
pub trait Host {
    /// The approval mode in force; asserted at the execution boundary.
    fn approval_mode(&self) -> ApprovalMode;
    /// The tool profile this session exposes.
    fn toolset(&self) -> Toolset;
    /// The frozen tool list offered to the model, in registration order.
    fn tool_specs(&self) -> &[ToolSpec];
    /// Cancellation is accepted-then-settled: the seam polls this only at
    /// step boundaries (before each dispatch), never mid-tool.
    fn cancelled(&self) -> bool;
    /// Append one event to the durable session log; assigns `seq` and returns
    /// the persisted [`Event`].
    fn append(&mut self, kind: EventKind) -> Result<Event, AgentError>;
    /// Raw execution of one resolved call (below the approval boundary).
    /// Never called by the loop directly — `dispatch` is the only path.
    fn execute(&mut self, call: &ToolCall) -> ToolResult;
    /// W27: set the open task identity stamped on subsequent events. `None` is
    /// "no task open", never task zero. The default is a no-op so hosts that do
    /// not carry task identity keep working; [`crate::SessionHost`] overrides it
    /// to stamp the log.
    fn set_task(&mut self, _task_id: Option<TaskId>) {}

    /// The durable events appended so far, in log order: W27 seeds the task fold
    /// from this prefix on resume, and W25 consumes a recorded `model_switch`
    /// from the record rather than a caller field. Empty by default, so an
    /// ephemeral host still drives the loop (which falls back to its configured
    /// model).
    fn events(&self) -> &[Event] {
        &[]
    }

    /// W10: the canonical live memory block, when this host carries a memory
    /// store. The default is `None` (no memory): the loop then compacts without
    /// a memory block and curation reports `memory_curation_skipped` (absent),
    /// never a fabricated empty block. [`crate::SessionHost`] overrides it.
    fn memory_block(&self) -> Option<Vec<u8>> {
        None
    }

    /// W10: the append-only memory store for this host, when it has one. The
    /// default is `None` (curation is absent, reported as a skip). This is the
    /// one place the loop obtains the store, so curation and the prompt block
    /// agree about which store is live.
    fn memory_store(&self) -> Option<telos_core::memory::MemoryStore> {
        None
    }

    /// W03b: poll any pending steer text delivered mid-turn at a step boundary.
    fn poll_steer(&mut self) -> Option<String> {
        None
    }

    /// W03b T6: the canonical live instructions block, discovered from AGENTS.md / CLAUDE.md.
    /// Default is `None`. [`crate::SessionHost`] overrides it.
    fn instructions_block(&self) -> Option<Vec<u8>> {
        None
    }

    /// G2-T2b: the operator this host carries, when it has one — the approver
    /// handle a production route hands to [`crate::seam::dispatch_gated`].
    ///
    /// The default is `None` (no operator attached), and that is what keeps every
    /// other [`Host`] fail-closed: a route that consults this answers `None` and
    /// takes [`crate::seam::dispatch`], which supplies [`NoApprover`](crate::approvals::NoApprover)
    /// and denies every asked call. Attachment is therefore explicit and per
    /// host, never inferred from a type; [`crate::SessionHost`] overrides it.
    fn operator(&self) -> Option<crate::host::OperatorApprover> {
        None
    }

    /// INTENT-W44: the deployment this host currently runs under, and nothing
    /// else. `None` — the default — is what makes the seam's authority gate
    /// ([`crate::seam::check_current_authority`]) refuse every dispatch, so a host
    /// that installs no deployment cannot execute in any mode, with or without an
    /// operator, and no approval default substitutes for it.
    /// [`crate::SessionHost`] overrides it.
    fn current_deployment(&self) -> Option<crate::host::CurrentDeployment> {
        None
    }

    /// INTENT-W44: the current deployment's authority, or `None` when none is
    /// installed. Read from the host, never from the event log: a plan, a
    /// `guard_trip` or any other recorded row is evidence, and evidence is not
    /// executable authority (D18). The default `None` refuses.
    fn deployment_authority(&self) -> Option<&crate::host::DeploymentAuthority> {
        None
    }

    /// The censor reason when cancelled, if known.
    fn cancellation_reason(&self) -> Option<CensorReason> {
        if self.cancelled() {
            Some(CensorReason::ManualCancel)
        } else {
            None
        }
    }
}

#[cfg(test)]
#[path = "types_tests.rs"]
mod tests;
