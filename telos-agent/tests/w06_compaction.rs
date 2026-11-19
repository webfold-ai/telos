use std::collections::BTreeSet;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use telos_agent::conversation::choose_suffix_cut;
use telos_agent::model_loop::{run_session, LoopLimits, RunConfig};
use telos_agent::providers::retry::ProviderError;
use telos_agent::providers::{ChatProvider, ModelRef, TurnRequest, TurnResponse, WireMessage};
use telos_agent::types::{ApprovalMode, ToolCall, Toolset, TurnInput};
use telos_agent::SessionHost;

static N: AtomicU64 = AtomicU64::new(0);

struct TempDir(PathBuf);
impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn temp_dir() -> TempDir {
    let n = N.fetch_add(1, Ordering::Relaxed);
    let path = std::env::temp_dir().join(format!("intent-w06-compact-{}-{n}", std::process::id()));
    std::fs::create_dir_all(&path).expect("create temp directory");
    TempDir(path)
}

#[derive(Clone)]
struct RecordingProvider {
    requests: Arc<Mutex<Vec<TurnRequest>>>,
    next: usize,
}

impl ChatProvider for RecordingProvider {
    fn stream_turn(&mut self, request: &TurnRequest) -> Result<TurnResponse, ProviderError> {
        self.requests.lock().unwrap().push(request.clone());
        let response = match self.next {
            0 | 1 => {
                let base = if self.next == 0 { "old" } else { "new" };
                self.next += 1;
                TurnResponse {
                    content: format!("{base} {}", "payload ".repeat(8_000)),
                    tool_calls: ["a", "b"]
                        .into_iter()
                        .map(|suffix| ToolCall {
                            call_id: format!("{base}-{suffix}"),
                            name: "missing_test_tool".into(),
                            args: serde_json::json!({"suffix": suffix}),
                        })
                        .collect(),
                    finish: "tool_calls".into(),
                    provider_call_extra: ["a", "b"]
                        .into_iter()
                        .map(|suffix| {
                            (
                                format!("{base}-{suffix}"),
                                serde_json::json!({"opaque": format!("sig-{base}-{suffix}")}),
                            )
                        })
                        .collect(),
                    ..TurnResponse::default()
                }
            }
            _ => TurnResponse {
                content: "finished".into(),
                finish: "stop".into(),
                ..TurnResponse::default()
            },
        };
        Ok(response)
    }
}

fn assert_tool_batches_are_closed(messages: &[WireMessage]) {
    let mut pending = BTreeSet::new();
    for message in messages {
        match message.role.as_str() {
            "assistant" if !message.tool_calls.is_empty() => {
                assert!(
                    pending.is_empty(),
                    "a new assistant batch started before the previous batch closed"
                );
                for call in &message.tool_calls {
                    assert!(
                        pending.insert(call.call_id.as_str()),
                        "duplicate tool call id {}",
                        call.call_id
                    );
                    assert!(
                        call.provider_extra.is_some(),
                        "opaque provider metadata was lost for {}",
                        call.call_id
                    );
                }
            }
            "tool" => {
                let id = message
                    .tool_call_id
                    .as_deref()
                    .expect("tool result has call id");
                assert!(pending.remove(id), "orphan or duplicate tool result {id}");
            }
            _ => {}
        }
    }
    assert!(
        pending.is_empty(),
        "request contains unresolved tool calls: {pending:?}"
    );
}

#[test]
fn suffix_cut_selects_only_validated_boundaries_and_fails_closed() {
    let safe = [false, false, true, false, true, false, false];
    assert_eq!(choose_suffix_cut(6, 2, 2, &safe), Some(4));
    assert_eq!(choose_suffix_cut(6, 2, 4, &safe), Some(2));
    assert_eq!(choose_suffix_cut(6, 2, 1, &safe), Some(4));
    assert_eq!(choose_suffix_cut(6, 7, 1, &safe), None);
    assert_eq!(choose_suffix_cut(6, 2, 1, &[false, false, true]), None);
}

#[test]
fn ctrl_w06_compaction_preserves_prefix_and_only_complete_tool_batches() {
    let dir = temp_dir();
    std::fs::write(
        dir.0.join("AGENTS.md"),
        "instruction-anchor preserve this rule",
    )
    .expect("write task instructions");
    let requests = Arc::new(Mutex::new(Vec::new()));
    let mut provider = RecordingProvider {
        requests: requests.clone(),
        next: 0,
    };
    let mut host = SessionHost::open(
        &dir.0.join("events.jsonl"),
        &dir.0,
        "mock/recorded",
        telos_agent::approvals::NamedMode::new(Some(ApprovalMode::Sovereign)),
        Toolset::Coding,
        "ses_w06_compact",
        None,
    )
    .expect("open session host");

    run_session(
        &mut host,
        &mut provider,
        TurnInput::User {
            text: "task-anchor preserve this request".into(),
        },
        &RunConfig {
            model: ModelRef::parse("mock/recorded").unwrap(),
            system_prompt: Some("system-anchor preserve this instruction".into()),
        },
        &LoopLimits::default(),
    )
    .expect("run the actual model loop");

    let requests = requests.lock().unwrap();
    assert_eq!(
        requests.len(),
        3,
        "two tool batches require a final third request"
    );
    for request in requests.iter() {
        assert_eq!(request.messages[0].role, "system");
        assert_eq!(
            request.messages[0].content,
            "system-anchor preserve this instruction"
        );
        assert_eq!(request.messages[1].role, "system");
        assert_eq!(
            request.messages[1].content,
            "instruction-anchor preserve this rule"
        );
        assert!(request
            .messages
            .iter()
            .any(|m| m.role == "user" && m.content == "task-anchor preserve this request"));
        assert_tool_batches_are_closed(&request.messages);
    }
    let last = &requests[2].messages;
    let newest = last
        .iter()
        .find(|m| m.role == "assistant" && m.tool_calls.iter().any(|c| c.call_id == "new-a"))
        .expect("the newest complete parallel batch is retained");
    assert_eq!(newest.tool_calls.len(), 2);
    assert!(newest.tool_calls.iter().all(|c| c.provider_extra.is_some()));
}

#[test]
fn ctrl_w06_compaction_does_not_rewrite_an_oversized_protected_prefix() {
    let dir = temp_dir();
    std::fs::write(dir.0.join("AGENTS.md"), "protected-instruction")
        .expect("write protected instruction");
    let requests = Arc::new(Mutex::new(Vec::new()));
    let mut provider = RecordingProvider {
        requests: requests.clone(),
        next: 2,
    };
    let mut host = SessionHost::open(
        &dir.0.join("events.jsonl"),
        &dir.0,
        "mock/recorded",
        telos_agent::approvals::NamedMode::new(Some(ApprovalMode::Sovereign)),
        Toolset::Coding,
        "ses_w06_large_prefix",
        None,
    )
    .expect("open session host");
    let system = format!("protected-system {}", "prefix ".repeat(8_000));
    let task = format!("protected-task {}", "request ".repeat(8_000));
    run_session(
        &mut host,
        &mut provider,
        TurnInput::User { text: task.clone() },
        &RunConfig {
            model: ModelRef::parse("mock/recorded").unwrap(),
            system_prompt: Some(system.clone()),
        },
        &LoopLimits::default(),
    )
    .expect("run actual model loop with large initial prefix");
    let requests = requests.lock().unwrap();
    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0].messages[0].content, system);
    assert_eq!(requests[0].messages[1].content, "protected-instruction");
    assert_eq!(requests[0].messages[2].content, task);
}
