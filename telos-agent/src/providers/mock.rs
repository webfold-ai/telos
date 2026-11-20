//! The mock provider (T2): replays recorded SSE streams through the SAME
//! parser/assembler as the real client, with optional scripted mid-stream
//! failures. No provider quirks — a mock that special-cased anything would
//! make the loop tests meaningless.

use std::path::Path;

use serde::Deserialize;
use serde_json::Value;

use super::retry::ProviderError;
use super::sse::{SseMessage, SseParser, StreamAssembler};
use super::{
    ChatProvider, ProgressBody, ProgressScope, ProgressSink, ProviderProgress, TurnRequest,
    TurnResponse,
};
use crate::types::AgentError;

/// One scripted provider step.
#[derive(Clone, Debug, Deserialize)]
pub struct MockStep {
    /// The recorded SSE body to replay verbatim.
    pub sse: String,
    /// If set, the stream fails after this many replayed bytes with this
    /// error (mid-stream error/retry property).
    pub fail_after_bytes: Option<usize>,
    /// Error code for the injected failure (default `stream_reset`).
    #[serde(default)]
    pub fail_code: Option<String>,
}

/// Deterministic splitmix64 — reproducible "random" chunk splits.
pub struct Rng(pub u64);

impl Rng {
    pub fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E3779B97F4A7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58476D1CE4E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D049BB133111EB);
        z ^ (z >> 31)
    }
    pub fn below(&mut self, bound: usize) -> usize {
        if bound == 0 {
            0
        } else {
            (self.next_u64() % bound as u64) as usize
        }
    }
}

pub struct MockProvider {
    steps: Vec<MockStep>,
    next: usize,
    rng: Rng,
    /// Maximum bytes per fed chunk (random in 1..=max_chunk).
    max_chunk: usize,
    /// Scripted TTFT/total-stream time reported on every response (deterministic
    /// stand-in for a provider-measured value; `None` = not reported).
    ttft_ms: Option<u64>,
    /// W09: replay the final step for every later request. A daemon tick has no
    /// fixed request count, so a scripted provider may stand in for many turns.
    repeat: bool,
}

impl MockProvider {
    pub fn new(steps: Vec<MockStep>) -> Self {
        Self {
            steps,
            next: 0,
            rng: Rng(0x53656564_30310000),
            max_chunk: 7,
            ttft_ms: None,
            repeat: false,
        }
    }

    /// W09: replay the final scripted step for every later request (a daemon
    /// tick has no fixed request count). An empty fixture still errors.
    pub fn for_every_step(mut self) -> Self {
        self.repeat = true;
        self
    }

    pub fn with_seed(mut self, seed: u64) -> Self {
        self.rng = Rng(seed | 1);
        self
    }

    /// Report a deterministic TTFT (and equal total stream time) on every
    /// response, so the loop's `request.ttft_ms` relay is testable without a
    /// clock.
    pub fn with_ttft_ms(mut self, ms: u64) -> Self {
        self.ttft_ms = Some(ms);
        self
    }

    pub fn from_fixture(path: &Path) -> Result<Self, AgentError> {
        let text = std::fs::read_to_string(path)
            .map_err(|e| AgentError::Usage(format!("read fixture {}: {e}", path.display())))?;
        #[derive(Deserialize)]
        struct Fixture {
            #[serde(default)]
            steps: Vec<MockStep>,
        }
        let fixture: Fixture = serde_json::from_str(&text)
            .map_err(|e| AgentError::Usage(format!("parse fixture {}: {e}", path.display())))?;
        Ok(Self::new(fixture.steps))
    }

    /// Replay one recorded stream with random byte splits, optionally failing
    /// mid-stream after `fail_after_bytes` bytes.
    ///
    /// `observe` is the IL5/B live-progress route: `Some` reports every event's
    /// wire delta through `sink` as the replay reads it, and `None` reports
    /// nothing — the same `stream_turn` behaviour, not a second replay path.
    fn replay(
        &mut self,
        step: &MockStep,
        mut observe: Option<(&ProgressScope, &mut dyn ProgressSink)>,
    ) -> Result<TurnResponse, ProviderError> {
        let mut parser = SseParser::new();
        let mut assembler = StreamAssembler::new();
        let fail_at = step.fail_after_bytes;
        let mut fed: usize = 0;
        let mut rest = step.sse.as_bytes();
        while !rest.is_empty() {
            let bound = self.max_chunk.min(rest.len());
            let cut = 1 + self.rng.below(bound);
            let (chunk, tail) = rest.split_at(cut.min(rest.len()));
            rest = tail;
            fed += chunk.len();
            if let Some(at) = fail_at {
                if fed >= at {
                    // the partial stream is simply dead here: the loop discards
                    // its in-progress request and asks the classifier
                    let code = step.fail_code.clone().unwrap_or_else(|| "reset".into());
                    return Err(ProviderError::Stream {
                        code,
                        message: format!("injected mid-stream failure after {fed} bytes"),
                    });
                }
            }
            for msg in parser.feed(chunk) {
                if let Some((scope, sink)) = observe.as_mut() {
                    publish(&msg, scope, sink);
                }
                assembler.apply(&msg)?;
            }
        }
        for msg in parser.finish() {
            if let Some((scope, sink)) = observe.as_mut() {
                publish(&msg, scope, sink);
            }
            assembler.apply(&msg)?;
        }
        assembler.finish()
    }
}

/// IL5/B: report ONE replayed event's wire delta through the sink, in the same
/// spellings [`StreamAssembler`] reads (`content`, `reasoning_content` with the
/// `reasoning` fallback, `tool_calls[].{id, function.{name, arguments}}`).
///
/// This is `openai_compat`'s own `publish`, which is private to that module. The
/// second copy is the price of a mock that STREAMS instead of swallowing: a mock
/// that published its settled content as one delta would claim a whole response
/// arrived at once, which is exactly what [`ChatProvider::stream_turn_with_progress`]
///'s default rule refuses to let an adapter with an incremental source say.
fn publish(msg: &SseMessage, scope: &ProgressScope, sink: &mut dyn ProgressSink) {
    let SseMessage::Data(text) = msg else {
        return;
    };
    let delta = serde_json::from_str::<Value>(text).ok().and_then(|value| {
        value
            .get("choices")?
            .as_array()?
            .first()?
            .get("delta")?
            .as_object()
            .cloned()
    });
    let Some(delta) = delta else {
        return;
    };
    let delta = Value::Object(delta);
    if let Some(text) = delta.get("content").and_then(Value::as_str) {
        emit(sink, scope, ProgressBody::TextDelta { text: text.into() });
    }
    if let Some(text) = delta
        .get("reasoning_content")
        .or_else(|| delta.get("reasoning"))
        .and_then(Value::as_str)
    {
        emit(
            sink,
            scope,
            ProgressBody::ReasoningDelta { text: text.into() },
        );
    }
    let calls = delta.get("tool_calls").and_then(Value::as_array);
    for call in calls.into_iter().flatten() {
        let index = call.get("index").and_then(Value::as_u64).unwrap_or(0);
        let given = call.get("id").and_then(Value::as_str).unwrap_or_default();
        let call_id = if given.is_empty() {
            format!("#{index}")
        } else {
            given.to_string()
        };
        let function = call.get("function");
        let name = function
            .and_then(|f| f.get("name"))
            .and_then(Value::as_str)
            .unwrap_or_default();
        if !given.is_empty() || !name.is_empty() {
            emit(
                sink,
                scope,
                ProgressBody::ToolCallStarted {
                    call_id: call_id.clone(),
                    name: name.into(),
                },
            );
        }
        if let Some(fragment) = function
            .and_then(|f| f.get("arguments"))
            .and_then(Value::as_str)
        {
            emit(
                sink,
                scope,
                ProgressBody::ToolCallFragment {
                    call_id,
                    fragment: fragment.into(),
                },
            );
        }
    }
}

/// One event, keyed from the attempt's shared scope: [`ProviderProgress::new`].
fn emit(sink: &mut dyn ProgressSink, scope: &ProgressScope, body: ProgressBody) {
    sink.on_progress(ProviderProgress::new(scope, body));
}

impl ChatProvider for MockProvider {
    fn stream_turn(&mut self, req: &TurnRequest) -> Result<TurnResponse, ProviderError> {
        self.turn(req, None)
    }

    /// IL5/B: the replay reports each recorded event's delta as it reads it, so
    /// a surface folding this mock's progress sees the answer arrive rather than
    /// appear whole at the end. The assembler stays the authority and the
    /// returned [`TurnResponse`] is byte-identical to the no-sink path — the
    /// only difference is what the sink is told on the way.
    fn stream_turn_with_progress(
        &mut self,
        req: &TurnRequest,
        scope: &ProgressScope,
        sink: &mut dyn ProgressSink,
    ) -> Result<TurnResponse, ProviderError> {
        self.turn(req, Some((scope, sink)))
    }
}

impl MockProvider {
    /// The one step-taking body both trait entries share, so the observed and
    /// the unobserved replay cannot drift: `observe` is the whole difference.
    fn turn(
        &mut self,
        _req: &TurnRequest,
        observe: Option<(&ProgressScope, &mut dyn ProgressSink)>,
    ) -> Result<TurnResponse, ProviderError> {
        let index = if self.next < self.steps.len() {
            self.next
        } else if self.repeat && !self.steps.is_empty() {
            self.steps.len() - 1
        } else {
            return Err(ProviderError::Stream {
                code: "fixture_exhausted".into(),
                message: format!("mock fixture ran out at step {}", self.next),
            });
        };
        let step = self.steps[index].clone();
        self.next += 1;
        let mut resp = self.replay(&step, observe)?;
        resp.ttft_ms = self.ttft_ms;
        resp.stream_ms = self.ttft_ms;
        Ok(resp)
    }
}

/// W38 T2, the OPPONENT: a recorded stream whose `usage` reports
/// `output_tokens` ABOVE the ceiling the request declared — a provider that
/// ignored the cap and billed past it. Replayed through the SAME
/// parser/assembler as every other fixture, so the enforcement claim has an
/// adversary instead of a cooperating mock.
///
/// The figure is [`CAP_IGNORING_OUTPUT_TOKENS`]; the declaration it overruns
/// is [`crate::model_loop::LOOP_REQUEST_BOUND`]'s output ceiling, which is
/// lower. A mock that honoured the cap would make the assertion in
/// `ctrl-w38-mock-ignores-output-cap` unfalsifiable.
pub const CAP_IGNORING_OUTPUT_TOKENS: u64 = 9_999;

pub const CAP_IGNORING_SSE: &str = concat!(
    "data: {\"choices\":[{\"index\":0,\"delta\":{\"role\":\"assistant\",\"content\":\"ok\"},",
    "\"finish_reason\":null}]}\n\n",
    "data: {\"choices\":[{\"index\":0,\"delta\":{},\"finish_reason\":\"stop\"}],",
    "\"usage\":{\"prompt_tokens\":1000,\"completion_tokens\":9999}}\n\n",
    "data: [DONE]\n\n",
);

/// A [`MockStep`] over [`CAP_IGNORING_SSE`], for the cap-ignored opponent.
pub fn cap_ignoring_step() -> MockStep {
    MockStep {
        sse: CAP_IGNORING_SSE.to_string(),
        fail_after_bytes: None,
        fail_code: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn step(body: &str) -> MockStep {
        MockStep {
            sse: body.to_string(),
            fail_after_bytes: None,
            fail_code: None,
        }
    }

    const BODY: &str = concat!(
        "data: {\"choices\":[{\"delta\":{\"content\":\"hi\"}}]}\n\n",
        "data: {\"choices\":[{\"delta\":{},\"finish_reason\":\"stop\"}]}\n\n",
        "data: [DONE]\n\n",
    );

    #[test]
    fn replays_recorded_stream_regardless_of_split_seed() {
        let baseline = MockProvider::new(vec![step(BODY)])
            .with_seed(1)
            .stream_turn(&turn_req())
            .expect("baseline");
        assert_eq!(baseline.content, "hi");
        for seed in 2..40u64 {
            let got = MockProvider::new(vec![step(BODY)])
                .with_seed(seed)
                .stream_turn(&turn_req())
                .expect("replay");
            assert_eq!(got, baseline, "seed {seed} drifted");
        }
    }

    #[test]
    fn scripted_mid_stream_failure_fires_after_partial_bytes() {
        let mut mock = MockProvider::new(vec![MockStep {
            sse: BODY.to_string(),
            fail_after_bytes: Some(10),
            fail_code: None,
        }]);
        let err = mock.stream_turn(&turn_req()).expect_err("must fail");
        assert!(
            matches!(err, ProviderError::Stream { ref code, .. } if code == "reset"),
            "{err:?}"
        );
        assert_eq!(
            super::super::retry::classify(&err),
            super::super::retry::RetryDecision::Retry
        );
    }

    #[test]
    fn exhausted_fixture_is_a_typed_error() {
        let mut mock = MockProvider::new(Vec::new());
        let err = mock.stream_turn(&turn_req()).expect_err("empty");
        assert!(
            matches!(err, ProviderError::Stream { ref code, .. } if code == "fixture_exhausted")
        );
    }

    #[test]
    fn the_cap_ignoring_fixture_really_reports_above_the_declared_ceiling() {
        // A mock that did NOT ignore the cap would make the loop's allowance
        // assertion unfalsifiable, so the opponent is checked from the
        // assembler side too: the reported figure must exceed the ceiling the
        // loop declares.
        let mut mock = MockProvider::new(vec![cap_ignoring_step()]);
        let req = turn_req();
        let resp = mock.stream_turn(&req).expect("replay");
        assert_eq!(resp.usage.output_tokens, Some(CAP_IGNORING_OUTPUT_TOKENS));
        let declared = crate::model_loop::LOOP_REQUEST_BOUND;
        assert!(
            CAP_IGNORING_OUTPUT_TOKENS > declared.output_tokens,
            "the opponent must overrun the declared ceiling"
        );
        assert!(
            declared.honoured_by(&resp.usage).is_err(),
            "the declared ceiling must be violated by this fixture"
        );
        // The mock sends no ceiling to anyone, so it takes the trait's honest
        // default: ADVISORY, not a claimed enforcement.
        assert_eq!(mock.bound_capability(&req).label(), "ADVISORY");
    }

    /// IL5/B: the replay REPORTS its recorded deltas through a live sink as it
    /// reads them, and the settled response is byte-identical to the one the
    /// unobserved path returns.
    ///
    /// Without this override the mock takes
    /// [`ChatProvider::stream_turn_with_progress`]'s DEFAULT — report nothing —
    /// so every surface that watches a mock-driven turn would watch it go blank.
    /// Falsifier: delete the override, or the `publish` call inside `replay`, and
    /// the sink's rendered event list reds with nothing after `started`.
    #[test]
    fn the_replay_reports_its_deltas_through_a_progress_sink() {
        use crate::host::progress::{CoalescingSink, ProgressLog, PROGRESS_COALESCE_BYTES};

        let mut observed = ProgressLog::default();
        let scope = ProgressScope::new(0, 1, "t0c1a1");
        let req = turn_req();
        let watched = {
            let mut sink = CoalescingSink::new(&mut observed, PROGRESS_COALESCE_BYTES);
            MockProvider::new(vec![step(BODY)])
                .with_seed(7)
                .stream_turn_with_progress(&req, &scope, &mut sink)
                .expect("replay")
        };
        let plain = MockProvider::new(vec![step(BODY)])
            .with_seed(7)
            .stream_turn(&req)
            .expect("replay");

        assert_eq!(
            watched, plain,
            "attaching a sink MUST NOT change the settled response"
        );
        assert_eq!(
            observed.text_of((0, 1, "t0c1a1")),
            watched.content,
            "the streamed text is the settled content, counted once"
        );
        assert!(
            observed
                .rendered()
                .iter()
                .any(|line| line.starts_with("text@")),
            "the replay MUST publish its content deltas: {:?}",
            observed.rendered()
        );
    }

    fn turn_req() -> TurnRequest {
        TurnRequest {
            model: super::super::ModelRef::parse("mock/recorded").expect("ref"),
            messages: Vec::new(),
            tools: Vec::new(),
            bound: crate::model_loop::LOOP_REQUEST_BOUND,
        }
    }
}
