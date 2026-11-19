//! T1 fixture tests: recorded SSE fixtures under `domains/tiny/fixtures/sse`
//! are parsed by the real client's parser/assembler — the same code path the
//! HTTP client uses (`providers::sse::parse_stream`).
//!
//! Control (C-T1): `malformed.txt` carries a truncated chunk; the parse MUST
//! fail with `ProviderError::Malformed`. Removing the rejection (silently
//! skipping bad chunks) reddens `malformed_fixture_must_fail_to_parse`.

use telos_agent::providers::mock::{cap_ignoring_step, MockProvider, MockStep};
use telos_agent::providers::retry::ProviderError;
use telos_agent::providers::sse::parse_stream;
use telos_agent::providers::{ChatProvider, ModelRef, RequestBound, TurnRequest, Usage};
use telos_agent::types::{EventKind, Host, ToolResult};

/// W38 T1: the literal below NAMES its ceiling. There is no `Default` for
/// `TurnRequest` and no spread escape, so a fixture that forgot the field would
/// not compile rather than send an unbounded request.
const BOUND: RequestBound = RequestBound {
    output_tokens: 8_192,
    reasoning_tokens: 4_096,
};

fn fixtures() -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../domains/tiny/fixtures/sse")
}

#[test]
fn malformed_fixture_must_fail_to_parse() {
    let body = std::fs::read_to_string(fixtures().join("malformed.txt")).expect("fixture exists");
    let err = parse_stream(&body).expect_err("malformed fixture must NOT parse");
    match err {
        ProviderError::Malformed { message } => {
            assert!(message.contains("not valid JSON"), "{message}")
        }
        other => panic!("expected Malformed, got {other:?}"),
    }
}

#[test]
fn malformed_fixture_always_fails_regardless_of_chunk_splits() {
    let body = std::fs::read_to_string(fixtures().join("malformed.txt")).expect("fixture exists");
    let req = TurnRequest {
        model: ModelRef::parse("mock/recorded").expect("ref"),
        messages: Vec::new(),
        tools: Vec::new(),
        bound: BOUND,
    };
    for seed in 1..24u64 {
        let mut mock = MockProvider::new(vec![MockStep {
            sse: body.clone(),
            fail_after_bytes: None,
            fail_code: None,
        }])
        .with_seed(seed);
        let err = mock.stream_turn(&req).expect_err("must fail");
        assert!(
            matches!(err, ProviderError::Malformed { .. }),
            "seed {seed}: {err:?}"
        );
        // and a malformed chunk is never worth retrying
        assert_eq!(
            telos_agent::providers::retry::classify(&err),
            telos_agent::providers::retry::RetryDecision::Fail
        );
    }
}

#[test]
fn malformed_arguments_fixture_is_a_typed_error() {
    // A valid SSE envelope whose accumulated tool-call `arguments` is not
    // JSON: it MUST surface as `Malformed` carrying the raw fragment — never
    // silently become `{}`.
    let body = std::fs::read_to_string(fixtures().join("malformed-arguments.txt"))
        .expect("fixture exists");
    let err = parse_stream(&body).expect_err("malformed arguments must NOT parse");
    match err {
        ProviderError::Malformed { message } => {
            assert!(message.contains("arguments"), "{message}");
            assert!(
                message.contains("{not json"),
                "raw fragment missing: {message}"
            );
        }
        other => panic!("expected Malformed, got {other:?}"),
    }
}

#[test]
fn tool_call_without_a_name_is_malformed() {
    let body = concat!(
        "data: {\"choices\":[{\"index\":0,\"delta\":{\"tool_calls\":[{\"index\":0,\"id\":\"c\",",
        "\"type\":\"function\",\"function\":{\"arguments\":\"{}\"}}]},\"finish_reason\":\"tool_calls\"}]}\n\n",
        "data: [DONE]\n\n",
    );
    let err = parse_stream(body).expect_err("a nameless tool call must NOT parse");
    assert!(
        matches!(err, ProviderError::Malformed { ref message } if message.contains("name")),
        "{err:?}"
    );
}

#[test]
fn wellformed_stream_fixture_parses() {
    let body = concat!(
        "data: {\"choices\":[{\"delta\":{\"content\":\"fine\"}}]}\n\n",
        "data: {\"choices\":[{\"delta\":{},\"finish_reason\":\"stop\"}]}\n\n",
        "data: [DONE]\n\n",
    );
    let parsed = parse_stream(body).expect("parses");
    assert_eq!(parsed.content, "fine");
    assert_eq!(parsed.finish, "stop");
}

// ═══════════════════════════════════════════════
// W38: the two named enforcement cases
// ═══════════════════════════════════════════════

use telos_agent::model_loop::{
    run_session, AttemptAccount, AttemptCause, AttemptDecision, LoopLimits, RunConfig,
    LOOP_ATTEMPTS_BOUND, LOOP_REQUEST_BOUND, RETRY_EXHAUSTED,
};
use telos_agent::providers::CAP_DISREGARDED;
use telos_agent::types::{AgentError, ApprovalMode, Event, SessionOutcome, Toolset, TurnInput};

/// A recording host with no tools, so the loop's only provider interaction is
/// the request under test.
struct RecordHost {
    events: Vec<Event>,
}

impl Host for RecordHost {
    fn approval_mode(&self) -> ApprovalMode {
        ApprovalMode::Sovereign
    }
    fn toolset(&self) -> Toolset {
        Toolset::Coding
    }
    fn tool_specs(&self) -> &[telos_agent::ToolSpec] {
        &[]
    }
    fn cancelled(&self) -> bool {
        false
    }
    fn append(&mut self, kind: EventKind) -> Result<Event, AgentError> {
        let ev = Event::new(self.events.len() as u64, kind);
        self.events.push(ev.clone());
        Ok(ev)
    }
    fn execute(&mut self, call: &telos_agent::ToolCall) -> ToolResult {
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

/// `ctrl-w38-mock-ignores-output-cap` — a provider that ignores the cap and
/// reports more output tokens than the request declared. The allowance
/// assertion reds: the turn reaches its provider, the reported figure is above
/// the ceiling, and the turn is REFUSED with both figures named instead of
/// settling above the bound.
///
/// Falsifier: `seed-w38-wire-cap-dropped` (the cap never leaves the adapter) is
/// covered by the wire test in `providers::openai_compat`; deleting
/// `RequestBound::honoured_by`'s check in `model_loop` reds this case, because
/// the turn would then emit a response row and finish `Complete`.
#[test]
fn mock_ignoring_the_output_cap_is_refused_before_any_cost_row() {
    let mut host = RecordHost { events: Vec::new() };
    let mut provider = MockProvider::new(vec![cap_ignoring_step()]);
    let result = run_session(
        &mut host,
        &mut provider,
        TurnInput::User { text: "hi".into() },
        &RunConfig::default(),
        &LoopLimits::default(),
    )
    .expect("the run settles rather than panicking");

    assert_eq!(
        result.outcome,
        SessionOutcome::Error,
        "a turn that overran its declared ceiling must not report success"
    );
    let error = host
        .events
        .iter()
        .find_map(|e| match &e.kind {
            EventKind::ErrorRaised(err) => Some(err),
            _ => None,
        })
        .expect("the refusal is a typed row, not silence");
    assert_eq!(error.code, CAP_DISREGARDED, "refusal marker lost");
    // The refusal names BOTH figures: declared ceiling and reported actual.
    assert!(
        error
            .message
            .contains(&LOOP_REQUEST_BOUND.output_tokens.to_string()),
        "declared ceiling missing from the refusal: {}",
        error.message
    );
    assert!(
        error
            .message
            .contains(&telos_agent::providers::mock::CAP_IGNORING_OUTPUT_TOKENS.to_string()),
        "reported actual missing from the refusal: {}",
        error.message
    );
    // No cost row may exist: the turn was refused before settlement, so nothing
    // draws above the bound's figure.
    assert!(
        !host
            .events
            .iter()
            .any(|e| matches!(e.kind, EventKind::Response(_))),
        "a refused turn must emit no response (cost) row"
    );
}

/// The positive half of the same assertion: a provider that honours the cap
/// completes and does emit its response row, so the refusal above is a real
/// decision and not a blanket refusal of every turn.
#[test]
fn a_honoured_cap_completes_and_settles() {
    let mut host = RecordHost { events: Vec::new() };
    let body = concat!(
        "data: {\"choices\":[{\"index\":0,\"delta\":{\"content\":\"ok\"},",
        "\"finish_reason\":null}]}\n\n",
        "data: {\"choices\":[{\"index\":0,\"delta\":{},\"finish_reason\":\"stop\"}],",
        "\"usage\":{\"prompt_tokens\":1000,\"completion_tokens\":500}}\n\n",
        "data: [DONE]\n\n",
    );
    let mut provider = MockProvider::new(vec![MockStep {
        sse: body.to_string(),
        fail_after_bytes: None,
        fail_code: None,
    }]);
    let result = run_session(
        &mut host,
        &mut provider,
        TurnInput::User { text: "hi".into() },
        &RunConfig::default(),
        &LoopLimits::default(),
    )
    .expect("run");
    assert_eq!(result.outcome, SessionOutcome::Complete);
    assert!(
        host.events
            .iter()
            .any(|e| matches!(e.kind, EventKind::Response(_))),
        "an honoured turn settles normally"
    );
    // The declaration reaches the provider unchanged, and the assertion the
    // loop applied is the same pure function the fixture was checked against.
    assert_eq!(
        LOOP_REQUEST_BOUND.honoured_by(&Usage {
            output_tokens: Some(500),
            ..Usage::default()
        }),
        Ok(())
    );
    // The mock is a fixture, not an adapter: it takes the trait's honest
    // default and its row label is ADVISORY, not a claimed HARD control.
    let req = TurnRequest {
        model: ModelRef::parse("mock/recorded").expect("ref"),
        messages: Vec::new(),
        tools: Vec::new(),
        bound: LOOP_REQUEST_BOUND,
    };
    assert_eq!(provider.bound_capability(&req).label(), "ADVISORY");
    assert_eq!(
        req.bound.enforceable(&provider.bound_capability(&req)),
        Err(telos_agent::providers::BoundRefusal::NoProviderCeiling {
            requested: LOOP_REQUEST_BOUND.output_tokens
        })
    );
}

/// A provider that fails RETRYABLY on every call, counting the requests it was
/// actually given. `Transport` is the classifier's retry class, so the loop
/// obeys the classifier `max_retries` times — the account is what stops it.
struct AlwaysRetryable {
    requests: u64,
}

impl ChatProvider for AlwaysRetryable {
    fn stream_turn(
        &mut self,
        _req: &TurnRequest,
    ) -> Result<telos_agent::providers::TurnResponse, ProviderError> {
        self.requests += 1;
        Err(ProviderError::Transport {
            message: "connection reset".into(),
        })
    }
}

/// `ctrl-w38-retry-exhaustion-stops` — the loop stops AT the attempts bound.
/// `max_retries` is set well above [`LOOP_ATTEMPTS_BOUND`] so the classifier
/// path alone would allow more requests than the account permits: the observed
/// count is therefore attributable to the account, not to the existing count.
///
/// Falsifier: `seed-w38-retry-check-after-send` (the bound check moved after
/// `stream_turn`) yields `LOOP_ATTEMPTS_BOUND + 1` requests and this reds; so
/// does a silent exhaustion with no `retry_exhausted` row.
#[test]
fn retry_exhaustion_stops_at_the_attempts_bound() {
    let mut host = RecordHost { events: Vec::new() };
    let mut provider = AlwaysRetryable { requests: 0 };
    let limits = LoopLimits {
        max_retries: 9,
        ..LoopLimits::default()
    };
    let result = run_session(
        &mut host,
        &mut provider,
        TurnInput::User { text: "hi".into() },
        &RunConfig::default(),
        &limits,
    )
    .expect("the run settles rather than panicking");

    assert_eq!(
        provider.requests, LOOP_ATTEMPTS_BOUND,
        "the loop retried past the attempts bound (bound + 1 is the red)"
    );
    assert_eq!(result.outcome, SessionOutcome::Error);
    // The exhaustion is the existing StreamRetry-then-stop shape, marked.
    let last_retry = host
        .events
        .iter()
        .rev()
        .find_map(|e| match &e.kind {
            EventKind::StreamRetry(r) => Some(r),
            _ => None,
        })
        .expect("exhaustion is not silent");
    assert_eq!(last_retry.code, RETRY_EXHAUSTED, "exhaustion marker lost");
    // And it is a TYPED refusal naming attempts used and bound.
    let error = host
        .events
        .iter()
        .find_map(|e| match &e.kind {
            EventKind::ErrorRaised(err) => Some(err),
            _ => None,
        })
        .expect("exhaustion refusal is a typed row");
    assert_eq!(error.code, RETRY_EXHAUSTED);
    let message = &error.message;
    assert!(
        message.contains(&format!(
            "attempts used {} of bound {LOOP_ATTEMPTS_BOUND}",
            LOOP_ATTEMPTS_BOUND
        )),
        "refusal must name attempts used and bound: {message}"
    );
}

/// The retry account as a PURE decision core, with the micro-USD half driven
/// directly — the loop carries the unpriced marker because it cannot price a
/// request at this boundary, so the money bound is exercised here rather than
/// left unstated there.
#[test]
fn the_attempt_account_permits_exactly_the_bound_and_never_charges_a_refusal() {
    let mut account = AttemptAccount::new(2, 100);
    for attempt in 1..=2u64 {
        assert_eq!(
            account.permit(40),
            AttemptDecision::Permit {
                attempt,
                remaining_micro_usd: 100 - 40 * attempt
            },
            "attempt {attempt} must be permitted inside the bound"
        );
    }
    let refusal = match account.permit(1) {
        AttemptDecision::Refused(r) => r,
        other => panic!("the {}-th attempt must be refused, got {other:?}", 3),
    };
    assert_eq!(refusal.cause, AttemptCause::AttemptsBound);
    assert_eq!(refusal.attempts_used, 2);
    assert_eq!(refusal.attempts_bound, 2);
    // A request that was NOT sent is not billed.
    assert_eq!(account.attempts_used(), 2);
    assert_eq!(account.micro_usd_drawn(), 80);
    assert!(
        refusal.message().contains("attempts used 2 of bound 2"),
        "{refusal:?}"
    );

    // The money bound refuses too, and names the money figures.
    let mut money = AttemptAccount::new(10, 100);
    assert!(matches!(money.permit(60), AttemptDecision::Permit { .. }));
    let refused = match money.permit(60) {
        AttemptDecision::Refused(r) => r,
        other => panic!("an over-draw must be refused, got {other:?}"),
    };
    assert_eq!(refused.cause, AttemptCause::MicroUsdBound);
    assert_eq!(refused.micro_usd_drawn, 60);
    assert_eq!(refused.micro_usd_bound, 100);
    assert_eq!(money.micro_usd_drawn(), 60, "a refusal drew money");
}
