use super::*;
use serde_json::json;
use std::sync::atomic::{AtomicUsize, Ordering};
fn scan(middle: Vec<Value>, finish: &str, outcome: &str) -> EventStats {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let path = std::env::temp_dir().join(format!(
        "intent-archive-censor-{}-{}.jsonl",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    let mut rows = vec![json!({"type":"session_started"})];
    rows.extend(middle);
    rows.push(json!({"type":"turn_finished","turn":0,"reason":finish}));
    rows.push(json!({"type":"session_finished","turns":1,"outcome":outcome}));
    let text = rows
        .into_iter()
        .enumerate()
        .map(|(i, mut row)| {
            row["v"] = json!(1);
            row["seq"] = json!(i);
            format!("{row}\n")
        })
        .collect::<String>();
    fs::write(&path, text).unwrap();
    let stats = read_events(&path);
    fs::remove_file(path).unwrap();
    stats
}
fn start() -> Value {
    json!({"type":"turn_started","turn":0})
}
fn censor(turn: u64, reason: &str) -> Value {
    json!({"type":"censor","turn":turn,"reason":reason})
}
#[test]
fn root_archive_duplicate_censor_has_named_binding_diagnostic() {
    let s = scan(
        vec![
            start(),
            censor(0, "model_call_ceiling"),
            censor(0, "model_call_ceiling"),
        ],
        "cap",
        "error",
    );
    assert!(
        s.issue
            .as_deref()
            .is_some_and(|x| x.contains("single active turn")),
        "duplicate censor was admitted: {:?}",
        s.issue
    );
}
#[test]
fn root_archive_stale_and_misphased_censors_are_rejected() {
    for middle in [
        vec![start(), censor(1, "manual_cancel")],
        vec![censor(0, "manual_cancel"), start()],
    ] {
        let s = scan(middle, "cancelled", "cancelled");
        assert!(
            s.issue
                .as_deref()
                .is_some_and(|x| x.contains("single active turn")),
            "invalid censor was admitted: {:?}",
            s.issue
        );
    }
}
#[test]
fn root_archive_censor_mismatch_has_named_terminal_diagnostic() {
    let s = scan(
        vec![start(), censor(0, "wall_clock_deadline")],
        "cap",
        "error",
    );
    assert!(
        s.issue
            .as_deref()
            .is_some_and(|x| x.contains("censor reason disagrees")),
        "wrong censor pair was admitted: {:?}",
        s.issue
    );
    assert!(s.terminal.is_none());
}
#[test]
fn root_archive_valid_typed_censor_pairs_are_accepted() {
    for (reason, finish, outcome, terminal) in [
        ("model_call_ceiling", "cap", "error", "ceiling"),
        ("wall_clock_deadline", "cancelled", "cancelled", "cancelled"),
        ("manual_cancel", "cancelled", "cancelled", "cancelled"),
    ] {
        let s = scan(vec![start(), censor(0, reason)], finish, outcome);
        assert!(s.issue.is_none(), "valid censor refused: {:?}", s.issue);
        assert_eq!(s.terminal.as_deref(), Some(terminal));
    }
}
