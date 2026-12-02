//! W20b — end-to-end emission through the real loop, verified by the frozen
//! W20 read side.
//!
//! Drives `run_session_with` with a mock provider whose usage reports every
//! bucket, then rebuilds the produced `events.jsonl` through
//! `telos_core::stats` and checks:
//!
//! - `request`/`prompt_block`/`response` rows exist in call order;
//! - every block count is labelled `estimated (cl100k_base @ 0.12.0)`;
//! - the composition sum equals the request total (`verify_sum` on a real
//!   rebuild) and the composition is `estimated`;
//! - the run's own cost equals the read side's recomputation (no disagreement).

use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

use telos_agent::emission::projection::project;
use telos_agent::emission::{tokenizer, EmissionConfig};
use telos_agent::model_loop::{run_session_with, LoopLimits, RunConfig};
use telos_agent::prompt::StablePrefix;
use telos_agent::providers::mock::{MockProvider, MockStep};
use telos_agent::providers::{ModelRef, WireMessage};
use telos_agent::types::{ApprovalMode, EventKind, Host, SessionOutcome, Toolset, TurnInput};
use telos_core::stats::prefix::Provenance;
use telos_core::stats::rates::{RateRegistry, RateTable};
use telos_core::stats::raw::parse_jsonl;
use telos_core::stats::sqlite::{rebuild, StatsStore};

static N: AtomicU64 = AtomicU64::new(0);

/// The pre-registered pinned tokenizer (`docs/DIAGNOSTICS.md` §5). Hard-coded
/// here so a silent version drift reddens the W20b control.
const PINNED_TOKENIZER: &str = "cl100k_base@0.12.0";

struct Dir(PathBuf);
impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn workdir() -> Dir {
    let n = N.fetch_add(1, Ordering::Relaxed);
    let p = std::env::temp_dir().join(format!("intent-w20b-{}-{n}", std::process::id()));
    std::fs::create_dir_all(&p).unwrap();
    Dir(p)
}

fn rates() -> RateRegistry {
    let mut reg = RateRegistry::new();
    reg.insert(
        "mock",
        "recorded",
        RateTable {
            version: "w20b-mock-1".into(),
            currency: "USD".into(),
            input: 100_000,
            output: 200_000,
            reasoning: 200_000,
            cache_read: 10_000,
            cache_write: 100_000,
            tiers: vec![],
            effective_from: "2026-09-25".into(),
        },
    )
    .expect("the fixture table carries no negative price");
    reg
}

const USAGE_SSE: &str = concat!(
    "data: {\"choices\":[{\"index\":0,\"delta\":{\"role\":\"assistant\",\"content\":\"ok\"},\"finish_reason\":null}]}\n\n",
    "data: {\"choices\":[{\"index\":0,\"delta\":{},\"finish_reason\":\"stop\"}],",
    "\"usage\":{\"prompt_tokens\":1000,\"completion_tokens\":500,",
    "\"prompt_tokens_details\":{\"cached_tokens\":0},",
    "\"cache_creation_input_tokens\":1000,\"reasoning_tokens\":0}}\n\n",
    "data: [DONE]\n\n",
);

#[test]
fn loop_emits_rows_the_read_side_recomputes() {
    let dir = workdir();
    let log = dir.0.join("events.jsonl");
    let mut host = telos_agent::SessionHost::open(
        &log,
        &dir.0,
        "mock/recorded",
        telos_agent::approvals::NamedMode::new(Some(ApprovalMode::Sovereign)),
        Toolset::Coding,
        "w20b-e2e",
        Some(("mock".into(), "env:MOCK_KEY".into())),
    )
    .expect("open host");
    let mut provider = MockProvider::new(vec![MockStep {
        sse: USAGE_SSE.to_string(),
        fail_after_bytes: None,
        fail_code: None,
    }])
    .with_ttft_ms(11);
    let config = RunConfig {
        model: ModelRef::parse("mock/recorded").expect("model ref"),
        system_prompt: Some("you are intent".into()),
    };
    let emission = EmissionConfig {
        rates: Some(rates()),
        rate_version: Some("w20b-mock-1".into()),
    };
    let _ = run_session_with(
        &mut host,
        &mut provider,
        TurnInput::User {
            text: "say ok".into(),
        },
        &config,
        &LoopLimits::default(),
        &emission,
    )
    .expect("run");

    // ── the emitted rows, in call order ───────────────────────────────
    let events = host.events();
    let request_idx = events
        .iter()
        .position(|e| e.kind.tag() == "request")
        .expect("a request row");
    let response_idx = events
        .iter()
        .position(|e| e.kind.tag() == "response")
        .expect("a response row");
    assert!(request_idx < response_idx, "request precedes its response");
    let blocks: Vec<_> = events
        .iter()
        .filter_map(|e| match &e.kind {
            EventKind::PromptBlock(b) => Some(b),
            _ => None,
        })
        .collect();
    assert!(blocks.len() >= 2, "system + tools at minimum");
    for b in &blocks {
        assert_eq!(b.source, Provenance::Estimated);
        assert_eq!(
            b.tokenizer.as_deref(),
            Some(PINNED_TOKENIZER),
            "every estimated count shares the pinned tokenizer version"
        );
        assert!(b.tokens.is_some(), "a pinned-tokenizer count is present");
    }
    // `bytes` is a real serialized length, recomputable from the same frozen
    // snapshot the loop projects (system + tools + the wire history): a
    // placeholder/zeroed `bytes` reddens here (the sixth W20b control).
    let expected = project(
        &StablePrefix::new("you are intent", host.tool_specs()),
        &[
            WireMessage {
                role: "system".into(),
                content: "you are intent".into(),
                tool_calls: Vec::new(),
                tool_call_id: None,
            },
            WireMessage {
                role: "user".into(),
                content: "say ok".into(),
                tool_calls: Vec::new(),
                tool_call_id: None,
            },
        ],
    );
    assert_eq!(blocks.len(), expected.blocks.len(), "same block partition");
    for (b, e) in blocks.iter().zip(expected.blocks.iter()) {
        assert_eq!(b.block_id, e.block_id, "content-addressed block id");
        assert_eq!(
            b.bytes, e.bytes,
            "block {b:?}: bytes MUST be the canonical serialized length"
        );
        assert!(b.bytes > 0, "block {b:?}: a real block has real bytes");
    }
    let response = events
        .iter()
        .find_map(|e| match &e.kind {
            EventKind::Response(r) => Some(r),
            _ => None,
        })
        .expect("response payload");
    assert_eq!(response.source, Provenance::ProviderReported);
    assert_eq!(response.in_tokens, Some(1000));
    assert_eq!(response.out_tokens, Some(500));
    assert_eq!(response.cache_write_tokens, Some(1000));
    let cost = response.cost.as_ref().expect("a cost with a rate version");
    assert_eq!(cost.usd, "0.000300", "hand-computed micro-USD 300");
    assert_eq!(cost.rate_version, "w20b-mock-1");
    assert_eq!(response.finish_reason, "stop");
    assert_eq!(response.tool_calls, 0);

    // ── the frozen read side recomputes the same numbers ──────────────
    let text = std::fs::read_to_string(&log).expect("read log");
    let raw = parse_jsonl(&text).expect("parse jsonl");
    let store = StatsStore::open_in_memory().expect("store");
    let report = rebuild(&store, &raw, &rates()).expect("rebuild runs verify_sum");
    assert_eq!(report.requests, 1);
    assert_eq!(report.responses, 1);
    assert!(report.blocks >= 2);
    assert_eq!(report.cost_disagreements, 0, "the run's cost recomputes");
    assert_eq!(report.cost_refused, 0);

    let block_rows: Vec<_> = raw
        .iter()
        .filter_map(telos_core::stats::raw::PromptBlockRow::from_event)
        .collect();
    // The raw read side (what `telos-runtime stats prompt --json` reads) carries the
    // same real byte counts, not just the in-memory event copy.
    assert_eq!(block_rows.len(), expected.blocks.len());
    for (row, e) in block_rows.iter().zip(expected.blocks.iter()) {
        assert_eq!(row.bytes, e.bytes as i64, "raw prompt_block bytes");
        assert!(row.bytes > 0, "raw prompt_block bytes are real");
    }
    let comps = telos_core::stats::prefix::compositions_from_rows(&block_rows);
    assert_eq!(comps.len(), 1, "one composition per model call");
    let comp = &comps[0];
    assert_eq!(comp.provenance(), Provenance::Estimated);
    assert!(!comp.has_missing());
    assert!(comp.sum_tokens() > 0);
    let request_total: i64 = raw
        .iter()
        .filter_map(telos_core::stats::raw::RequestRow::from_event)
        .next()
        .and_then(|r| r.prompt_tokens)
        .expect("request declares its prompt total");
    assert_eq!(
        comp.sum_tokens(),
        request_total,
        "the composition sum equals the request total"
    );
}

/// A provider that reports only input/output leaves the cache buckets unknown;
/// the run MUST refuse to price it rather than treating unknown as zero.
#[test]
fn partial_usage_refuses_cost_but_still_emits_rows() {
    let dir = workdir();
    let log = dir.0.join("events.jsonl");
    let mut host = telos_agent::SessionHost::open(
        &log,
        &dir.0,
        "mock/recorded",
        telos_agent::approvals::NamedMode::new(Some(ApprovalMode::Sovereign)),
        Toolset::Coding,
        "w20b-partial",
        None,
    )
    .expect("open host");
    let sse = concat!(
        "data: {\"choices\":[{\"delta\":{\"content\":\"ok\"}}]}\n\n",
        "data: {\"choices\":[{\"delta\":{},\"finish_reason\":\"stop\"}],",
        "\"usage\":{\"prompt_tokens\":10,\"completion_tokens\":4}}\n\n",
        "data: [DONE]\n\n",
    );
    let mut provider = MockProvider::new(vec![MockStep {
        sse: sse.to_string(),
        fail_after_bytes: None,
        fail_code: None,
    }]);
    let config = RunConfig {
        model: ModelRef::parse("mock/recorded").expect("model ref"),
        system_prompt: Some("you are intent".into()),
    };
    let _ = run_session_with(
        &mut host,
        &mut provider,
        TurnInput::User { text: "hi".into() },
        &config,
        &LoopLimits::default(),
        &EmissionConfig {
            rates: Some(rates()),
            rate_version: Some("w20b-mock-1".into()),
        },
    )
    .expect("run");
    let response = host
        .events()
        .iter()
        .find_map(|e| match &e.kind {
            EventKind::Response(r) => Some(r),
            _ => None,
        })
        .expect("response row");
    assert_eq!(response.cache_read_tokens, None, "unknown, not zero");
    assert!(response.cost.is_none(), "a partial usage refuses cost");
    assert_eq!(response.in_tokens, Some(10));
    assert_eq!(response.out_tokens, Some(4));
}

/// A provider that reports input/output/cache but omits `reasoning_tokens`
/// leaves the reasoning bucket unknown; the run MUST refuse to price it as
/// zero, exactly like the cache buckets (`docs/DIAGNOSTICS.md` §0.3).
#[test]
fn missing_reasoning_bucket_refuses_cost_but_still_emits_rows() {
    let dir = workdir();
    let log = dir.0.join("events.jsonl");
    let mut host = telos_agent::SessionHost::open(
        &log,
        &dir.0,
        "mock/recorded",
        telos_agent::approvals::NamedMode::new(Some(ApprovalMode::Sovereign)),
        Toolset::Coding,
        "w20b-reasoning",
        None,
    )
    .expect("open host");
    let sse = concat!(
        "data: {\"choices\":[{\"delta\":{\"content\":\"ok\"}}]}\n\n",
        "data: {\"choices\":[{\"delta\":{},\"finish_reason\":\"stop\"}],",
        "\"usage\":{\"prompt_tokens\":10,\"completion_tokens\":4,",
        "\"prompt_tokens_details\":{\"cached_tokens\":0},",
        "\"cache_creation_input_tokens\":5}}\n\n",
        "data: [DONE]\n\n",
    );
    let mut provider = MockProvider::new(vec![MockStep {
        sse: sse.to_string(),
        fail_after_bytes: None,
        fail_code: None,
    }]);
    let config = RunConfig {
        model: ModelRef::parse("mock/recorded").expect("model ref"),
        system_prompt: Some("you are intent".into()),
    };
    let _ = run_session_with(
        &mut host,
        &mut provider,
        TurnInput::User { text: "hi".into() },
        &config,
        &LoopLimits::default(),
        &EmissionConfig {
            rates: Some(rates()),
            rate_version: Some("w20b-mock-1".into()),
        },
    )
    .expect("run");
    let response = host
        .events()
        .iter()
        .find_map(|e| match &e.kind {
            EventKind::Response(r) => Some(r),
            _ => None,
        })
        .expect("response row");
    // Every other bucket is present and the table is configured: only the
    // reasoning bucket is unknown, so the refusal is attributable to it.
    assert_eq!(response.in_tokens, Some(10));
    assert_eq!(response.out_tokens, Some(4));
    assert_eq!(response.cache_read_tokens, Some(0));
    assert_eq!(response.cache_write_tokens, Some(5));
    assert_eq!(response.reasoning_tokens, None, "unknown, not zero");
    assert!(
        response.cost.is_none(),
        "an unknown reasoning bucket refuses the cost object (no rate stamp)"
    );
}

/// T2 abort: a request that was issued then abandoned (a non-retryable stream
/// failure) still emits its `request` row carrying the typed abort class, its
/// hash and prompt total — but no blocks and no response.
#[test]
fn abandoned_attempt_records_the_typed_abort_class() {
    let dir = workdir();
    let log = dir.0.join("events.jsonl");
    let mut host = telos_agent::SessionHost::open(
        &log,
        &dir.0,
        "mock/recorded",
        telos_agent::approvals::NamedMode::new(Some(ApprovalMode::Sovereign)),
        Toolset::Coding,
        "w20b-abort",
        None,
    )
    .expect("open host");
    let mut provider = MockProvider::new(vec![MockStep {
        sse: USAGE_SSE.to_string(),
        fail_after_bytes: Some(10),
        fail_code: Some("fatal".into()),
    }]);
    let config = RunConfig {
        model: ModelRef::parse("mock/recorded").expect("model ref"),
        system_prompt: Some("you are intent".into()),
    };
    let result = run_session_with(
        &mut host,
        &mut provider,
        TurnInput::User {
            text: "say ok".into(),
        },
        &config,
        &LoopLimits::default(),
        &EmissionConfig {
            rates: Some(rates()),
            rate_version: Some("w20b-mock-1".into()),
        },
    )
    .expect("the loop records the failure; it is not a Rust error");
    assert_eq!(result.outcome, SessionOutcome::Error);

    let events = host.events();
    let request = events
        .iter()
        .find_map(|e| match &e.kind {
            EventKind::Request(r) => Some(r),
            _ => None,
        })
        .expect("the abandoned request row was emitted");
    assert_eq!(
        request.abort.as_deref(),
        Some("stream_fatal"),
        "the typed provider class is recorded on the request row"
    );
    assert_eq!(request.retries, Some(0), "first attempt");
    assert!(
        request.request_hash.is_some(),
        "the projection hash is known even on an abort"
    );
    assert!(
        request.prompt_tokens.is_some(),
        "the prompt total is known even on an abort"
    );
    assert!(
        events
            .iter()
            .all(|e| !matches!(e.kind, EventKind::PromptBlock(_))),
        "an abandoned attempt emits no prompt_block rows"
    );
    assert!(
        events
            .iter()
            .all(|e| !matches!(e.kind, EventKind::Response(_))),
        "an abandoned attempt emits no response row"
    );
}

/// The pinned decision itself: the label and wire tag are exactly as
/// pre-registered (a version drift reddens the W20b controls).
#[test]
fn tokenizer_label_and_tag_are_pinned() {
    assert_eq!(
        tokenizer::label(),
        "estimated (tokenizer cl100k_base @ 0.12.0)"
    );
    assert_eq!(tokenizer::version_tag(), PINNED_TOKENIZER);
}
