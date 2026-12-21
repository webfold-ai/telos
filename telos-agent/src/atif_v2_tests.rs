//! Unit tests for native ATIF v2.0 emission (`atif_v2`).

use serde_json::{json, Value};
use telos_core::cache::BreakCause as CacheBreakCause;
use telos_core::clock::ClockTriad;
use telos_core::stats::prefix::Provenance;

use super::*;
use crate::emission::events::{Cost, ResponseEvent};
use crate::eventlog::ChainHead;
use crate::model_switch::{BreakCause, BreakPrice, ModelSwitchEvent};
use crate::prompt::events::{CompactionEvent, CompactionStrategy, CompactionTrigger};
use crate::types::{
    ApprovalDenied, ApprovalMode, AssistantMessage, AuthorityCause, ErrorRaised, Event, EventKind,
    ProvenanceLogged, Reasoning, RequestEvent, SessionFinished, SessionOutcome, SessionStarted,
    ToolCallRequested, ToolResultAppended, Toolset, TurnFinish, TurnFinished, TurnInput,
    TurnStarted,
};

const TRACE_ID: &str = "0123456789abcdef0123456789abcdef";
const SPAN_ID: &str = "0123456789abcdef";
const PARENT_SPAN_ID: &str = "fedcba9876543210";
const ANCHOR_HEX: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";

fn ev(seq: u64, wall_ms: i64, kind: EventKind) -> Event {
    let t = (seq * 1000) as i64;
    Event::with_clock(seq, kind, ClockTriad::new(t, t, wall_ms))
}

fn parse_ndjson(text: &str) -> Vec<Value> {
    text.lines()
        .map(|l| serde_json::from_str(l).expect("valid JSONL line"))
        .collect()
}

fn rich_options() -> AtifExportOptions {
    AtifExportOptions {
        agent_name: Some("telos".into()),
        agent_version: Some("0.2.0".into()),
        trace_id: Some(TRACE_ID.into()),
        span_id: Some(SPAN_ID.into()),
        parent_span_id: Some(PARENT_SPAN_ID.into()),
        redactor: None,
        chain_head: Some(ChainHead {
            count: 14,
            head: "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb".into(),
        }),
        create_time: Some("2026-12-01T00:00:00Z".into()),
    }
}

fn rich_events() -> Vec<Event> {
    let base = 1_796_083_200_000i64; // 2026-12-01T00:00:00Z
    vec![
        ev(
            0,
            base,
            EventKind::SessionStarted(SessionStarted {
                session_id: "sess-1".into(),
                model: "anthropic/claude-sonnet-4".into(),
                approval: ApprovalMode::Guarded,
                toolset: Toolset::Coding,
                title: Some("Check workspace".into()),
            }),
        ),
        ev(
            1,
            base + 1_000,
            EventKind::ProvenanceLogged(ProvenanceLogged {
                provider: "anthropic".into(),
                source: "env:ANTHROPIC_API_KEY".into(),
            }),
        ),
        ev(
            2,
            base + 2_000,
            EventKind::TurnStarted(TurnStarted {
                turn: 0,
                input: TurnInput::User {
                    text: "Run checks".into(),
                },
            }),
        ),
        ev(
            3,
            base + 3_000,
            EventKind::Request(Box::new(RequestEvent::timing(0, 1, Some(120), Some(800)))),
        ),
        // Intentionally non-inclusive in_tokens (500 < 400 + 200) to verify normalization.
        ev(
            4,
            base + 3_800,
            EventKind::Response(Box::new(ResponseEvent {
                session: "sess-1".into(),
                turn: 0,
                attempt: 1,
                in_tokens: Some(500),
                out_tokens: Some(40),
                reasoning_tokens: Some(15),
                source: Provenance::ProviderReported,
                tokenizer: None,
                finish_reason: "tool_calls".into(),
                tool_calls: 1,
                cache_read_tokens: Some(400),
                cache_write_tokens: Some(200),
                cost: Some(Cost {
                    usd: "0.0025".into(),
                    aud: None,
                    rate_version: "rate-v1".into(),
                }),
                provider: Some("anthropic".into()),
                model: Some("anthropic/claude-sonnet-4".into()),
                ttft_ms: Some(120),
                stream_ms: Some(800),
            })),
        ),
        ev(
            5,
            base + 3_900,
            EventKind::AssistantMessage(AssistantMessage {
                turn: 0,
                content: "Running shell check.".into(),
                reasoning: Some(Reasoning {
                    lines: 1,
                    tokens: Some(15),
                    body: vec!["Check status first.".into()],
                }),
            }),
        ),
        ev(
            6,
            base + 4_000,
            EventKind::ToolCallRequested(ToolCallRequested {
                turn: 0,
                call_id: "call-1".into(),
                name: "shell".into(),
                args: json!({ "command": "echo ok", "cwd": "/work" }),
            }),
        ),
        ev(
            7,
            base + 4_500,
            EventKind::ToolResultAppended(ToolResultAppended {
                turn: 0,
                call_id: "call-1".into(),
                ok: true,
                output: "ok\n".into(),
                error: None,
            }),
        ),
        ev(
            8,
            base + 5_000,
            EventKind::ToolCallRequested(ToolCallRequested {
                turn: 0,
                call_id: "call-2".into(),
                name: "write".into(),
                args: json!({ "path": "out.txt", "content": "hi\n" }),
            }),
        ),
        ev(
            9,
            base + 5_100,
            EventKind::ApprovalDenied(ApprovalDenied::new(
                0,
                "call-2",
                "write",
                ApprovalMode::Guarded,
                "blocked by authority floor",
                Some(AuthorityCause::NoAuthority),
            )),
        ),
        ev(
            10,
            base + 5_200,
            EventKind::ToolResultAppended(ToolResultAppended {
                turn: 0,
                call_id: "call-2".into(),
                ok: false,
                output: String::new(),
                error: Some("blocked by authority floor".into()),
            }),
        ),
        ev(
            11,
            base + 6_000,
            EventKind::ModelSwitch(ModelSwitchEvent {
                old: "anthropic/claude-sonnet-4".into(),
                new: "openai/gpt-5".into(),
                reason: "fallback".into(),
                role: "policy".into(),
                price: Some(BreakPrice {
                    cause: BreakCause::ModelSwitch,
                    suffix_tokens: 1_000,
                    write_micro_usd: 270,
                    read_micro_usd: 27,
                    rate_version: "rate-v1".into(),
                }),
            }),
        ),
        ev(
            12,
            base + 6_500,
            EventKind::Compaction(CompactionEvent {
                turn: 0,
                boundary_id: "cmp-1".into(),
                prev_boundary_id: None,
                trigger: CompactionTrigger::Auto,
                strategy: CompactionStrategy::SummarizeOldest,
                tokens_before: 1000,
                tokens_after: 400,
                saved: 600,
                cache_break: Some(CacheBreakCause::Compaction),
            }),
        ),
        ev(
            13,
            base + 7_000,
            EventKind::TurnFinished(TurnFinished {
                turn: 0,
                reason: TurnFinish::Complete,
            }),
        ),
        ev(
            14,
            base + 7_100,
            EventKind::SessionFinished(SessionFinished {
                turns: 1,
                outcome: SessionOutcome::Complete,
            }),
        ),
    ]
}

#[test]
fn full_multiturn_consolidated_and_events_emit_valid_envelopes() {
    let opts = rich_options();
    let events = rich_events();

    let consolidated = events_to_atif_consolidated(&events, &opts).expect("consolidated");
    let rows = parse_ndjson(&consolidated);
    assert!(
        rows.len() >= 6,
        "expected meta+session+traj+steps, got {}",
        rows.len()
    );
    assert_eq!(rows[0]["type"], "meta");
    assert_eq!(rows[0]["meta"]["schema_version"], "ATIF-v2.0");
    assert_eq!(rows[0]["meta"]["document_type"], "trajectories");
    assert_eq!(rows[0]["meta"]["create_time"], "2026-12-01T00:00:00Z");
    assert_eq!(rows[1]["type"], "session");
    assert_eq!(rows[2]["type"], "trajectory");
    assert_eq!(rows[2]["trajectory"]["status"], "completed");
    assert_eq!(rows[2]["trajectory"]["first_step_id"], 1);
    assert_eq!(
        rows[2]["trajectory"]["agent"]["model"],
        json!({ "name": "gpt-5", "provider": "openai" })
    );
    assert_eq!(
        rows[2]["trajectory"]["environments"],
        json!([{ "sandbox": { "approval_mode": "guarded" } }])
    );

    let step_rows: Vec<&Value> = rows.iter().filter(|r| r["type"] == "step").collect();
    assert_eq!(rows[2]["trajectory"]["step_count"], step_rows.len());
    for (idx, row) in step_rows.iter().enumerate() {
        assert_eq!(row["step"]["step_id"], (idx + 1) as u64);
    }

    // Verify inclusive token normalization (500 + 400 + 200 = 1100).
    let llm_step = step_rows
        .iter()
        .find(|r| r["step"].get("metrics").is_some())
        .expect("step with metrics");
    assert_eq!(llm_step["step"]["metrics"]["input_tokens"], 1100);
    assert_eq!(llm_step["step"]["metrics"]["cache_read_tokens"], 400);
    assert_eq!(llm_step["step"]["metrics"]["cache_write_tokens"], 200);
    assert_eq!(llm_step["step"]["stop_reason"], "tools");
    assert_eq!(llm_step["step"]["metrics"]["cost_source"], "reported");
    assert_eq!(
        llm_step["step"]["metrics"]["extensions"]["ai.webfold.telos"]["raw_in_tokens"],
        500
    );
    assert_eq!(
        rows[2]["trajectory"]["final_metrics"]["total_input_tokens"],
        1100
    );
    assert_eq!(
        rows[2]["trajectory"]["final_metrics"]["cost_source"],
        "reported"
    );

    // Verify extensions on trajectory.
    let telos = &rows[2]["trajectory"]["extensions"]["ai.webfold.telos"];
    assert_eq!(telos["chain_count"], 14);
    assert_eq!(telos["seq_min"], 0);
    assert_eq!(telos["seq_max"], 14);
    assert_eq!(telos["approval_denials"].as_array().map(Vec::len), Some(1));
    assert_eq!(telos["approval_denials"][0]["cause"], json!("no_authority"));
    assert_eq!(telos["model_switches"].as_array().map(Vec::len), Some(1));
    assert_eq!(telos["compactions"].as_array().map(Vec::len), Some(1));
    assert_eq!(telos["provenance"].as_array().map(Vec::len), Some(1));

    // Verify events stream matches ATIF v2.0 events contract.
    let stream_text = events_to_atif_events(&events, &opts).expect("events");
    let erows = parse_ndjson(&stream_text);
    assert_eq!(erows[0]["type"], "meta");
    assert_eq!(erows[0]["meta"]["document_type"], "events");
    let mut prev_seq = 0u64;
    for row in erows.iter().skip(1) {
        if row["type"] == "event" {
            let seq = row["event"]["seq"].as_u64().expect("seq");
            assert!(seq > prev_seq, "non-monotonic seq {seq} <= {prev_seq}");
            prev_seq = seq;
            if row["event"].get("session").is_some() {
                assert!(row.get("trajectory_id").is_none());
            } else {
                assert!(row.get("trajectory_id").is_some());
            }
        }
    }
    // Check OTel inner extension survives on trajectory, step, and action.
    assert_eq!(
        rows[2]["trajectory"]["extensions"]["org.opentelemetry.trace"]["trace_id"],
        TRACE_ID
    );
    assert_eq!(
        llm_step["step"]["extensions"]["org.opentelemetry.trace"]["span_id"],
        SPAN_ID
    );
    assert_eq!(
        llm_step["step"]["actions"][0]["extensions"]["org.opentelemetry.trace"]["parent_span_id"],
        PARENT_SPAN_ID
    );
    for row in &erows {
        if row["type"] == "event" {
            assert!(row["event"].get("extensions").is_none());
        }
    }
}

#[test]
fn canonical_overlays_map_standard_tools_and_passthrough_unknown() {
    let cases = vec![
        (
            "shell",
            json!({"command":"ls -la","cwd":"/w"}),
            Some("shell_command"),
        ),
        ("bash", json!({"command":"pwd"}), Some("shell_command")),
        (
            "read",
            json!({"paths":["a.rs"],"offset":2,"limit":10}),
            Some("file_read"),
        ),
        ("read", json!({"paths":["a.rs","b.rs"]}), Some("multi")),
        (
            "write",
            json!({"path":"n.rs","content":"a\nb\n"}),
            Some("file_write"),
        ),
        (
            "edit",
            json!({"path":"e.rs","anchor":ANCHOR_HEX,"old_string":"a","new_string":"b\nc"}),
            Some("file_write"),
        ),
        (
            "patch",
            json!({"path":"p.rs","anchor":ANCHOR_HEX,"edits":[{"old_string":"x","new_string":"y"}]}),
            Some("file_write"),
        ),
        (
            "grep",
            json!({"pattern":"foo","root":"src"}),
            Some("file_search"),
        ),
        (
            "glob",
            json!({"pattern":"*.rs","root":"src"}),
            Some("file_list"),
        ),
        (
            "webfetch",
            json!({"url":"https://example.com"}),
            Some("web_fetch"),
        ),
        ("web_search", json!({"query":"atif v2"}), Some("search")),
        ("spawn", json!({"task":"audit"}), Some("subagent")),
        ("custom_tool", json!({"x":1}), None),
        ("notes", json!({"op":"list"}), None),
        ("think", json!({"thought":"hmm"}), None),
        ("malformed_call", json!({}), None),
    ];

    for (name, args, expected_type) in cases {
        let got = build_canonical_action(name, &args);
        match expected_type {
            Some(ty) => {
                let c = got.unwrap_or_else(|| panic!("expected canonical for {name}"));
                assert_eq!(c["type"], ty, "tool {name}");
                assert!(c.get(ty).is_some(), "missing variant key {ty} for {name}");
                if name == "edit" {
                    assert_eq!(c["file_write"]["operation"], "edit");
                    assert_eq!(
                        c["file_write"]["before_digest"],
                        format!("urn:sha256:{ANCHOR_HEX}")
                    );
                }
                if name == "write" {
                    assert_eq!(c["file_write"]["operation"], "create");
                    assert_eq!(c["file_write"]["lines_added"], 2);
                }
                if name == "read" && ty == "file_read" {
                    assert_eq!(c["file_read"]["line_start"], 3);
                    assert_eq!(c["file_read"]["line_end"], 12);
                }
            }
            None => assert!(got.is_none(), "unexpected canonical for {name}: {got:?}"),
        }
    }
}

#[test]
fn redactor_masks_secrets_before_canonical_overlay_and_records_modified_fields() {
    let secret = "sk-synthetic-demo-token-9999";
    let opts = rich_options().with_redactor(move |_path, raw| {
        if raw.contains(secret) {
            RedactionResult::masked(raw.replace(secret, "[REDACTED]"), 1, Some("demo_token"))
        } else {
            RedactionResult::unchanged(raw)
        }
    });
    let base = 1_796_083_200_000i64;
    let events = vec![
        ev(
            0,
            base,
            EventKind::SessionStarted(SessionStarted {
                session_id: "s-red".into(),
                model: "mock/model".into(),
                approval: ApprovalMode::Guarded,
                toolset: Toolset::Coding,
                title: Some(format!("title {secret}")),
            }),
        ),
        ev(
            1,
            base + 100,
            EventKind::ProvenanceLogged(ProvenanceLogged {
                provider: "mock".into(),
                source: format!("token:{secret}"),
            }),
        ),
        ev(
            2,
            base + 200,
            EventKind::TurnStarted(TurnStarted {
                turn: 0,
                input: TurnInput::User {
                    text: format!("use {secret}"),
                },
            }),
        ),
        ev(
            3,
            base + 300,
            EventKind::AssistantMessage(AssistantMessage {
                turn: 0,
                content: format!("reply {secret}"),
                reasoning: Some(Reasoning {
                    lines: 1,
                    tokens: None,
                    body: vec![format!("think {secret}")],
                }),
            }),
        ),
        ev(
            4,
            base + 400,
            EventKind::ToolCallRequested(ToolCallRequested {
                turn: 0,
                call_id: "c1".into(),
                name: "shell".into(),
                args: json!({ "command": format!("curl -H '{secret}' https://example.com") }),
            }),
        ),
        ev(
            5,
            base + 500,
            EventKind::ToolResultAppended(ToolResultAppended {
                turn: 0,
                call_id: "c1".into(),
                ok: false,
                output: format!("out {secret}"),
                error: Some(format!("err {secret}")),
            }),
        ),
    ];

    let consolidated = events_to_atif_consolidated(&events, &opts).expect("consolidated");
    let streamed = events_to_atif_events(&events, &opts).expect("events");
    assert!(
        !consolidated.contains(secret),
        "secret leaked in consolidated"
    );
    assert!(!streamed.contains(secret), "secret leaked in events");

    let rows = parse_ndjson(&consolidated);
    let mf = rows[2]["trajectory"]["extensions"]["ai.webfold.telos"]["modified_fields"]
        .as_array()
        .expect("modified_fields list");
    for expected in [
        "session.title",
        "provenance.source",
        "step.content[0].text",
        "step.content[0].reasoning.text",
        "step.content[1].text",
        "arguments.command",
        "output[0].text",
        "error.message",
    ] {
        assert!(
            mf.iter().any(|v| v == expected),
            "missing {expected} in {mf:?}"
        );
    }
    assert_eq!(
        rows[2]["trajectory"]["modified_fields"]["arguments.command"]["redactions"][0]["code"],
        "demo_token"
    );
}

#[test]
fn empty_and_minimal_logs_omit_first_step_id_when_empty() {
    let opts = AtifExportOptions::default();
    let empty_cons = events_to_atif_consolidated(&[], &opts).expect("empty consolidated");
    let rows = parse_ndjson(&empty_cons);
    assert_eq!(rows[0]["meta"]["document_type"], "trajectories");
    assert!(rows[0]["meta"]["manifest"]["trajectories"][0]["trajectory"]
        .get("first_step_id")
        .is_none());
    assert_eq!(rows[2]["trajectory"]["step_count"], 0);
    assert!(rows[2]["trajectory"].get("first_step_id").is_none());

    let empty_ev = events_to_atif_events(&[], &opts).expect("empty events");
    assert_eq!(parse_ndjson(&empty_ev).len(), 1);

    let minimal = vec![
        Event::new(
            0,
            EventKind::ToolCallRequested(ToolCallRequested {
                turn: 0,
                call_id: "c1".into(),
                name: "custom_op".into(),
                args: json!({ "a": 1 }),
            }),
        ),
        Event::new(
            1,
            EventKind::ErrorRaised(ErrorRaised {
                turn: 0,
                code: "boom".into(),
                message: "failed".into(),
            }),
        ),
    ];
    let min_rows = parse_ndjson(&events_to_atif_consolidated(&minimal, &opts).expect("minimal"));
    assert_eq!(min_rows[2]["trajectory"]["status"], "failed");
    assert_eq!(min_rows[2]["trajectory"]["first_step_id"], 1);
    assert!(min_rows[3]["step"]["actions"][0].get("canonical").is_none());
}

#[test]
fn rejects_malformed_otel_ids_and_writer_matches_convenience() {
    for bad in [
        "",
        "abc",
        "00000000000000000000000000000000",
        "0123456789ABCDEF0123456789abcdef",
    ] {
        assert!(
            validate_trace_id(bad).is_err(),
            "expected error for {bad:?}"
        );
    }
    for bad in ["", "abc", "0000000000000000", "0123456789ABCDEF"] {
        assert!(validate_span_id(bad).is_err(), "expected error for {bad:?}");
    }

    let opts = rich_options();
    let events = rich_events();
    let expected = events_to_atif_events(&events, &opts).expect("convenience");
    let mut writer = AtifEventWriter::new(Vec::new(), opts).expect("writer");
    for event in &events {
        writer.write_event(event).expect("write_event");
    }
    let got = String::from_utf8(writer.finish().expect("finish")).expect("utf8");
    assert_eq!(got, expected);
}
