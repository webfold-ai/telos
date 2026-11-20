//! T2 — the mock loop. Properties (each ships with the falsifiable control
//! recorded in `docs/waves/w01-real-model-loop.md` and its doc comments):
//!
//! 1. random chunk splits of one recorded SSE stream → identical transcript;
//! 2. parallel tool calls in one response — every one dispatched, each with
//!    exactly one result;
//! 3. mid-stream error → single-classifier retry after a partial append;
//! 4. cancel mid-tool — remaining calls settle, never-orphan holds;
//! 5. every `tool_use` gets exactly one result across every fixture.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use telos_agent::model_loop::{run_session, LoopLimits, RunConfig};
use telos_agent::providers::mock::MockProvider;
use telos_agent::providers::ModelRef;
use telos_agent::transcript::Transcript;
use telos_agent::types::{
    AgentError, ApprovalMode, Event, EventKind, Host, RequestEvent, SessionOutcome, ToolCall,
    ToolResult, Toolset, TurnInput,
};

static N: AtomicU64 = AtomicU64::new(0);

struct Dir(PathBuf);
impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn workdir(label: &str) -> Dir {
    let n = N.fetch_add(1, Ordering::Relaxed);
    let p = std::env::temp_dir().join(format!("intent-loop-{label}-{}-{n}", std::process::id()));
    std::fs::create_dir_all(&p).unwrap();
    Dir(p)
}

fn fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../domains/tiny/fixtures/sse")
}

fn model() -> ModelRef {
    ModelRef::parse("mock/recorded").unwrap()
}

/// W24: open with a deterministic clock so the chunk-split-invariance property
/// compares the loop's events, not wall time. Production uses
/// `SessionHost::open` (the platform clock).
#[allow(clippy::too_many_arguments)]
fn open_host(
    log_path: &Path,
    work_dir: &Path,
    model: &str,
    mode: ApprovalMode,
    toolset: Toolset,
    session_id: &str,
    provenance: Option<(String, String)>,
) -> anyhow::Result<telos_agent::SessionHost> {
    let mut host = telos_agent::SessionHost::open_with_clock(
        log_path,
        work_dir,
        model,
        telos_agent::approvals::NamedMode::new(Some(mode)),
        toolset,
        session_id,
        provenance,
        Box::new(telos_core::clock::FakeClock::new(
            telos_core::clock::ClockTriad::new(0, 0, 0),
        )),
    )?;
    // INTENT-W44: this suite is about the loop, not about deployment authority, so
    // the fixture names a current deployment; without one the seam's authority gate
    // refuses every call before reaching what is under test. The gate's own
    // refusals are covered in `src/seam_tests.rs`.
    let (deployment, authority) = telos_agent::host::stub_deployment(7, "mock-loop-fixture");
    host.set_deployment(deployment, authority);
    Ok(host)
}

/// A host that requests cancellation once `after` tool calls have executed —
/// accepted-then-settled: the loop sees it at the next step boundary.
struct CancelAfter {
    inner: telos_agent::SessionHost,
    after: usize,
    executed: usize,
}

impl Host for CancelAfter {
    fn approval_mode(&self) -> ApprovalMode {
        self.inner.approval_mode()
    }
    fn toolset(&self) -> Toolset {
        self.inner.toolset()
    }
    // INTENT-W44: this wrapper delegates, so a refusal is attributable to the inner
    // host's own absence of authority and not to a default `None` on the wrapper.
    fn current_deployment(&self) -> Option<telos_agent::host::CurrentDeployment> {
        self.inner.current_deployment()
    }
    fn deployment_authority(&self) -> Option<&telos_agent::host::DeploymentAuthority> {
        self.inner.deployment_authority()
    }
    fn tool_specs(&self) -> &[telos_agent::ToolSpec] {
        self.inner.tool_specs()
    }
    fn cancelled(&self) -> bool {
        self.executed >= self.after
    }
    fn append(&mut self, kind: EventKind) -> Result<Event, AgentError> {
        self.inner.append(kind)
    }
    fn execute(&mut self, call: &ToolCall) -> ToolResult {
        self.executed += 1;
        self.inner.execute(call)
    }
    fn events(&self) -> &[Event] {
        self.inner.events()
    }
}

struct Run {
    transcript: Transcript,
    events: Vec<Event>,
    dir: Dir,
}

fn run_fixture(fixture: &str, seed: u64, mode: ApprovalMode) -> Run {
    let dir = workdir(fixture);
    let mut host = open_host(
        &dir.0.join("events.jsonl"),
        &dir.0,
        "mock/recorded",
        mode,
        Toolset::Coding,
        "test",
        None,
    )
    .unwrap();
    let mut provider = MockProvider::from_fixture(&fixtures().join(fixture))
        .unwrap()
        .with_seed(seed);
    let _result = run_session(
        &mut host,
        &mut provider,
        TurnInput::User {
            text: "do the task".into(),
        },
        &RunConfig {
            model: model(),
            system_prompt: None,
        },
        &LoopLimits::default(),
    )
    .unwrap();
    let events = host.events().to_vec();
    Run {
        transcript: Transcript::from_events(&events),
        events,
        dir,
    }
}

fn run_cancel_fixture(fixture: &str, cancel_after: usize) -> (Transcript, Vec<Event>, Dir) {
    let dir = workdir(fixture);
    let inner = open_host(
        &dir.0.join("events.jsonl"),
        &dir.0,
        "mock/recorded",
        ApprovalMode::Sovereign,
        Toolset::Coding,
        "test",
        None,
    )
    .unwrap();
    let mut host = CancelAfter {
        inner,
        after: cancel_after,
        executed: 0,
    };
    let mut provider = MockProvider::from_fixture(&fixtures().join(fixture))
        .unwrap()
        .with_seed(11);
    let _result = run_session(
        &mut host,
        &mut provider,
        TurnInput::User {
            text: "do the task".into(),
        },
        &RunConfig::default(),
        &LoopLimits::default(),
    )
    .unwrap();
    let events = host.inner.events().to_vec();
    (Transcript::from_events(&events), events, dir)
}

fn never_orphan(events: &[Event]) {
    let transcript = Transcript::from_events(events);
    assert!(
        transcript.orphan_violation().is_none(),
        "never-orphan violated: {:?}",
        transcript.orphan_violation()
    );
}

fn tag_count(events: &[Event], tag: &str) -> usize {
    events.iter().filter(|e| e.kind.tag() == tag).count()
}

// ── Property 1: chunk-split invariance ──────────────────────────────────

#[test]
fn random_chunk_splits_produce_an_identical_transcript() {
    let baseline = run_fixture("t01-two-turn.json", 1, ApprovalMode::Sovereign);
    for seed in 2..48u64 {
        let run = run_fixture("t01-two-turn.json", seed, ApprovalMode::Sovereign);
        assert_eq!(
            run.transcript, baseline.transcript,
            "transcript drifted under chunk split seed {seed}"
        );
        assert_eq!(
            run.events, baseline.events,
            "event log drifted under chunk split seed {seed}"
        );
    }
    never_orphan(&baseline.events);
}

// ── Property 2: parallel tool calls ─────────────────────────────────────

#[test]
fn parallel_tool_calls_in_one_response_all_dispatched_and_paired() {
    let run = run_fixture("t01-two-turn.json", 3, ApprovalMode::Sovereign);
    assert_eq!(tag_count(&run.events, "tool_call_requested"), 2);
    assert_eq!(tag_count(&run.events, "tool_result_appended"), 2);
    // both side effects happened
    assert!(
        run.dir.0.join("greeting.txt").is_file(),
        "write not executed"
    );
    assert!(run.dir.0.join("marker.txt").is_file(), "bash not executed");
    // results are ordered call-by-call and precede the next model call
    let result_ids: Vec<String> = run
        .events
        .iter()
        .filter_map(|e| match &e.kind {
            EventKind::ToolResultAppended(r) => Some(r.call_id.clone()),
            _ => None,
        })
        .collect();
    assert_eq!(result_ids, vec!["call_w1", "call_b1"]);
    // the loop made exactly two model calls (tool turn + final turn)
    assert_eq!(tag_count(&run.events, "assistant_message"), 2);
    never_orphan(&run.events);
}

// ── Property 3: mid-stream error → retry after partial append ───────────

#[test]
fn mid_stream_error_retries_after_partial_append() {
    let clean = run_fixture("t01-two-turn.json", 5, ApprovalMode::Sovereign);
    let retried = run_fixture("t02-retry.json", 5, ApprovalMode::Sovereign);

    // the retry is loop-visible
    assert_eq!(tag_count(&retried.events, "stream_retry"), 1);
    match retried
        .events
        .iter()
        .find(|e| e.kind.tag() == "stream_retry")
        .map(|e| &e.kind)
    {
        Some(EventKind::StreamRetry(r)) => {
            assert_eq!(r.code, "stream_reset");
            assert_eq!(r.attempt, 1);
        }
        other => panic!("bad stream_retry event: {other:?}"),
    }
    // the conversation converges: same assistant turns, same tool results
    assert_eq!(retried.transcript, clean.transcript);
    // and the retry event is the ONLY difference in the log
    let mut clean_tags = clean
        .events
        .iter()
        .map(|e| e.kind.tag())
        .collect::<Vec<_>>();
    // The retry is recorded immediately before the first request (W27's
    // task/outcome rows precede both); anchor on that request, not a raw index.
    let first_request = clean_tags
        .iter()
        .position(|tag| *tag == "request")
        .expect("a request in the clean run");
    clean_tags.insert(first_request, "stream_retry");
    let retried_tags: Vec<&str> = retried.events.iter().map(|e| e.kind.tag()).collect();
    assert_eq!(retried_tags, clean_tags);
    never_orphan(&retried.events);
}

// ── Property 4: cancel mid-tool ─────────────────────────────────────────

#[test]
fn cancel_mid_tool_settles_every_call_with_exactly_one_result() {
    let (transcript, events, dir) = run_cancel_fixture("t03-cancel.json", 1);
    assert_eq!(tag_count(&events, "tool_call_requested"), 2);
    assert_eq!(tag_count(&events, "tool_result_appended"), 2);
    // first executed, second settled-not-executed
    assert!(dir.0.join("first.txt").is_file(), "first call must run");
    assert!(
        !dir.0.join("second.txt").is_file(),
        "second call must NOT run"
    );
    let settled = events
        .iter()
        .filter_map(|e| match &e.kind {
            EventKind::ToolResultAppended(r) if r.call_id == "call_c2" => Some(r),
            _ => None,
        })
        .next()
        .expect("call_c2 result");
    assert!(!settled.ok);
    assert_eq!(settled.error.as_deref(), Some("cancelled before execution"));
    // turn finished cancelled
    match events
        .iter()
        .find(|e| e.kind.tag() == "turn_finished")
        .map(|e| &e.kind)
    {
        Some(EventKind::TurnFinished(f)) => {
            assert_eq!(f.reason, telos_agent::types::TurnFinish::Cancelled);
        }
        other => panic!("bad turn_finished: {other:?}"),
    }
    never_orphan(&events);
    let _ = transcript;
}

/// Cancelling *after the last dispatch of a batch* must still settle the turn
/// as cancelled: the loop must not issue a fresh model request and finish
/// `Complete`, dropping the cancel.
#[test]
fn cancel_after_the_last_dispatch_is_settled_cancelled() {
    // t01-two-turn has exactly two tool calls in one batch.
    let (transcript, events, dir) = run_cancel_fixture("t01-two-turn.json", 2);
    match events
        .iter()
        .find(|e| e.kind.tag() == "turn_finished")
        .map(|e| &e.kind)
    {
        Some(EventKind::TurnFinished(f)) => {
            assert_eq!(
                f.reason,
                telos_agent::types::TurnFinish::Cancelled,
                "cancel after the last dispatch must not settle Complete"
            );
        }
        other => panic!("bad turn_finished: {other:?}"),
    }
    // No second model call: both calls dispatched once, neither orphaned.
    assert_eq!(tag_count(&events, "tool_result_appended"), 2);
    never_orphan(&events);
    let _ = (transcript, dir);
}

/// W04 (deferred W01 item): a user cancel maps to `SessionOutcome::Cancelled`,
/// not `Error`; both the returned result and the durable `session_finished`
/// event agree. The CLI turns this into exit 130 (a user cancel is not a
/// failure). Control: mapping `Cancelled => Error` reddens this test.
#[test]
fn cancel_maps_to_session_outcome_cancelled_not_error() {
    let dir = workdir("cancel-outcome");
    let inner = open_host(
        &dir.0.join("events.jsonl"),
        &dir.0,
        "mock/recorded",
        ApprovalMode::Sovereign,
        Toolset::Coding,
        "test",
        None,
    )
    .unwrap();
    let mut host = CancelAfter {
        inner,
        after: 0,
        executed: 0,
    };
    let mut provider = MockProvider::from_fixture(&fixtures().join("t01-two-turn.json")).unwrap();
    let result = run_session(
        &mut host,
        &mut provider,
        TurnInput::User {
            text: "do the task".into(),
        },
        &RunConfig::default(),
        &LoopLimits::default(),
    )
    .unwrap();
    assert_eq!(result.outcome, SessionOutcome::Cancelled);
    let events = host.inner.events();
    match events
        .iter()
        .find(|e| e.kind.tag() == "session_finished")
        .map(|e| &e.kind)
    {
        Some(EventKind::SessionFinished(f)) => {
            assert_eq!(f.outcome, SessionOutcome::Cancelled, "log outcome");
        }
        other => panic!("bad session_finished: {other:?}"),
    }

    // A `TurnInput::Cancel` input takes the same path.
    let dir2 = workdir("cancel-input-outcome");
    let mut host2 = open_host(
        &dir2.0.join("events.jsonl"),
        &dir2.0,
        "mock/recorded",
        ApprovalMode::Sovereign,
        Toolset::Coding,
        "test",
        None,
    )
    .unwrap();
    let mut provider2 = MockProvider::from_fixture(&fixtures().join("t01-two-turn.json")).unwrap();
    let result2 = run_session(
        &mut host2,
        &mut provider2,
        TurnInput::Cancel,
        &RunConfig::default(),
        &LoopLimits::default(),
    )
    .unwrap();
    assert_eq!(result2.outcome, SessionOutcome::Cancelled);
}

// ── Property 5: never-orphan across all fixtures ────────────────────────

#[test]
fn request_ttft_is_relayed_with_the_provider_value() {
    let dir = workdir("ttft");
    let mut host = open_host(
        &dir.0.join("events.jsonl"),
        &dir.0,
        "mock/recorded",
        ApprovalMode::Sovereign,
        Toolset::Coding,
        "ttft",
        None,
    )
    .unwrap();
    // The mock reports a deterministic TTFT; no clock is involved.
    let mut provider = MockProvider::from_fixture(&fixtures().join("t01-two-turn.json"))
        .unwrap()
        .with_seed(3)
        .with_ttft_ms(37);
    run_session(
        &mut host,
        &mut provider,
        TurnInput::User { text: "x".into() },
        &RunConfig::default(),
        &LoopLimits::default(),
    )
    .unwrap();

    let requests: Vec<&RequestEvent> = host
        .events()
        .iter()
        .filter_map(|e| match &e.kind {
            EventKind::Request(r) => Some(r.as_ref()),
            _ => None,
        })
        .collect();
    assert_eq!(requests.len(), 2, "one request event per model call");
    for (i, r) in requests.iter().enumerate() {
        assert_eq!(
            r.ttft_ms,
            Some(37),
            "provider TTFT must be relayed verbatim"
        );
        assert_eq!(r.stream_ms, Some(37));
        // W20b: `attempt` is the 1-based model-call ordinal (the read side's
        // `(session, turn, attempt)` key), so a tool turn's calls stay distinct;
        // `retries` is the separate retry count.
        assert_eq!(r.attempt, i as u64 + 1, "model-call ordinal");
        assert_eq!(r.retries, Some(0), "each call is a first try, not a retry");
    }
    // Timing is diagnostics only; it never becomes a transcript item.
    assert!(Transcript::from_events(host.events())
        .orphan_violation()
        .is_none());
    never_orphan(host.events());
}

/// A provider that reports no timing logs `None`, never a fabricated zero.
#[test]
fn missing_ttft_is_unknown_not_zero() {
    let run = run_fixture("t01-two-turn.json", 3, ApprovalMode::Sovereign);
    let requests: Vec<&RequestEvent> = run
        .events
        .iter()
        .filter_map(|e| match &e.kind {
            EventKind::Request(r) => Some(r.as_ref()),
            _ => None,
        })
        .collect();
    assert!(!requests.is_empty());
    for r in &requests {
        assert_eq!(r.ttft_ms, None);
        assert_eq!(r.stream_ms, None);
    }
    // and the on-disk line omits the unmeasured fields entirely
    let request_event = run
        .events
        .iter()
        .find(|e| e.kind.tag() == "request")
        .expect("a request event");
    let json = serde_json::to_string(request_event).unwrap_or_default();
    assert!(!json.contains("ttft_ms"), "{json}");
    assert!(!json.contains("stream_ms"), "{json}");
}
#[test]
fn every_tool_use_gets_exactly_one_result_on_every_fixture() {
    for fixture in [
        "t01-two-turn.json",
        "t02-retry.json",
        "t03-cancel.json",
        "t04-unknown.json",
        "t05-mixed.json",
    ] {
        let run = run_fixture(fixture, 7, ApprovalMode::Sovereign);
        let requested = tag_count(&run.events, "tool_call_requested");
        let appended = tag_count(&run.events, "tool_result_appended");
        assert_eq!(requested, appended, "{fixture}: {requested} vs {appended}");
        never_orphan(&run.events);
    }
}

#[test]
fn unknown_tool_gets_one_error_result_and_the_loop_continues() {
    let run = run_fixture("t04-unknown.json", 2, ApprovalMode::Sovereign);
    assert_eq!(tag_count(&run.events, "tool_call_requested"), 1);
    assert_eq!(tag_count(&run.events, "tool_result_appended"), 1);
    let result = run
        .events
        .iter()
        .filter_map(|e| match &e.kind {
            EventKind::ToolResultAppended(r) => Some(r),
            _ => None,
        })
        .next()
        .unwrap();
    assert!(!result.ok);
    assert!(result
        .error
        .as_deref()
        .unwrap_or_default()
        .contains("unknown tool"));
    // the loop made the second model call and finished complete
    assert_eq!(tag_count(&run.events, "assistant_message"), 2);
    never_orphan(&run.events);
}

#[test]
fn mixed_read_write_think_all_settle() {
    let run = run_fixture("t05-mixed.json", 9, ApprovalMode::Sovereign);
    assert!(run.dir.0.join("out.txt").is_file());
    let results: Vec<bool> = run
        .events
        .iter()
        .filter_map(|e| match &e.kind {
            EventKind::ToolResultAppended(r) => Some(r.ok),
            _ => None,
        })
        .collect();
    assert_eq!(results, vec![false, true, true]); // read fails (no file), write ok, think ok
    never_orphan(&run.events);
}

/// The mock provider's own contract: fixture exhaustion is a typed error.
#[test]
fn exhausted_fixture_fails_the_session() {
    let dir = workdir("exhausted");
    let mut host = open_host(
        &dir.0.join("events.jsonl"),
        &dir.0,
        "mock/recorded",
        ApprovalMode::Sovereign,
        Toolset::Coding,
        "test",
        None,
    )
    .unwrap();
    let mut provider = MockProvider::new(Vec::new()).with_seed(1);
    let result = run_session(
        &mut host,
        &mut provider,
        TurnInput::User { text: "x".into() },
        &RunConfig::default(),
        &LoopLimits::default(),
    );
    // stream_fixture_exhausted is classified Fail → the turn ends in error
    assert!(result.is_ok(), "session still completes structurally");
    let events = host.events().to_vec();
    assert_eq!(tag_count(&events, "error_raised"), 1);
    never_orphan(&events);
}

// ── Golden transcript (control baseline for T2 and T5) ─────────────────

#[test]
fn golden_transcript_matches() {
    let run = run_fixture("t01-two-turn.json", 42, ApprovalMode::Sovereign);
    let golden_path = fixtures().join("../golden/t01.transcript.json");
    let golden_text = std::fs::read_to_string(&golden_path)
        .unwrap_or_else(|e| panic!("read {}: {e}", golden_path.display()));
    let golden: Transcript =
        serde_json::from_str(&golden_text).unwrap_or_else(|e| panic!("parse golden: {e}"));
    assert_eq!(run.transcript, golden, "golden transcript drifted");
    never_orphan(&run.events);
}

#[test]
fn dump_transcript_json() {
    if std::env::var("INTENT_DUMP_GOLDEN").is_err() {
        return;
    }
    let run = run_fixture("t01-two-turn.json", 42, ApprovalMode::Sovereign);
    println!(
        "GOLDEN:{}",
        serde_json::to_string_pretty(&run.transcript).unwrap()
    );
}
