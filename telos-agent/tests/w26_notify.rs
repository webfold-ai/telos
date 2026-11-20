//! W26-T4 — notification classification and digest coalescing, control C-O4.
//! The table fixture is `domains/tiny/fixtures/stream/notifications.json`; the
//! mutation is recorded in `scripts/w26-controls.py`.

use telos_agent::orchestrate::{
    classify_notification, ChildEventKind, DigestCoalescer, NotifyCtx,
};
use telos_agent::types::NotificationClass;

fn kind_of(s: &str) -> ChildEventKind {
    match s {
        "progress" => ChildEventKind::Progress,
        "done" => ChildEventKind::Done,
        "fail" => ChildEventKind::Fail,
        "permission" => ChildEventKind::Permission,
        "budget_decision" => ChildEventKind::BudgetDecision,
        "budget_breach" => ChildEventKind::BudgetBreach,
        "user_breach" => ChildEventKind::UserBreach,
        // Anything else is the unknown constructor — never a panic.
        _ => ChildEventKind::Unknown,
    }
}

fn class_of(s: &str) -> NotificationClass {
    match s {
        "silent" => NotificationClass::Silent,
        "digest" => NotificationClass::Digest,
        "steer" => NotificationClass::Steer,
        "interrupt" => NotificationClass::Interrupt,
        other => panic!("unknown class in fixture: {other}"),
    }
}

#[test]
fn the_table_fixture_classifies_every_event_without_a_panic() {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../domains/tiny/fixtures/stream/notifications.json");
    let text = std::fs::read_to_string(path).expect("fixture");
    let json: serde_json::Value = serde_json::from_str(&text).expect("fixture is JSON");
    let events = json["events"].as_array().expect("events array");
    assert!(!events.is_empty());
    for e in events {
        let kind = kind_of(e["kind"].as_str().unwrap_or("x"));
        let want = class_of(e["class"].as_str().expect("class"));
        assert_eq!(
            classify_notification(kind, NotifyCtx::default()),
            want,
            "kind {}",
            e["kind"]
        );
    }
}

/// C-O4: 100 digest-class child events in one second coalesce to one digest.
#[test]
fn ctrl_w26_c_o4_one_hundred_events_coalesce_to_one_digest() {
    let mut c = DigestCoalescer::new();
    let mut emitted = 0;
    for i in 0..100i64 {
        if c.record(NotificationClass::Digest, i * 10_000).is_some() {
            emitted += 1;
        }
    }
    assert_eq!(emitted, 0, "nothing is emitted inside the window");
    let digest = c.flush(1_000_000).expect("one digest at the step boundary");
    assert_eq!(digest.count, 100, "100 child events => one digest");
    assert_eq!(digest.last_us, 990_000);
    // `DigestCoalescer::new` uses DIGEST_WINDOW_US = 60 s; 1 s of events is
    // one window's worth of coalescing (asserted via `count == 100`).
}

#[test]
fn an_unknown_event_is_silent_never_a_panic() {
    assert_eq!(
        classify_notification(ChildEventKind::Unknown, NotifyCtx::default()),
        NotificationClass::Silent
    );
}
