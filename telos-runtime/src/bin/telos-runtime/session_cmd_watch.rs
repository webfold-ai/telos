//! `telos-runtime session watch` — follow one session's record live, one typed row per event.
//!
//! `session events --after N` is the incremental read and `session status` is the
//! snapshot; this is the tail. It re-reads the record through the reader every other
//! verb on this surface uses ([`Session::identified`] → [`crate::verify_record`], so
//! every row it prints passed the replay and digest-chain check `telos-runtime resume`
//! verifies) and prints what the log gained since the previous read. No second reader
//! and no byte-offset tailing: `telos-runtime trace watch` offsets a raw log because a
//! monitor is started before its run exists, while here the session id must NAME the
//! record.
//!
//! **The cursor is the row index `session events --after` uses** ([`super::rows_after`]),
//! so a watch and an `events` read interleave on one log without repeating a row. A
//! record that SHRINKS under the cursor is refused by name: its tail was replaced, and
//! a watch must not print one record's rows under another record's identity.
//!
//! **Terminal** is the record's own `session_finished` row or the `closed.json` mark
//! `session close` writes — never a finished TURN, which a session emits once per turn
//! and `send` follows with the next one. SIGINT ends the watch on [`exit::CANCELLED`]
//! (130), the code a signalled exit already carries; the rows printed stay on stdout.
//!
//! `--json` prints the record's own row per line — the shape `session events` prints,
//! `index` included, so a consumer resumes with `--after <index>`. The default prints
//! one typed line per row: the record's type tag and the payload fields that row
//! carries, keyed by the field names the log itself writes.

use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use super::{print_indexed, refusal, rows_after, usage, Flags, Refused, Session};
use telos_agent::types::{exit, Event, EventKind};
use serde_json::Value;

/// How often the record is re-read while nothing new has arrived: the same 120 ms
/// `telos-runtime trace watch` polls at, so both live tails in this CLI wake on one period.
const POLL_MS: u64 = 120;

/// A payload value longer than this is cut, so one row stays one line.
const VALUE_CHARS: usize = 120;

/// The payload fields a typed row carries, in the order they are printed: who acted
/// (turn, call, tool, target), what happened (state, ok, outcome, reason, error) and
/// what was said (content, args). They are the record's OWN field names, so a row
/// names its fields as the log writes them rather than through a second list this file
/// would have to keep in step with the schemas.
const FIELDS: &[&str] = &[
    "turn", "turns", "call_id", "name", "target", "state", "ok", "outcome", "reason", "error",
    "content", "args",
];

/// One read of the record: the rows past the cursor, and whether the session is over.
#[derive(Debug)]
struct Poll {
    new: Vec<(u64, Event)>,
    total: usize,
    terminal: bool,
}

/// The rows the record has gained since `cursor`, and whether the session has reached
/// a terminal state. Pure over the replayed record, the cursor and the close mark, so
/// the loop in [`watch_verb`] is the only thing that waits on anything. A record
/// shorter than the cursor is refused: its tail was replaced under this watch.
fn poll(events: &[Event], cursor: usize, closed: bool, record: &Path) -> Result<Poll, Refused> {
    if events.len() < cursor {
        return Err(Refused::new(format!(
            "{} shrank from {cursor} to {} rows: its tail was replaced, so a watch cannot continue",
            record.display(),
            events.len()
        )));
    }
    Ok(Poll {
        new: rows_after(events, cursor as u64),
        total: events.len(),
        terminal: finished(events) || closed,
    })
}

/// The record's own terminal row. A finished turn is NOT terminal: a session runs many
/// turns and `send` admits the next one, so stopping there would end the watch before
/// the session ended.
fn finished(events: &[Event]) -> bool {
    events
        .iter()
        .any(|event| matches!(event.kind, EventKind::SessionFinished(_)))
}

/// One row as the operator reads it: the cursor `session events --after` resumes from,
/// the record's own type tag, and the payload fields that row carries.
fn typed_line(index: u64, event: &Event) -> String {
    let mut line = format!("[{index:>5}] {}", event.kind.tag());
    let Ok(value) = serde_json::to_value(event) else {
        return line;
    };
    for key in FIELDS {
        let Some(field) = value.get(*key) else {
            continue;
        };
        let Some(text) = field_text(field) else {
            continue;
        };
        line.push_str(&format!("  {key}={text}"));
    }
    line
}

/// A payload value as one token: a number and a bool print bare, a string is quoted so
/// a space inside it cannot read as another field, and a structure prints as its own
/// compact JSON — which is already one line, because a JSON string escapes its
/// newlines. `None` is null, which this surface does not render.
fn field_text(field: &Value) -> Option<String> {
    match field {
        Value::Number(number) => Some(number.to_string()),
        Value::Bool(flag) => Some(flag.to_string()),
        Value::Object(_) | Value::Array(_) => Some(cut(
            &serde_json::to_string(field).unwrap_or_default(),
            false,
        )),
        Value::String(text) => Some(cut(text, true)),
        Value::Null => None,
    }
}

/// `text` as one line of at most [`VALUE_CHARS`] characters, flattened and marked with
/// `…` when it was cut, and quoted when it carries spaces a reader must not split.
fn cut(text: &str, quote: bool) -> String {
    let mut line: String = text
        .chars()
        .take(VALUE_CHARS)
        .map(|c| if c == '\n' || c == '\r' { ' ' } else { c })
        .collect();
    if text.chars().nth(VALUE_CHARS).is_some() {
        line.push('…');
    }
    if quote {
        format!("{line:?}")
    } else {
        line
    }
}

/// `telos-runtime session watch ID [--work DIR] [--json]` — follow one session's record until
/// it finishes. The backlog is `session events --after <index>`, so this prints only
/// what arrives after it starts.
pub(super) fn watch_verb(args: &[String]) -> i32 {
    let flags = match Flags::parse(args, &["--work"], &["--json"]) {
        Ok(f) => f,
        Err(message) => return usage(message),
    };
    let id = match flags.id() {
        Ok(id) => id,
        Err(message) => return usage(message),
    };
    let json = flags.is_set("--json");
    // Located, verified and bound to THIS id before the first wait: an unknown session
    // refuses by name (exit 3) instead of following a record that may never appear.
    let (session, events) = match Session::resolved(flags.value("--work").unwrap_or("."), &id) {
        Ok(pair) => pair,
        Err(r) => return refusal(r),
    };
    let mut cursor = events.len();
    eprintln!(
        "telos-runtime: watching session {} from row {cursor} ({})",
        session.id,
        session.events.display()
    );
    let stop = Arc::new(AtomicBool::new(false));
    let _sigint = signal_hook::flag::register(signal_hook::consts::SIGINT, Arc::clone(&stop));
    loop {
        let (_, events) = match session.identified() {
            Ok(pair) => pair,
            Err(r) => return refusal(r),
        };
        let read = match poll(&events, cursor, session.closed.is_file(), &session.events) {
            Ok(read) => read,
            Err(r) => return refusal(r),
        };
        for (index, event) in &read.new {
            if json {
                if let Err(e) = print_indexed(*index, event) {
                    eprintln!("telos-runtime: serialize event row: {e}");
                    return exit::FAILURE;
                }
            } else {
                println!("{}", typed_line(*index, event));
            }
        }
        cursor = read.total;
        if read.terminal {
            eprintln!(
                "telos-runtime: session {} reached a terminal state at row {cursor}",
                session.id
            );
            return exit::OK;
        }
        if stop.load(Ordering::Relaxed) {
            eprintln!("telos-runtime: watch interrupted at row {cursor}");
            return exit::CANCELLED;
        }
        std::thread::sleep(std::time::Duration::from_millis(POLL_MS));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::session_cmd::EXIT_REFUSED;
    use telos_agent::types::{SessionFinished, SessionOutcome, ToolCallRequested};
    use serde_json::json;

    fn argv(args: &[&str]) -> Vec<String> {
        args.iter().map(|arg| (*arg).to_string()).collect()
    }
    fn asked(call_id: &str) -> Event {
        Event::new(
            0,
            EventKind::ToolCallRequested(ToolCallRequested {
                turn: 1,
                call_id: call_id.into(),
                name: "write".into(),
                args: json!({"path": "greeting.txt"}),
            }),
        )
    }
    fn turn_finished(last: &Event) -> Event {
        Event::new(
            last.seq + 1,
            EventKind::TurnFinished(telos_agent::types::TurnFinished {
                turn: 1,
                reason: telos_agent::types::TurnFinish::Complete,
            }),
        )
    }
    fn session_finished(events: &[Event]) -> Event {
        Event::new(
            events.len() as u64,
            EventKind::SessionFinished(SessionFinished {
                turns: 1,
                outcome: SessionOutcome::Complete,
            }),
        )
    }
    fn indices(read: &Poll) -> Vec<u64> {
        read.new.iter().map(|(index, _)| *index).collect()
    }
    /// The cursor contract and the falsifiable control: each poll prints STRICTLY the
    /// rows past the cursor, so no row is printed twice and a poll after the terminal
    /// row prints nothing. Making the filter `skip(0)` reddens the second poll; making
    /// `finished` accept `turn_finished` reddens the fourth — a watch must not end one
    /// turn before the session ends.
    #[test]
    fn each_row_is_printed_once_and_only_the_session_ends_the_watch() {
        let record = Path::new("sessions/s-1/events.jsonl");
        let first = vec![asked("a"), asked("b")];
        let read = poll(&first, 0, false, record).expect("a readable record");
        assert_eq!(indices(&read), vec![1, 2], "a watch from row 0 sees both");
        assert!(
            !read.terminal,
            "two asked calls have not finished the session"
        );

        let mut grown = first.clone();
        grown.push(turn_finished(&first[1]));
        let read = poll(&grown, 2, false, record).expect("the record grew");
        assert_eq!(
            indices(&read),
            vec![3],
            "the second poll prints only what arrived, never a repeat"
        );
        assert!(
            !read.terminal,
            "a finished TURN is not the end of the session: send admits the next one"
        );

        let mut ended = grown.clone();
        ended.push(session_finished(&grown));
        let read = poll(&ended, 3, false, record).expect("the session finished");
        assert_eq!(indices(&read), vec![4]);
        assert!(read.terminal, "session_finished ends the watch");
        let read = poll(&ended, 4, false, record).expect("the terminal row was printed");
        assert!(
            indices(&read).is_empty() && read.terminal,
            "the terminal row is printed once and the watch stays ended"
        );
        // A closed session with nothing left to print is terminal too: `session close`
        // ends the conversation without appending a row.
        let read = poll(&ended, 4, true, record).expect("a closed marker");
        assert!(read.terminal);
    }
    /// A record that shrank under the cursor is refused by name, with the row counts
    /// that disagree: continuing would print a replaced tail under the old identity.
    #[test]
    fn a_record_that_shrank_is_refused_by_name() {
        let record = Path::new("sessions/s-1/events.jsonl");
        let refused = poll(&[asked("a")], 4, false, record).expect_err("a replaced tail");
        let message = refused.to_string();
        assert!(
            message.contains("shrank from 4 to 1")
                && message.contains(&record.display().to_string()),
            "the refusal names the record and both counts: {message}"
        );
    }
    /// The typed row carries the record's own tag and the record's own field NAMES, so
    /// the row reads as the log writes and cannot drift from it through a second
    /// vocabulary. The keys are derived from the event, not hand-listed: a label map
    /// (`call_id` printed as `call`) reddens the key assertion, and dropping the tag,
    /// a field or the cursor reddens the rest.
    #[test]
    fn a_typed_row_names_its_type_and_its_call() {
        let event = asked("call_0");
        let line = typed_line(7, &event);
        assert!(line.starts_with("[    7] tool_call_requested"), "{line}");
        let value = serde_json::to_value(&event).expect("the record row serializes");
        let expected: Vec<&str> = FIELDS
            .iter()
            .copied()
            .filter(|key| value.get(*key).is_some())
            .collect();
        let (_, body) = line
            .split_once("] ")
            .expect("the row opens with the cursor");
        let keys: Vec<&str> = body
            .split_whitespace()
            .filter_map(|token| token.split_once('=').map(|(key, _)| key))
            .collect();
        assert_eq!(
            keys, expected,
            "the row is keyed by the record's own field names, in FIELDS order"
        );
        for field in ["turn=1", r#"call_id="call_0""#, r#"name="write""#] {
            assert!(line.contains(field), "{field} missing from {line}");
        }
        assert!(
            line.contains(r#"args={"path":"greeting.txt"}"#),
            "the row names what was asked for: {line}"
        );
        assert!(!line.contains('\n'), "one row is one line: {line}");
    }
    /// A long payload is cut, not wrapped: an assistant row stays one line whatever the
    /// model said, the cut is marked rather than silent, and a newline inside the value
    /// is flattened instead of splitting the row.
    #[test]
    fn a_long_payload_is_cut_to_one_line() {
        let event = Event::new(
            1,
            EventKind::AssistantMessage(telos_agent::types::AssistantMessage {
                turn: 1,
                content: format!("first\nsecond {}", "x".repeat(VALUE_CHARS * 2)),
                reasoning: None,
            }),
        );
        let line = typed_line(2, &event);
        assert!(!line.contains('\n'), "{line}");
        assert!(line.contains('…'), "a cut value is marked: {line}");
        assert!(
            line.contains(r#"content="first second x"#),
            "the newline is flattened, not dropped: {line}"
        );
        assert!(
            line.chars().count() < VALUE_CHARS + 80,
            "the content is cut to one line: {}",
            line.chars().count()
        );
    }
    /// The refusal the gate names: an unknown session id refuses by name, with a
    /// non-zero exit, and waits for nothing. `watch` on a record that does not exist
    /// is a typo, not a watch that will eventually find it.
    #[test]
    fn an_unknown_session_id_refuses_by_name() {
        let absent = std::env::temp_dir().join(format!(
            "intent-session-watch-absent-{}",
            std::process::id()
        ));
        let work = absent.to_str().expect("utf8 work dir").to_string();
        let refused = match Session::resolved(&work, "s-absent") {
            Err(r) => r,
            Ok(_) => panic!("a session with no record must not resolve"),
        };
        assert!(
            refused.to_string().contains("s-absent"),
            "the refusal names the id: {refused}"
        );
        assert_eq!(
            watch_verb(&argv(&["s-absent", "--work", work.as_str()])),
            EXIT_REFUSED,
            "an unknown session exits 3 and prints no rows"
        );
    }
}
