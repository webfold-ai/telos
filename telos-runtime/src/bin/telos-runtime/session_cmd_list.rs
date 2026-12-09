//! `telos-runtime session list` — every session under a work directory, with its live state.
//!
//! `status` addresses one session by id. This is the affordance that does not need
//! one: an operator (or a second process) can see what exists and what each session
//! is doing without reconstructing the `sessions/<id>/` store path by hand.

use super::awaiting::read_awaiting;
use super::census::counts;
use super::{
    pending_call, print_json, read_state, session_started, spend_of, store_dir, usage, Flags,
    Session,
};
use telos_agent::types::exit;
use serde_json::{json, Value};
use std::path::Path;

/// One row per session under `<work>/sessions/`, id-sorted. Each row carries the same
/// fields `status` reports for one session: state, model, event count, closure and the
/// store path.
pub(super) fn list_rows(work: &str) -> Vec<Value> {
    let sessions = Path::new(work).join("sessions");
    let mut ids: Vec<String> = match std::fs::read_dir(&sessions) {
        Ok(entries) => entries
            .filter_map(|entry| entry.ok())
            .filter(|entry| entry.path().is_dir())
            .filter_map(|entry| entry.file_name().to_str().map(str::to_string))
            .collect(),
        Err(_) => Vec::new(),
    };
    ids.sort();
    ids.into_iter()
        .filter_map(|id| {
            let session = Session::locate(work, &id).ok()?;
            let events = telos_agent::eventlog::replay(&session.events)
                .map(|replayed| replayed.events)
                .unwrap_or_default();
            let (responses, in_tokens, out_tokens) = spend_of(&events);
            let pending = pending_call(&events);
            let awaiting = read_awaiting(&session, pending.as_ref());
            let state = match &awaiting {
                Some(_) => "awaiting_approval".to_string(),
                None => read_state(&session),
            };
            let model = session_started(&events).map(|started| started.model.clone());
            Some(json!({
                "session": id,
                "state": state,
                "model": model,
                "events": events.len(),
                "closed": session.closed.is_file(),
                "store": store_dir(&session),
                "census": counts(&events),
                "spend": {"responses": responses, "in_tokens": in_tokens, "out_tokens": out_tokens},
            }))
        })
        .collect()
}

pub(super) fn list_verb(args: &[String]) -> i32 {
    let flags = match Flags::parse(args, &["--work"], &["--json"]) {
        Ok(f) => f,
        Err(message) => return usage(message),
    };
    let rows = list_rows(flags.value("--work").unwrap_or("."));
    if flags.is_set("--json") {
        return print_json(&Value::Array(rows));
    }
    for row in &rows {
        println!(
            "session: {} state={} model={} events={} responses={}",
            row["session"],
            row["state"],
            row["model"].as_str().unwrap_or("<unknown>"),
            row["events"],
            row["spend"]["responses"],
        );
    }
    exit::OK
}

#[cfg(test)]
mod tests {
    use super::*;
    /// `list` enumerates every session under the work dir without an id, so a caller
    /// can see what is running before it knows the id. A mutation that stops walking
    /// `sessions/` reddens the length and the id assertions.
    #[test]
    fn list_rows_enumerates_sessions_without_an_id() {
        let root = std::env::temp_dir().join(format!("intent-session-list-{}", std::process::id()));
        let dir = root.join("sessions").join("s-1");
        std::fs::create_dir_all(&dir).expect("create scratch session");
        std::fs::write(dir.join("state.json"), "{\"state\":\"running\"}").expect("state");
        std::fs::write(dir.join("events.jsonl"), "").expect("events");
        let rows = list_rows(root.to_str().expect("utf8 root"));
        assert_eq!(rows.len(), 1, "one session listed");
        assert_eq!(rows[0]["session"].as_str(), Some("s-1"));
        assert_eq!(rows[0]["state"].as_str(), Some("running"));
        assert_eq!(
            rows[0]["store"].as_str(),
            Some(dir.to_str().expect("utf8 dir"))
        );
        std::fs::remove_dir_all(&root).ok();
    }
}
