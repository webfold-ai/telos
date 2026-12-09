//! W20b — loop emission (`docs/waves/w20b-emission.md`).
//!
//! The loop emits the schema v1.1 `request`, `prompt_block` and `response` rows
//! through the one [`Host`] boundary. Every count carries its provenance: a
//! provider-reported total is `provider_reported`; a per-block count from the
//! pinned tokenizer is `estimated` with its version tag (`tokenizer.rs`); a
//! number nobody measured is **absent**, never zero.
//!
//! Cost is emitted only when a rate version is configured. With one, the run
//! prices its own recorded tokens with the same integer engine `telos-runtime stats`
//! recomputes against; a missing version refuses (no cost object at all).
//!
//! **T7 limit (recorded).** The tail swap-vs-append guard stays in
//! `stats::sqlite::derive_breaks` (the pipeline), not in `classify_change`
//! alone: the classifier sees only the frozen prefix hash and the first
//! differing kind, so a same-shaped tail swap is indistinguishable from an
//! append there without a signature change. The W20 recheck recorded this as
//! advisory; the pipeline guard remains the owner.

pub mod events;
pub mod projection;
pub mod tokenizer;

pub use events::{Cost, PromptBlockEvent, ResponseEvent};
pub use projection::Projection;

use telos_core::stats::prefix::{CacheStatus, Provenance};
use telos_core::stats::rates::{RateRegistry, TokenCounts};

use crate::providers::{TurnRequest, TurnResponse};
use crate::types::{AgentError, EventKind, Host, RequestEvent};

/// W20b emission configuration. The default emits rows but no cost (a run that
/// knows no rate version MUST refuse cost, never approximate it).
#[derive(Clone, Debug, Default)]
pub struct EmissionConfig {
    /// The versioned rate tables the run prices against.
    pub rates: Option<RateRegistry>,
    /// The rate version stamped on a `response` cost. Required for any cost.
    pub rate_version: Option<String>,
}

impl EmissionConfig {
    /// Price one response's tokens, or `None` (refuse) when there is no rate
    /// version, no table for the model, or any token bucket is unknown. A
    /// missing bucket MUST NOT be priced as zero. A provider-reported USD value
    /// is used verbatim when present (still requiring the rate version).
    pub fn cost(
        &self,
        provider: &str,
        model: &str,
        session: &str,
        turn: u64,
        tokens: Option<&TokenCounts>,
        provider_usd: Option<&str>,
    ) -> Option<Cost> {
        let version = self.rate_version.clone()?;
        let usd = match provider_usd {
            Some(usd) => usd.to_string(),
            None => {
                let rates = self.rates.as_ref()?;
                let micro = rates
                    .cost(provider, model, session, turn, Some(&version), tokens?)
                    .ok()?;
                usd_micro(micro)
            }
        };
        Some(Cost {
            usd,
            aud: None,
            rate_version: version,
        })
    }
}

/// Format integer micro-USD as an exact 6-decimal string (display edge; never
/// through `f64`).
pub fn usd_micro(micro: i64) -> String {
    let sign = if micro < 0 { "-" } else { "" };
    let abs = micro.unsigned_abs();
    format!("{sign}{}.{:06}", abs / 1_000_000, abs % 1_000_000)
}

/// The per-run emitter: owns the previous projection's ids (for per-block
/// `cache_status`) and the configured rate version.
pub struct Emitter {
    session: String,
    turn: u64,
    config: EmissionConfig,
    previous_ids: Vec<String>,
}

impl Emitter {
    pub fn new(session: impl Into<String>, turn: u64, config: EmissionConfig) -> Self {
        Self {
            session: session.into(),
            turn,
            config,
            previous_ids: Vec::new(),
        }
    }

    /// Emit the `request` row for one model call. `abort` names why the attempt
    /// was abandoned without a response (`None` on success).
    #[allow(clippy::too_many_arguments)]
    pub fn emit_request(
        &mut self,
        host: &mut impl Host,
        request: &TurnRequest,
        projection: &Projection,
        attempt: u64,
        retries: u64,
        abort: Option<&str>,
        ttft_ms: Option<u64>,
        stream_ms: Option<u64>,
    ) -> Result<(), AgentError> {
        host.append(EventKind::Request(Box::new(RequestEvent {
            turn: self.turn,
            attempt,
            session: Some(self.session.clone()),
            provider: Some(request.model.provider.clone()),
            model: Some(request.model.model.clone()),
            request_hash: Some(projection.request_hash.clone()),
            queue_ms: None,
            prompt_tokens: projection.prompt_tokens,
            retries: Some(retries),
            abort: abort.map(str::to_string),
            ttft_ms,
            stream_ms,
        })))?;
        Ok(())
    }

    /// Emit the ordered `prompt_block` rows for a completed request. The
    /// previous projection is consumed by the per-block cache status; a time
    /// marker cannot enter the frozen prefix because ids are content-addressed.
    pub fn emit_blocks(
        &mut self,
        host: &mut impl Host,
        request: &TurnRequest,
        projection: &Projection,
        attempt: u64,
        provider_cache_read: bool,
    ) -> Result<(), AgentError> {
        let statuses =
            projection::cache_statuses(&projection.ids, &self.previous_ids, provider_cache_read);
        let ttl_ms = telos_core::stats::capability::provider_cache_table()
            .get(&request.model.provider)
            .and_then(|cap| cap.ttl_ms)
            .and_then(|ms| u64::try_from(ms).ok());
        for (i, block) in projection.blocks.iter().enumerate() {
            host.append(EventKind::PromptBlock(Box::new(PromptBlockEvent {
                session: self.session.clone(),
                turn: self.turn,
                attempt,
                index: i as u32,
                kind: block.kind,
                tokens: block.tokens,
                source: Provenance::Estimated,
                tokenizer: block.tokenizer_tag(),
                bytes: block.bytes,
                cache_status: statuses.get(i).copied().unwrap_or(CacheStatus::Write),
                prefix_hash: projection
                    .prefix_hashes
                    .get(i)
                    .cloned()
                    .unwrap_or_else(|| projection.request_hash.clone()),
                block_id: block.block_id.clone(),
                ttl_ms,
                provider: Some(request.model.provider.clone()),
                model: Some(request.model.model.clone()),
            })))?;
        }
        self.previous_ids = projection.ids.clone();
        Ok(())
    }

    /// Emit the `response` row: provider-reported usage buckets, finish reason,
    /// tool-call count, and a cost only when a rate version is known.
    pub fn emit_response(
        &mut self,
        host: &mut impl Host,
        request: &TurnRequest,
        response: &TurnResponse,
        attempt: u64,
    ) -> Result<(), AgentError> {
        let usage = &response.usage;
        let reported = usage.input_tokens.is_some() || usage.output_tokens.is_some();
        let source = if reported {
            Provenance::ProviderReported
        } else {
            Provenance::Estimated
        };
        // Price only fully-reported buckets: an unknown reasoning or cache
        // bucket is not a zero, so the run refuses a computed cost rather than
        // undercharging under a `rate_version` stamp. A provider-reported USD
        // value is used verbatim (still version-gated).
        let cost = {
            let computed = if usage.input_tokens.is_some()
                && usage.output_tokens.is_some()
                && usage.reasoning_tokens.is_some()
                && usage.cache_read_tokens.is_some()
                && usage.cache_write_tokens.is_some()
            {
                Some(TokenCounts {
                    input: usage.input_tokens.unwrap_or(0) as i64,
                    output: usage.output_tokens.unwrap_or(0) as i64,
                    reasoning: usage.reasoning_tokens.unwrap_or(0) as i64,
                    cache_read: usage.cache_read_tokens.unwrap_or(0) as i64,
                    cache_write: usage.cache_write_tokens.unwrap_or(0) as i64,
                })
            } else {
                None
            };
            self.config.cost(
                &request.model.provider,
                &request.model.model,
                &self.session,
                self.turn,
                computed.as_ref(),
                usage.cost_usd.as_deref(),
            )
        };
        host.append(EventKind::Response(Box::new(ResponseEvent {
            session: self.session.clone(),
            turn: self.turn,
            attempt,
            in_tokens: usage.input_tokens,
            out_tokens: usage.output_tokens,
            reasoning_tokens: usage.reasoning_tokens,
            source,
            tokenizer: None,
            finish_reason: response.finish.clone(),
            tool_calls: response.tool_calls.len() as u64,
            cache_read_tokens: usage.cache_read_tokens,
            cache_write_tokens: usage.cache_write_tokens,
            cost,
            provider: Some(request.model.provider.clone()),
            model: Some(request.model.model.clone()),
            // The per-call speed row. Both figures are the PROVIDER's own
            // measurements relayed verbatim; a provider that neither streamed
            // nor timed the call leaves them `None` (unknown), which the read
            // side refuses into a rate rather than reading as a zero-duration
            // call (`docs/DIAGNOSTICS.md` §0.3).
            ttft_ms: response.ttft_ms,
            stream_ms: response.stream_ms,
        })))?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::providers::{Usage, LOOP_REQUEST_BOUND};
    use crate::types::{Event, ToolResult, Toolset};
    use telos_core::stats::rates::RateTable;

    /// A minimal [`Host`] that keeps every appended event, so a test can read
    /// the row `emit_response` actually wrote rather than a re-derivation of it.
    struct RecordingHost {
        events: Vec<Event>,
    }

    impl Host for RecordingHost {
        fn approval_mode(&self) -> crate::types::ApprovalMode {
            crate::types::ApprovalMode::Sovereign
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
        fn execute(&mut self, call: &crate::types::ToolCall) -> ToolResult {
            ToolResult {
                call_id: call.call_id.clone(),
                ok: true,
                output: String::new(),
                error: None,
            }
        }
    }

    fn request() -> TurnRequest {
        TurnRequest {
            model: crate::providers::ModelRef::parse("mock/recorded").expect("model ref"),
            messages: Vec::new(),
            tools: Vec::new(),
            bound: LOOP_REQUEST_BOUND,
        }
    }

    fn usage() -> Usage {
        Usage {
            input_tokens: Some(500),
            output_tokens: Some(800),
            reasoning_tokens: Some(0),
            cache_read_tokens: Some(400),
            cache_write_tokens: Some(200),
            cost_usd: None,
        }
    }

    fn emitted_row(host: &RecordingHost) -> crate::types::ResponseEvent {
        host.events
            .iter()
            .find_map(|e| match &e.kind {
                EventKind::Response(r) => Some((**r).clone()),
                _ => None,
            })
            .expect("emit_response wrote exactly one response row")
    }

    fn table() -> RateTable {
        RateTable {
            version: "v-test".into(),
            currency: "USD".into(),
            input: 100_000,
            output: 200_000,
            reasoning: 200_000,
            cache_read: 10_000,
            cache_write: 100_000,
            tiers: vec![],
            effective_from: "2026-09-25".into(),
        }
    }

    fn tokens() -> TokenCounts {
        TokenCounts {
            input: 1_000,
            output: 500,
            reasoning: 0,
            cache_read: 0,
            cache_write: 1_000,
        }
    }

    #[test]
    fn usd_micro_is_exact_and_display_only() {
        assert_eq!(usd_micro(300), "0.000300");
        assert_eq!(usd_micro(1), "0.000001");
        assert_eq!(usd_micro(-2_500_000), "-2.500000");
    }

    #[test]
    fn computed_cost_matches_the_integer_engine() {
        let mut rates = RateRegistry::new();
        rates
            .insert("mock", "recorded", table())
            .expect("the fixture table carries no negative price");
        let config = EmissionConfig {
            rates: Some(rates),
            rate_version: Some("v-test".into()),
        };
        let cost = config
            .cost("mock", "recorded", "s", 0, Some(&tokens()), None)
            .expect("a cost");
        // (1000*100000 + 500*200000 + 1000*100000) / 1e6 = 300micro
        assert_eq!(cost.usd, "0.000300");
        assert_eq!(cost.rate_version, "v-test");
    }

    #[test]
    fn missing_rate_version_or_unknown_bucket_refuses() {
        let mut rates = RateRegistry::new();
        rates
            .insert("mock", "recorded", table())
            .expect("the fixture table carries no negative price");
        let no_version = EmissionConfig {
            rates: Some(rates),
            rate_version: None,
        };
        assert!(no_version
            .cost("mock", "recorded", "s", 0, Some(&tokens()), None)
            .is_none());
        let with_version = EmissionConfig {
            rates: None,
            rate_version: Some("v-test".into()),
        };
        // No table and no provider value: refuse, never approximate.
        assert!(with_version
            .cost("mock", "recorded", "s", 0, Some(&tokens()), None)
            .is_none());
        // A provider-reported USD value is used verbatim (still version-gated).
        let cost = with_version
            .cost("mock", "recorded", "s", 0, None, Some("0.000123"))
            .expect("provider cost");
        assert_eq!(cost.usd, "0.000123");
    }

    /// DEEP-TOKENS-PER-SEC, control half 1: a provider that measured a
    /// first-token time and a stream time has BOTH relayed onto the `response`
    /// row, verbatim. Without this relay the read-side rates are all `None` on a
    /// real run and the row reads as "speed unknown" for every streaming call.
    #[test]
    fn the_response_row_carries_the_providers_own_timing() {
        let mut host = RecordingHost { events: Vec::new() };
        let mut emitter = Emitter::new("s", 1, EmissionConfig::default());
        let response = TurnResponse {
            content: "ok".into(),
            tool_calls: Vec::new(),
            finish: "stop".into(),
            usage: usage(),
            ttft_ms: Some(1000),
            stream_ms: Some(2000),
            reasoning: None,
            provider_call_extra: Default::default(),
        };
        emitter
            .emit_response(&mut host, &request(), &response, 1)
            .expect("emit");
        let row = emitted_row(&host);
        assert_eq!(row.ttft_ms, Some(1000));
        assert_eq!(row.stream_ms, Some(2000));
        // The relayed figures are the ones the read side turns into a rate.
        let line = serde_json::to_string(&row).expect("serialize");
        let view =
            telos_core::stats::raw::ResponseRow::from_event(&telos_core::stats::raw::RawEvent {
                seq: 0,
                kind: "response".into(),
                session: Some("s".into()),
                turn: Some(1),
                provider: Some("mock".into()),
                model: Some("mock/recorded".into()),
                value: serde_json::from_str(&line).expect("the emitted row is JSON"),
            })
            .expect("a response view");
        assert_eq!(view.generation_ms(), Some(1000));
        assert_eq!(view.output_tokens_per_sec(), Some(800.0));
    }

    /// DEEP-TOKENS-PER-SEC, control half 2: a provider that did not stream
    /// measured no first-token time, and the row says so with an ABSENT field.
    /// A mutation that wrote `0` here reddens this test — `0` reads as a
    /// zero-duration call, i.e. infinitely fast
    /// (`docs/DIAGNOSTICS.md` §0.3).
    #[test]
    fn a_non_streaming_response_row_carries_no_timing_at_all() {
        let mut host = RecordingHost { events: Vec::new() };
        let mut emitter = Emitter::new("s", 1, EmissionConfig::default());
        let response = TurnResponse {
            content: "ok".into(),
            tool_calls: Vec::new(),
            finish: "stop".into(),
            usage: usage(),
            ttft_ms: None,
            stream_ms: None,
            reasoning: None,
            provider_call_extra: Default::default(),
        };
        emitter
            .emit_response(&mut host, &request(), &response, 1)
            .expect("emit");
        let row = emitted_row(&host);
        assert_eq!(row.ttft_ms, None, "unknown, not 0");
        assert_eq!(row.stream_ms, None, "unknown, not 0");
        let line = serde_json::to_string(&row).expect("serialize");
        assert!(!line.contains("ttft_ms"), "absent, never 0: {line}");
        assert!(!line.contains("stream_ms"), "absent, never 0: {line}");
        // The token buckets the row already carried are untouched.
        assert_eq!(row.out_tokens, Some(800));
    }
}
