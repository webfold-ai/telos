//! CLI integration tests for `telos-runtime trace export`.

use std::path::PathBuf;
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};

use serde_json::{json, Value};
use telos_agent::eventlog::EventLog;
use telos_agent::model_switch::{BreakCause, BreakPrice, ModelSwitchEvent};
use telos_agent::prompt::events::{CompactionEvent, CompactionStrategy, CompactionTrigger};
use telos_agent::types::{
    ApprovalDenied, ApprovalMode, AssistantMessage, AuthorityCause, EventKind, OutcomeEvent,
    OutcomePhase, ProvenanceLogged, SessionFinished, SessionOutcome, SessionStarted,
    ToolCallRequested, ToolResultAppended, Toolset, TurnFinish, TurnFinished, TurnInput,
    TurnStarted,
};
use telos_core::cache::BreakCause as CacheBreakCause;
use telos_core::clock::{ClockTriad, FakeClock};

const TRACE_ID: &str = "0123456789abcdef0123456789abcdef";
const SPAN_ID: &str = "0123456789abcdef";
const PARENT_SPAN_ID: &str = "fedcba9876543210";

struct Guard(PathBuf);
impl Drop for Guard {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn temp_dir(label: &str) -> (PathBuf, Guard) {
    static N: AtomicU64 = AtomicU64::new(0);
    let n = N.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!(
        "telos-trace-export-{label}-{}-{n}",
        std::process::id()
    ));
    std::fs::create_dir_all(&dir).expect("create temp dir");
    (dir.clone(), Guard(dir))
}

fn write_sample_log(path: &std::path::Path) {
    let mut log = EventLog::create(path).expect("create log");
    let clock = FakeClock::new(ClockTriad::new(1_000, 1_000, 1_796_083_200_000));
    log.set_clock(Box::new(clock.clone()));
    log.append(EventKind::SessionStarted(SessionStarted {
        session_id: "cli-sess-1".into(),
        model: "anthropic/claude-sonnet-4".into(),
        approval: ApprovalMode::Guarded,
        toolset: Toolset::Coding,
        title: Some("CLI export".into()),
    }))
    .expect("session_started");
    clock.step_wall_ms(500);
    log.append(EventKind::ProvenanceLogged(ProvenanceLogged {
        provider: "anthropic".into(),
        source: "env:ANTHROPIC_API_KEY".into(),
    }))
    .expect("provenance");
    log.append(EventKind::Outcome(OutcomeEvent {
        subject: "turn:cli-sess-1:0".into(),
        phase: OutcomePhase::Started,
        class: None,
        duration_us: None,
    }))
    .expect("outcome started");
    clock.step_wall_ms(500);
    log.append(EventKind::TurnStarted(TurnStarted {
        turn: 0,
        input: TurnInput::User {
            text: "List files".into(),
        },
    }))
    .expect("turn_started");
    log.append(EventKind::AssistantMessage(AssistantMessage {
        turn: 0,
        content: "Checking files.".into(),
        reasoning: None,
    }))
    .expect("assistant");
    clock.step_wall_ms(200);
    log.append(EventKind::ToolCallRequested(ToolCallRequested {
        turn: 0,
        call_id: "c1".into(),
        name: "shell".into(),
        args: json!({ "command": "ls" }),
    }))
    .expect("tool call");
    log.append(EventKind::ToolResultAppended(ToolResultAppended {
        turn: 0,
        call_id: "c1".into(),
        ok: true,
        output: "README.md\n".into(),
        error: None,
    }))
    .expect("tool result");
    log.append(EventKind::ToolCallRequested(ToolCallRequested {
        turn: 0,
        call_id: "c2".into(),
        name: "write".into(),
        args: json!({ "path": "a.txt", "content": "x\n" }),
    }))
    .expect("tool call 2");
    log.append(EventKind::ApprovalDenied(ApprovalDenied::new(
        0,
        "c2",
        "write",
        ApprovalMode::Guarded,
        "denied by floor",
        Some(AuthorityCause::NoAuthority),
    )))
    .expect("denial");
    log.append(EventKind::ToolResultAppended(ToolResultAppended {
        turn: 0,
        call_id: "c2".into(),
        ok: false,
        output: String::new(),
        error: Some("denied by floor".into()),
    }))
    .expect("tool result 2");
    log.append(EventKind::ModelSwitch(ModelSwitchEvent {
        old: "anthropic/claude-sonnet-4".into(),
        new: "openai/gpt-5".into(),
        reason: "switch".into(),
        role: "policy".into(),
        price: Some(BreakPrice {
            cause: BreakCause::ModelSwitch,
            suffix_tokens: 1_000,
            write_micro_usd: 270,
            read_micro_usd: 27,
            rate_version: "rate-v1".into(),
        }),
    }))
    .expect("model switch");
    log.append(EventKind::Compaction(CompactionEvent {
        turn: 0,
        boundary_id: "b1".into(),
        prev_boundary_id: None,
        trigger: CompactionTrigger::Auto,
        strategy: CompactionStrategy::DropToolResults,
        tokens_before: 500,
        tokens_after: 200,
        saved: 300,
        cache_break: Some(CacheBreakCause::Compaction),
    }))
    .expect("compaction");
    log.append(EventKind::Outcome(OutcomeEvent {
        subject: "turn:cli-sess-1:0".into(),
        phase: OutcomePhase::Finished,
        class: None,
        duration_us: None,
    }))
    .expect("outcome finished");
    log.append(EventKind::TurnFinished(TurnFinished {
        turn: 0,
        reason: TurnFinish::Complete,
    }))
    .expect("turn finished");
    log.append(EventKind::SessionFinished(SessionFinished {
        turns: 1,
        outcome: SessionOutcome::Complete,
    }))
    .expect("session finished");
}

#[test]
fn trace_export_atif_and_events_and_existing_subcommands() {
    let (dir, _g) = temp_dir("ok");
    let events = dir.join("events.jsonl");
    let out = dir.join("out.atif.jsonl");
    write_sample_log(&events);

    let bin = env!("CARGO_BIN_EXE_telos-runtime");
    let status = Command::new(bin)
        .args([
            "trace",
            "export",
            "--events",
            events.to_str().expect("utf8 path"),
            "--format",
            "atif",
            "--out",
            out.to_str().expect("utf8 out"),
            "--trace-id",
            TRACE_ID,
            "--span-id",
            SPAN_ID,
            "--parent-span-id",
            PARENT_SPAN_ID,
            "--agent-name",
            "telos",
        ])
        .output()
        .expect("run trace export atif");
    assert!(
        status.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&status.stderr)
    );

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(&out).expect("meta").permissions().mode() & 0o777;
        assert_eq!(mode, 0o600, "expected 0600 file permissions, got {mode:o}");
    }

    let text = std::fs::read_to_string(&out).expect("read out");
    let rows: Vec<Value> = text
        .lines()
        .map(|l| serde_json::from_str(l).expect("json line"))
        .collect();
    assert_eq!(rows[0]["meta"]["schema_version"], "ATIF-v2.0");
    assert_eq!(rows[0]["meta"]["document_type"], "trajectories");
    assert_eq!(rows[1]["type"], "session");
    assert_eq!(rows[2]["type"], "trajectory");
    assert_eq!(
        rows[2]["trajectory"]["extensions"]["org.opentelemetry.trace"]["trace_id"],
        TRACE_ID
    );
    assert!(
        rows[2]["trajectory"]["extensions"]["ai.webfold.telos"]["chain_head"].is_string(),
        "chain_head should be populated from .chain sidecar"
    );

    let ev_out = Command::new(bin)
        .args([
            "trace",
            "export",
            "--events",
            events.to_str().expect("utf8 path"),
            "--format",
            "atif-events",
        ])
        .output()
        .expect("run trace export atif-events");
    assert!(
        ev_out.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&ev_out.stderr)
    );
    let erows: Vec<Value> = String::from_utf8(ev_out.stdout)
        .expect("utf8 stdout")
        .lines()
        .map(|l| serde_json::from_str(l).expect("json line"))
        .collect();
    assert_eq!(erows[0]["meta"]["document_type"], "events");
    assert!(erows.len() > 2);

    // Existing coverage and show remain unchanged.
    let cov = Command::new(bin)
        .args([
            "trace",
            "coverage",
            "--events",
            events.to_str().expect("utf8 path"),
            "--json",
        ])
        .output()
        .expect("run trace coverage");
    assert!(cov.status.success());
    let cov_json: Value = serde_json::from_slice(&cov.stdout).expect("coverage json");
    assert_eq!(cov_json["coverage"], 1.0);
    assert_eq!(cov_json["paired"], 1);

    let show = Command::new(bin)
        .args([
            "trace",
            "show",
            "--events",
            events.to_str().expect("utf8 path"),
        ])
        .output()
        .expect("run trace show");
    assert!(show.status.success());
    let show_text = String::from_utf8(show.stdout).expect("show utf8");
    assert!(show_text.contains("session cli-sess-1"), "{show_text}");
    assert!(show_text.contains("outcome complete"), "{show_text}");
}

#[test]
fn trace_export_invalid_args_return_usage_exit_code() {
    let (dir, _g) = temp_dir("bad");
    let events = dir.join("events.jsonl");
    write_sample_log(&events);
    let bin = env!("CARGO_BIN_EXE_telos-runtime");

    for args in [
        vec![
            "trace",
            "export",
            "--events",
            events.to_str().unwrap(),
            "--format",
            "bogus",
        ],
        vec!["trace", "export", "--events", events.to_str().unwrap()],
        vec![
            "trace",
            "export",
            "--events",
            events.to_str().unwrap(),
            "--format",
            "atif",
            "--trace-id",
            "bad",
        ],
        vec![
            "trace",
            "export",
            "--events",
            events.to_str().unwrap(),
            "--format",
            "atif",
            "--span-id",
            "0000000000000000",
        ],
    ] {
        let out = Command::new(bin).args(&args).output().expect("run");
        assert_eq!(
            out.status.code(),
            Some(2),
            "expected exit 2 for {args:?}, got {:?}",
            out.status.code()
        );
    }
}
