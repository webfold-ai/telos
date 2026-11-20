use super::*;

#[test]
fn approval_modes_serialize_lowercase() {
    assert_eq!(
        serde_json::to_string(&ApprovalMode::Sovereign).unwrap_or_default(),
        "\"sovereign\""
    );
    assert_eq!(
        serde_json::to_string(&ApprovalMode::Guarded).unwrap_or_default(),
        "\"guarded\""
    );
    assert_eq!(
        serde_json::to_string(&ApprovalMode::Plan).unwrap_or_default(),
        "\"plan\""
    );
}

#[test]
fn event_carries_explicit_version_and_tag() {
    let e = Event::new(
        7,
        EventKind::SessionStarted(SessionStarted {
            session_id: "s1".into(),
            model: "mock/recorded".into(),
            approval: ApprovalMode::Sovereign,
            toolset: Toolset::Coding,
            title: None,
        }),
    );
    let s = serde_json::to_string(&e).unwrap_or_default();
    assert!(s.contains("\"v\":1"), "explicit v field missing: {s}");
    assert!(s.contains("\"seq\":7"), "seq missing: {s}");
    assert!(
        s.contains("\"type\":\"session_started\""),
        "tag missing: {s}"
    );
    let back: Event = serde_json::from_str(&s).unwrap_or_else(|e| {
        panic!("round-trip failed: {e}");
    });
    assert_eq!(back, e);
}

/// A `session_started` line written before `title` existed carries no `title`
/// key. `#[serde(default)]` on the field is what makes it replay; drop the
/// attribute and this test fails by name.
#[test]
fn session_started_without_title_key_still_replays() {
    let line = r#"{"v":1,"seq":0,"type":"session_started","session_id":"s1","model":"mock/recorded","approval":"sovereign","toolset":"coding"}"#;
    let back: Event = serde_json::from_str(line)
        .unwrap_or_else(|e| panic!("pre-field session_started must replay: {e}"));
    assert_eq!(
        back.kind,
        EventKind::SessionStarted(SessionStarted {
            session_id: "s1".into(),
            model: "mock/recorded".into(),
            approval: ApprovalMode::Sovereign,
            toolset: Toolset::Coding,
            title: None,
        })
    );
}

/// `skip_serializing_if` keeps a titleless `session_started` byte-identical to
/// the pre-field line, so a log written by an untitled open replays to the same
/// bytes on the next write.
#[test]
fn session_started_titleless_writes_no_title_key() {
    let s = serde_json::to_string(&Event::new(
        0,
        EventKind::SessionStarted(SessionStarted {
            session_id: "s1".into(),
            model: "mock/recorded".into(),
            approval: ApprovalMode::Sovereign,
            toolset: Toolset::Coding,
            title: None,
        }),
    ))
    .unwrap_or_default();
    assert!(!s.contains("title"), "titleless line emitted a key: {s}");
    let named = serde_json::to_string(&Event::new(
        0,
        EventKind::SessionStarted(SessionStarted {
            session_id: "s1".into(),
            model: "mock/recorded".into(),
            approval: ApprovalMode::Sovereign,
            toolset: Toolset::Coding,
            title: Some("x".into()),
        }),
    ))
    .unwrap_or_default();
    assert!(named.contains(r#""title":"x""#), "title missing: {named}");
}

#[test]
fn tool_result_wire_format_is_frozen() {
    let ok = ToolResult {
        call_id: "call_1".into(),
        ok: true,
        output: "wrote 13 bytes".into(),
        error: None,
    };
    assert_eq!(
        ok.wire(),
        serde_json::json!({"role":"tool","tool_call_id":"call_1","content":"wrote 13 bytes"})
    );
    let err = ToolResult::denied("call_2", "guarded: write requires approval");
    assert_eq!(
        err.wire(),
        serde_json::json!({"role":"tool","tool_call_id":"call_2",
            "content":"error: guarded: write requires approval"})
    );
}

#[test]
fn turn_input_is_one_tagged_union() {
    let cases = [
        TurnInput::User { text: "hi".into() },
        TurnInput::Steer {
            text: "go left".into(),
        },
        TurnInput::ChildEvent {
            child: "c1".into(),
            payload: serde_json::json!({"done": true}),
        },
        TurnInput::ModelSwitch {
            model: "deepseek/deepseek-chat".into(),
        },
        TurnInput::Cancel,
        TurnInput::Scheduled {
            job: "heartbeat".into(),
        },
    ];
    let tags = [
        "user",
        "steer",
        "child_event",
        "model_switch",
        "cancel",
        "scheduled",
    ];
    for (input, tag) in cases.iter().zip(tags) {
        let s = serde_json::to_string(input).unwrap_or_default();
        assert!(s.contains(&format!("\"kind\":\"{tag}\"")), "{s}");
        let back: TurnInput =
            serde_json::from_str(&s).unwrap_or_else(|e| panic!("round-trip failed for {tag}: {e}"));
        assert_eq!(back, *input);
    }
}

#[test]
fn provenance_line_is_provider_source() {
    let p = ProvenanceLogged {
        provider: "deepseek".into(),
        source: "env:DEEPSEEK_API_KEY".into(),
    };
    assert_eq!(p.line(), "provider=deepseek source=env:DEEPSEEK_API_KEY");
}

#[test]
fn exit_codes_are_frozen() {
    assert_eq!(exit::OK, 0);
    assert_eq!(exit::FAILURE, 1);
    assert_eq!(exit::USAGE, 2);
    // A user cancel is not a failure: distinct code, Unix SIGINT rule.
    assert_eq!(exit::CANCELLED, 130);
    assert_ne!(exit::CANCELLED, exit::FAILURE);
}

/// T1: v1 adds `resume`/`inbox_claimed`/`forked`; the required `resume`
/// field is never defaulted (unknown ≠ zero), and unknown payload fields
/// are rejected rather than silently dropped.
#[test]
fn v1_recovery_events_round_trip_and_reject_malformed() {
    let resume = EventKind::Resume(ResumeEvent {
        prev_run_id: "run-0".into(),
        wall_gap_ms: 14_400_000,
        active_gap_ms: None,
        suspend_ms: Some(900_000),
        offline_ms: Some(13_500_000),
        idle: IdleClass::Suspended,
        detector: GapDetector::BootRelative,
    });
    let event = Event::new(5, resume);
    let line = serde_json::to_string(&event).unwrap_or_default();
    assert!(line.contains("\"type\":\"resume\""), "{line}");
    assert!(line.contains("\"wall_gap_ms\":14400000"), "{line}");
    assert!(!line.contains("active_gap_ms"), "unknown omitted: {line}");
    let back: Event = serde_json::from_str(&line).unwrap_or_else(|e| panic!("round-trip: {e}"));
    assert_eq!(back, event);

    // A dropped required v1 field is a typed parse failure (control seed).
    let dropped = line.replace(",\"wall_gap_ms\":14400000", "");
    assert!(
        serde_json::from_str::<Event>(&dropped).is_err(),
        "missing wall_gap_ms MUST NOT default"
    );

    // Unknown payload fields are rejected.
    let unknown = line.replace(
        "\"wall_gap_ms\":14400000",
        "\"wall_gap_ms\":14400000,\"mystery\":1",
    );
    assert!(
        serde_json::from_str::<Event>(&unknown).is_err(),
        "unknown field MUST be rejected"
    );

    let claim = EventKind::InboxClaimed(InboxClaimed {
        claim_id: "c-1".into(),
        input: TurnInput::User { text: "hi".into() },
    });
    assert_eq!(claim.tag(), "inbox_claimed");
    let forked = EventKind::Forked(ForkedEvent {
        parent_session: "s0".into(),
        parent_run_id: Some("run-0".into()),
        at_seq: 4,
        at_message: 2,
    });
    assert_eq!(forked.tag(), "forked");
    let json = serde_json::to_string(&Event::new(0, claim)).unwrap_or_default();
    let back: Event = serde_json::from_str(&json).unwrap_or_else(|e| panic!("claim: {e}"));
    assert_eq!(back.kind.tag(), "inbox_claimed");
}

#[test]
fn cancelled_outcome_is_a_first_class_session_outcome() {
    assert_eq!(
        serde_json::to_string(&SessionOutcome::Cancelled).unwrap_or_default(),
        "\"cancelled\""
    );
}

#[test]
fn every_event_kind_has_a_tag() {
    // Exhaustiveness guard: adding a variant without a tag mapping fails
    // to compile; this pins the spellings the log depends on.
    assert_eq!(
        EventKind::TurnFinished(TurnFinished {
            turn: 0,
            reason: TurnFinish::Cap
        })
        .tag(),
        "turn_finished"
    );
    assert_eq!(
        serde_json::to_string(&TurnFinish::Complete).unwrap_or_default(),
        "\"complete\""
    );
    assert_eq!(
        EventKind::Request(Box::new(RequestEvent::timing(0, 1, None, None))).tag(),
        "request"
    );
    assert_eq!(
        EventKind::Censored(Censored {
            turn: 0,
            reason: CensorReason::WallClockDeadline
        })
        .tag(),
        "censor"
    );
}

#[test]
fn request_event_omits_unmeasured_timing() {
    let measured = EventKind::Request(Box::new(RequestEvent::timing(0, 1, Some(12), Some(30))));
    let s = serde_json::to_string(&Event::new(0, measured)).unwrap_or_default();
    assert!(s.contains("\"type\":\"request\""), "{s}");
    assert!(s.contains("\"ttft_ms\":12"), "{s}");

    let unmeasured = EventKind::Request(Box::new(RequestEvent::timing(0, 1, None, None)));
    let s = serde_json::to_string(&Event::new(0, unmeasured)).unwrap_or_default();
    assert!(
        !s.contains("ttft_ms"),
        "unknown must not be serialized: {s}"
    );
    // and it replays (the versioned log round-trips)
    let back: Event = serde_json::from_str(&s).unwrap_or_else(|e| panic!("replay: {e}"));
    assert_eq!(back.kind.tag(), "request");
}

/// T1: the W24 clock triad is additive, omitted when unknown, and the two
/// discontinuity kinds round-trip.
#[test]
fn clock_triad_is_additive_and_unknown_is_omitted() {
    let bare = Event::new(
        0,
        EventKind::AssistantMessage(AssistantMessage {
            turn: 0,
            content: "x".into(),
            reasoning: None,
        }),
    );
    let s = serde_json::to_string(&bare).unwrap_or_default();
    assert!(!s.contains("mono_us"), "unknown timing omitted: {s}");
    assert!(!s.contains("wall_unix_ms"), "{s}");
    let back: Event = serde_json::from_str(&s).unwrap_or_else(|e| panic!("v1 replay: {e}"));
    assert_eq!(back.triad(), None, "absent is unknown, not zero");

    let triad = telos_core::clock::ClockTriad::new(10, 20, 30);
    let anchored = Event::with_clock(
        1,
        EventKind::ClockAnchor(telos_core::clock::ClockAnchor {
            run_id: "r".into(),
            boot_id: "b".into(),
            mono_origin_us: 10,
            boot_origin_us: 20,
            wall_origin_unix_ms: 30,
            mono_source: "fake".into(),
        }),
        triad,
    );
    let line = serde_json::to_string(&anchored).unwrap_or_default();
    assert!(line.contains("\"mono_us\":10"), "{line}");
    assert!(line.contains("\"type\":\"clock_anchor\""), "{line}");
    let back: Event = serde_json::from_str(&line).unwrap_or_else(|e| panic!("anchor: {e}"));
    assert_eq!(back.triad(), Some(triad));

    let step = EventKind::ClockStep(telos_core::clock::ClockStep {
        at_mono_us: 10,
        wall_before_ms: 30,
        wall_after_ms: 3_600_030,
        direction: telos_core::clock::StepDirection::Forward,
        kind: telos_core::clock::StepKind::WallStep,
    });
    assert_eq!(step.tag(), "clock_step");
    let step_line = serde_json::to_string(&Event::new(2, step)).unwrap_or_default();
    assert_eq!(
        serde_json::from_str::<Event>(&step_line)
            .unwrap_or_else(|e| panic!("step: {e}"))
            .kind
            .tag(),
        "clock_step"
    );
}

/// T5: the task boundary is first-class — `task_id` is a common field and
/// the paired open/close kinds round-trip; `None` is no task, not task 0.
#[test]
fn task_identity_is_common_and_paired_open_close_round_trips() {
    let bare = Event::new(
        0,
        EventKind::AssistantMessage(AssistantMessage {
            turn: 0,
            content: "x".into(),
            reasoning: None,
        }),
    );
    let s = serde_json::to_string(&bare).unwrap_or_default();
    assert!(!s.contains("task_id"), "no open task: field omitted: {s}");

    let open = Event::with_context(
        1,
        EventKind::TaskOpen(TaskOpenEvent { turn: 0 }),
        Some(telos_core::clock::ClockTriad::new(100, 150, 200)),
        Some(7),
    );
    let line = serde_json::to_string(&open).unwrap_or_default();
    assert!(line.contains("\"type\":\"task_open\""), "{line}");
    assert!(line.contains("\"task_id\":7"), "{line}");
    let back: Event = serde_json::from_str(&line).unwrap_or_else(|e| panic!("open: {e}"));
    assert_eq!(back.task_id, Some(7));

    let close = EventKind::TaskClose(TaskCloseEvent {
        reason: telos_core::clock::task::TaskCloseReason::Completed,
        active_us: 500,
        wall_us: 600,
        wall_uncertain: false,
    });
    assert_eq!(close.tag(), "task_close");
    let line = serde_json::to_string(&Event::new(2, close)).unwrap_or_default();
    assert!(
        line.contains("\"reason\":\"completed\""),
        "close reason spelling: {line}"
    );
}
