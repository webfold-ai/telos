//! Settling a provider failure, and never stranding a turn over one.
//!
//! The classifier calls `Malformed` a `Fail` — correctly, because retrying
//! identical bytes cannot fix a call with no name or unparseable arguments. The
//! loop then took that verdict as "the turn is over": it appended `error_raised`
//! and finished. The model got no tool result, so it had nothing to correct, and
//! the turn could only end. That is the stranded turn this module exists to
//! remove.
//!
//! A malformed call is a model error, not a provider outage: retrying cannot help
//! because the bytes are the same, and refusing to continue leaves the model with
//! no way to learn. So the loop SETTLES it — a synthetic error result under a
//! fresh `call_id`, the frozen wire pair pushed so the next request carries the
//! error, and the turn continued — and the record says out loud that it did.
//!
//! Two properties bind that settlement, and both are load-bearing:
//!
//! - **It is marked, never disguised.** The `tool_call_requested` row exists
//!   only because the frozen never-orphan invariant requires a result to have a
//!   call, and every marker on it says the model asked for nothing: the `call_id`
//!   is minted in [`SYNTHETIC_CALL_ID_PREFIX`], a namespace no provider id can
//!   fall in; the `name` is [`MALFORMED_CALL_TOOL_NAME`], which names no tool in
//!   any registry; the assistant message the wire pairs with says `(synthetic)`;
//!   and the result's `error` carries [`MALFORMED_CALL_ERROR_CODE`]. A reader
//!   checks [`ToolResultAppended::is_synthetic`] and knows. The args stay `{}`,
//!   because the model's arguments were unparseable and `{}` admits nothing
//!   rather than guessing what it meant.
//! - **It is bounded.** A model that emits malformed calls forever is STOPPED,
//!   not looped: the recovery count belongs to the turn (no model call resets
//!   it), and past [`RECOVERY_BOUND`] the turn settles with a typed error naming
//!   both figures. Every other `Fail` — auth above all — keeps today's
//!   behaviour: `error_raised`, then `Finished(Error)`.
//!
//! A first-class `malformed_call_settled` EVENT row would say the same thing in
//! one typed place, and is the residual this task leaves: adding the kind breaks
//! the one exhaustive `match` over [`EventKind`] in the tree
//! (`crates/intent-tui/src/log_overlay.rs:88`), a file outside its scope, so the
//! markers above are the shape that ships.

use crate::emission::projection::Projection;
use crate::emission::Emitter;
use crate::host::progress::CoalescingSink;
use crate::providers::retry::ProviderError;
use crate::providers::{
    AttemptAccount, ProgressBody, ProgressScope, TurnRequest, WireMessage, WireToolCall,
    LOOP_ATTEMPTS_BOUND,
};
use crate::types::{
    malformed_call_id, AgentError, AssistantMessage, ErrorRaised, EventKind, Host,
    ToolCallRequested, ToolResult, ToolResultAppended, TurnFinish, MALFORMED_CALL_ERROR_CODE,
    MALFORMED_CALL_TOOL_NAME,
};

use super::{report, tool_wire, TurnState};

/// Recoveries one turn may spend. The figure is [`LOOP_ATTEMPTS_BOUND`] — the
/// loop's single attempt bound — because the bound answers the same question
/// here: how many times may this turn re-ask a model that is not producing a
/// usable call. It is named here so a reader can see the reuse instead of
/// inferring it.
pub(super) const RECOVERY_BOUND: u64 = LOOP_ATTEMPTS_BOUND;

/// The code an exhausted recovery budget carries in `error_raised`. Stable,
/// because a surface branches on the string and `malformed` alone would read the
/// same as a single recoverable call.
pub(super) const RECOVERY_EXHAUSTED: &str = "malformed_recovery_exhausted";

/// What the loop's failure arm hands the settlement: the turn's conversation, the
/// request that failed and its projection, the progress scope of the attempt, and
/// the turn counters the decision reads. One bundle, because the arm itself must
/// stay a small expression and the decision lives here.
pub(super) struct Failure<'a, 'p> {
    pub messages: &'a mut Vec<WireMessage>,
    pub request: &'a TurnRequest,
    pub projection: &'a Projection,
    pub emitter: &'a mut Emitter,
    pub progress: &'a mut CoalescingSink<'p>,
    pub scope: Option<&'a ProgressScope>,
    pub turn: u64,
    pub call: u64,
    pub retries: u64,
    /// Recoveries this turn has already spent, against [`RECOVERY_BOUND`].
    pub recoveries: u64,
    pub model_calls: usize,
}

/// The settlement's two answers: the state the loop continues in, and the turn's
/// recovery count after this settlement. The count is RETURNED rather than
/// written through a reference, so a caller cannot forget to keep it and the
/// decision stays a function of what it was handed.
pub(super) struct Settled {
    pub state: TurnState,
    pub recoveries: u64,
}

/// Settle one provider failure the classifier did not let the loop retry.
///
/// Every attempt reports its terminal event and records the aborted request
/// first — the request WAS issued and abandoned, so the record keeps its hash and
/// its typed abort class, with no blocks and no response. Then the cause decides:
///
/// - `Malformed` within budget: settle the call ([`recover`]) and continue the
///   turn with the next model call.
/// - `Malformed` past [`RECOVERY_BOUND`]: refuse another recovery, name both
///   figures in `error_raised` and finish `Error` — a model that never produces a
///   usable call is stopped, not retried.
/// - anything else (`auth`, a non-retryable status, a non-reset stream code):
///   `error_raised` and `Finished(Error)`, unchanged.
pub(super) fn settle_provider_failure<H: Host>(
    host: &mut H,
    mut failure: Failure<'_, '_>,
    err: &ProviderError,
) -> Result<Settled, AgentError> {
    report(
        failure.progress,
        failure.scope,
        ProgressBody::AttemptFailed {
            code: err.code(),
            message: err.to_string(),
        },
    );
    failure.emitter.emit_request(
        host,
        failure.request,
        failure.projection,
        failure.call,
        failure.retries,
        Some(&err.code()),
        None,
        None,
    )?;
    let recoveries = failure.recoveries;
    match err {
        ProviderError::Malformed { message } if recoveries < RECOVERY_BOUND => {
            let (call, model_calls) = (failure.call, failure.model_calls);
            recover(host, &mut failure, message)?;
            Ok(Settled {
                state: TurnState::Requesting {
                    call: call + 1,
                    retries: 0,
                    model_calls,
                    // The next model call is a NEW call, so it gets a fresh
                    // account: the malformed attempt is spent against the account
                    // it belonged to, not against this one's.
                    account: AttemptAccount::for_loop(),
                },
                recoveries: recoveries + 1,
            })
        }
        ProviderError::Malformed { message } => {
            host.append(EventKind::ErrorRaised(ErrorRaised {
                turn: failure.turn,
                code: RECOVERY_EXHAUSTED.to_string(),
                message: format!(
                    "{RECOVERY_EXHAUSTED}: turn {} spent {} of its {RECOVERY_BOUND} malformed-call \
                     recoveries, and the last call could not be parsed: {message}",
                    failure.turn, recoveries,
                ),
            }))?;
            Ok(Settled {
                state: TurnState::Finished(TurnFinish::Error),
                recoveries,
            })
        }
        other => {
            host.append(EventKind::ErrorRaised(ErrorRaised {
                turn: failure.turn,
                code: other.code(),
                message: other.to_string(),
            }))?;
            Ok(Settled {
                state: TurnState::Finished(TurnFinish::Error),
                recoveries,
            })
        }
    }
}

/// Settle ONE malformed call, and say so.
///
/// Three rows, and the third is what the model reads:
///
/// 1. the assistant message, whose content SAYS it is synthetic, because the
///    wire pairs a tool result with an assistant call and the record would
///    otherwise show a turn the model never took;
/// 2. the `tool_call_requested` row the never-orphan invariant requires — one
///    request, one result, under a fresh id in the reserved namespace;
/// 3. the `tool_result_appended` error the model reads next.
///
/// Then the same pair goes on the wire, so the next request carries the error
/// instead of silently dropping a call the model believes it made.
fn recover<H: Host>(
    host: &mut H,
    failure: &mut Failure<'_, '_>,
    message: &str,
) -> Result<(), AgentError> {
    let recovery = failure.recoveries + 1;
    // Fresh, and in a namespace the model never mints: no real call can collide
    // with it, and a reader tells the two apart from the string alone.
    let call_id = malformed_call_id(failure.turn, failure.call, recovery);
    let notice = format!(
        "(synthetic) the loop settled a malformed tool call the model could not finish writing: \
         {message}"
    );
    let result = ToolResult::denied(&call_id, &format!("{MALFORMED_CALL_ERROR_CODE}: {message}"));

    host.append(EventKind::AssistantMessage(AssistantMessage {
        turn: failure.turn,
        content: notice.clone(),
        reasoning: None,
    }))?;
    host.append(EventKind::ToolCallRequested(ToolCallRequested {
        turn: failure.turn,
        call_id: call_id.clone(),
        name: MALFORMED_CALL_TOOL_NAME.to_string(),
        // The arguments were unparseable. `{}` is the shape that admits nothing,
        // not a guess at what the model meant.
        args: serde_json::json!({}),
    }))?;
    host.append(EventKind::ToolResultAppended(ToolResultAppended {
        turn: failure.turn,
        call_id: call_id.clone(),
        ok: false,
        output: String::new(),
        error: result.error.clone(),
    }))?;

    failure.messages.push(WireMessage {
        role: "assistant".into(),
        content: notice,
        tool_calls: vec![WireToolCall {
            call_id,
            name: MALFORMED_CALL_TOOL_NAME.into(),
            args: "{}".into(),
            provider_extra: None,
        }],
        tool_call_id: None,
    });
    failure.messages.push(tool_wire(&result)?);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model_loop::{run_session, LoopLimits, RunConfig, RunResult};
    use crate::types::{
        malformed_call_id, ApprovalMode, Event, SessionOutcome, ToolCall, Toolset, TurnInput,
        MALFORMED_CALL_ERROR_CODE, MALFORMED_CALL_TOOL_NAME, SYNTHETIC_CALL_ID_PREFIX,
    };

    /// The host under test: an in-memory log and nothing else. The settlement
    /// dispatches nothing, so this host needs no deployment — a host without one
    /// is refused by the seam, which is the fail-closed default and is not
    /// reachable from this path anyway.
    struct Recorder {
        events: Vec<Event>,
    }

    impl Host for Recorder {
        fn approval_mode(&self) -> ApprovalMode {
            ApprovalMode::Sovereign
        }
        fn toolset(&self) -> Toolset {
            Toolset::Coding
        }
        fn tool_specs(&self) -> &[crate::types::ToolSpec] {
            &[]
        }
        fn cancelled(&self) -> bool {
            false
        }
        fn append(&mut self, kind: EventKind) -> Result<Event, AgentError> {
            let seq = self.events.len() as u64;
            let event = Event::new(seq, kind);
            self.events.push(event.clone());
            Ok(event)
        }
        fn execute(&mut self, call: &ToolCall) -> ToolResult {
            ToolResult {
                call_id: call.call_id.clone(),
                ok: true,
                output: String::new(),
                error: None,
            }
        }
        fn events(&self) -> &[Event] {
            &self.events
        }
    }

    /// A provider that fails its first `malformed` attempts with the malformed
    /// error the SSE assembler raises, then answers. `auth` names the other arm a
    /// recovery must never take.
    struct MalformedThen {
        malformed: u64,
        auth: bool,
        requests: Vec<TurnRequest>,
    }

    impl MalformedThen {
        fn after_one() -> Self {
            Self {
                malformed: 1,
                auth: false,
                requests: Vec::new(),
            }
        }

        fn forever() -> Self {
            Self {
                malformed: u64::MAX,
                auth: false,
                requests: Vec::new(),
            }
        }

        fn auth() -> Self {
            Self {
                malformed: 0,
                auth: true,
                requests: Vec::new(),
            }
        }
    }

    impl crate::providers::ChatProvider for MalformedThen {
        fn stream_turn(
            &mut self,
            request: &TurnRequest,
        ) -> Result<crate::providers::TurnResponse, ProviderError> {
            self.requests.push(request.clone());
            let seen = self.requests.len() as u64;
            if self.auth {
                return Err(ProviderError::Auth {
                    message: "no credential resolved".into(),
                });
            }
            if seen <= self.malformed {
                return Err(ProviderError::Malformed {
                    message: "tool call 0 has no function name".into(),
                });
            }
            Ok(crate::providers::TurnResponse {
                content: "RECOVERED-ANSWER".into(),
                finish: "stop".into(),
                ..Default::default()
            })
        }
    }

    fn run(host: &mut Recorder, provider: &mut MalformedThen) -> RunResult {
        run_with(host, provider, LoopLimits::default())
    }

    fn run_with(
        host: &mut Recorder,
        provider: &mut MalformedThen,
        limits: LoopLimits,
    ) -> RunResult {
        run_session(
            host,
            provider,
            TurnInput::User { text: "go".into() },
            &RunConfig::default(),
            &limits,
        )
        .expect("the run settles")
    }

    /// Every row the loop itself settled, as the record's own predicate names it.
    fn synthetic(events: &[Event]) -> Vec<&ToolResultAppended> {
        events
            .iter()
            .filter_map(|event| match &event.kind {
                EventKind::ToolResultAppended(result) if result.is_synthetic() => Some(result),
                _ => None,
            })
            .collect()
    }

    fn results_for<'a>(events: &'a [Event], call_id: &str) -> Vec<&'a ToolResultAppended> {
        events
            .iter()
            .filter_map(|event| match &event.kind {
                EventKind::ToolResultAppended(result) if result.call_id == call_id => Some(result),
                _ => None,
            })
            .collect()
    }

    /// The defect: one malformed call ended the turn with no result for the model
    /// to read. The turn settles the call instead, and the model answers.
    #[test]
    fn a_malformed_call_settles_and_the_agent_retries() {
        let mut host = Recorder { events: Vec::new() };
        let mut provider = MalformedThen::after_one();
        let result = run(&mut host, &mut provider);

        assert_eq!(
            provider.requests.len(),
            2,
            "the model is asked again: a malformed call is settled, not terminal"
        );
        assert_eq!(result.outcome, SessionOutcome::Complete);
        assert_eq!(result.final_message, "RECOVERED-ANSWER");

        // The second request carries the error the model has to correct.
        let retry = &provider.requests[1];
        let answered = retry
            .messages
            .iter()
            .find(|message| message.role == "tool")
            .expect("the retry carries the settled result");
        assert!(
            answered.content.contains("no function name"),
            "{}",
            answered.content
        );
        assert!(
            answered.content.starts_with("error:"),
            "the result is the frozen error form, not a bare string: {}",
            answered.content
        );
        // …and the wire pairs it: a tool result with no assistant call is a wire
        // violation, which is why the settlement appends both halves.
        assert!(
            retry.messages.iter().any(|message| message
                .tool_calls
                .iter()
                .any(|call| Some(call.call_id.as_str()) == answered.tool_call_id.as_deref())),
            "the tool result has the assistant call the wire pairs it with"
        );

        assert_eq!(
            synthetic(&host.events).len(),
            1,
            "one settlement, one result"
        );
    }

    /// The record must never claim the model made a valid call it did not make.
    /// So the settlement is marked four ways over, each checkable without prose:
    /// the reserved id namespace, the reserved tool name, the synthetic assistant
    /// message, and the error code on the result.
    #[test]
    fn the_synthetic_result_is_recorded_as_synthetic() {
        let mut host = Recorder { events: Vec::new() };
        let mut provider = MalformedThen::after_one();
        run(&mut host, &mut provider);

        let settled = synthetic(&host.events);
        assert_eq!(settled.len(), 1, "the record's own predicate finds the row");
        let result = settled[0];

        // 1. The id is in the namespace no provider id falls in, and it is fresh
        // per settlement: `malformed-{turn}-{call}-{recovery}`.
        assert!(
            result.call_id.starts_with(SYNTHETIC_CALL_ID_PREFIX),
            "the id is minted in the reserved namespace: {}",
            result.call_id
        );
        assert_eq!(result.call_id, malformed_call_id(0, 1, 1));

        // 2. The request the invariant requires carries the reserved name — one no
        // registry offers — and arguments that admit nothing rather than a guess
        // at what the model meant.
        let call = host
            .events
            .iter()
            .find_map(|event| match &event.kind {
                EventKind::ToolCallRequested(call) if call.call_id == result.call_id => Some(call),
                _ => None,
            })
            .expect("the synthetic request");
        assert_eq!(call.name, MALFORMED_CALL_TOOL_NAME);
        assert_eq!(call.args, serde_json::json!({}));

        // 3. The assistant message the wire pairs with says it is synthetic, so
        // the record does not read as a turn the model took.
        let at = host
            .events
            .iter()
            .position(|event| {
                matches!(&event.kind, EventKind::ToolCallRequested(c) if c.call_id == result.call_id)
            })
            .expect("the synthetic request is in the record");
        match &host.events[at.saturating_sub(1)].kind {
            EventKind::AssistantMessage(message) => assert!(
                message.content.starts_with("(synthetic)"),
                "the message does not claim the model wrote it: {}",
                message.content
            ),
            other => panic!("the synthetic assistant message precedes the pair, got {other:?}"),
        }

        // 4. The result is an ERROR under the named code, never a fabricated
        // success, and it carries the provider's own words verbatim.
        assert!(!result.ok, "a malformed call did not succeed");
        let error = result.error.as_deref().expect("an error, not silence");
        assert_eq!(
            error,
            format!("{MALFORMED_CALL_ERROR_CODE}: tool call 0 has no function name")
        );
    }

    /// The bound is what makes a recovery safe: a model that never produces a
    /// usable call is stopped, so the turn cannot loop on its own error.
    #[test]
    fn malformed_calls_are_bounded() {
        let mut host = Recorder { events: Vec::new() };
        let mut provider = MalformedThen::forever();
        // The loop's own model-call ceiling is set ABOVE the recovery bound, so
        // the bound is what stops this run. It is also what makes the control
        // report instead of hang: with the bound removed the loop reaches THIS
        // cap and the assertions below fail on the count, not on the clock.
        let result = run_with(
            &mut host,
            &mut provider,
            LoopLimits {
                max_model_calls: 32,
                ..LoopLimits::default()
            },
        );

        assert_eq!(
            RECOVERY_BOUND,
            crate::providers::LOOP_ATTEMPTS_BOUND,
            "the figure is the loop's own attempt bound, reused rather than invented"
        );
        assert_eq!(
            provider.requests.len() as u64,
            RECOVERY_BOUND + 1,
            "the bound is spent and then refused: one request per recovery, plus the refusal"
        );
        // The same figure as literals, so a mutation of the constant itself cannot
        // move both sides of the comparison above.
        assert_eq!(
            provider.requests.len(),
            4,
            "three recoveries, then the refusal"
        );
        assert_eq!(
            synthetic(&host.events).len(),
            3,
            "three settlements, and the fourth call was refused rather than settled"
        );
        assert_eq!(
            result.outcome,
            SessionOutcome::Error,
            "a turn that never produced a usable call ends as an error, not a loop"
        );

        let refusals = host
            .events
            .iter()
            .filter_map(|event| match &event.kind {
                EventKind::ErrorRaised(raised) if raised.code == RECOVERY_EXHAUSTED => Some(raised),
                _ => None,
            })
            .collect::<Vec<_>>();
        assert_eq!(refusals.len(), 1, "one refusal, once");
        assert!(
            refusals[0]
                .message
                .contains(&format!("{RECOVERY_BOUND} of its {RECOVERY_BOUND}")),
            "the refusal names the figure spent and the bound: {}",
            refusals[0].message
        );

        // Each recovery settled exactly one call under its OWN fresh id: the
        // never-orphan invariant holds across the whole bounded run, and no two
        // settlements can be mistaken for one another.
        let ids = synthetic(&host.events)
            .iter()
            .map(|result| result.call_id.clone())
            .collect::<Vec<_>>();
        for recovery in 1..=RECOVERY_BOUND {
            let id = malformed_call_id(0, recovery, recovery);
            assert_eq!(results_for(&host.events, &id).len(), 1, "{id} settled once");
            assert!(ids.contains(&id), "{id} is in the record");
        }
    }

    /// Only `Malformed` recovers. An auth failure is not the model's to correct,
    /// so it keeps ending the turn — a recovery here would spend a model call on
    /// an error no answer can fix.
    #[test]
    fn an_auth_failure_still_ends_the_turn() {
        let mut host = Recorder { events: Vec::new() };
        let mut provider = MalformedThen::auth();
        let result = run(&mut host, &mut provider);

        assert_eq!(provider.requests.len(), 1, "auth is not re-asked");
        assert_eq!(result.outcome, SessionOutcome::Error);
        assert!(
            synthetic(&host.events).is_empty(),
            "no settlement was recorded"
        );
        assert!(
            host.events.iter().any(|event| matches!(
                &event.kind,
                EventKind::ErrorRaised(raised) if raised.code == "auth"
            )),
            "the auth code is the one in the record"
        );
    }
}
