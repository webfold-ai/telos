//! The locked session close verb.
use super::*;

/// `session close ID` — end the conversation: the record is verified, its fold hash
pub(super) fn close_verb(args: &[String]) -> i32 {
    let flags = match Flags::parse(args, &["--work"], &["--json"]) {
        Ok(f) => f,
        Err(message) => return usage(message),
    };
    let id = match flags.id() {
        Ok(id) => id,
        Err(message) => return usage(message),
    };
    let session = match Session::locate(flags.value("--work").unwrap_or("."), &id) {
        Ok(session) => session,
        Err(r) => return refusal(r),
    };
    let Some(dir) = session.events.parent() else {
        return refusal(Refused::new("session record has no parent".to_string()));
    };
    let _writer = match telos_runtime::session_writer::SessionWriter::take(dir) {
        Ok(writer) => writer,
        Err(error) => return refusal(Refused::new(error)),
    };
    if session.closed.is_file() {
        return refusal(Refused::new(format!(
            "session {} is already closed",
            session.id
        )));
    }
    let (record, events) = match session.identified() {
        Ok(pair) => pair,
        Err(r) => return refusal(r),
    };
    let fold = record.recovered;
    let row = json!({
        "session": session.id,
        "closed_ms": now_ms(),
        "events": events.len(),
        "inputs": fold.fold.acked.len(),
        "pending_claims": fold.fold.pending.len(),
        "fold": fold.fold_hash,
        "events_path": session.events.display().to_string(),
    });
    if let Err(e) = write_json(&session.closed, &row) {
        eprintln!("telos-runtime: write {}: {e}", session.closed.display());
        return exit::FAILURE;
    }
    if flags.is_set("--json") {
        return print_json(&row);
    }
    println!(
        "closed: session={} events={} inputs={} pending={} fold={}",
        session.id,
        events.len(),
        fold.fold.acked.len(),
        fold.fold.pending.len(),
        fold.fold_hash,
    );
    exit::OK
}
