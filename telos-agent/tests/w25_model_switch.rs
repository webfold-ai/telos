//! W25 acceptance tests — role registry, the one switch admission path, and the
//! priced break.
//!
//! The falsifiers live here by name so `scripts/w25-controls.py` can seed one
//! removal at a time:
//! - `ctrl_w25_break_pricing_is_attached_and_recomputable` (T4)
//! - `ctrl_w25_unknown_role_is_typed_with_the_known_list` (T1)
//! - `ctrl_w25_switch_event_records_old_new_and_reason` (T2)
//! - `ctrl_w25_admission_refuses_an_unknown_role` (T1 at the seam)
//!
//! T3's freeze is exercised through the real loop in `w25_eval_freeze.rs` and
//! end-to-end through `telos-runtime run --suite` in
//! `crates/intent-cli/tests/w25_suite_freeze.rs` (the eval job is
//! process-global, so those are separate, single-test binaries). This file
//! never opens an eval job, so its policy-role switches run against clear
//! process state.

use telos_agent::model_switch::{
    self, BreakCause, LocalPricer, ModelSwitchEvent, SwitchCtx, SwitchError, POLICY_ROLE,
};
use telos_agent::seam;
use telos_agent::types::{
    AgentError, ApprovalMode, Event, EventKind, Host, SessionStarted, ToolCall, ToolResult,
    ToolSpec, Toolset,
};
use telos_core::settings::{defaults_layer, merge_effective, resolve_role, RoleError};

/// A host that records appended events and never executes a tool.
struct Recorder {
    events: Vec<Event>,
}

impl Recorder {
    fn new() -> Self {
        Self { events: Vec::new() }
    }
}

impl Host for Recorder {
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
}

fn defaults_effective() -> telos_core::settings::Effective {
    merge_effective(&[defaults_layer().expect("built-in defaults parse")]).expect("defaults merge")
}

/// T1: an unknown role is a typed error carrying the known list; a known role
/// resolves to its configured `provider/model`.
#[test]
fn ctrl_w25_unknown_role_is_typed_with_the_known_list() {
    let effective = defaults_effective();
    assert_eq!(
        resolve_role(&effective, "policy").expect("policy resolves"),
        "deepseek/deepseek-chat"
    );
    let err = resolve_role(&effective, "polciy").expect_err("an unknown role MUST refuse");
    match &err {
        RoleError::Unknown { requested, known } => {
            assert_eq!(requested, "polciy");
            assert!(known.contains(&"policy"), "known list: {known:?}");
        }
        other => panic!("expected RoleError::Unknown, got {other:?}"),
    }
    assert!(
        err.to_string().contains("unknown model role"),
        "typed message: {err}"
    );
}

/// T1 on the admission path (major 3): the seam validates the role itself, so
/// no route — loop or CLI — can write a `model_switch` for an unknown role.
#[test]
fn ctrl_w25_admission_refuses_an_unknown_role() {
    let mut host = Recorder::new();
    let ctx = SwitchCtx::new("polciy", "operator");
    let err = seam::admit_model_switch(
        &mut host,
        "deepseek/deepseek-chat",
        "deepseek/deepseek-reasoner",
        &ctx,
        &LocalPricer::default(),
    )
    .expect_err("an unknown role MUST be refused at admission");
    match &err {
        SwitchError::UnknownRole(e) => {
            assert!(e.to_string().contains("unknown model role"), "{e}");
            assert!(e.to_string().contains("policy"), "known list: {e}");
        }
        other => panic!("expected UnknownRole, got {other:?}"),
    }
    assert!(
        host.events.is_empty(),
        "a refused role MUST NOT append an event"
    );
}

/// T2: the switch is one event with old/new/reason/role, appended through the
/// one seam.
#[test]
fn ctrl_w25_switch_event_records_old_new_and_reason() {
    let mut host = Recorder::new();
    let ctx = SwitchCtx::new(POLICY_ROLE, "operator picked a cheaper model");
    let event = seam::admit_model_switch(
        &mut host,
        "deepseek/deepseek-chat",
        "google/gemini-2.5-flash",
        &ctx,
        &LocalPricer::default(),
    )
    .expect("switch admitted");
    assert_eq!(event.old, "deepseek/deepseek-chat");
    assert_eq!(event.new, "google/gemini-2.5-flash");
    assert_eq!(event.reason, "operator picked a cheaper model");
    assert_eq!(event.role, POLICY_ROLE);
    match &host.events.last().expect("an event was appended").kind {
        EventKind::ModelSwitch(recorded) => assert_eq!(recorded, &event),
        other => panic!("last event must be the switch, got {other:?}"),
    }
}

/// T4: a switch that changes the prefix is priced, and the price is recomputable
/// from the event's own fields.
#[test]
fn ctrl_w25_break_pricing_is_attached_and_recomputable() {
    let mut host = Recorder::new();
    let ctx = SwitchCtx::new("critic", "operator");
    let pricer = LocalPricer::new("test-v1", 1_000, 270, 27).expect("valid rates");
    let event = seam::admit_model_switch(
        &mut host,
        "deepseek/deepseek-chat",
        "google/gemini-2.5-flash",
        &ctx,
        &pricer,
    )
    .expect("switch admitted");
    let price = event
        .price
        .clone()
        .expect("a changed reference is a priced break");
    assert_eq!(price.cause, BreakCause::ModelSwitch);
    assert_eq!(price.micro_usd(), 243);
    assert_eq!(price.suffix_tokens, 1_000);
    assert_eq!(price.rate_version, "test-v1");
    // Recompute from the event alone: micro_usd = write - read.
    assert_eq!(
        price.write_micro_usd - price.read_micro_usd,
        event.price_micro_usd().expect("priced")
    );

    // Every price input is on the serialized event, so a reader recomputes the
    // number instead of trusting it (minor 7 / advisory 10).
    let json = serde_json::to_value(&event).expect("serialize");
    let p = &json["price"];
    assert_eq!(p["cause"], "model_switch");
    assert_eq!(p["suffix_tokens"], 1_000);
    assert_eq!(p["write_micro_usd"], 270);
    assert_eq!(p["read_micro_usd"], 27);
    assert_eq!(p["rate_version"], "test-v1");
    assert_eq!(
        p["write_micro_usd"].as_i64().unwrap() - p["read_micro_usd"].as_i64().unwrap(),
        243,
        "micro_usd is recomputable from the event's own fields"
    );
}

/// Acceptance: two different models are exercised in one session through the
/// one seam, and the recorded `old` chains from the previous `new`.
#[test]
fn ctrl_w25_two_models_in_one_session_through_the_one_seam() {
    let mut host = Recorder::new();
    host.append(EventKind::SessionStarted(SessionStarted {
        session_id: "s".into(),
        model: "deepseek/deepseek-chat".into(),
        approval: ApprovalMode::Sovereign,
        toolset: Toolset::Coding,
        title: None,
    }))
    .expect("session opens");
    let ctx = SwitchCtx::policy("operator");
    let pricer = LocalPricer::default();

    let current = model_switch::current_model(&host.events).expect("session model");
    let first = seam::admit_model_switch(
        &mut host,
        &current,
        "deepseek/deepseek-reasoner",
        &ctx,
        &pricer,
    )
    .expect("first switch");
    let current = model_switch::current_model(&host.events).expect("switched model");
    let second = seam::admit_model_switch(
        &mut host,
        &current,
        "google/gemini-2.5-flash",
        &ctx,
        &pricer,
    )
    .expect("second switch");

    assert_eq!(first.old, "deepseek/deepseek-chat");
    assert_eq!(first.new, "deepseek/deepseek-reasoner");
    assert_eq!(second.old, "deepseek/deepseek-reasoner");
    assert_eq!(second.new, "google/gemini-2.5-flash");
    assert_eq!(
        model_switch::current_model(&host.events).as_deref(),
        Some("google/gemini-2.5-flash")
    );
    let switches = host
        .events
        .iter()
        .filter(|e| e.kind.tag() == "model_switch")
        .count();
    assert_eq!(switches, 2, "both switches are on the one record");
}

/// The event is additive on the wire: absent price is omitted, unknown payload
/// fields are rejected.
#[test]
fn ctrl_w25_switch_event_round_trips_and_omits_no_break() {
    let event = Event::new(
        9,
        EventKind::ModelSwitch(ModelSwitchEvent {
            old: "deepseek/a".into(),
            new: "deepseek/a".into(),
            reason: "no-op".into(),
            role: POLICY_ROLE.into(),
            price: None,
        }),
    );
    let line = serde_json::to_string(&event).expect("serialize");
    assert!(line.contains("\"type\":\"model_switch\""), "{line}");
    assert!(
        !line.contains("\"price\""),
        "no break omits the field: {line}"
    );
    let back: Event = serde_json::from_str(&line).expect("round-trip");
    assert_eq!(back, event);

    let unknown = line.replace("\"reason\":\"no-op\"", "\"reason\":\"no-op\",\"mystery\":1");
    assert!(
        serde_json::from_str::<Event>(&unknown).is_err(),
        "unknown payload fields MUST be rejected"
    );
}
