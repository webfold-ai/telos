//! The one model-driven loop (T2). A typed state machine per turn — no
//! `while(true)` + booleans (`docs/ARCHITECTURE.md` principle 2) — driving
//! any [`ChatProvider`] through the single dispatch seam. Provider quirks
//! (SSE framing, retry classification, auth) live below the provider trait;
//! the loop speaks only requests, responses and typed errors.

// The prior-turn context seed is a sibling module declared here, so `lib.rs`
// does not change and no call site moves. The `mod` path is spelled out for the
// reason `host.rs` spells out its two: a child `mod` inside a `#[path]`-included
// parent resolves against the included file's directory rather than against its
// own name, and `model_loop/prior_turns.rs` is the same path either way. Every
// public item is re-exported below, so `model_loop::project_prior_turns`,
// `model_loop::project_continuation` and `model_loop::PRIOR_TURN_MESSAGE_CAP`
// resolve exactly as before.
#[path = "model_loop/prior_turns.rs"]
mod prior_turns;

pub use prior_turns::{
    project_continuation, project_prior_turns, CONTINUATION_MESSAGE_CAP, CONTINUATION_QUOTE_CHARS,
    CONTINUATION_STATE_BYTES, PRIOR_TURN_MESSAGE_CAP,
};

// The compaction boundary walk is a third sibling, declared here for the same
// reason `prior_turns` above is: `lib.rs` does not change and no call site
// moves. What moved is one decision — compact a prompt over the derived
// threshold toward half of it, then curate memory and report hygiene at the
// boundary — plus the rewrite engine the ladder drives and the clock its
// receipts are stamped from. What stayed here is the wiring: the two step
// boundaries that call the walk and the state machine that interleaves them.
#[path = "model_loop/compaction.rs"]
mod compaction;

use compaction::compact_and_curate;

// The context window the threshold is DERIVED from: the bare constant is gone.
mod window;

// The result-witness check on a `Complete` settlement is a fourth sibling.
#[path = "model_loop/completion.rs"]
pub mod completion;

pub use completion::{admit_complete, CompletionWitness, EmptyCompletion, EMPTY_COMPLETION};

// The provider-failure settlement is a fifth sibling, declared for the reason
// `prior_turns` above is: a `Malformed` call must not end the turn.
#[path = "model_loop/recovery.rs"]
mod recovery;

use recovery::{settle_provider_failure, Failure};

use std::time::Instant;

use crate::emission::{projection::project_with_instructions_and_memory, EmissionConfig, Emitter};
use crate::host::progress::{CoalescingSink, PROGRESS_COALESCE_BYTES};
use crate::model_switch::POLICY_ROLE;
use crate::orchestrate::tasks;
use crate::providers::retry::{self, RetryDecision};
use crate::providers::{
    ChatProvider, ProgressBody, ProgressScope, ProgressSink, ProviderProgress, TurnRequest,
    TurnResponse, WireMessage, WireToolCall,
};
use crate::seam;
use crate::types::{
    AgentError, AssistantMessage, CensorReason, Censored, Event, EventKind, Host, OutcomeClass,
    OutcomeEvent, OutcomePhase, SessionFinished, SessionOutcome, StreamRetry, ToolCall, ToolResult,
    TurnFinish, TurnFinished, TurnInput, TurnStarted,
};
use telos_core::calibration::{Actual, Estimate, EstimateSource};
use telos_core::clock::task::TaskTracker;
use telos_core::clock::ClockTriad;

/// Loop caps. Retries are decided by the single classifier; `max_retries`
/// bounds how many times the loop may obey it per model call.
#[derive(Clone, Copy, Debug)]
pub struct LoopLimits {
    pub max_model_calls: usize,
    pub max_retries: u64,
    pub wall_clock_deadline: Option<Instant>,
}

impl Default for LoopLimits {
    fn default() -> Self {
        Self {
            // The parent session is the locus of control: it ends when the
            // operator stops it, or at a DECLARED deadline/budget — never at an
            // arbitrary round-trip count. A model-call ceiling belongs to BOUNDED
            // work (a subagent task, an eval trial, a fleet worker), each of which
            // declares its own allowance. `INTENT_MAX_MODEL_CALLS` may still
            // declare one for a lane that wants it; unset means unbounded.
            max_model_calls: usize::MAX,
            max_retries: 2,
            wall_clock_deadline: None,
        }
    }
}

impl LoopLimits {
    /// The caps for a real run: `INTENT_MAX_MODEL_CALLS` (default unbounded — the
    /// parent runs until the operator stops it; a bounded lane sets it) and
    /// `INTENT_MAX_RETRIES` (default 2). A value that does not parse is ignored —
    /// the caps are not a contract surface, and a mis-set env var must not fail a
    /// run that would otherwise reach a verdict.
    pub fn from_env() -> Self {
        let mut limits = Self::default();
        if let Some(n) = std::env::var("INTENT_MAX_MODEL_CALLS")
            .ok()
            .and_then(|s| s.trim().parse().ok())
        {
            limits.max_model_calls = n;
        }
        if let Some(n) = std::env::var("INTENT_MAX_RETRIES")
            .ok()
            .and_then(|s| s.trim().parse().ok())
        {
            limits.max_retries = n;
        }
        limits
    }
}

/// Extra configuration for one run.
#[derive(Clone, Debug)]
pub struct RunConfig {
    /// The model the provider adapter dials (labels the request).
    pub model: crate::providers::ModelRef,
    pub system_prompt: Option<String>,
}

// W38 T4: the bounded attempt account and the declared ceiling. Both are
// re-exported from the request boundary, which owns the closed decision cores
// they belong to; this module holds the WIRING (charge before send, refuse
// before settlement). They are named here so the loop's public API reads as one
// account.
pub use crate::providers::{
    AttemptAccount, AttemptCause, AttemptDecision, AttemptRefusal, LOOP_ATTEMPTS_BOUND,
    LOOP_REQUEST_BOUND, RETRY_EXHAUSTED, UNPRICED_MICRO_USD_BOUND,
};

/// What a completed run reports. `outcome` carries the failure kind; the
/// transcript is always complete in the host log — a failed run still has a
/// final message worth printing.
#[derive(Clone, Debug)]
pub struct RunResult {
    pub final_message: String,
    pub outcome: SessionOutcome,
    pub turns: u64,
}

impl Default for RunConfig {
    fn default() -> Self {
        Self {
            model: crate::providers::ModelRef {
                provider: "mock".into(),
                model: "recorded".into(),
            },
            system_prompt: None,
        }
    }
}

/// Typed turn states. `Requesting` may transition to itself (retry, via the
/// classifier) or to `Dispatching`; `Dispatching` drains into `Requesting`
/// (next model call with the appended results) or settles into `Finished`.
///
/// `call` is the 1-based model-call ordinal within the turn (the emission key),
/// `retries` the retry count for the current call. They are distinct so a
/// multi-call tool turn gives each `request`/`prompt_block`/`response` a unique
/// `(session, turn, attempt)` key instead of replacing the previous call's rows.
/// `account` is W38 T4's per-model-call attempt account: it is carried BY the
/// requesting state and reset with the call, so one call's exhaustion can never
/// inherit the next call's draws.
enum TurnState {
    Requesting {
        call: u64,
        retries: u64,
        model_calls: usize,
        account: AttemptAccount,
    },
    Dispatching {
        calls: Vec<crate::types::ToolCall>,
        idx: usize,
        model_calls: usize,
        call: u64,
    },
    Finished(TurnFinish),
}

/// G2-T2b: the ONE production dispatch route. The gate is consulted iff this
/// host carries an operator — [`Host::operator`] answers `Some` — and every
/// other host keeps the fail-closed [`seam::dispatch`], which supplies
/// `NoApprover` and denies each asked call. Attachment is a property the host
/// declares, never a type test at the call site.
///
/// Both production routes go through this one function: the turn loop below and
/// [`crate::orchestrate::engine::Engine::task_start`], so the rule cannot drift
/// between them. The handle is taken before `host` is borrowed mutably — the
/// verdicts live behind the host's own `Arc`, so a surface may submit between
/// dispatches.
pub(crate) fn dispatch_call<H: Host>(
    host: &mut H,
    call: &ToolCall,
    turn: u64,
) -> Result<ToolResult, AgentError> {
    let attached = host.operator();
    match attached {
        Some(mut operator) => seam::dispatch_gated(host, call, turn, &mut operator),
        None => seam::dispatch(host, call, turn),
    }
}

/// Run one input to completion against a provider through the host boundary.
///
/// The conversation is append-only: assistant messages, tool calls and tool
/// results (in the frozen wire format) accumulate; a retried stream appends
/// nothing to the conversation, only a `stream_retry` event.
///
/// This is the emission-default entry point: rows are emitted, cost is refused
/// (no rate version). [`run_session_with`] takes an explicit
/// [`EmissionConfig`] for a caller that knows a rate version.
pub fn run_session(
    host: &mut impl Host,
    provider: &mut impl ChatProvider,
    input: TurnInput,
    config: &RunConfig,
    limits: &LoopLimits,
) -> Result<RunResult, AgentError> {
    run_session_with(
        host,
        provider,
        input,
        config,
        limits,
        &EmissionConfig::default(),
    )
}

/// [`run_session`] with an explicit W20b [`EmissionConfig`] (rate tables and
/// the rate version stamped on `response` costs).
pub fn run_session_with(
    host: &mut impl Host,
    provider: &mut impl ChatProvider,
    input: TurnInput,
    config: &RunConfig,
    limits: &LoopLimits,
    emission: &EmissionConfig,
) -> Result<RunResult, AgentError> {
    run_session_with_prior_turns(host, provider, input, config, limits, emission, &[])
}

/// [`run_session_with`] continuing a recorded session. `prior` is the verified
/// record's wire projection ([`project_prior_turns`]), appended AFTER the
/// system/instruction prefix and BEFORE this turn's user input, so the history
/// joins the pruneable suffix `protected_prefix_len` measures. Total: `&[]` is
/// the fresh path and leaves the vector byte-identical to the unseeded shape.
pub fn run_session_with_prior_turns(
    host: &mut impl Host,
    provider: &mut impl ChatProvider,
    input: TurnInput,
    config: &RunConfig,
    limits: &LoopLimits,
    emission: &EmissionConfig,
    prior: &[WireMessage],
) -> Result<RunResult, AgentError> {
    run_core(host, provider, input, config, limits, emission, prior, None)
}

/// [`run_session_with_prior_turns`] publishing LIVE progress (IL5/A3) to `sink`.
///
/// Every provider attempt reports its start, its deltas as they arrive and its
/// terminal event through `sink`, keyed `(turn, attempt, message_id, sequence)`
/// and coalesced within one attempt ([`CoalescingSink`]). Nothing here changes
/// the record: the settled `TurnResponse` stays authoritative for content,
/// usage and acceptance, a retried attempt's provisional tail is voided rather
/// than appended, and the durable events are byte-identical to the no-sink
/// path.
///
/// The sink is the caller's, so a surface owns its bound ([`ProgressRoute`]) and
/// drains it from a UI tick while this call runs.
#[allow(clippy::too_many_arguments)]
pub fn run_session_with_progress(
    host: &mut impl Host,
    provider: &mut impl ChatProvider,
    input: TurnInput,
    config: &RunConfig,
    limits: &LoopLimits,
    emission: &EmissionConfig,
    prior: &[WireMessage],
    sink: &mut dyn ProgressSink,
) -> Result<RunResult, AgentError> {
    run_core(
        host,
        provider,
        input,
        config,
        limits,
        emission,
        prior,
        Some(sink),
    )
}

/// The one loop body. `sink` is `None` for every entry point that does not
/// publish progress, and that path calls [`ChatProvider::stream_turn`] exactly
/// as before: an unobserved run is not a differently-behaving run.
#[allow(clippy::too_many_arguments)]
fn run_core(
    host: &mut impl Host,
    provider: &mut impl ChatProvider,
    input: TurnInput,
    config: &RunConfig,
    limits: &LoopLimits,
    emission: &EmissionConfig,
    prior: &[WireMessage],
    sink: Option<&mut dyn ProgressSink>,
) -> Result<RunResult, AgentError> {
    let turn: u64 = 0;
    // W27 T0: seed the task fold from the durable prefix so a resumed run does
    // not re-open a task a prior run already closed (exactly-once across folds).
    let mut tracker = tasks::tracker_from_log(host.events());
    let session = tasks::session_id(host.events()).unwrap_or_default();
    let subject = tasks::turn_subject(&session, turn);
    // W20b: emit the request/prompt_block/response rows for every model call.
    let mut emitter = Emitter::new(session.clone(), turn, emission.clone());

    let started = host.append(EventKind::TurnStarted(TurnStarted {
        turn,
        input: input.clone(),
    }))?;
    if let Some(task_event) = tasks::task_event(&started) {
        let boundaries = tracker.observe(task_event);
        tasks::emit_boundaries(host, &boundaries)?;
    }
    // T1: the generic `Started` half of the turn's outcome pair.
    host.append(EventKind::Outcome(OutcomeEvent {
        subject: subject.clone(),
        phase: OutcomePhase::Started,
        class: None,
        duration_us: None,
    }))?;
    let start_triad = started.triad();

    let text = match input {
        TurnInput::User { text } => text,
        // W09: a steer admitted at a step boundary is text the model sees now.
        TurnInput::Steer { text } => text,
        TurnInput::Cancel => {
            host.append(EventKind::Censored(Censored {
                turn,
                reason: CensorReason::ManualCancel,
            }))?;
            return finish(
                host,
                &mut tracker,
                &subject,
                start_triad,
                turn,
                TurnFinish::Cancelled,
                1,
                String::new(),
            );
        }
        // W25 T2: a model switch is admitted at this step boundary through the
        // one seam. It ends the turn without another model call; the event
        // carries old/new/reason and, when the prefix broke, its price. Mid-turn
        // switches cannot happen: the arm is only reachable between steps.
        TurnInput::ModelSwitch { model } => {
            // G5-T3: the record is the provenance, not this loop's config. The
            // seam reads this role's current model off the log and prices the
            // break through the same rate tables `telos-runtime model switch` builds,
            // so `old` cannot contradict the chain the price is labelled
            // against and an unmeasured price is never written as a number.
            // `config.model` remains the fallback for a record that names no
            // session at all, which the seam then refuses.
            let configured = format!("{}/{}", config.model.provider, config.model.model);
            let refusal = seam::admit_recorded_switch(
                host,
                POLICY_ROLE,
                &model,
                "operator",
                &configured,
                None,
            )
            .err();
            let reason = match refusal {
                None => TurnFinish::Complete,
                Some(_) => TurnFinish::Error,
            };
            // Close the turn on BOTH arms, including a refusal. `finish`
            // appends the `turn_finished` / `outcome` pair, and a turn the
            // record never closes holds `turn_open` forever — which is the
            // fold's `steerable`, and every admission that waits for
            // quiescence waits behind it. A refused switch that left the turn
            // open would refuse every later prompt in the session for the
            // operator. The refusal is reported only once the turn is closed,
            // so a failed append is the error reported instead.
            let closed = finish(
                host,
                &mut tracker,
                &subject,
                start_triad,
                turn,
                reason,
                1,
                String::new(),
            )?;
            return match refusal {
                None => Ok(closed),
                Some(refusal) => Err(AgentError::Usage(refusal.to_string())),
            };
        }
        // W09 T2: a scheduled tick enters through the SAME union as any other
        // input and is consumed at this step boundary. The job's prompt is read
        // from the durable `job` row (the log is the authority), so a tick
        // surviving a restart still carries its work.
        TurnInput::Scheduled { job } => crate::jobs::prompt_for(host.events(), &job)
            .unwrap_or_else(|| format!("scheduled job {job}")),
        // W09 T2: a child completion is consumed at this step boundary — the
        // main stream never awaits a child (`docs/ARCHITECTURE.md` §11). The
        // orchestrator (reconstructed from the log) settles the stream and
        // classifies the notification; the summary becomes the turn's text.
        TurnInput::ChildEvent { child, payload } => ingest_child(host, &child, &payload, turn)?,
    };

    let mut messages: Vec<WireMessage> = Vec::new();
    // The frozen runtime snapshot (W05): one system prompt + the tool registry
    // bound for the whole turn, hashed once (`docs/ARCHITECTURE.md` §12).
    let mut stable = crate::prompt::StablePrefix::new(
        config.system_prompt.clone().unwrap_or_default(),
        host.tool_specs(),
    );
    if config.system_prompt.is_some() {
        messages.push(WireMessage {
            role: "system".into(),
            content: stable.system_prompt().to_string(),
            tool_calls: Vec::new(),
            tool_call_id: None,
        });
    }
    // T6: discover instructions into the frozen prefix and prompt
    if let Some(instructions) = host.instructions_block() {
        if let Ok(text) = std::str::from_utf8(&instructions) {
            messages.push(WireMessage {
                role: "system".into(),
                content: text.to_string(),
                tool_calls: Vec::new(),
                tool_call_id: None,
            });
        }
    }
    // INTENT-P1-T3b: the record's prior turns, between the frozen prefix and this input.
    messages.extend_from_slice(prior);
    messages.push(WireMessage {
        role: "user".into(),
        content: text,
        tool_calls: Vec::new(),
        tool_call_id: None,
    });
    // This initial system/instruction/task prefix is immutable across every
    // compaction rung. Later steer messages belong to the pruneable suffix.
    let protected_prefix_len = messages.len();

    // The model the FIRST boundary derives against: this read runs before any
    // request exists, and the request site re-reads per call.
    let boundary_model = window::routed_model(host.events(), config);

    // W10 T4: the compaction ladder and the memory-curation pass at the first
    // step boundary (the W05 T3/T4 loop-wiring residual). A prompt over the
    // DERIVED threshold compacts toward half of it; curation always runs at the
    // boundary, so it is never only a test-only path.
    compact_and_curate(
        host,
        &stable,
        &mut messages,
        protected_prefix_len,
        turn,
        &session,
        &boundary_model,
    )?;

    let mut state = TurnState::Requesting {
        call: 1,
        retries: 0,
        model_calls: 0,
        account: AttemptAccount::for_loop(),
    };
    // The turn's malformed-call recoveries: no model call resets them.
    let mut recoveries: u64 = 0;
    // The one sink this run publishes through, owned here so each attempt can
    // reborrow it: a `CoalescingSink` borrows its sink for one attempt and
    // nothing outlives that borrow.
    let mut feed = FeedSink { slot: sink };
    let mut last_assistant = String::new();
    loop {
        state = match state {
            TurnState::Requesting {
                call,
                retries,
                mut model_calls,
                mut account,
            } => {
                if limits
                    .wall_clock_deadline
                    .is_some_and(|d| Instant::now() >= d)
                {
                    host.append(EventKind::Censored(Censored {
                        turn,
                        reason: CensorReason::WallClockDeadline,
                    }))?;
                    TurnState::Finished(TurnFinish::Cancelled)
                } else if host.cancelled() {
                    // Accepted-then-settled: a cancel that arrives after the
                    // last dispatch of a batch is still honoured here, before
                    // another model request is issued.
                    let reason = host
                        .cancellation_reason()
                        .unwrap_or(CensorReason::ManualCancel);
                    host.append(EventKind::Censored(Censored { turn, reason }))?;
                    TurnState::Finished(TurnFinish::Cancelled)
                } else if model_calls >= limits.max_model_calls {
                    host.append(EventKind::Censored(Censored {
                        turn,
                        reason: CensorReason::ModelCallCeiling,
                    }))?;
                    TurnState::Finished(TurnFinish::Cap)
                } else {
                    // W38 T4: every attempt is a billable provider request, so
                    // it is charged BEFORE it is sent. An attempt with nothing
                    // left to allocate is not sent, and exhaustion is the
                    // existing `StreamRetry`-then-stop shape with a typed
                    // refusal naming the figures — never a loop, never silence.
                    // The check precedes `model_calls += 1`, so a request that
                    // was NOT sent consumes no model call and needs no
                    // rollback.
                    if let AttemptDecision::Refused(refusal) = account.permit(0) {
                        host.append(EventKind::StreamRetry(StreamRetry {
                            turn,
                            attempt: retries + 1,
                            code: RETRY_EXHAUSTED.into(),
                        }))?;
                        host.append(EventKind::ErrorRaised(crate::types::ErrorRaised {
                            turn,
                            code: RETRY_EXHAUSTED.into(),
                            message: refusal.message(),
                        }))?;
                        TurnState::Finished(TurnFinish::Error)
                    } else {
                        model_calls += 1;
                        // T2: retain the bound tool definitions even if the live
                        // registry changed mid-turn; the change is recorded once.
                        if let Some(retention) = stable.observe_tools(host.tool_specs()) {
                            host.append(EventKind::ToolRetention(
                                crate::types::ToolRetentionEvent {
                                    turn,
                                    retained_hash: retention.retained_hash,
                                    live_hash: retention.live_hash,
                                    retained_tools: retention.retained_tools,
                                },
                            ))?;
                        }
                        while let Some(steer_text) = host.poll_steer() {
                            messages.push(WireMessage {
                                role: "user".into(),
                                content: steer_text,
                                tool_calls: Vec::new(),
                                tool_call_id: None,
                            });
                        }
                        let request = TurnRequest {
                            // The effective policy model is read from the record, so
                            // an admitted `model_switch` is CONSUMED by the next
                            // request instead of being record-only (advisory 12).
                            model: window::routed_model(host.events(), config),
                            messages: messages.clone(),
                            tools: stable.tools().to_vec(),
                            // W38 T1: the loop NEVER builds a request without a
                            // declared ceiling. W39's admission replaces this
                            // figure with the reservation's priced ceiling; until
                            // then it is the loop's own named one.
                            bound: LOOP_REQUEST_BOUND,
                        };
                        // W20b T3: project the prompt BEFORE dispatch so the
                        // request hash / prompt total are known even on an abort.
                        let memory = host.memory_block();
                        let instructions = host.instructions_block();
                        let projection = project_with_instructions_and_memory(
                            &stable,
                            &messages,
                            instructions.as_deref(),
                            memory.as_deref(),
                        );
                        // IL5/A3: one scope and one coalescing sink per
                        // ATTEMPT. The scope is minted by the loop (it knows the
                        // turn, the model call and the retry ordinal), so the
                        // provider and this loop draw `sequence` from one
                        // counter and a retry names a different `attempt_id`
                        // from the tail it voids. With no sink this is exactly
                        // the old call.
                        let attempt = retries + 1;
                        let observing = feed.attached();
                        let mut out = CoalescingSink::new(&mut feed, PROGRESS_COALESCE_BYTES);
                        let scope = observing.then(|| {
                            ProgressScope::new(turn, attempt, format!("t{turn}c{call}a{attempt}"))
                        });
                        report(&mut out, scope.as_ref(), ProgressBody::AttemptStarted);
                        let attempt_response = match scope.as_ref() {
                            Some(scope) => {
                                provider.stream_turn_with_progress(&request, scope, &mut out)
                            }
                            None => provider.stream_turn(&request),
                        };
                        match attempt_response {
                            Ok(response) => {
                                // W38 T2/leg 1: the ceiling is a DECLARATION until
                                // the provider's own reported usage says otherwise.
                                // A response that overruns it is refused HERE,
                                // before any cost row is emitted, so the turn can
                                // never settle above the bound's figure. An absent
                                // usage bucket is unknown, not a pass and not a
                                // fail (`docs/DIAGNOSTICS.md` §0.3).
                                if let Err(refusal) = request.bound.honoured_by(&response.usage) {
                                    emitter.emit_request(
                                        host,
                                        &request,
                                        &projection,
                                        call,
                                        retries,
                                        Some(crate::providers::CAP_DISREGARDED),
                                        response.ttft_ms,
                                        response.stream_ms,
                                    )?;
                                    host.append(EventKind::ErrorRaised(
                                        crate::types::ErrorRaised {
                                            turn,
                                            code: crate::providers::CAP_DISREGARDED.into(),
                                            message: format!("{refusal:?}"),
                                        },
                                    ))?;
                                    // The bound was disregarded: this attempt's
                                    // provisional tail is void, not an answer.
                                    report(
                                        &mut out,
                                        scope.as_ref(),
                                        ProgressBody::AttemptFailed {
                                            code: crate::providers::CAP_DISREGARDED.into(),
                                            message: format!("{refusal:?}"),
                                        },
                                    );
                                    TurnState::Finished(TurnFinish::Error)
                                } else {
                                    // Settled: the consumer reconciles its tail
                                    // against the record emitted below.
                                    report(
                                        &mut out,
                                        scope.as_ref(),
                                        ProgressBody::AttemptCompleted {
                                            finish: response.finish.clone(),
                                        },
                                    );
                                    if !response.content.is_empty() {
                                        last_assistant = response.content.clone();
                                    }
                                    // W20b T2/T3/T4: the request, the ordered blocks
                                    // and the response, in call order. Relay the
                                    // provider's timing; unknown stays `None` (never a
                                    // fabricated zero).
                                    emitter.emit_request(
                                        host,
                                        &request,
                                        &projection,
                                        call,
                                        retries,
                                        None,
                                        response.ttft_ms,
                                        response.stream_ms,
                                    )?;
                                    let cache_read = response
                                        .usage
                                        .cache_read_tokens
                                        .is_some_and(|tokens| tokens > 0);
                                    emitter.emit_blocks(
                                        host,
                                        &request,
                                        &projection,
                                        call,
                                        cache_read,
                                    )?;
                                    emitter.emit_response(host, &request, &response, call)?;
                                    host.append(EventKind::AssistantMessage(AssistantMessage {
                                        turn,
                                        content: response.content.clone(),
                                        // W27 T4: reasoning is first-class on the
                                        // assistant payload; absence stays `None`.
                                        reasoning: response.reasoning.clone(),
                                    }))?;
                                    messages.push(assistant_wire(&response));
                                    if response.tool_calls.is_empty() {
                                        TurnState::Finished(TurnFinish::Complete)
                                    } else {
                                        TurnState::Dispatching {
                                            calls: response.tool_calls,
                                            idx: 0,
                                            model_calls,
                                            call,
                                        }
                                    }
                                }
                            }
                            Err(err) => match retry::classify(&err) {
                                RetryDecision::Retry if retries < limits.max_retries => {
                                    // Void this attempt's tail BEFORE the
                                    // replacement attempt publishes anything:
                                    // a retried answer never becomes a settled
                                    // one, and is never double-counted.
                                    report(
                                        &mut out,
                                        scope.as_ref(),
                                        ProgressBody::AttemptRetrying { code: err.code() },
                                    );
                                    host.append(EventKind::StreamRetry(StreamRetry {
                                        turn,
                                        attempt: retries + 1,
                                        code: err.code(),
                                    }))?;
                                    TurnState::Requesting {
                                        call,
                                        retries: retries + 1,
                                        model_calls: model_calls - 1,
                                        // W38 T4: the account CARRIES ACROSS the
                                        // retry (the same model call, so the same
                                        // draws) and is reset only with the call.
                                        account,
                                    }
                                }
                                // Every other classification settles in one place.
                                _ => {
                                    let settled = settle_provider_failure(
                                        host,
                                        Failure {
                                            messages: &mut messages,
                                            request: &request,
                                            projection: &projection,
                                            emitter: &mut emitter,
                                            progress: &mut out,
                                            scope: scope.as_ref(),
                                            turn,
                                            call,
                                            retries,
                                            recoveries,
                                            model_calls,
                                        },
                                        &err,
                                    )?;
                                    recoveries = settled.recoveries;
                                    settled.state
                                }
                            },
                        }
                    }
                }
            }
            TurnState::Dispatching {
                calls,
                idx,
                model_calls,
                call,
            } => {
                if idx >= calls.len() {
                    while let Some(steer_text) = host.poll_steer() {
                        messages.push(WireMessage {
                            role: "user".into(),
                            content: steer_text,
                            tool_calls: Vec::new(),
                            tool_call_id: None,
                        });
                    }
                    // W10 T4: compact and curate at the step boundary before the
                    // next model call, against the same routed model.
                    compact_and_curate(
                        host,
                        &stable,
                        &mut messages,
                        protected_prefix_len,
                        turn,
                        &session,
                        // Re-read: a switch may have been admitted since the
                        // first boundary, and the threshold must follow the
                        // model this boundary's request will carry.
                        &window::routed_model(host.events(), config),
                    )?;
                    TurnState::Requesting {
                        call: call + 1,
                        retries: 0,
                        model_calls,
                        // W38 T4: a fresh model call gets a fresh account; the
                        // previous call's draws are not this call's budget.
                        account: AttemptAccount::for_loop(),
                    }
                } else if limits
                    .wall_clock_deadline
                    .is_some_and(|d| Instant::now() >= d)
                    || host.cancelled()
                {
                    // ONE cause-selection then ONE settle path: the wall-clock
                    // deadline and a manual cancel share the accepted-batch
                    // settlement below, so neither duplicates the loop.
                    let reason = if limits
                        .wall_clock_deadline
                        .is_some_and(|d| Instant::now() >= d)
                    {
                        CensorReason::WallClockDeadline
                    } else {
                        host.cancellation_reason()
                            .unwrap_or(CensorReason::ManualCancel)
                    };
                    host.append(EventKind::Censored(Censored { turn, reason }))?;
                    for call in &calls[idx..] {
                        let result = seam::settle_cancelled(host, call, turn)?;
                        emit_tool_actual(host, call)?;
                        messages.push(tool_wire(&result)?);
                    }
                    TurnState::Finished(TurnFinish::Cancelled)
                } else {
                    let result = dispatch_call(host, &calls[idx], turn)?;
                    // W27 T6: pair the tool's `expect_us` estimate with the
                    // measured actual. A missing estimate is unknown (no
                    // `Estimate` row), never zero.
                    emit_tool_actual(host, &calls[idx])?;
                    messages.push(tool_wire(&result)?);
                    TurnState::Dispatching {
                        calls,
                        idx: idx + 1,
                        model_calls,
                        call,
                    }
                }
            }
            TurnState::Finished(reason) => {
                let _ = &last_assistant;
                return finish(
                    host,
                    &mut tracker,
                    &subject,
                    start_triad,
                    turn,
                    reason,
                    1,
                    last_assistant,
                );
            }
        };
    }
}

// ------------------------------------------------------------------ continuation
//
// A slice that reaches the model-call ceiling is CENSORED, not retried: the loop
// appends `Censored` + `TurnFinished{Cap}` and returns. What makes a long task
// survivable is not a larger ceiling but a next slice that still knows what the
// censored one learned. [`SliceGrant`] is that slice's fresh authorisation and
// allowance, [`run_slice`] the only route that spends one, and
// [`project_continuation`] the seed it spends them on.

/// One continuation slice's fresh authorisation and allowance.
///
/// Issued against ONE verified record and never carried across a slice: the
/// censored slice's `LoopLimits` are not this slice's budget, and the
/// authorisation to continue is a new decision, not the residue of the old one.
/// Two properties bind the grant, and both are checked again at spend time
/// ([`run_slice`]): the session id and the record's event count. A grant whose
/// record has since moved is refused, so a slice can never be applied to work it
/// was not authorised against and no completed effect can be settled twice by a
/// stale grant.
///
/// Tool authorisation is NOT carried. Every call the continuation makes is
/// admitted by the seam against the host's CURRENT approval mode, so the prior
/// slice's `Sovereign` invocation authorises nothing here. One exclusion, named:
/// a grant window persisted in the project config under `permissions.grants.ttl`
/// still covers its target across sessions — that is G2-T3's stated behaviour,
/// not this type's.
#[derive(Clone, Debug)]
pub struct SliceGrant {
    session: String,
    granted_at: usize,
    allowance: LoopLimits,
}

impl SliceGrant {
    /// Authorise one continuation of `record` with `allowance` for the next slice.
    ///
    /// Refused, fail-closed, for a record with no finished slice (nothing was
    /// lost, so there is nothing to continue) and for a newest slice that finished
    /// `Complete` (a continuation would repeat a finished task; the resume path is
    /// [`project_prior_turns`]). A zero allowance is refused too: it would censor
    /// the next slice before its first request, which is the failure this type
    /// exists to make impossible.
    pub fn issue(record: &[Event], allowance: LoopLimits) -> Result<Self, AgentError> {
        let newest = record
            .iter()
            .rev()
            .find_map(|event| match &event.kind {
                EventKind::TurnFinished(finished) => Some(finished.reason),
                _ => None,
            })
            .ok_or_else(|| {
                AgentError::Usage(
                    "continuation grant: the record has no finished slice, so no context \
                     was lost and there is nothing to continue"
                        .into(),
                )
            })?;
        if newest == TurnFinish::Complete {
            return Err(AgentError::Usage(
                "continuation grant: the newest slice finished Complete; a continuation would \
                 repeat a finished task, and the resume path is project_prior_turns"
                    .into(),
            ));
        }
        if allowance.max_model_calls == 0 {
            return Err(AgentError::Usage(
                "continuation grant: the allowance is zero model calls, so the next slice would \
                 be censored before its first request"
                    .into(),
            ));
        }
        Ok(Self {
            session: tasks::session_id(record).unwrap_or_default(),
            granted_at: record.len(),
            allowance,
        })
    }

    /// The allowance this grant spends. A fresh [`LoopLimits`] per slice; the
    /// censored slice's own limits are not visible here.
    pub fn allowance(&self) -> LoopLimits {
        self.allowance
    }

    /// The record's event count the grant was made against. Read-only: a spend
    /// against a record of a different length is refused.
    pub fn granted_at(&self) -> usize {
        self.granted_at
    }
}

/// Run one continuation slice: the granted allowance, a fresh turn against the
/// host's current authorisation, and a seed that carries the censored slice's task
/// state ([`project_continuation`]) instead of a count.
///
/// The loop never calls this. A ceiling inside [`run_session_with_prior_turns`]
/// still censors and returns, so an evaluation ceiling stays censoring and is not
/// converted into an automatic retry; continuing is a caller decision, against a
/// caller budget, with a caller-issued authorisation.
pub fn run_slice(
    host: &mut impl Host,
    provider: &mut impl ChatProvider,
    input: TurnInput,
    config: &RunConfig,
    grant: &SliceGrant,
    emission: &EmissionConfig,
) -> Result<RunResult, AgentError> {
    if host.events().len() != grant.granted_at {
        return Err(AgentError::Usage(format!(
            "continuation: the grant was issued against {} events and the record now holds {}; \
             re-read the record and re-authorise",
            grant.granted_at,
            host.events().len()
        )));
    }
    let session = tasks::session_id(host.events()).unwrap_or_default();
    if session != grant.session {
        return Err(AgentError::Usage(format!(
            "continuation: the grant names session {:?} and the record is {:?}",
            grant.session, session
        )));
    }
    let prior = project_continuation(host.events())?;
    run_session_with_prior_turns(
        host,
        provider,
        input,
        config,
        &grant.allowance,
        emission,
        &prior,
    )
}

/// IL5/A3: the run's one progress sink, held so each attempt reborrows it. The
/// `None` arm is the unobserved run: every `report` and every provider call is
/// the old call with nothing to show.
struct FeedSink<'a> {
    slot: Option<&'a mut dyn ProgressSink>,
}

impl FeedSink<'_> {
    /// Whether a surface is watching. `false` keeps the loop on its original
    /// call path, so an unobserved run is not a differently-behaving run.
    fn attached(&self) -> bool {
        self.slot.is_some()
    }
}

impl ProgressSink for FeedSink<'_> {
    fn on_progress(&mut self, event: ProviderProgress) {
        if let Some(slot) = self.slot.as_mut() {
            slot.on_progress(event);
        }
    }
}

/// IL5/A3: publish one loop lifecycle event through the coalescing sink, if this
/// run has one. O(1) when there is no sink: the whole function is the `None`
/// branch, which is why an unobserved run costs nothing per attempt.
fn report(out: &mut CoalescingSink<'_>, scope: Option<&ProgressScope>, body: ProgressBody) {
    if let Some(scope) = scope {
        out.on_progress(ProviderProgress::new(scope, body));
    }
}

/// W09 T2: consume one `TurnInput::ChildEvent` at a step boundary through the
/// W26 orchestrator. The orchestrator is reconstructed from the durable log
/// (derived state), settles the stream exactly once, classifies the
/// notification and coalesces a digest. The returned string is the turn's text;
/// the child result itself lives in the log, never in an await.
fn ingest_child(
    host: &mut impl Host,
    child: &str,
    payload: &serde_json::Value,
    _turn: u64,
) -> Result<String, AgentError> {
    let session = tasks::session_id(host.events()).unwrap_or_default();
    let mut orch = crate::orchestrate::Orchestrator::from_log(session, host.events());
    let now_us = host
        .events()
        .iter()
        .rev()
        .find_map(|e| e.triad())
        .map(|t| t.mono_us)
        .unwrap_or(0);
    match orch.child_event(host, child, payload, now_us, true) {
        Ok(outcome) => Ok(format!("child {child} {:?}: {payload}", outcome.class)),
        // A completion for a stream this log does not know is still a
        // notification, not a crash: report it and continue (fail-visible).
        Err(crate::orchestrate::DispatchError::UnknownStream(_)) => {
            Ok(format!("child {child} unknown: {payload}"))
        }
        Err(e) => Err(AgentError::Usage(format!("child event: {e}"))),
    }
}

/// End one turn: the terminal `outcome`, the quiescence task flush, and the
/// session outcome. The `finished` `outcome` is always emitted, so a truncated
/// run is still a named gap rather than a silent drop.
#[allow(clippy::too_many_arguments)]
fn finish(
    host: &mut impl Host,
    tracker: &mut TaskTracker,
    subject: &str,
    start_triad: Option<ClockTriad>,
    turn: u64,
    reason: TurnFinish,
    turns: u64,
    last_assistant: String,
) -> Result<RunResult, AgentError> {
    // a `Complete` turn must carry a result witness — the
    // paths its record shows it touched, or a statement that it changed none.
    // An unwitnessed completion closes `Error` and says why in the record.
    let reason = admit_complete(host, turn, reason, &last_assistant)?;
    let finished = host.append(EventKind::TurnFinished(TurnFinished { turn, reason }))?;
    if let Some(task_event) = tasks::task_event(&finished) {
        let _ = tracker.observe(task_event);
    }
    // W27 T0: stream/session quiescence flushes the deferred close so the last
    // task of the session does not stay open.
    let closed = tracker.finish();
    tasks::emit_boundaries(host, &closed)?;

    let duration_us = match (start_triad, finished.triad()) {
        (Some(start), Some(end)) => telos_core::clock::duration_us(start, end),
        _ => None,
    };
    host.append(EventKind::Outcome(OutcomeEvent {
        subject: subject.to_string(),
        phase: OutcomePhase::Finished,
        class: Some(match reason {
            TurnFinish::Complete => OutcomeClass::Ok,
            TurnFinish::Cancelled => OutcomeClass::Cancelled,
            TurnFinish::Error | TurnFinish::Cap => OutcomeClass::Error,
        }),
        duration_us,
    }))?;

    let outcome = match reason {
        TurnFinish::Complete => SessionOutcome::Complete,
        // W04: a user cancel is its own outcome, not a failure. The CLI maps
        // this to `exit::CANCELLED` (a user cancel is not exit 1).
        TurnFinish::Cancelled => SessionOutcome::Cancelled,
        _ => SessionOutcome::Error,
    };
    host.append(EventKind::SessionFinished(SessionFinished {
        turns,
        outcome,
    }))?;
    Ok(RunResult {
        final_message: last_assistant,
        outcome,
        turns,
    })
}

/// W27 T6: record the tool's declared estimate (when it carried a positive
/// `expect_us`) and its measured actual. A missing/non-positive estimate emits
/// no `Estimate` row, so calibration counts it unknown, never zero. The actual
/// is derived from the recorded monotonic triads; an unmeasured span stays
/// `None`, never a fabricated zero.
fn emit_tool_actual(host: &mut impl Host, call: &ToolCall) -> Result<(), AgentError> {
    let declared = call
        .args
        .get("expect_us")
        .and_then(serde_json::Value::as_i64)
        .filter(|v| *v > 0);
    if let Some(declared_us) = declared {
        host.append(EventKind::Estimate(Estimate {
            scope: "tool".into(),
            subject: call.call_id.clone(),
            declared_us: Some(declared_us),
            lo_us: None,
            hi_us: None,
            source: EstimateSource::Heuristic,
        }))?;
    }
    let began = host.events().iter().rev().find_map(|e| match &e.kind {
        EventKind::ToolCallRequested(c) if c.call_id == call.call_id => e.triad(),
        _ => None,
    });
    let ended = host.events().iter().rev().find_map(|e| match &e.kind {
        EventKind::ToolResultAppended(r) if r.call_id == call.call_id => e.triad(),
        _ => None,
    });
    let elapsed_us = match (began, ended) {
        (Some(a), Some(b)) => telos_core::clock::duration_us(a, b).filter(|v| *v > 0),
        _ => None,
    };
    host.append(EventKind::Actual(Actual {
        subject: call.call_id.clone(),
        elapsed_us,
        wall_uncertain: false,
    }))?;
    Ok(())
}

fn assistant_wire(response: &TurnResponse) -> WireMessage {
    WireMessage {
        role: "assistant".into(),
        content: response.content.clone(),
        tool_calls: response
            .tool_calls
            .iter()
            .map(|c| WireToolCall {
                call_id: c.call_id.clone(),
                name: c.name.clone(),
                args: c.args.to_string(),
                provider_extra: response.provider_call_extra.get(&c.call_id).cloned(),
            })
            .collect(),
        tool_call_id: None,
    }
}

/// Build the tool-result wire message from the FROZEN append format
/// (`ToolResult::wire` is the single definition). The shape is VALIDATED: a
/// drift in the frozen format is a typed error, never a silent empty field.
fn tool_wire(result: &crate::types::ToolResult) -> Result<WireMessage, AgentError> {
    wire_message(&result.wire())
}

/// Validate one frozen tool-result wire value into a [`WireMessage`].
fn wire_message(wire: &serde_json::Value) -> Result<WireMessage, AgentError> {
    let field = |name: &str| -> Result<String, AgentError> {
        wire.get(name)
            .and_then(|v| v.as_str())
            .map(str::to_string)
            .ok_or_else(|| {
                AgentError::Usage(format!("tool-result wire missing string {name:?}: {wire}"))
            })
    };
    Ok(WireMessage {
        role: field("role")?,
        content: field("content")?,
        tool_calls: Vec::new(),
        tool_call_id: Some(field("tool_call_id")?),
    })
}

#[cfg(test)]
#[path = "model_loop_tests.rs"]
mod tests;
