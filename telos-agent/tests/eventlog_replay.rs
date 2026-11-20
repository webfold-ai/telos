//! T4 — event log v0: replay produces an identical transcript; torn trailing
//! lines are tolerated and reported; a dropped event is detected.
//!
//! Control (C-T4): removing one line from a completed log MUST make replay
//! fail with a seq gap — the replayed transcript can never silently mismatch.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use telos_agent::eventlog;
use telos_agent::model_loop::{run_session, LoopLimits, RunConfig};
use telos_agent::providers::mock::MockProvider;
use telos_agent::transcript::Transcript;
use telos_agent::types::{ApprovalMode, Event, Toolset, TurnInput};

static N: AtomicU64 = AtomicU64::new(0);

struct Dir(PathBuf);
impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn workdir() -> Dir {
    let n = N.fetch_add(1, Ordering::Relaxed);
    let p = std::env::temp_dir().join(format!("intent-t4-{}-{n}", std::process::id()));
    std::fs::create_dir_all(&p).unwrap();
    Dir(p)
}

fn fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../domains/tiny/fixtures/sse")
}

/// Run the two-turn fixture and return (log path, in-memory events).
fn run_session_log(dir: &Dir) -> (PathBuf, Vec<Event>) {
    let log_path = dir.0.join("events.jsonl");
    let mut host = telos_agent::SessionHost::open(
        &log_path,
        &dir.0,
        "mock/recorded",
        telos_agent::approvals::NamedMode::new(Some(ApprovalMode::Sovereign)),
        Toolset::Coding,
        "t4",
        None,
    )
    .unwrap();
    let mut provider = MockProvider::from_fixture(&fixtures().join("t01-two-turn.json"))
        .unwrap()
        .with_seed(21);
    run_session(
        &mut host,
        &mut provider,
        TurnInput::User {
            text: "do the task".into(),
        },
        &RunConfig::default(),
        &LoopLimits::default(),
    )
    .unwrap();
    (log_path, host.events().to_vec())
}

#[test]
fn replay_produces_the_identical_transcript() {
    let dir = workdir();
    let (log_path, events) = run_session_log(&dir);
    let replayed = eventlog::replay(&log_path).unwrap();
    assert!(replayed.torn.is_none(), "a clean run has no torn tail");
    assert_eq!(
        replayed.events, events,
        "replayed events differ from in-memory"
    );
    assert_eq!(
        Transcript::from_events(&replayed.events),
        Transcript::from_events(&events),
        "replayed transcript differs"
    );
    // every line is versioned at the current schema version
    for line in std::fs::read_to_string(&log_path).unwrap().lines() {
        let v: serde_json::Value = serde_json::from_str(line).unwrap();
        assert_eq!(v["v"], 1, "explicit version field missing: {line}");
        assert!(v["seq"].is_u64(), "seq missing: {line}");
    }
}

#[test]
fn torn_trailing_line_is_tolerated_and_reported() {
    let dir = workdir();
    let (log_path, events) = run_session_log(&dir);
    // simulate a crash mid-write: append half an event
    let mut text = std::fs::read_to_string(&log_path).unwrap();
    text.push_str("{\"v\":0,\"seq\":9,\"type\":\"assistant_m");
    std::fs::write(&log_path, text).unwrap();

    let replayed = eventlog::replay(&log_path).unwrap();
    assert!(replayed.torn.is_some(), "the torn tail must be reported");
    // everything before the tear replays exactly
    assert_eq!(replayed.events, events);
    assert_eq!(
        Transcript::from_events(&replayed.events),
        Transcript::from_events(&events)
    );
}

#[test]
fn dropped_event_makes_replay_fail_with_a_gap() {
    let dir = workdir();
    let (log_path, events) = run_session_log(&dir);
    // drop one event from the middle (the loss the control simulates)
    let lines: Vec<String> = std::fs::read_to_string(&log_path)
        .unwrap()
        .lines()
        .map(str::to_string)
        .collect();
    let victim = lines
        .iter()
        .position(|l| l.contains("tool_result_appended"))
        .expect("a tool result to drop");
    let dropped: Vec<&str> = lines
        .iter()
        .enumerate()
        .filter(|(i, _)| *i != victim)
        .map(|(_, l)| l.as_str())
        .collect();
    std::fs::write(&log_path, dropped.join("\n") + "\n").unwrap();

    let err = eventlog::replay(&log_path).unwrap_err();
    assert!(err.to_string().contains("seq gap"), "{err}");
    // and the transcripts cannot be equal: the in-memory copy still has it
    assert_ne!(
        Transcript::from_events(&events).items.len(),
        Transcript::from_events(&events[..victim]).items.len(),
    );
}

#[test]
fn schema_version_mismatch_is_never_reinterpreted() {
    let dir = workdir();
    let (log_path, _events) = run_session_log(&dir);
    let text = std::fs::read_to_string(&log_path).unwrap();
    // v1 is current; an unknown *future* version must never be reinterpreted.
    let bumped = text.replace("\"v\":1", "\"v\":9");
    std::fs::write(&log_path, bumped).unwrap();
    let err = eventlog::replay(&log_path).unwrap_err();
    assert!(err.to_string().contains("schema version"), "{err}");
}
