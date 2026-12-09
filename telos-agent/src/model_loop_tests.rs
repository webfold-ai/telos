use super::*;
use crate::eventlog;
use crate::providers::retry::ProviderError;
use crate::providers::ModelRef;
use crate::SessionHost;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

fn fixture(name: &str) -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../domains/tiny/fixtures/wire")
        .join(name)
}

#[test]
fn frozen_wire_round_trips() {
    let result = crate::types::ToolResult {
        call_id: "call_1".into(),
        ok: true,
        output: "wrote 3 bytes".into(),
        error: None,
    };
    let msg = wire_message(&result.wire()).expect("frozen wire validates");
    assert_eq!(msg.role, "tool");
    assert_eq!(msg.content, "wrote 3 bytes");
    assert_eq!(msg.tool_call_id.as_deref(), Some("call_1"));
    assert!(msg.tool_calls.is_empty());
}

#[test]
fn malformed_wire_fixture_is_a_typed_error_not_a_default() {
    let text = std::fs::read_to_string(fixture("malformed-tool-result.json"))
        .expect("malformed-wire fixture exists");
    let value: serde_json::Value = serde_json::from_str(&text).expect("fixture is JSON");
    let err = wire_message(&value).expect_err("malformed wire MUST fail");
    match err {
        AgentError::Usage(message) => {
            assert!(message.contains("content"), "{message}");
            assert!(message.contains("missing string"), "{message}");
        }
        other => panic!("expected Usage, got {other:?}"),
    }
}

struct GateHost {
    events: Vec<crate::types::Event>,
    cancelled: bool,
    /// INTENT-W44: the loop tests are about the loop, so this host names a
    /// current deployment and the seam's authority gate admits it. The gate's own
    /// refusals are covered in `seam_tests.rs`.
    deployment: Option<(
        crate::host::CurrentDeployment,
        crate::host::DeploymentAuthority,
    )>,
}

impl Host for GateHost {
    fn approval_mode(&self) -> crate::types::ApprovalMode {
        crate::types::ApprovalMode::Sovereign
    }
    fn current_deployment(&self) -> Option<crate::host::CurrentDeployment> {
        self.deployment.as_ref().map(|(d, _)| d.clone())
    }
    fn deployment_authority(&self) -> Option<&crate::host::DeploymentAuthority> {
        self.deployment.as_ref().map(|(_, a)| a)
    }
    fn toolset(&self) -> crate::types::Toolset {
        crate::types::Toolset::Coding
    }
    fn tool_specs(&self) -> &[crate::types::ToolSpec] {
        &[]
    }
    fn cancelled(&self) -> bool {
        self.cancelled
    }
    fn append(&mut self, kind: EventKind) -> Result<crate::types::Event, AgentError> {
        let seq = self.events.len() as u64;
        let ev = crate::types::Event::new(seq, kind);
        self.events.push(ev.clone());
        Ok(ev)
    }
    fn execute(&mut self, call: &ToolCall) -> crate::types::ToolResult {
        crate::types::ToolResult {
            call_id: call.call_id.clone(),
            ok: true,
            output: String::new(),
            error: None,
        }
    }
    fn events(&self) -> &[crate::types::Event] {
        &self.events
    }
}

struct CountingProvider {
    calls: usize,
}

impl ChatProvider for CountingProvider {
    fn stream_turn(
        &mut self,
        _req: &TurnRequest,
    ) -> Result<TurnResponse, crate::providers::retry::ProviderError> {
        self.calls += 1;
        Ok(TurnResponse {
            content: "ok".into(),
            finish: "stop".into(),
            ..Default::default()
        })
    }
}

#[test]
fn expired_deadline_appends_censored_with_no_further_provider_call() {
    let mut host = GateHost {
        events: Vec::new(),
        cancelled: false,
        deployment: Some(crate::host::stub_deployment(7, "model-loop-fixture")),
    };
    let mut provider = CountingProvider { calls: 0 };
    let limits = LoopLimits {
        max_model_calls: 10,
        max_retries: 0,
        wall_clock_deadline: Some(
            std::time::Instant::now()
                .checked_sub(std::time::Duration::from_millis(50))
                .expect("valid instant"),
        ),
    };
    let res = run_session(
        &mut host,
        &mut provider,
        TurnInput::User { text: "hi".into() },
        &RunConfig::default(),
        &limits,
    )
    .expect("run_session succeeds");

    assert_eq!(res.outcome, SessionOutcome::Cancelled);
    assert_eq!(provider.calls, 0, "no provider call after expired deadline");

    let censor = host
        .events
        .iter()
        .find_map(|e| match &e.kind {
            EventKind::Censored(c) => Some(c),
            _ => None,
        })
        .expect("must append Censored event");
    assert_eq!(censor.turn, 0);
    assert_eq!(censor.reason, CensorReason::WallClockDeadline);
}

#[test]
fn manual_cancel_appends_censored_manual_cancel() {
    let mut host = GateHost {
        events: Vec::new(),
        cancelled: true,
        deployment: Some(crate::host::stub_deployment(7, "model-loop-fixture")),
    };
    let mut provider = CountingProvider { calls: 0 };
    let limits = LoopLimits::default();
    let res = run_session(
        &mut host,
        &mut provider,
        TurnInput::User { text: "hi".into() },
        &RunConfig::default(),
        &limits,
    )
    .expect("run_session succeeds");

    assert_eq!(res.outcome, SessionOutcome::Cancelled);
    assert_eq!(provider.calls, 0, "no provider call when cancelled");

    let censor = host
        .events
        .iter()
        .find_map(|e| match &e.kind {
            EventKind::Censored(c) => Some(c),
            _ => None,
        })
        .expect("must append Censored event");
    assert_eq!(censor.turn, 0);
    assert_eq!(censor.reason, CensorReason::ManualCancel);
}

#[test]
fn model_call_cap_appends_censored_model_call_ceiling() {
    let mut host = GateHost {
        events: Vec::new(),
        cancelled: false,
        deployment: Some(crate::host::stub_deployment(7, "model-loop-fixture")),
    };
    let mut provider = CountingProvider { calls: 0 };
    let limits = LoopLimits {
        max_model_calls: 0,
        ..Default::default()
    };
    let res = run_session(
        &mut host,
        &mut provider,
        TurnInput::User { text: "hi".into() },
        &RunConfig::default(),
        &limits,
    )
    .expect("run_session succeeds");

    assert_eq!(res.outcome, SessionOutcome::Error);
    assert_eq!(provider.calls, 0, "no provider call when cap is zero");

    let censor = host
        .events
        .iter()
        .find_map(|e| match &e.kind {
            EventKind::Censored(c) => Some(c),
            _ => None,
        })
        .expect("must append Censored event");
    assert_eq!(censor.turn, 0);
    assert_eq!(censor.reason, CensorReason::ModelCallCeiling);
}

// --------------------------------------------------------------- continuation
//
// The multi-slice fixture. Grade `tested` (`intent/AGENTS.md` §5): it drives the
// production loop (`run_session`, `run_slice`) over a real `SessionHost` record
// and reads the record back through `eventlog::resume`, which requires a verified
// digest chain, so the continuation seed is the production projection and not a
// reconstruction of it.

/// The fact slice 1 discovers with `read` and the continuation needs. A lane that
/// loses it cannot finish, which is what makes the control non-vacuous.
const FACT: &str = "OK-4471";
const LANE_READ: &str = "call_lane_read";
const LANE_WRITE: &str = "call_lane_write";

/// Filler slices between the discovery and the censor. The bounded prior-turn
/// window keeps [`PRIOR_TURN_MESSAGE_CAP`] messages, the discovery slice
/// contributes four and each filler two, so the discovery falls out of the window
/// at ten fillers: `4 + 2 * FILLER_SLICES + 3 >= PRIOR_TURN_MESSAGE_CAP + 3`.
const FILLER_SLICES: usize = 10;

static WORKDIRS: AtomicU64 = AtomicU64::new(0);

struct Dir(PathBuf);

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn workdir(label: &str) -> Dir {
    let n = WORKDIRS.fetch_add(1, Ordering::Relaxed);
    let path = std::env::temp_dir().join(format!(
        "intent-longtask-{label}-{}-{n}",
        std::process::id()
    ));
    std::fs::create_dir_all(&path).expect("create the work dir");
    Dir(path)
}

fn log_path(dir: &Path) -> PathBuf {
    dir.join("events.jsonl")
}

fn config() -> RunConfig {
    RunConfig {
        model: ModelRef::parse("mock/recorded").expect("the model label parses"),
        system_prompt: Some("SYSTEM-PREFIX".into()),
    }
}

fn open_host(dir: &Path, session: &str, mode: crate::types::ApprovalMode) -> SessionHost {
    let mut host = SessionHost::open(
        &log_path(dir),
        dir,
        "mock/recorded",
        crate::approvals::NamedMode::new(Some(mode)),
        crate::types::Toolset::Coding,
        session,
        None,
    )
    .expect("open a fresh record");
    // INTENT-W44: these suites are about the loop and the continuation, so the
    // host names a current deployment. A fixture that must observe the authority
    // gate refusing builds one without this line.
    let (deployment, authority) = crate::host::stub_deployment(7, "model-loop-fixture");
    host.set_deployment(deployment, authority);
    host
}

fn reopen_host(dir: &Path, mode: crate::types::ApprovalMode) -> SessionHost {
    let mut host = SessionHost::reopen(
        &log_path(dir),
        dir,
        crate::approvals::NamedMode::new(Some(mode)),
        crate::types::Toolset::Coding,
        Box::new(telos_core::clock::OsClock::new()),
    )
    .expect("reopen the record for append");
    // INTENT-W44: a continuation requires fresh authority too — it is installed
    // here per invocation, never carried over the record.
    let (deployment, authority) = crate::host::stub_deployment(7, "model-loop-fixture");
    host.set_deployment(deployment, authority);
    host
}

/// The verified record, read back the way the append seam reads it: replay,
/// require a verified digest chain, take the events.
fn verified_events(dir: &Path) -> Vec<Event> {
    let resumed = eventlog::resume(&log_path(dir)).expect("replay the record");
    assert!(
        resumed.chain.is_verified(),
        "the record's digest chain must verify before it is projected"
    );
    resumed.events
}

fn text(content: &str) -> TurnResponse {
    TurnResponse {
        content: content.into(),
        finish: "stop".into(),
        ..TurnResponse::default()
    }
}

fn calling(content: &str, calls: Vec<ToolCall>) -> TurnResponse {
    TurnResponse {
        content: content.into(),
        tool_calls: calls,
        finish: "tool_calls".into(),
        ..TurnResponse::default()
    }
}

fn read_call(call_id: &str, path: &str) -> ToolCall {
    ToolCall {
        call_id: call_id.into(),
        name: "read".into(),
        args: serde_json::json!({ "paths": [path] }),
    }
}

fn write_call(call_id: &str, path: &str, content: &str) -> ToolCall {
    ToolCall {
        call_id: call_id.into(),
        name: "write".into(),
        args: serde_json::json!({ "path": path, "content": content }),
    }
}

/// A provider scripted by request ordinal that keeps every request, so a case
/// asserts on the payload the loop actually built. `gate` makes the model's FIRST
/// move a function of that payload: a request whose text carries `gate.0` is
/// answered with `gate.1`, one that does not with `gate.2`. The continuation
/// cases use it so the outcome follows the continuation state rather than the
/// test's expectations. Later requests fall through to `script`, so a slice that
/// had to redo work still finishes instead of looping.
struct Scripted {
    requests: Vec<TurnRequest>,
    script: Vec<TurnResponse>,
    gate: Option<(String, TurnResponse, TurnResponse)>,
}

impl Scripted {
    fn new(script: Vec<TurnResponse>) -> Self {
        Self {
            requests: Vec::new(),
            script,
            gate: None,
        }
    }

    fn gated(fact: &str, carries: TurnResponse, missing: TurnResponse) -> Self {
        Self {
            requests: Vec::new(),
            script: Vec::new(),
            gate: Some((fact.into(), carries, missing)),
        }
    }

    fn request(&self, index: usize) -> &TurnRequest {
        self.requests
            .get(index)
            .unwrap_or_else(|| panic!("the loop issued fewer than {} requests", index + 1))
    }
}

impl ChatProvider for Scripted {
    fn stream_turn(&mut self, request: &TurnRequest) -> Result<TurnResponse, ProviderError> {
        self.requests.push(request.clone());
        let index = self.requests.len() - 1;
        if index == 0 {
            if let Some((fact, carries, missing)) = &self.gate {
                return Ok(if wire_text(request).contains(fact.as_str()) {
                    carries.clone()
                } else {
                    missing.clone()
                });
            }
        }
        Ok(self
            .script
            .get(index)
            .cloned()
            .unwrap_or_else(|| text("SCRIPT-EXHAUSTED")))
    }
}

/// The text a payload carries: every message body joined, which is what the model
/// would read.
fn wire_text(request: &TurnRequest) -> String {
    texts(&request.messages)
}

fn texts(messages: &[WireMessage]) -> String {
    messages
        .iter()
        .map(|m| m.content.as_str())
        .collect::<Vec<_>>()
        .join("\n")
}

/// Every `tool` message names a call some assistant message in the same array
/// requested, and every call got its result. The wire rejects an orphan, so this
/// is the property the continuation's cut must not break.
fn assert_no_orphaned_tool_results(messages: &[WireMessage], context: &str) {
    let mut pending: Vec<&str> = Vec::new();
    for message in messages {
        match message.role.as_str() {
            "assistant" if !message.tool_calls.is_empty() => {
                assert!(
                    pending.is_empty(),
                    "{context}: a new batch opened before the previous one closed"
                );
                for call in &message.tool_calls {
                    assert!(
                        !pending.contains(&call.call_id.as_str()),
                        "{context}: duplicate call id {}",
                        call.call_id
                    );
                    pending.push(&call.call_id);
                }
            }
            "tool" => {
                let id = message
                    .tool_call_id
                    .as_deref()
                    .unwrap_or_else(|| panic!("{context}: a tool message with no tool_call_id"));
                let position = pending
                    .iter()
                    .position(|open| *open == id)
                    .unwrap_or_else(|| {
                        panic!("{context}: tool result {id:?} has no assistant tool_call")
                    });
                pending.remove(position);
            }
            _ => {}
        }
    }
    assert!(
        pending.is_empty(),
        "{context}: {} tool calls never got a result",
        pending.len()
    );
}

/// The number of `ToolCallRequested` rows for `name` naming `path`, whether the
/// tool takes it as `path` (`write`, `edit`) or in `paths` (`read`).
fn calls_to(events: &[Event], name: &str, path: &str) -> usize {
    events
        .iter()
        .filter(|event| match &event.kind {
            EventKind::ToolCallRequested(call) => {
                call.name == name
                    && (call.args.get("path").and_then(|v| v.as_str()) == Some(path)
                        || call
                            .args
                            .get("paths")
                            .and_then(|v| v.as_array())
                            .is_some_and(|list| list.iter().any(|p| p.as_str() == Some(path))))
            }
            _ => false,
        })
        .count()
}

fn count_kind(events: &[Event], kind: fn(&EventKind) -> bool) -> usize {
    events.iter().filter(|e| kind(&e.kind)).count()
}

fn turn_started(kind: &EventKind) -> bool {
    matches!(kind, EventKind::TurnStarted(_))
}

fn turn_finished(kind: &EventKind) -> bool {
    matches!(kind, EventKind::TurnFinished(_))
}

fn ceiling_censors(events: &[Event]) -> usize {
    events
        .iter()
        .filter(|e| {
            matches!(
                &e.kind,
                EventKind::Censored(c) if c.reason == CensorReason::ModelCallCeiling
            )
        })
        .count()
}

/// A lane of slices over one record: slice 1 discovers [`FACT`] from a file read,
/// [`FILLER_SLICES`] cheap slices push that discovery out of the bounded prior-turn
/// window, and the LAST slice is censored at its model-call ceiling with its task
/// unfinished. Returns the verified record and the censored slice's outcome.
fn censored_lane(dir: &Path) -> (Vec<Event>, SessionOutcome) {
    std::fs::write(dir.join("probe.txt"), format!("{FACT}\n")).expect("write the probe file");
    let mut host = open_host(dir, "ses_lane", crate::types::ApprovalMode::Sovereign);

    // Slice 1: `read` returns the fact and the reply names it. Four wire messages,
    // and the slice finishes, so nothing is lost yet.
    let mut provider = Scripted::new(vec![
        calling("READING", vec![read_call(LANE_READ, "probe.txt")]),
        text(&format!("PROBE-SAYS {FACT}")),
    ]);
    let discovered = run_session(
        &mut host,
        &mut provider,
        TurnInput::User {
            text: "READ-THE-PROBE".into(),
        },
        &config(),
        &LoopLimits::default(),
    )
    .expect("the discovery slice runs");
    assert_eq!(discovered.outcome, SessionOutcome::Complete);

    // Filler slices: one model call each, text only, so each contributes exactly
    // `user` + `assistant` and the bounded window has to discard to stay bounded.
    for index in 0..FILLER_SLICES {
        let mut provider = Scripted::new(vec![text(&format!("FILLER-{index}"))]);
        let filler = run_session(
            &mut host,
            &mut provider,
            TurnInput::User {
                text: format!("FILLER-PROMPT-{index}"),
            },
            &config(),
            &LoopLimits {
                max_model_calls: 1,
                ..LoopLimits::default()
            },
        )
        .expect("a filler slice runs");
        assert_eq!(filler.outcome, SessionOutcome::Complete);
    }

    // The censored slice: its one allowed model call settles one effect, and the
    // ceiling refuses the next request with the task unfinished.
    let mut provider = Scripted::new(vec![calling(
        "WRITING",
        vec![write_call(LANE_WRITE, "answer.txt", FACT)],
    )]);
    let censored = run_session(
        &mut host,
        &mut provider,
        TurnInput::User {
            text: "WRITE-THE-ANSWER".into(),
        },
        &config(),
        &LoopLimits {
            max_model_calls: 1,
            ..LoopLimits::default()
        },
    )
    .expect("the censored slice runs");
    assert_eq!(
        provider.requests.len(),
        1,
        "the ceiling refuses the second request; the loop does not retry it"
    );
    assert_eq!(censored.outcome, SessionOutcome::Error);
    drop(host);
    (verified_events(dir), censored.outcome)
}

/// The named case. A slice censored at the model-call ceiling leaves a record
/// whose bounded prior-turn window has already discarded the discovery. The
/// continuation carries it instead: the next request names the standing task, the
/// settled effects and the position the slice stopped at, so the task completes
/// on the first call and no completed effect is done twice.
#[test]
fn a_censored_slice_continues_with_its_task_state_and_repeats_nothing() {
    let dir = workdir("cont");
    let (record, outcome) = censored_lane(&dir.0);
    assert_eq!(outcome, SessionOutcome::Error);

    // Precondition, measured on the record: the plain prior-turn seed — what the
    // append seam takes today — has discarded the discovery and says only how many
    // messages went.
    let plain = project_prior_turns(&record).expect("project the censored record");
    assert!(
        plain[0].content.starts_with("[compacted: "),
        "the fixture must over-run the bounded window, else nothing was discarded: {:?}",
        plain[0].content
    );
    assert!(
        !texts(&plain).contains(FACT),
        "the bounded window dropped the discovered fact, which is the failure the \
         continuation repairs: {}",
        texts(&plain)
    );

    let grant = SliceGrant::issue(
        &record,
        LoopLimits {
            max_model_calls: 4,
            ..LoopLimits::default()
        },
    )
    .expect("authorise the continuation");
    assert_eq!(grant.granted_at(), record.len());
    assert_eq!(grant.allowance().max_model_calls, 4);

    // The continuation is authorised for itself: `Sovereign` for THIS slice.
    let mut host = reopen_host(&dir.0, crate::types::ApprovalMode::Sovereign);
    let mut provider = Scripted::gated(
        FACT,
        text(&format!("ANSWER {FACT}")),
        // Without the carried state the model has not seen the fact, so it settles
        // the completed effect again, under the completed call's own id.
        calling("REDOING", vec![write_call(LANE_WRITE, "answer.txt", FACT)]),
    );
    let result = run_slice(
        &mut host,
        &mut provider,
        TurnInput::User {
            text: "CONTINUE-THE-LANE".into(),
        },
        &config(),
        &grant,
        &EmissionConfig::default(),
    )
    .expect("the continuation slice runs");

    assert_eq!(
        result.outcome,
        SessionOutcome::Complete,
        "the task completes on the first continuation call"
    );
    assert_eq!(provider.requests.len(), 1, "no re-derivation is needed");

    let request = provider.request(0);
    // The seed the request carries IS the production projection of the record, and
    // it is message-bounded.
    let seed = project_continuation(&record).expect("project the continuation seed");
    assert!(
        seed.len() <= CONTINUATION_MESSAGE_CAP,
        "the continuation seed is message-bounded: {} > {CONTINUATION_MESSAGE_CAP}",
        seed.len()
    );
    assert_eq!(
        &request.messages[1..1 + seed.len()],
        &seed[..],
        "the request carries the seed verbatim, ahead of this slice's input"
    );
    let block = seed
        .first()
        .expect("the seed is never empty for a censored slice")
        .content
        .clone();
    assert!(
        block.starts_with("[continuation: "),
        "the seed opens with the task-state block: {block}"
    );
    assert!(block.contains(FACT), "the fact is carried: {block}");
    assert!(
        block.contains("WRITE-THE-ANSWER"),
        "the standing task is carried: {block}"
    );
    assert!(
        block.contains(&format!("write#{LANE_WRITE} ok")),
        "the completed effect is named, so it is not done twice: {block}"
    );
    assert!(
        block.contains(&format!("read#{LANE_READ} ok")),
        "the discovery effect is named with its result: {block}"
    );
    assert!(
        block.contains("at the model-call ceiling"),
        "the block names the censor that ended the slice: {block}"
    );
    assert!(
        block.len() <= CONTINUATION_STATE_BYTES,
        "the state block is byte-bounded: {} > {CONTINUATION_STATE_BYTES}",
        block.len()
    );
    assert_no_orphaned_tool_results(&request.messages, "the continuation request");

    // The record after the continuation: one settled write to `answer.txt`, so no
    // completed effect crossed the slice boundary twice, and the lane's events
    // are still there ahead of the new ones.
    let after = verified_events(&dir.0);
    assert_eq!(
        calls_to(&after, "write", "answer.txt"),
        1,
        "the completed write is settled exactly once across the slice boundary"
    );
    assert_eq!(
        calls_to(&after, "read", "probe.txt"),
        1,
        "the discovery read is settled exactly once"
    );
    assert!(
        after.len() > record.len(),
        "the record grew by append: {} then {}",
        record.len(),
        after.len()
    );
    assert_eq!(
        after[record.len()].seq,
        record.len() as u64,
        "the continuation's events follow the lane's, contiguously"
    );
}

/// The negative control, kept as a permanent case: remove the continuation state
/// from the next request — the seed the append seam takes today — and the task
/// that needs the discovered fact settles a completed effect again instead of
/// finishing. Same loop, same record, same provider, only the seed differs.
#[test]
fn without_the_continuation_state_the_next_slice_repeats_a_completed_effect() {
    let dir = workdir("control");
    let (record, _) = censored_lane(&dir.0);

    // The control seed: no task-state block, so nothing but a count.
    let plain = project_prior_turns(&record).expect("project the censored record");
    assert!(
        !plain
            .iter()
            .any(|m| m.content.starts_with("[continuation: ")),
        "the control carries no continuation state by construction"
    );
    let mut host = reopen_host(&dir.0, crate::types::ApprovalMode::Sovereign);
    let mut provider = Scripted::gated(
        FACT,
        text(&format!("ANSWER {FACT}")),
        calling("REDOING", vec![write_call(LANE_WRITE, "answer.txt", FACT)]),
    );
    let result = run_session_with_prior_turns(
        &mut host,
        &mut provider,
        TurnInput::User {
            text: "CONTINUE-THE-LANE".into(),
        },
        &config(),
        &LoopLimits {
            max_model_calls: 4,
            ..LoopLimits::default()
        },
        &EmissionConfig::default(),
        &plain,
    )
    .expect("the unseeded continuation runs");

    assert!(
        !wire_text(provider.request(0)).contains(FACT),
        "the control request cannot carry the fact"
    );
    assert_eq!(
        result.outcome,
        SessionOutcome::Complete,
        "the model still answers — it just answers by redoing the work"
    );
    assert_eq!(
        provider.requests.len(),
        2,
        "CONTROL: the unseeded slice needs a second call to redo the settled effect"
    );
    assert_eq!(
        calls_to(&verified_events(&dir.0), "write", "answer.txt"),
        2,
        "CONTROL: the completed effect is repeated, which is exactly the repetition \
         the continuation state prevents"
    );
}

/// The continuation spends the GRANT's allowance, not the censored slice's, and
/// censors at its own ceiling rather than continuing: exactly `max_model_calls`
/// requests, one censor row, one finished turn, no second slice opened.
#[test]
fn a_continuation_spends_its_own_allowance_and_censors_at_its_own_ceiling() {
    let dir = workdir("allowance");
    let (record, _) = censored_lane(&dir.0);
    let grant = SliceGrant::issue(
        &record,
        LoopLimits {
            max_model_calls: 3,
            ..LoopLimits::default()
        },
    )
    .expect("authorise the continuation");

    // A provider that always asks for a tool, so the slice runs to its ceiling
    // instead of finishing.
    let script = (0..4)
        .map(|n| {
            calling(
                "AGAIN",
                vec![write_call(
                    &format!("call_s2_{n}"),
                    &format!("scratch-{n}.txt"),
                    "x",
                )],
            )
        })
        .collect();
    let mut host = reopen_host(&dir.0, crate::types::ApprovalMode::Sovereign);
    let mut provider = Scripted::new(script);
    let result = run_slice(
        &mut host,
        &mut provider,
        TurnInput::User {
            text: "CONTINUE-THE-LANE".into(),
        },
        &config(),
        &grant,
        &EmissionConfig::default(),
    )
    .expect("the continuation slice runs");

    assert_eq!(
        provider.requests.len(),
        3,
        "the grant's allowance is spent, not the censored slice's single call"
    );
    assert_eq!(
        result.outcome,
        SessionOutcome::Error,
        "a ceiling is an error outcome, as the first slice's was"
    );
    let after = verified_events(&dir.0);
    assert_eq!(
        ceiling_censors(&after) - ceiling_censors(&record),
        1,
        "one censor row per censored slice, and no automatic retry"
    );
    assert_eq!(
        count_kind(&after, turn_finished) - count_kind(&record, turn_finished),
        1,
        "the continuation settles exactly one turn"
    );
    assert_eq!(
        count_kind(&after, turn_started) - count_kind(&record, turn_started),
        1,
        "the loop opened no second slice by itself"
    );
}

/// A continuation needs fresh authorisation: a grant is refused for a record with
/// no finished slice, for a completed newest slice, for a zero allowance, and at
/// spend time for a record that has moved since the grant was issued.
#[test]
fn a_continuation_needs_a_fresh_grant_against_an_unchanged_record() {
    let dir = workdir("grant");
    let (record, _) = censored_lane(&dir.0);

    let unfinished = record
        .iter()
        .take_while(|e| !matches!(&e.kind, EventKind::TurnFinished(_)))
        .cloned()
        .collect::<Vec<_>>();
    let refusal = SliceGrant::issue(&unfinished, LoopLimits::default())
        .expect_err("a record with no finished slice is not a continuation");
    assert!(
        refusal.to_string().contains("no finished slice"),
        "{refusal}"
    );

    let zero = SliceGrant::issue(
        &record,
        LoopLimits {
            max_model_calls: 0,
            ..LoopLimits::default()
        },
    )
    .expect_err("a zero allowance would censor before the first request");
    assert!(zero.to_string().contains("zero model calls"), "{zero}");

    // A newest slice that completed is a resume, not a continuation.
    let mut complete = record.clone();
    let last = complete
        .iter()
        .rposition(|e| matches!(&e.kind, EventKind::TurnFinished(_)))
        .expect("the censored slice finished");
    complete[last] = Event::new(
        last as u64,
        EventKind::TurnFinished(TurnFinished {
            turn: 0,
            reason: TurnFinish::Complete,
        }),
    );
    let refusal = SliceGrant::issue(&complete, LoopLimits::default())
        .expect_err("a completed slice is a resume");
    assert!(refusal.to_string().contains("Complete"), "{refusal}");

    // A grant whose record moved on is refused at spend time, before any request.
    let grant = SliceGrant::issue(&record, LoopLimits::default()).expect("authorise");
    let mut host = reopen_host(&dir.0, crate::types::ApprovalMode::Sovereign);
    let mut landed = Scripted::new(vec![text("ONE")]);
    run_session(
        &mut host,
        &mut landed,
        TurnInput::User {
            text: "WORK-LANDED-AFTER-THE-GRANT".into(),
        },
        &config(),
        &LoopLimits::default(),
    )
    .expect("a slice after the grant");
    let mut provider = Scripted::new(vec![text("UNREACHABLE")]);
    let refusal = run_slice(
        &mut host,
        &mut provider,
        TurnInput::User {
            text: "CONTINUE-THE-LANE".into(),
        },
        &config(),
        &grant,
        &EmissionConfig::default(),
    )
    .expect_err("a stale grant must not spend");
    assert!(
        refusal
            .to_string()
            .contains("re-read the record and re-authorise"),
        "{refusal}"
    );
    assert!(
        provider.requests.is_empty(),
        "the refused slice issued no model request"
    );
}

/// The continuation inherits no tool authorisation: the mutating calls the prior
/// slice ran under `Sovereign` are ASKED again on the continuation slice, and each
/// is denied while this slice's operator has queued no verdict for its cut-in.
/// A refusal is the tool's answer, not the turn's — the loop continues.
#[test]
fn a_continuation_does_not_inherit_the_prior_slices_tool_authorisation() {
    let dir = workdir("authorisation");
    let (record, _) = censored_lane(&dir.0);
    let grant = SliceGrant::issue(&record, LoopLimits::default()).expect("authorise");

    // `Guarded`: read-only calls are allowed, mutating ones are asked.
    let mut host = reopen_host(&dir.0, crate::types::ApprovalMode::Guarded);
    let asked = [
        write_call("call_s2_a", "guarded-a.txt", "a"),
        write_call("call_s2_b", "guarded-b.txt", "b"),
    ];
    let mut provider = Scripted::new(vec![
        calling("TRYING", vec![asked[0].clone()]),
        calling("TRYING-AGAIN", vec![asked[1].clone()]),
        text("STOPPED"),
    ]);
    let result = run_slice(
        &mut host,
        &mut provider,
        TurnInput::User {
            text: "CONTINUE-THE-LANE".into(),
        },
        &config(),
        &grant,
        &EmissionConfig::default(),
    )
    .expect("the continuation slice runs");

    assert_eq!(result.outcome, SessionOutcome::Complete);
    assert_eq!(
        provider.requests.len(),
        3,
        "a refused call is the tool's answer, not the turn's: the loop keeps going"
    );
    for call in &asked {
        let settled = host
            .events()
            .iter()
            .filter_map(|e| match &e.kind {
                EventKind::ToolResultAppended(r) if r.call_id == call.call_id => Some(r),
                _ => None,
            })
            .collect::<Vec<_>>();
        assert_eq!(settled.len(), 1, "{} settled once", call.call_id);
        assert!(
            !settled[0].ok,
            "the prior slice's Sovereign mode authorises nothing here: {}",
            call.call_id
        );
        let reason = settled[0].error.clone().unwrap_or_default();
        assert!(
            reason.contains("no operator verdict is queued"),
            "{call_id}: {reason}",
            call_id = call.call_id
        );
        let path = call.args.get("path").and_then(|v| v.as_str()).unwrap_or("");
        assert!(
            !dir.0.join(path).exists(),
            "{path}: the refused call wrote nothing"
        );
    }
}

/// The continuation's authorisation is a live, slice-local decision: the operator
/// channel answers one ask per dispatch, a verdict admits only the cut-in it names,
/// and a fresh grant per slice is what lets a later slice be answered at all.
#[test]
fn a_continuation_answers_this_slice_s_cut_in_and_no_other() {
    let dir = workdir("cutin");
    let (record, _) = censored_lane(&dir.0);
    let asked = write_call("call_s2_a", "guarded-a.txt", "a");
    let other = write_call("call_s2_b", "guarded-b.txt", "b");

    // One verdict, naming the SECOND call. The first ask consumes it and refuses on
    // the mismatch; the second ask finds an empty queue and refuses. So a verdict
    // admits its own cut-in and nothing else.
    // Two calls then the ceiling, so this slice ends censored and a second
    // continuation is authorised against it.
    let grant = SliceGrant::issue(
        &record,
        LoopLimits {
            max_model_calls: 2,
            ..LoopLimits::default()
        },
    )
    .expect("authorise");
    let mut host = reopen_host(&dir.0, crate::types::ApprovalMode::Guarded);
    host.submit_verdict(crate::host::OperatorVerdict::Allow {
        target: crate::seam::target_of(&other.name, &other.args),
    });
    let mut provider = Scripted::new(vec![
        calling("TRYING", vec![asked.clone()]),
        calling("TRYING-AGAIN", vec![other.clone()]),
        text("UNREACHABLE"),
    ]);
    let censored = run_slice(
        &mut host,
        &mut provider,
        TurnInput::User {
            text: "CONTINUE-THE-LANE".into(),
        },
        &config(),
        &grant,
        &EmissionConfig::default(),
    )
    .expect("the continuation slice runs");
    assert_eq!(
        provider.requests.len(),
        2,
        "both asks were answered and the ceiling took the third request"
    );
    assert_eq!(censored.outcome, SessionOutcome::Error);
    let refusal = host
        .events()
        .iter()
        .filter_map(|e| match &e.kind {
            EventKind::ToolResultAppended(r) if r.call_id == asked.call_id => Some(r),
            _ => None,
        })
        .next()
        .expect("the first call settled");
    assert!(!refusal.ok);
    assert!(
        refusal
            .error
            .clone()
            .unwrap_or_default()
            .contains("not the blocked"),
        "the mismatched verdict is refused by name: {:?}",
        refusal.error
    );
    for path in ["guarded-a.txt", "guarded-b.txt"] {
        assert!(
            !dir.0.join(path).exists(),
            "{path}: one verdict for one call wrote nothing"
        );
    }

    // A second slice, authorised afresh against the record the first one left, with
    // the verdict queued for its own cut-in: the ask is answerable.
    drop(host);
    let refreshed = verified_events(&dir.0);
    let grant = SliceGrant::issue(
        &refreshed,
        LoopLimits {
            max_model_calls: 2,
            ..LoopLimits::default()
        },
    )
    .expect("re-authorise");
    assert_ne!(
        grant.granted_at(),
        record.len(),
        "the second authorisation is a new one, against the record the first slice left"
    );
    let mut host = reopen_host(&dir.0, crate::types::ApprovalMode::Guarded);
    host.submit_verdict(crate::host::OperatorVerdict::Allow {
        target: crate::seam::target_of(&asked.name, &asked.args),
    });
    let mut provider = Scripted::new(vec![
        calling("TRYING", vec![asked.clone()]),
        text("STOPPED"),
    ]);
    run_slice(
        &mut host,
        &mut provider,
        TurnInput::User {
            text: "CONTINUE-THE-LANE".into(),
        },
        &config(),
        &grant,
        &EmissionConfig::default(),
    )
    .expect("the second continuation slice runs");
    assert_eq!(provider.requests.len(), 2);
    assert!(
        dir.0.join("guarded-a.txt").exists(),
        "the verdict queued for this slice's cut-in admitted the call"
    );
}

#[path = "model_loop/completion_tests.rs"]
mod completion_tests;
