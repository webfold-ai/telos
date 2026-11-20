//! W20b — the additive schema v1.1 payloads the loop emits
//! (`docs/DIAGNOSTICS.md` §1). Every optional field is omitted when unknown;
//! `None` is never serialized as `0` (`docs/DIAGNOSTICS.md` §0.3).

use serde::{Deserialize, Serialize};

use telos_core::stats::prefix::{BlockKind, CacheStatus, Provenance};

/// A money value attached to a `response` row (`docs/DIAGNOSTICS.md` §1
/// `cost {usd, aud, rate_version}`). `usd` is an exact decimal string at
/// micro-USD precision; `aud` is only present when a conversion source
/// reported it. A missing `rate_version` means the emitter MUST NOT write a
/// cost at all (refuse, never approximate).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Cost {
    /// Exact USD decimal (micro-USD precision), e.g. `"0.000420"`.
    pub usd: String,
    /// Exact AUD decimal, when a conversion source reported it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub aud: Option<String>,
    /// The rate-table version the cost is computed against.
    pub rate_version: String,
}

/// One `prompt_block` row: an ordered prompt section with its attribution.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PromptBlockEvent {
    pub session: String,
    pub turn: u64,
    pub attempt: u64,
    pub index: u32,
    pub kind: BlockKind,
    /// Token count; absent is unknown, never zero.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tokens: Option<u64>,
    /// Provenance of `tokens` (`estimated` for the pinned tokenizer).
    pub source: Provenance,
    /// The pinned tokenizer spelling, present exactly when `source` is
    /// `estimated`; a version mismatch between blocks reddens the control.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tokenizer: Option<String>,
    pub bytes: u64,
    pub cache_status: CacheStatus,
    /// `prefix_hash(index)` over the ordered block ids (W05 semantics).
    pub prefix_hash: String,
    /// `sha256(kind || 0x1f || canonical_bytes)` (W05 semantics).
    pub block_id: String,
    /// Vendor cache TTL in milliseconds, when the capability table has one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ttl_ms: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub provider: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
}

/// One `response` row: provider-reported usage, finish reason and cost.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ResponseEvent {
    pub session: String,
    pub turn: u64,
    pub attempt: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub in_tokens: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub out_tokens: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reasoning_tokens: Option<u64>,
    /// Provenance of the token buckets (`provider_reported` when the provider
    /// returned usage, `estimated` otherwise).
    pub source: Provenance,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tokenizer: Option<String>,
    pub finish_reason: String,
    /// Number of tool calls in the response (a real zero when there are none).
    pub tool_calls: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cache_read_tokens: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cache_write_tokens: Option<u64>,
    /// Present only when a rate version was known (cost refuses otherwise).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cost: Option<Cost>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub provider: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    /// Provider-measured time to the first streamed token, in milliseconds.
    /// Absent when the provider did not stream (a non-streaming call has no
    /// first-token instant) or measured nothing: unknown, never `0`
    /// (`docs/DIAGNOSTICS.md` §0.3).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ttft_ms: Option<u64>,
    /// Provider-measured whole-call duration in milliseconds (request sent →
    /// last token, so it CONTAINS `ttft_ms`). Absent when unmeasured.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stream_ms: Option<u64>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unknown_fields_are_omitted_not_zeroed() {
        let block = PromptBlockEvent {
            session: "s".into(),
            turn: 0,
            attempt: 1,
            index: 0,
            kind: BlockKind::History,
            tokens: None,
            source: Provenance::Estimated,
            tokenizer: Some("cl100k_base@0.12.0".into()),
            bytes: 0,
            cache_status: CacheStatus::Miss,
            prefix_hash: "x".into(),
            block_id: "y".into(),
            ttl_ms: None,
            provider: None,
            model: None,
        };
        let line = serde_json::to_string(&block).expect("serialize");
        assert!(!line.contains("tokens"), "{line}");
        assert!(!line.contains("ttl_ms"), "{line}");
        assert!(line.contains("\"source\":\"estimated\""), "{line}");
    }

    #[test]
    fn cost_decimal_and_rate_version_round_trip() {
        let cost = Cost {
            usd: "0.000420".into(),
            aud: None,
            rate_version: "ds-v1".into(),
        };
        let line = serde_json::to_string(&cost).expect("serialize");
        assert_eq!(line, r#"{"usd":"0.000420","rate_version":"ds-v1"}"#);
        let back: Cost = serde_json::from_str(&line).expect("replay");
        assert_eq!(back, cost);
    }

    fn response(timing: (Option<u64>, Option<u64>)) -> ResponseEvent {
        ResponseEvent {
            session: "s".into(),
            turn: 1,
            attempt: 1,
            in_tokens: Some(500),
            out_tokens: Some(800),
            reasoning_tokens: Some(0),
            source: Provenance::ProviderReported,
            tokenizer: None,
            finish_reason: "stop".into(),
            tool_calls: 0,
            cache_read_tokens: Some(400),
            cache_write_tokens: Some(200),
            cost: None,
            provider: Some("mock".into()),
            model: Some("mock/recorded".into()),
            ttft_ms: timing.0,
            stream_ms: timing.1,
        }
    }

    /// The wire half of the DEEP-TOKENS-PER-SEC control: a provider that
    /// streamed writes both durations, and the row replays them.
    #[test]
    fn a_streamed_response_carries_both_durations() {
        let event = response((Some(1000), Some(2000)));
        let line = serde_json::to_string(&event).expect("serialize");
        assert!(line.contains(r#""ttft_ms":1000"#), "{line}");
        assert!(line.contains(r#""stream_ms":2000"#), "{line}");
        let back: ResponseEvent = serde_json::from_str(&line).expect("replay");
        assert_eq!(back, event);
    }

    /// A NON-STREAMING response measured no first-token instant. The keys MUST
    /// be absent from the wire. A mutation that wrote `0` reddens this: `0` is
    /// not "unknown", it is a zero-duration call that reads as infinitely fast
    /// (`docs/DIAGNOSTICS.md` §0.3).
    #[test]
    fn a_non_streaming_response_omits_the_timing_keys_entirely() {
        let line = serde_json::to_string(&response((None, None))).expect("serialize");
        assert!(!line.contains("ttft_ms"), "absent, never 0: {line}");
        assert!(!line.contains("stream_ms"), "absent, never 0: {line}");
        // The token buckets are untouched: only the timing is absent.
        assert!(line.contains(r#""out_tokens":800"#), "{line}");
    }
}
