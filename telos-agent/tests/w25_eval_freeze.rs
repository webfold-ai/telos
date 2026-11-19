//! W25 T3 integration — the evaluation freeze is REAL process state, enforced
//! through the real loop, and it genuinely pins the policy model.
//!
//! ONE test in this binary: the eval job is process-global, so a second
//! concurrent test in the same process would observe it. The end-to-end
//! suite-run path lives in `crates/intent-cli/tests/w25_suite_freeze.rs`.

use telos_agent::model_loop::{run_session, LoopLimits, RunConfig};
use telos_agent::model_switch::{self, EvalGuard, LocalPricer, SwitchCtx, POLICY_ROLE};
use telos_agent::providers::{
    retry::ProviderError, ChatProvider, ModelRef, TurnRequest, TurnResponse,
};
use telos_agent::types::{
    AgentError, ApprovalMode, Event, EventKind, Host, SessionStarted, ToolCall, ToolResult,
    ToolSpec, Toolset, TurnInput,
};

/// An in-memory host whose record the loop can read (so a recorded switch is
/// consumed) without touching the filesystem.
struct MemHost {
    events: Vec<Event>,
}

impl MemHost {
    fn new(base_model: &str) -> Self {
        let mut host = Self { events: Vec::new() };
        host.append(EventKind::SessionStarted(SessionStarted {
            session_id: "w25-eval".into(),
            model: base_model.into(),
            approval: ApprovalMode::Sovereign,
            toolset: Toolset::Coding,
            title: None,
        }))
        .expect("seed session_started");
        host
    }
}

impl Host for MemHost {
    fn approval_mode(&self) -> ApprovalMode {
        ApprovalMode::Sovereign
    }
    fn toolset(&self) -> Toolset {
        Toolset::Coding
    }
    fn tool_specs(&self) -> &[ToolSpec] {
        &[]
    }
    fn cancelled(&self) -> bool {
        false
    }
    fn append(&mut self, kind: EventKind) -> Result<Event, AgentError> {
        let event = Event::new(self.events.len() as u64, kind);
        self.events.push(event.clone());
        Ok(event)
    }
    fn execute(&mut self, call: &ToolCall) -> ToolResult {
        ToolResult::denied(&call.call_id, "no executor in this test host")
    }
    fn events(&self) -> &[Event] {
        &self.events
    }
}

/// Records the model of every request, then completes with no tool calls.
#[derive(Default)]
struct RecordingProvider {
    requested: Vec<String>,
}

impl ChatProvider for RecordingProvider {
    fn stream_turn(&mut self, req: &TurnRequest) -> Result<TurnResponse, ProviderError> {
        self.requested
            .push(format!("{}/{}", req.model.provider, req.model.model));
        Ok(TurnResponse {
            content: "ok".into(),
            ..TurnResponse::default()
        })
    }
}

#[test]
fn ctrl_w25_freeze_refuses_and_names_the_job_through_the_loop() {
    let base = "mock/recorded";
    let config = RunConfig {
        model: ModelRef::parse(base).expect("valid base ref"),
        system_prompt: None,
    };
    let limits = LoopLimits::default();
    let mut host = MemHost::new(base);
    let mut provider = RecordingProvider::default();

    assert!(
        model_switch::active_eval_job().is_none(),
        "the process-owned state starts clear"
    );

    // 1) With the process-owned job active, a policy switch through the real
    //    loop is refused, names the job, records nothing, and never asks the
    //    provider.
    let job = EvalGuard::begin("eval-r7B").expect("no job is active");
    assert_eq!(
        model_switch::active_eval_job()
            .as_ref()
            .map(|j| j.id.as_str()),
        Some("eval-r7B")
    );
    let err = run_session(
        &mut host,
        &mut provider,
        TurnInput::ModelSwitch {
            model: "google/gemini-2.5-flash".into(),
        },
        &config,
        &limits,
    )
    .expect_err("a frozen policy model MUST refuse the switch");
    let message = err.to_string();
    assert!(
        message.contains("eval-r7B"),
        "the refusal names the job: {message}"
    );
    assert!(provider.requested.is_empty(), "no request while frozen");
    assert!(
        !host.events.iter().any(|e| e.kind.tag() == "model_switch"),
        "a refused switch appends no event"
    );

    // 2) The freeze is policy-only: a critic switch is still admitted while the
    //    job is active, and it does not move the policy model.
    let ctx = SwitchCtx::new("critic", "operator");
    let admitted = telos_agent::seam::admit_model_switch(
        &mut host,
        base,
        "deepseek/deepseek-reasoner",
        &ctx,
        &LocalPricer::default(),
    )
    .expect("the critic model is not frozen");
    assert_eq!(admitted.role, "critic");
    assert_eq!(
        model_switch::current_model_for_role(&host.events, POLICY_ROLE).as_deref(),
        Some(base),
        "the critic switch did not move the policy model"
    );

    // 3) Dropping the guard releases the freeze; the policy switch is admitted.
    drop(job);
    assert!(
        model_switch::active_eval_job().is_none(),
        "the guard released the job"
    );
    run_session(
        &mut host,
        &mut provider,
        TurnInput::ModelSwitch {
            model: "google/gemini-2.5-flash".into(),
        },
        &config,
        &limits,
    )
    .expect("an unfrozen policy switch is admitted");

    // 4) The NEXT request CONSUMES the recorded switch instead of being
    //    record-only.
    run_session(
        &mut host,
        &mut provider,
        TurnInput::User {
            text: "continue".into(),
        },
        &config,
        &limits,
    )
    .expect("the next turn runs");
    assert_eq!(
        provider.requested.last().map(String::as_str),
        Some("google/gemini-2.5-flash"),
        "the loop dials the recorded policy model on the next request"
    );
    assert_eq!(
        model_switch::current_model(&host.events).as_deref(),
        Some("google/gemini-2.5-flash")
    );
}
