//! The read-side view of the schema v1.1 raw event rows
//! (`docs/DIAGNOSTICS.md` §1).
//!
//! This is deliberately a *view*, not the writer: it tolerates event kinds it
//! does not understand (so `telos-runtime stats` runs over any session log) and
//! extracts the typed rows the stats tables need. An absent number is `None`,
//! never `0`.
//!
//! **Emitter merge point.** The `prompt_block` and `response` rows are the
//! W20 contract for the loop's event emission; this module is the consumer.
//! The writer lives in `telos-agent` and is not owned by this wave.

use serde_json::Value;

use crate::stats::prefix::{BlockKind, CacheStatus, Provenance};
use crate::stats::rates::micro_from_decimal_str;
use crate::stats::StatsError;

/// The schema's decimal `cost.usd` read exactly (`micro_from_decimal_str`), or
/// an integer `cost.micro_usd`. A JSON number is routed through its own decimal
/// spelling, never `as_f64`.
fn micro_from_json_decimal(value: &Value) -> Option<i64> {
    match value {
        Value::String(s) => micro_from_decimal_str(s).ok(),
        Value::Number(n) => micro_from_decimal_str(&n.to_string()).ok(),
        _ => None,
    }
}

/// One parsed JSONL line with its common fields lifted out.
#[derive(Clone, Debug)]
pub struct RawEvent {
    pub seq: u64,
    pub kind: String,
    pub session: Option<String>,
    pub turn: Option<u64>,
    pub provider: Option<String>,
    pub model: Option<String>,
    pub value: Value,
}

impl RawEvent {
    pub fn parse_line(line: &str) -> Result<Self, StatsError> {
        let value: Value =
            serde_json::from_str(line).map_err(|e| StatsError::Raw(format!("bad JSON: {e}")))?;
        let obj = value
            .as_object()
            .ok_or_else(|| StatsError::Raw("event is not a JSON object".into()))?;
        let kind = obj
            .get("type")
            .and_then(Value::as_str)
            .ok_or_else(|| StatsError::Raw("event missing `type`".into()))?
            .to_string();
        let seq = obj
            .get("seq")
            .and_then(Value::as_u64)
            .ok_or_else(|| StatsError::Raw("event missing `seq`".into()))?;
        let session = obj
            .get("session")
            .and_then(Value::as_str)
            .or_else(|| obj.get("session_id").and_then(Value::as_str))
            .map(str::to_string);
        Ok(Self {
            seq,
            kind,
            session,
            turn: obj.get("turn").and_then(Value::as_u64),
            provider: obj
                .get("provider")
                .and_then(Value::as_str)
                .map(str::to_string),
            model: obj.get("model").and_then(Value::as_str).map(str::to_string),
            value,
        })
    }

    fn payload_i64(&self, key: &str) -> Option<i64> {
        self.value.get(key).and_then(Value::as_i64)
    }

    fn payload_u64(&self, key: &str) -> Option<u64> {
        self.value.get(key).and_then(Value::as_u64)
    }

    fn payload_str(&self, key: &str) -> Option<&str> {
        self.value.get(key).and_then(Value::as_str)
    }
}

/// Parse every non-blank line of a JSONL log.
pub fn parse_jsonl(text: &str) -> Result<Vec<RawEvent>, StatsError> {
    text.lines()
        .filter(|l| !l.trim().is_empty())
        .map(RawEvent::parse_line)
        .collect()
}

/// `request` row.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RequestRow {
    pub session: String,
    pub turn: u64,
    pub attempt: u64,
    pub request_hash: Option<String>,
    pub queue_ms: Option<i64>,
    pub ttft_ms: Option<i64>,
    pub stream_ms: Option<i64>,
    /// The request's declared prompt-token total, when the emitter records one.
    /// `None` means "unknown", so the composition-sum check cannot fire.
    pub prompt_tokens: Option<i64>,
}

impl RequestRow {
    pub fn from_event(e: &RawEvent) -> Option<Self> {
        (e.kind == "request").then(|| Self {
            session: e.session.clone().unwrap_or_default(),
            turn: e.turn.unwrap_or(0),
            attempt: e.payload_u64("attempt").unwrap_or(1),
            request_hash: e.payload_str("request_hash").map(str::to_string),
            queue_ms: e.payload_i64("queue_ms"),
            ttft_ms: e.payload_i64("ttft_ms"),
            stream_ms: e.payload_i64("stream_ms"),
            prompt_tokens: e
                .payload_i64("prompt_tokens")
                .or_else(|| e.payload_i64("total_tokens")),
        })
    }
}

/// `prompt_block` row. `tokens` absent is unknown, never zero.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PromptBlockRow {
    pub session: String,
    pub turn: u64,
    pub attempt: u64,
    pub index: i64,
    pub kind: BlockKind,
    pub tokens: Option<i64>,
    /// The provenance the event *declared* (`docs/DIAGNOSTICS.md` §1
    /// `tokens + source`); `None` means the emitter did not declare one.
    pub source: Option<Provenance>,
    pub bytes: i64,
    pub cache_status: CacheStatus,
    pub prefix_hash: Option<String>,
    pub block_id: Option<String>,
}

impl PromptBlockRow {
    pub fn from_event(e: &RawEvent) -> Option<Self> {
        (e.kind == "prompt_block").then(|| Self {
            session: e.session.clone().unwrap_or_default(),
            turn: e.turn.unwrap_or(0),
            attempt: e.payload_u64("attempt").unwrap_or(1),
            index: e.payload_i64("index").unwrap_or(0),
            kind: BlockKind::parse(e.payload_str("kind").unwrap_or("other")),
            tokens: e.payload_i64("tokens"),
            source: match e.payload_str("source") {
                Some("provider_reported") => Some(Provenance::ProviderReported),
                Some("estimated") => Some(Provenance::Estimated),
                Some("counterfactual") => Some(Provenance::Counterfactual),
                _ => None,
            },
            bytes: e.payload_i64("bytes").unwrap_or(0),
            cache_status: CacheStatus::parse(e.payload_str("cache_status").unwrap_or("miss")),
            prefix_hash: e.payload_str("prefix_hash").map(str::to_string),
            block_id: e.payload_str("block_id").map(str::to_string),
        })
    }

    /// The provenance of `tokens`: the declared source when present, else
    /// inferred from whether a number exists. Never re-derives an explicit
    /// declaration (`docs/DIAGNOSTICS.md` §0.3 provenance control).
    pub fn tokens_source(&self) -> Provenance {
        self.source
            .unwrap_or_else(|| Provenance::from_reported(self.tokens.is_some()))
    }
}

/// `response` row. The same row the cost engine consumes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ResponseRow {
    pub session: String,
    pub turn: u64,
    pub attempt: u64,
    pub input: Option<i64>,
    pub output: Option<i64>,
    pub reasoning: Option<i64>,
    pub cache_read: Option<i64>,
    pub cache_write: Option<i64>,
    /// The schema cost (`docs/DIAGNOSTICS.md` §1 `cost {usd, aud,
    /// rate_version}`). Authoritative when present; validated against the
    /// recomputation and any disagreement is labelled.
    pub schema_cost_micro_usd: Option<i64>,
    /// The non-schema top-level `cost_micro_usd` spelling. Never displayed
    /// unless it can be validated; it MUST NOT win over a recomputable value.
    pub cost_micro_usd: Option<i64>,
    pub rate_version: Option<String>,
    pub source: Provenance,
    /// Time to the first streamed token, in milliseconds. `None` when the
    /// provider did not stream — a non-streaming call has no first-token
    /// instant — or reported no timing. Unknown, never zero: `0` would read as
    /// "infinitely fast" (`docs/DIAGNOSTICS.md` §0.3).
    pub ttft_ms: Option<i64>,
    /// The provider-measured whole-call duration in milliseconds (request sent
    /// → last token, so it CONTAINS [`ResponseRow::ttft_ms`]). `None` when
    /// nobody measured it.
    pub stream_ms: Option<i64>,
}

impl ResponseRow {
    pub fn from_event(e: &RawEvent) -> Option<Self> {
        if e.kind != "response" {
            return None;
        }
        let source = match e.payload_str("source") {
            Some("estimated") => Provenance::Estimated,
            Some("counterfactual") => Provenance::Counterfactual,
            _ => Provenance::ProviderReported,
        };
        let schema_cost_micro_usd = e.value.get("cost").and_then(|c| {
            c.get("usd")
                .and_then(micro_from_json_decimal)
                .or_else(|| c.get("micro_usd").and_then(Value::as_i64))
        });
        let cost_micro_usd = e.payload_i64("cost_micro_usd");
        let rate_version = e
            .payload_str("rate_version")
            .or_else(|| {
                e.value
                    .get("cost")
                    .and_then(|c| c.get("rate_version"))
                    .and_then(Value::as_str)
            })
            .map(str::to_string);
        Some(Self {
            session: e.session.clone().unwrap_or_default(),
            turn: e.turn.unwrap_or(0),
            attempt: e.payload_u64("attempt").unwrap_or(1),
            input: e
                .payload_i64("in_tokens")
                .or_else(|| e.payload_i64("input")),
            output: e
                .payload_i64("out_tokens")
                .or_else(|| e.payload_i64("output")),
            reasoning: e
                .payload_i64("reasoning_tokens")
                .or_else(|| e.payload_i64("reasoning")),
            cache_read: e
                .payload_i64("cache_read_tokens")
                .or_else(|| e.payload_i64("cache_read")),
            cache_write: e
                .payload_i64("cache_write_tokens")
                .or_else(|| e.payload_i64("cache_write")),
            schema_cost_micro_usd,
            cost_micro_usd,
            rate_version,
            source,
            ttft_ms: e.payload_i64("ttft_ms"),
            stream_ms: e.payload_i64("stream_ms"),
        })
    }

    /// Whether the provider reported every token bucket.
    pub fn reported(&self) -> bool {
        self.input.is_some()
            && self.output.is_some()
            && self.cache_read.is_some()
            && self.cache_write.is_some()
    }

    /// The GENERATION duration in milliseconds: `stream_ms − ttft_ms`, the
    /// window from the first token to the last.
    ///
    /// `None` unless both halves are known and `stream_ms >= ttft_ms`. A call
    /// whose first-token instant nobody measured has no separable generation
    /// window — its whole duration is prefill and generation fused — and
    /// `stream_ms < ttft_ms` is a clock regression, not a negative duration.
    /// Both refuse rather than yield a figure.
    pub fn generation_ms(&self) -> Option<i64> {
        let stream = self.stream_ms?;
        let ttft = self.ttft_ms?;
        stream.checked_sub(ttft).filter(|gen| *gen > 0)
    }

    /// The five disjoint buckets summed (`docs/DIAGNOSTICS.md` §0). `None`
    /// when ANY bucket is unknown: an unknown bucket is not a zero, so a total
    /// over it understates the call.
    pub fn total_tokens(&self) -> Option<i64> {
        let sum = i128::from(self.input?)
            + i128::from(self.output?)
            + i128::from(self.reasoning?)
            + i128::from(self.cache_read?)
            + i128::from(self.cache_write?);
        i64::try_from(sum).ok()
    }

    /// `tokens × 1000 / ms` in tokens per second, refusing a non-positive
    /// window. A zero-duration measurement would divide by zero, and an
    /// infinite rate is the one figure this row must never publish.
    fn tok_per_sec(tokens: i64, ms: i64) -> Option<f64> {
        (ms > 0).then(|| tokens as f64 * 1000.0 / ms as f64)
    }

    /// Output tokens per SECOND over the generation window
    /// ([`ResponseRow::generation_ms`]): the decode rate with prefill excluded.
    ///
    /// `None` when the output count or the window is unknown — never `0.0`
    /// (which reads as "generated nothing") and never `inf`.
    pub fn output_tokens_per_sec(&self) -> Option<f64> {
        Self::tok_per_sec(self.output?, self.generation_ms()?)
    }

    /// Total tokens per SECOND over the whole call's wall
    /// ([`ResponseRow::stream_ms`]): every token the call moved, over the time
    /// the call took end to end, prefill included. Same refusals as
    /// [`ResponseRow::output_tokens_per_sec`].
    pub fn total_tokens_per_sec(&self) -> Option<f64> {
        Self::tok_per_sec(self.total_tokens()?, self.stream_ms?)
    }
}

/// `tool` row, reduced to the typed `tools` columns.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ToolRow {
    pub session: String,
    pub turn: u64,
    pub name: String,
    pub args_digest: Option<String>,
    pub duration_us: Option<i64>,
    pub output_bytes: Option<i64>,
    pub output_tokens: Option<i64>,
    pub ok: bool,
    pub error_class: Option<String>,
}

impl ToolRow {
    pub fn from_event(e: &RawEvent) -> Option<Self> {
        (e.kind == "tool").then(|| Self {
            session: e.session.clone().unwrap_or_default(),
            turn: e.turn.unwrap_or(0),
            name: e.payload_str("name").unwrap_or("unknown").to_string(),
            args_digest: e.payload_str("args_digest").map(str::to_string),
            duration_us: e.payload_i64("duration_us"),
            output_bytes: e.payload_i64("output_bytes"),
            output_tokens: e.payload_i64("output_tokens"),
            ok: e.value.get("ok").and_then(Value::as_bool).unwrap_or(false),
            error_class: e.payload_str("error_class").map(str::to_string),
        })
    }
}

/// `compaction` row.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CompactionRow {
    pub session: String,
    pub turn: u64,
    pub trigger: String,
    pub boundary_id: Option<String>,
    pub tokens_before: Option<i64>,
    pub tokens_after: Option<i64>,
    pub saved: Option<i64>,
    pub cache_break: bool,
}

impl CompactionRow {
    pub fn from_event(e: &RawEvent) -> Option<Self> {
        (e.kind == "compaction").then(|| Self {
            session: e.session.clone().unwrap_or_default(),
            turn: e.turn.unwrap_or(0),
            trigger: e.payload_str("trigger").unwrap_or("unknown").to_string(),
            boundary_id: e.payload_str("boundary_id").map(str::to_string),
            tokens_before: e.payload_i64("tokens_before"),
            tokens_after: e.payload_i64("tokens_after"),
            saved: e.payload_i64("saved"),
            cache_break: e
                .value
                .get("cache_break")
                .and_then(Value::as_bool)
                .unwrap_or(false),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_typed_rows_and_omits_unknown_numbers() {
        let events = parse_jsonl(
            r#"{"v":1,"seq":0,"type":"session_started","session":"s","model":"deepseek/deepseek-chat"}
{"v":1,"seq":1,"type":"request","session":"s","turn":1,"attempt":1,"ttft_ms":12}
{"v":1,"seq":2,"type":"prompt_block","session":"s","turn":1,"attempt":1,"index":0,"kind":"system","tokens":10,"bytes":4,"cache_status":"read","prefix_hash":"ab"}
{"v":1,"seq":3,"type":"prompt_block","session":"s","turn":1,"attempt":1,"index":1,"kind":"history","bytes":4,"cache_status":"write"}
{"v":1,"seq":4,"type":"response","session":"s","turn":1,"attempt":1,"in_tokens":5,"cache_read_tokens":10,"cache_write_tokens":2,"rate_version":"v1"}
{"v":1,"seq":5,"type":"unknown_kind","session":"s"}
"#,
        )
        .unwrap();
        assert_eq!(events.len(), 6);
        let req = RequestRow::from_event(&events[1]).unwrap();
        assert_eq!(req.ttft_ms, Some(12));
        assert_eq!(req.queue_ms, None, "unknown is not zero");
        let block = PromptBlockRow::from_event(&events[2]).unwrap();
        assert_eq!(block.kind, BlockKind::System);
        assert_eq!(block.cache_status, CacheStatus::Read);
        let missing = PromptBlockRow::from_event(&events[3]).unwrap();
        assert_eq!(missing.tokens, None);
        let resp = ResponseRow::from_event(&events[4]).unwrap();
        assert_eq!(resp.cache_read, Some(10));
        assert_eq!(resp.output, None);
        assert!(!resp.reported());
        // The unknown kind is tolerated and yields no typed row.
        assert!(ResponseRow::from_event(&events[5]).is_none());
    }

    #[test]
    fn source_label_is_preserved() {
        let e = RawEvent::parse_line(
            r#"{"seq":0,"type":"response","session":"s","turn":1,"source":"estimated"}"#,
        )
        .unwrap();
        assert_eq!(
            ResponseRow::from_event(&e).unwrap().source,
            Provenance::Estimated
        );
    }

    fn response(line: &str) -> ResponseRow {
        ResponseRow::from_event(&RawEvent::parse_line(line).expect("parse")).expect("response row")
    }

    /// The control for `DEEP-TOKENS-PER-SEC`: a known token count and a known
    /// duration give the EXACT tokens/second, both ways.
    ///
    /// 800 output tokens over a 1000 ms generation window is 800.0 tok/s; 2000
    /// total tokens over a 2000 ms whole call is 1000.0 tok/s. The two differ
    /// because the generation window excludes the 1000 ms the provider spent
    /// before its first token, which is exactly the distinction the row exists
    /// to keep.
    #[test]
    fn known_tokens_and_duration_give_the_exact_rate_both_ways() {
        let row = response(
            r#"{"seq":0,"type":"response","session":"s","turn":1,"attempt":1,
                "in_tokens":500,"out_tokens":800,"reasoning_tokens":100,
                "cache_read_tokens":400,"cache_write_tokens":200,
                "ttft_ms":1000,"stream_ms":2000}"#,
        );
        assert_eq!(row.ttft_ms, Some(1000));
        assert_eq!(row.stream_ms, Some(2000));
        // generation window = stream_ms - ttft_ms
        assert_eq!(row.generation_ms(), Some(1000));
        // 500 + 800 + 100 + 400 + 200, the five disjoint buckets.
        assert_eq!(row.total_tokens(), Some(2000));
        // output over generation: 800 * 1000 / 1000
        assert_eq!(row.output_tokens_per_sec(), Some(800.0));
        // total over wall: 2000 * 1000 / 2000
        assert_eq!(row.total_tokens_per_sec(), Some(1000.0));
    }

    /// The second half of the control: a NON-STREAMING response measured no
    /// first-token instant, so TTFT — and every rate derived from it — is
    /// UNKNOWN. A mutation that wrote `0` here reddens this test, because `0`
    /// would read as "infinitely fast".
    #[test]
    fn non_streaming_response_leaves_ttft_unknown_not_zero() {
        let row = response(
            r#"{"seq":0,"type":"response","session":"s","turn":1,"attempt":1,
                "in_tokens":500,"out_tokens":800,"reasoning_tokens":100,
                "cache_read_tokens":400,"cache_write_tokens":200}"#,
        );
        assert_eq!(row.ttft_ms, None, "no stream, no first-token instant");
        assert_eq!(row.stream_ms, None, "unknown timing is not zero");
        assert_eq!(row.generation_ms(), None, "no window, no window");
        assert_eq!(row.output_tokens_per_sec(), None);
        assert_eq!(row.total_tokens_per_sec(), None);
        // The buckets are still reported; only the timing is absent.
        assert_eq!(row.total_tokens(), Some(2000));
    }

    /// A zero duration is not a fast call, it is an absent measurement: the
    /// provider timing path reports milliseconds, and a `0` there means the
    /// span was never observed. Refuse the rate rather than divide by zero
    /// (`generation_ms` requires a positive window).
    #[test]
    fn a_zero_window_is_refused_rather_than_divided() {
        let degenerate =
            response(r#"{"seq":0,"type":"response","out_tokens":800,"ttft_ms":0,"stream_ms":0}"#);
        assert_eq!(degenerate.generation_ms(), None, "0ms is not a window");
        assert_eq!(degenerate.output_tokens_per_sec(), None);
        assert_eq!(degenerate.total_tokens_per_sec(), None);
        // A total that overflows i64 is refused as unknown, not wrapped.
        let huge = response(
            r#"{"seq":0,"type":"response","in_tokens":9223372036854775807,
                "out_tokens":9223372036854775807,"reasoning_tokens":0,
                "cache_read_tokens":0,"cache_write_tokens":0,"stream_ms":1000}"#,
        );
        assert_eq!(huge.total_tokens(), None, "an i64 overflow is not a total");
        assert_eq!(huge.total_tokens_per_sec(), None);
    }

    /// A `stream_ms` below `ttft_ms` is a clock regression, not a negative
    /// duration: the whole call cannot be shorter than its own first token.
    #[test]
    fn a_stream_shorter_than_its_ttft_is_refused() {
        let regressed = response(
            r#"{"seq":0,"type":"response","out_tokens":800,"ttft_ms":900,"stream_ms":400}"#,
        );
        assert_eq!(regressed.generation_ms(), None);
        assert_eq!(regressed.output_tokens_per_sec(), None);
    }

    /// The emitter's row and this view agree on the spellings: the JSONL the
    /// loop writes is what these three tests parse. Without the relay in
    /// `emit_response` every rate above would be `None` on a real run.
    #[test]
    fn timing_survives_the_round_trip_off_the_emitter_spelling() {
        let row = response(
            r#"{"seq":0,"type":"response","session":"s","turn":1,"attempt":1,
                "out_tokens":120,"ttft_ms":250,"stream_ms":1000}"#,
        );
        // 120 output over the 750 ms generation window.
        assert_eq!(row.generation_ms(), Some(750));
        assert_eq!(row.output_tokens_per_sec(), Some(160.0));
        // An unknown reasoning bucket refuses the total-side rate; the
        // output-side rate does not need it.
        assert_eq!(row.total_tokens(), None);
        assert_eq!(row.total_tokens_per_sec(), None);
    }
}
