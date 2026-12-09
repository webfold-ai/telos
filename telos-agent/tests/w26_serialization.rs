//! W26 declared serialization commit: the additive stream event kinds and
//! fields round-trip under schema v1, omit unknown optionals, reject unknown
//! payload fields, and leave a v1 record without them replayable.

use telos_agent::types::{
    DigestEvent, Event, EventKind, NotificationClass, StreamCancelEvent, StreamDispatch,
    StreamKind, StreamResultEvent, StreamState, StreamStateEvent, StreamWaitEvent,
};

#[test]
fn w26_stream_event_kinds_round_trip_additively() {
    let dispatch = EventKind::StreamDispatch(Box::new(StreamDispatch {
        stream: "st-1".into(),
        kind: StreamKind::Subagent,
        parent: "parent".into(),
        session: "parent".into(),
        child_session: Some("sub-child".into()),
        prompt: "p".into(),
        model: "m".into(),
        tools: vec!["read".into()],
        budget: Some(5),
        expect_us: None,
        worktree: None,
    }));
    assert_eq!(dispatch.tag(), "stream_dispatch");
    let line = serde_json::to_string(&Event::new(0, dispatch)).unwrap_or_default();
    assert!(line.contains("\"type\":\"stream_dispatch\""), "{line}");
    assert!(line.contains("\"v\":1"), "{line}");
    assert!(!line.contains("expect_us"), "unknown omitted: {line}");
    assert!(
        line.contains("\"child_session\":\"sub-child\""),
        "the child's OWN session is on the wire: {line}"
    );
    let back: Event = serde_json::from_str(&line).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(back.kind.tag(), "stream_dispatch");

    // W33/R2: a v1 dispatch with no `child_session` still replays, and the
    // absence is unknown rather than the owning session — a consumer that
    // addresses the child then refuses instead of steering the parent.
    let legacy = r#"{"v":1,"seq":0,"type":"stream_dispatch","stream":"st-1","kind":"subagent","parent":"parent","session":"parent","prompt":"p","model":"m","tools":[]}"#;
    let back: Event =
        serde_json::from_str(legacy).unwrap_or_else(|e| panic!("a legacy dispatch: {e}"));
    let EventKind::StreamDispatch(d) = &back.kind else {
        panic!("a stream_dispatch replays as one");
    };
    assert_eq!(d.child_session, None, "absence is unknown, not a parent id");
    assert_eq!(d.session, "parent", "the owning session is unchanged");

    let kinds = [
        EventKind::StreamState(StreamStateEvent {
            stream: "st-1".into(),
            state: StreamState::Running,
            parent: "p".into(),
            session: "s".into(),
        }),
        EventKind::StreamResult(StreamResultEvent {
            stream: "st-1".into(),
            ok: true,
            output: "x".into(),
            error: None,
            parent: "p".into(),
            session: "s".into(),
        }),
        EventKind::StreamCancel(StreamCancelEvent {
            stream: "st-1".into(),
            reason: "user".into(),
            parent: "p".into(),
            session: "s".into(),
        }),
        EventKind::StreamWait(StreamWaitEvent {
            behind: vec!["st-1".into()],
            waited_us: 10,
            parent: "p".into(),
            session: "s".into(),
        }),
        EventKind::Digest(DigestEvent {
            parent: "p".into(),
            session: "s".into(),
            class: NotificationClass::Digest,
            count: 3,
            first_mono_us: 1,
            last_mono_us: 2,
        }),
    ];
    let tags = [
        "stream_state",
        "stream_result",
        "stream_cancel",
        "stream_wait",
        "digest",
    ];
    for (k, tag) in kinds.into_iter().zip(tags) {
        assert_eq!(k.tag(), tag);
        let s = serde_json::to_string(&Event::new(0, k)).unwrap_or_default();
        let back: Event = serde_json::from_str(&s).unwrap_or_else(|e| panic!("{tag}: {e}"));
        assert_eq!(back.kind.tag(), tag);
    }

    // A v1 record WITHOUT the stream kinds still replays (additive).
    let old = r#"{"v":1,"seq":0,"type":"assistant_message","turn":0,"content":"hi"}"#;
    let back: Event = serde_json::from_str(old).unwrap_or_else(|e| panic!("v1: {e}"));
    assert_eq!(back.kind.tag(), "assistant_message");

    // Unknown payload fields on a stream payload are rejected.
    let bad = line.replace("\"stream\":\"st-1\"", "\"stream\":\"st-1\",\"mystery\":1");
    assert!(
        serde_json::from_str::<Event>(&bad).is_err(),
        "unknown field MUST be rejected"
    );
}
