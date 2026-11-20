//! INTENT-P1-T3b — a continued turn's request carries the record's prior turns.
//!
//! The record was already multi-turn, fold-checkpointed and digest-chained
//! (`INTENT-P1-T3`); the model's wire context was not. These cases drive the
//! real seam — [`SessionHost::open`] → `run_session`, then [`SessionHost::reopen`]
//! → [`project_prior_turns`] → [`run_session_with_prior_turns`] — with a
//! provider that captures every [`TurnRequest`], so the assertion is on the
//! payload that would be sent, not on a reconstruction of it.
//!
//! Grade: `tested` (`intent/AGENTS.md` §5). Nothing here is `proved`; no
//! `#[pure_core]` function was added and no `docs/PROOF.md` row changes. The cut
//! choice inside [`project_prior_turns`] is the existing
//! `conversation::choose_suffix_cut` core; the role scan that feeds it is the
//! named trust boundary the source comment states.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use telos_agent::emission::EmissionConfig;
use telos_agent::model_loop::{
    project_prior_turns, run_session, run_session_with_prior_turns, LoopLimits, RunConfig,
    PRIOR_TURN_MESSAGE_CAP,
};
use telos_agent::providers::retry::ProviderError;
use telos_agent::providers::{ChatProvider, ModelRef, TurnRequest, TurnResponse, WireMessage};
use telos_agent::types::{ApprovalMode, Event, EventKind, ToolCall, Toolset, TurnInput};
use telos_agent::SessionHost;

static N: AtomicU64 = AtomicU64::new(0);

struct Dir(PathBuf);
impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn workdir(label: &str) -> Dir {
    let n = N.fetch_add(1, Ordering::Relaxed);
    let p = std::env::temp_dir().join(format!("intent-ctxseed-{label}-{}-{n}", std::process::id()));
    std::fs::create_dir_all(&p).expect("create work dir");
    Dir(p)
}

fn model() -> ModelRef {
    ModelRef::parse("mock/recorded").expect("model label parses")
}

fn config() -> RunConfig {
    RunConfig {
        model: model(),
        system_prompt: Some("SYSTEM-PREFIX".into()),
    }
}

/// A provider that keeps every request it was handed, so a test can assert on
/// the exact `messages` array the loop built. Scripted by request index: 0 is a
/// text-only answer, 1 issues one `write`, anything later finishes the turn.
#[derive(Clone)]
struct CapturingProvider {
    requests: Arc<Mutex<Vec<TurnRequest>>>,
    next: usize,
}

impl CapturingProvider {
    /// A provider whose script starts at `next`, so a case can ask for the
    /// text-only reply (0) or the tool-calling one (1).
    fn starting_at(requests: &Arc<Mutex<Vec<TurnRequest>>>, next: usize) -> Self {
        Self {
            requests: Arc::clone(requests),
            next,
        }
    }

    fn first_request(&self) -> TurnRequest {
        self.requests
            .lock()
            .expect("requests lock")
            .first()
            .cloned()
            .expect("the loop issued at least one model request")
    }
}

impl ChatProvider for CapturingProvider {
    fn stream_turn(&mut self, request: &TurnRequest) -> Result<TurnResponse, ProviderError> {
        self.requests
            .lock()
            .expect("requests lock")
            .push(request.clone());
        let index = self.next;
        self.next += 1;
        Ok(match index {
            1 => TurnResponse {
                content: "CALLING".into(),
                tool_calls: vec![ToolCall {
                    call_id: "call_prior_1".into(),
                    name: "write".into(),
                    args: serde_json::json!({"path": "greeting.txt", "content": "hello"}),
                }],
                finish: "tool_calls".into(),
                ..TurnResponse::default()
            },
            n if n > 1 => TurnResponse {
                content: "DONE".into(),
                finish: "stop".into(),
                ..TurnResponse::default()
            },
            _ => TurnResponse {
                content: "FIRST-ANSWER".into(),
                finish: "stop".into(),
                ..TurnResponse::default()
            },
        })
    }
}

fn open(path: &Path, dir: &Path, session: &str) -> SessionHost {
    SessionHost::open(
        &path.join("events.jsonl"),
        dir,
        "mock/recorded",
        telos_agent::approvals::NamedMode::new(Some(ApprovalMode::Sovereign)),
        Toolset::Coding,
        session,
        None,
    )
    .expect("open a fresh record")
}

fn reopen(path: &Path, dir: &Path) -> SessionHost {
    SessionHost::reopen(
        &path.join("events.jsonl"),
        dir,
        telos_agent::approvals::NamedMode::new(Some(ApprovalMode::Sovereign)),
        Toolset::Coding,
        Box::new(telos_core::clock::OsClock::new()),
    )
    .expect("reopen the record for append")
}

/// The verified record, read back the way the `-c` path reads it: replay, require
/// a verified chain, then take the events.
fn verified_events(dir: &Path) -> Vec<Event> {
    let resumed = telos_agent::eventlog::resume(&dir.join("events.jsonl")).expect("replay record");
    assert!(
        resumed.chain.is_verified(),
        "the record's digest chain must verify before it is projected"
    );
    resumed.events
}

fn roles(messages: &[WireMessage]) -> Vec<&str> {
    messages.iter().map(|m| m.role.as_str()).collect()
}

fn contents(messages: &[WireMessage]) -> Vec<&str> {
    messages.iter().map(|m| m.content.as_str()).collect()
}

/// Every `tool` message names a call that some assistant message in the same
/// array requested. The wire rejects an orphan, so this is the property the
/// compaction boundary must not break.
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
                let position = pending.iter().position(|p| *p == id);
                assert!(
                    position.is_some(),
                    "{context}: tool result {id:?} has no assistant tool_call in the payload"
                );
                pending.remove(position.expect("checked above"));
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

/// The projection with the cap removed: a test-side oracle for the boundary
/// case's "kept suffix" comparison. It mirrors `project_prior_turns` minus
/// `bound_prior_turns`; it is not a second production path.
fn unbounded_projection(events: &[Event]) -> Vec<WireMessage> {
    let mut messages: Vec<WireMessage> = Vec::new();
    let mut open: Option<usize> = None;
    for event in events {
        match &event.kind {
            EventKind::TurnStarted(started) => {
                if let TurnInput::User { text } = &started.input {
                    messages.push(WireMessage {
                        role: "user".into(),
                        content: text.clone(),
                        tool_calls: Vec::new(),
                        tool_call_id: None,
                    });
                    open = None;
                }
            }
            EventKind::AssistantMessage(assistant) => {
                messages.push(WireMessage {
                    role: "assistant".into(),
                    content: assistant.content.clone(),
                    tool_calls: Vec::new(),
                    tool_call_id: None,
                });
                open = Some(messages.len() - 1);
            }
            EventKind::ToolCallRequested(call) => {
                if let Some(index) = open {
                    messages[index]
                        .tool_calls
                        .push(telos_agent::providers::WireToolCall {
                            call_id: call.call_id.clone(),
                            name: call.name.clone(),
                            args: call.args.to_string(),
                            provider_extra: None,
                        });
                }
            }
            EventKind::ToolResultAppended(result) => {
                let known = messages
                    .iter()
                    .any(|m| m.tool_calls.iter().any(|c| c.call_id == result.call_id));
                if known {
                    let wire = telos_agent::types::ToolResult {
                        call_id: result.call_id.clone(),
                        ok: result.ok,
                        output: result.output.clone(),
                        error: result.error.clone(),
                    }
                    .wire();
                    messages.push(WireMessage {
                        role: wire["role"].as_str().unwrap_or("tool").to_string(),
                        content: wire["content"].as_str().unwrap_or_default().to_string(),
                        tool_calls: Vec::new(),
                        tool_call_id: wire["tool_call_id"].as_str().map(str::to_string),
                    });
                }
            }
            _ => {}
        }
    }
    messages
}

/// One tool-calling turn on a fresh record, and the events it left behind.
fn seed_one_exchange(dir: &Path, session: &str) -> Vec<Event> {
    let requests = Arc::new(Mutex::new(Vec::new()));
    let mut host = open(dir, dir, session);
    let mut provider = CapturingProvider::starting_at(&requests, 1);
    let _ = run_session(
        &mut host,
        &mut provider,
        TurnInput::User {
            text: "ONE-PROMPT".into(),
        },
        &config(),
        &LoopLimits::default(),
    )
    .expect("one turn");
    verified_events(dir)
}

// ---------------------------------------------------------------- the shape

/// The projection is a pure function of the record: the four conversation event
/// kinds, in log order, and nothing else.
#[test]
fn a_record_projects_to_its_turns_in_log_order() {
    let dir = workdir("shape");
    let events = seed_one_exchange(&dir.0, "ses_shape");
    let projected = project_prior_turns(&events).expect("project the record");

    assert_eq!(
        roles(&projected),
        vec!["user", "assistant", "tool", "assistant"],
        "one user input, the assistant batch, its tool result, and the reply"
    );
    assert_eq!(projected[0].content, "ONE-PROMPT");
    assert_eq!(projected[1].content, "CALLING");
    assert_eq!(
        projected[1].tool_calls.len(),
        1,
        "the recorded tool call attaches to the assistant message"
    );
    assert_eq!(projected[1].tool_calls[0].call_id, "call_prior_1");
    assert_eq!(projected[1].tool_calls[0].name, "write");
    assert!(
        projected[1].tool_calls[0].provider_extra.is_none(),
        "the record carries no provider opaque per-call field, so neither does \
         the projection — stated, not reconstructed"
    );
    // The tool result routes through the frozen append format, so it is
    // byte-identical to the message the recorded turn actually sent.
    assert_eq!(projected[2].role, "tool");
    assert_eq!(projected[2].tool_call_id.as_deref(), Some("call_prior_1"));
    assert!(
        !projected[2].content.is_empty(),
        "the tool result carries the tool's own bytes, not a placeholder"
    );
    assert_eq!(projected[3].content, "DONE");
    assert_no_orphaned_tool_results(&projected, "a whole record");

    // A record with no conversation projects to nothing: the fresh path.
    assert!(
        project_prior_turns(&[]).expect("empty record").is_empty(),
        "an empty record seeds nothing, so a fresh run's payload is unchanged"
    );
}

// ------------------------------------------------------------- the boundary

/// The cap bounds the seeded vector INCLUDING the marker; the cut lands on a
/// `user` index, the dropped span is replaced by ONE marker naming it, and no
/// tool result is orphaned by the cut.
#[test]
fn the_compaction_boundary_drops_whole_turns_and_says_so() {
    let dir = workdir("bound");
    let mut host = open(&dir.0, &dir.0, "ses_bound");
    // Each turn is `user`, `assistant`+1 call, `tool`, `assistant` = 4 messages,
    // so this many turns puts the history well over the cap.
    let turns = PRIOR_TURN_MESSAGE_CAP / 2 + 3;
    for index in 0..turns {
        // A fresh provider per turn, always starting at the tool-calling reply,
        // so every turn contributes the same four-message shape.
        let requests = Arc::new(Mutex::new(Vec::new()));
        let mut provider = CapturingProvider::starting_at(&requests, 1);
        let _ = run_session(
            &mut host,
            &mut provider,
            TurnInput::User {
                text: format!("PROMPT-{index}"),
            },
            &config(),
            &LoopLimits::default(),
        )
        .expect("a turn");
    }

    let events = verified_events(&dir.0);
    let unbounded = unbounded_projection(&events);
    assert!(
        unbounded.len() > PRIOR_TURN_MESSAGE_CAP,
        "the fixture must exceed the cap, otherwise nothing is dropped: {} <= {PRIOR_TURN_MESSAGE_CAP}",
        unbounded.len()
    );

    let projected = project_prior_turns(&events).expect("project the long record");
    assert_eq!(
        roles(&projected).first().copied(),
        Some("user"),
        "the dropped span is replaced by a marker at the head"
    );
    assert!(
        projected[0].content.starts_with("[compacted: "),
        "the marker names the count of dropped messages, so a truncated history \
         is never indistinguishable from a short one: {:?}",
        projected[0].content
    );
    assert!(
        projected.len() <= PRIOR_TURN_MESSAGE_CAP,
        "the cap holds INCLUDING the marker: {} > {PRIOR_TURN_MESSAGE_CAP}",
        projected.len()
    );
    let dropped: usize = projected[0]
        .content
        .trim_start_matches("[compacted: ")
        .trim_end_matches(" prior-turn messages coalesced]")
        .parse()
        .expect("the marker names a number");
    assert_eq!(
        dropped,
        unbounded.len() - (projected.len() - 1),
        "the marker count is the number of messages actually dropped"
    );
    assert_eq!(
        &projected[1..],
        &unbounded[dropped..],
        "the kept suffix is the newest messages, unchanged"
    );
    assert_eq!(
        unbounded[dropped].role, "user",
        "the cut lands on a turn boundary, so no tool result is orphaned"
    );
    assert_no_orphaned_tool_results(&projected, "after the cut");

    // A short record is never cut and never gets a marker.
    let short_dir = workdir("short");
    let short =
        project_prior_turns(&seed_one_exchange(&short_dir.0, "ses_short")).expect("short record");
    assert!(
        !short.iter().any(|m| m.content.starts_with("[compacted: ")),
        "a record under the cap carries no marker"
    );
    assert_eq!(short.len(), 4, "one four-message turn is kept whole");
}

// --------------------------------------------------------------- the payload

/// The named case. A `-c` run's request payload must carry the prior turn: the
/// model's first request on the continued run names the earlier input, the
/// earlier assistant body, the tool result and the earlier reply — ahead of the
/// new input, after the frozen prefix.
#[test]
fn a_continued_runs_request_payload_carries_the_prior_turn() {
    let dir = workdir("payload");
    let first = Arc::new(Mutex::new(Vec::new()));

    // Run 1: a fresh record whose first reply issues one `write`, so the record
    // carries a real exchange for the continuation to see.
    let mut host = open(&dir.0, &dir.0, "ses_payload");
    let mut provider = CapturingProvider::starting_at(&first, 1);
    let _ = run_session(
        &mut host,
        &mut provider,
        TurnInput::User {
            text: "WHAT-IS-IN-GREETING".into(),
        },
        &config(),
        &LoopLimits::default(),
    )
    .expect("first run");
    let fresh = provider.first_request();
    let fresh_text: Vec<&str> = contents(&fresh.messages);
    assert_eq!(
        fresh_text,
        vec!["SYSTEM-PREFIX", "WHAT-IS-IN-GREETING"],
        "a fresh run's payload is the prefix and this turn's input, nothing else"
    );

    // Run 2: the append seam, exactly as `-c` takes it — verify the record,
    // project it, reopen for append, then seed the loop.
    let events = verified_events(&dir.0);
    let prior = project_prior_turns(&events).expect("project the verified record");
    assert!(
        !prior.is_empty(),
        "the record carries a prior turn, so the seed is non-empty"
    );

    let second = Arc::new(Mutex::new(Vec::new()));
    let mut continued = reopen(&dir.0, &dir.0);
    let mut provider = CapturingProvider::starting_at(&second, 0);
    let result = run_session_with_prior_turns(
        &mut continued,
        &mut provider,
        TurnInput::User {
            text: "NOW-ADD-A-GREETING".into(),
        },
        &config(),
        &LoopLimits::default(),
        &EmissionConfig::default(),
        &prior,
    )
    .expect("continued run");

    let request = provider.first_request();
    assert_eq!(
        roles(&request.messages),
        vec!["system", "user", "assistant", "tool", "assistant", "user"],
        "each projected message keeps the role the record gave it, ahead of the \
         new input: {:?}",
        roles(&request.messages)
    );
    // The text-bearing messages, with the tool result's own bytes elided: the
    // prior turn's input, its assistant body and its closing reply are all
    // present, in order, after the frozen prefix and before the new input.
    let mut text = contents(&request.messages);
    text[3] = "<tool result>";
    assert_eq!(
        text,
        vec![
            "SYSTEM-PREFIX",
            "WHAT-IS-IN-GREETING",
            "CALLING",
            "<tool result>",
            "DONE",
            "NOW-ADD-A-GREETING",
        ],
        "the continued run's request must carry the prior turn ahead of the new \
         input, after the frozen prefix"
    );
    assert_eq!(
        request.messages[2].tool_calls[0].call_id, "call_prior_1",
        "the projected assistant message carries the recorded call"
    );
    assert_eq!(
        request.messages[3].tool_call_id.as_deref(),
        Some("call_prior_1"),
        "the projected tool result keeps the call id the assistant requested"
    );
    assert_no_orphaned_tool_results(&request.messages, "the continued run's request payload");
    assert_eq!(result.turns, 1, "the continued run is one turn");

    // The record grew by append: the first run's events are still there.
    assert!(
        continued.events().len() > events.len(),
        "the append seam kept the prior events: {} then {}",
        events.len(),
        continued.events().len()
    );
}

/// The unseeded seam is the fresh path: `&[]` produces exactly the payload the
/// loop produced before the prior-turn seed existed.
#[test]
fn an_unseeded_run_sends_only_the_prefix_and_its_own_input() {
    let dir = workdir("unseeded");
    let requests = Arc::new(Mutex::new(Vec::new()));
    let mut host = open(&dir.0, &dir.0, "ses_unseeded");
    let mut provider = CapturingProvider::starting_at(&requests, 0);
    let _ = run_session_with_prior_turns(
        &mut host,
        &mut provider,
        TurnInput::User {
            text: "SOLO-PROMPT".into(),
        },
        &config(),
        &LoopLimits::default(),
        &EmissionConfig::default(),
        &[],
    )
    .expect("unseeded run");
    let request = provider.first_request();
    let text: Vec<&str> = contents(&request.messages);
    assert_eq!(
        text,
        vec!["SYSTEM-PREFIX", "SOLO-PROMPT"],
        "an empty seed is byte-identical to the unseeded shape"
    );
}
