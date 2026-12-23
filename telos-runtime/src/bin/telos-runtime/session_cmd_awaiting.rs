//! The decision record of a headless `telos-runtime session`: the pending call a
//! `ToolCallRequested` row leaves owed, the answers bound to it, and the durable
//! awaiting row W47/T3 suspends on. Split out of `session_cmd.rs` at the 1200-line
//! per-file cap and declared there as
//! `#[path = "session_cmd_awaiting.rs"] mod awaiting;`, so `super` resolves to the
//! session module and no other path changes.
//!
//! Two records, and the split between them is the point. `events.jsonl` is the
//! session record: one `tool_call_requested` per asked call and one result per
//! call, so an asked call whose result was a refusal still owes its decision.
//! `awaiting.json` is this surface's own projection of the IL4/A1
//! [`PendingRequest`](telos_agent::host::PendingRequest) — request id, command,
//! working directory, rule and grant scope — written while the channel is
//! suspended and durable, so a second process (and a restart of the first) reads
//! what the suspended one is holding. Where the two disagree the RECORD wins:
//! [`read_awaiting`] returns nothing for a call the record no longer shows as
//! pending, so a settled question can never be read as a suspension.
//!
//! The waiting itself is in `telos-agent`'s operator channel (W47/T3); this file
//! is the surface: [`answer_source`] is the channel's answer source — it records
//! the awaiting row and reads the answers file on every poll, which is how an
//! answer written by another process resumes a dispatch suspended in this one.

use telos_agent::host::OperatorVerdict;
use telos_agent::host::{Outcome, PendingRequest};
use telos_agent::seam::GrantWindow;
use telos_agent::types::{Event, EventKind};
use serde_json::{json, Value};

use super::{now_ms, write_json, Refused, Session};

/// The asked call a decision is still owed on: the identity an answer is refused
/// against, read from the record.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct PendingCall {
    pub(super) call_id: String,
    pub(super) turn: u64,
    pub(super) name: String,
    pub(super) target: String,
}

/// The pending decision of a record: the NEWEST asked call, and only when no
/// successful result settled it. A refused call is still pending — the decision
/// it owed was never made — so `session answer` can still resolve it after the
/// refusal. Pure over the record.
pub(super) fn pending_call(events: &[Event]) -> Option<PendingCall> {
    let mut asked: Option<PendingCall> = None;
    let mut settled = false;
    for event in events {
        match &event.kind {
            EventKind::ToolCallRequested(call) => {
                settled = false;
                asked = Some(PendingCall {
                    call_id: call.call_id.clone(),
                    turn: call.turn,
                    name: call.name.clone(),
                    target: telos_agent::seam::target_of(&call.name, &call.args),
                });
            }
            EventKind::ToolResultAppended(result)
                if asked.as_ref().is_some_and(|c| c.call_id == result.call_id) =>
            {
                settled = result.ok;
            }
            _ => {}
        }
    }
    asked.filter(|_| !settled)
}

/// One answer, bound to the `call_id` it was authorised against. Nothing but
/// `session answer` writes this file.
pub(super) fn answer_row(
    call: &PendingCall,
    allow: bool,
    window: Option<u64>,
    reason: Option<&str>,
) -> Value {
    json!({
        "call_id": call.call_id,
        "target": call.target,
        "verdict": if allow { "allow" } else { "deny" },
        "window": window,
        "reason": reason,
        "at_ms": now_ms(),
    })
}

/// Append one answer and flush it: an answer a waiting `send` cannot see is not
/// an answer.
pub(super) fn append_answer(session: &Session, row: &Value) -> std::io::Result<()> {
    use std::io::Write as _;
    let mut file = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&session.answers)?;
    writeln!(file, "{}", serde_json::to_string(row)?)?;
    file.flush()?;
    file.sync_all()
}

/// The answer bound to `call_id`, or `None` when the operator has not answered it.
/// A line this build cannot parse is refused by its own path and line, so a
/// half-written answer is never read as a verdict.
pub(super) fn answer_for(session: &Session, call_id: &str) -> Result<Option<Value>, Refused> {
    let Ok(text) = std::fs::read_to_string(&session.answers) else {
        return Ok(None);
    };
    let mut found = None;
    for (index, line) in text.lines().enumerate() {
        if line.trim().is_empty() {
            continue;
        }
        let row = serde_json::from_str::<Value>(line).map_err(|e| {
            Refused::new(format!(
                "{} line {}: {e}",
                session.answers.display(),
                index + 1
            ))
        })?;
        if row.get("call_id").and_then(Value::as_str) == Some(call_id) {
            found = Some(row);
        }
    }
    Ok(found)
}

/// The verdict one answer row carries. A zero-turn window grants nothing, so the
/// call is allowed for itself alone rather than granted a window that cannot
/// exist; a refusal carries the operator's own reason.
pub(super) fn verdict_of(row: &Value) -> OperatorVerdict {
    let target = row
        .get("target")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let grant = row.get("window").and_then(Value::as_u64).and_then(|turns| {
        GrantWindow::new(target, turns).map(|window| OperatorVerdict::Grant { window })
    });
    if row.get("verdict").and_then(Value::as_str) == Some("allow") {
        grant.unwrap_or_else(|| OperatorVerdict::Allow {
            target: target.to_string(),
        })
    } else {
        OperatorVerdict::Deny(
            row.get("reason")
                .and_then(Value::as_str)
                .unwrap_or("denied by the operator")
                .to_string(),
        )
    }
}

/// Submit the operator's answer for one asked call to the session's channel. The
/// verdict is bound to the exact call, so it authorises that call and no other.
/// `Ok(false)` means nobody has answered it yet.
pub(super) fn submit_answer(
    host: &telos_agent::SessionHost,
    session: &Session,
    call: &PendingCall,
) -> Result<bool, Refused> {
    let Some(row) = answer_for(session, &call.call_id)? else {
        return Ok(false);
    };
    host.submit_verdict_for_call(verdict_of(&row), call.call_id.clone());
    Ok(true)
}

/// The IL4/A1 question as this surface records it: the request id, the exact
/// command, the working directory, the rule that fired and the scope a grant
/// could take. Pure over the question.
pub(super) fn awaiting_row(request: &PendingRequest) -> Value {
    json!({
        "request_id": request.request_id(),
        "call_id": request.call_id(),
        "turn": request.turn(),
        "name": request.name(),
        "command": request.command(),
        "cwd": request.work_dir().display().to_string(),
        "rule": request.rule(),
        "scope": request.scope().describe(),
        "grant_available": request.grant_available(),
        "at_ms": now_ms(),
    })
}

/// Record the suspended question durably, so it outlives the process holding it.
/// A failure is a diagnostic, not a silent loss: the channel is still suspended
/// in memory and the record still shows the asked call.
pub(super) fn write_awaiting(session: &Session, request: &PendingRequest) {
    if let Err(e) = write_json(&session.awaiting, &awaiting_row(request)) {
        eprintln!(
            "telos-runtime: write {}: {e} (the awaiting row is advisory)",
            session.awaiting.display()
        );
    }
}

/// The durable awaiting row, but only while the RECORD still shows the call it
/// names. The record is authoritative: a row whose call has since settled is not
/// a suspension, and neither is one for a call the record never asked.
pub(super) fn read_awaiting(session: &Session, pending: Option<&PendingCall>) -> Option<Value> {
    let row = std::fs::read_to_string(&session.awaiting)
        .ok()
        .and_then(|text| serde_json::from_str::<Value>(&text).ok())?;
    let call_id = row.get("call_id")?.as_str()?;
    match pending {
        Some(call) if call.call_id == call_id => Some(row),
        _ => None,
    }
}

/// Forget the awaiting row: the question settled, so the suspension is over.
pub(super) fn clear_awaiting(session: &Session) {
    match std::fs::remove_file(&session.awaiting) {
        Ok(()) => {}
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => eprintln!("telos-runtime: remove {}: {e}", session.awaiting.display()),
    }
}

/// The channel's answer source for one session: on every poll while a call is
/// suspended it records the question durably and reads the answers file for the
/// call being asked. The row it returns is bound to that `call_id`, so an answer
/// written for another call is not consumed here (the channel refuses the
/// mismatch naming both ids).
///
/// An unreadable or half-written answers file is not an answer: the wait keeps
/// polling, and if it runs out the channel refuses naming the timeout.
#[allow(clippy::type_complexity, reason = "the channel's answer-source shape")]
pub(super) fn answer_source(
    session: Session,
) -> Box<dyn FnMut(&PendingRequest) -> Option<OperatorVerdict> + Send> {
    Box::new(move |request: &PendingRequest| {
        write_awaiting(&session, request);
        match answer_for(&session, request.call_id()) {
            Ok(Some(row)) => Some(verdict_of(&row)),
            _ => None,
        }
    })
}

/// The decision this turn left owed, read from the operator channel's OWN settled
/// decisions (`IL4/A1` `DecidedBy::NoAnswer` — the absent verdict, never a human's
/// refusal), cross-checked against the record's pending call. The reason travels
/// with it, so a surface can print `timeout` rather than say only that a decision
/// is owed.
pub(super) fn awaiting_decision(host: &telos_agent::SessionHost) -> Option<(PendingCall, String)> {
    let events = host.events().to_vec();
    let (call_id, reason) =
        host.decisions()
            .into_iter()
            .rev()
            .find_map(|decision| match decision.outcome() {
                Outcome::Denied {
                    decided_by: telos_agent::host::DecidedBy::NoAnswer,
                    reason,
                } => Some((decision.call_id().to_string(), reason.clone())),
                _ => None,
            })?;
    let call = pending_call(&events).filter(|call| call.call_id == call_id)?;
    Some((call, reason))
}

#[cfg(test)]
mod tests {
    use super::*;
    use telos_agent::approvals::ApprovalRequest;
    use telos_agent::host::GrantAvailability;
    use std::sync::atomic::{AtomicU64, Ordering};

    static N: AtomicU64 = AtomicU64::new(0);

    struct Dir(std::path::PathBuf);
    impl Drop for Dir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn workdir(label: &str) -> Dir {
        let n = N.fetch_add(1, Ordering::Relaxed);
        let p = std::env::temp_dir().join(format!(
            "intent-session-awaiting-{label}-{}-{n}",
            std::process::id()
        ));
        std::fs::create_dir_all(&p).unwrap();
        Dir(p)
    }

    fn question(command: &str, turn: u64) -> PendingRequest {
        PendingRequest::new(
            &ApprovalRequest {
                turn,
                call_id: "call_write".into(),
                name: "write".into(),
                args: json!({"path": command, "content": "x"}),
                rule: "guarded: write mutates state and needs an approval verdict".into(),
                requirement: telos_agent::approvals::HumanRequirement::Any,
            },
            std::path::Path::new("/work/repo"),
            GrantAvailability::Unavailable {
                reason: "the project offers no window",
            },
        )
    }

    fn pending_for(request: &PendingRequest) -> PendingCall {
        PendingCall {
            call_id: request.call_id().to_string(),
            turn: request.turn(),
            name: request.name().to_string(),
            target: request.command().to_string(),
        }
    }

    /// W47/T3: the durable awaiting row carries the IL4/A1 question whole — the
    /// request id, the exact command, the working directory, the rule and the
    /// grant scope — and it survives a process restart, because a second process
    /// locates the session and reads the same row with nothing carried over in
    /// memory.
    #[test]
    fn the_awaiting_record_carries_the_question_and_survives_a_restart() {
        let dir = workdir("row");
        let session = Session::locate(&dir.0.display().to_string(), "s-test").unwrap();
        let request = question("secret.txt", 4);

        write_awaiting(&session, &request);
        assert!(
            session.awaiting.is_file(),
            "the awaiting row is on disk at {}",
            session.awaiting.display()
        );

        // A second process: locate again from the path alone and read.
        let later = Session::locate(&dir.0.display().to_string(), "s-test").unwrap();
        let row = read_awaiting(&later, Some(&pending_for(&request)))
            .expect("the awaiting row is readable after the restart");
        assert_eq!(row["request_id"], "apr-call_write-4", "{row}");
        assert_eq!(row["call_id"], "call_write", "{row}");
        assert_eq!(row["turn"], 4, "{row}");
        assert_eq!(row["name"], "write", "{row}");
        assert_eq!(row["command"], "write secret.txt", "{row}");
        assert_eq!(row["cwd"], "/work/repo", "{row}");
        assert!(
            row["rule"].as_str().unwrap().contains("guarded"),
            "the rule that fired: {row}"
        );
        assert!(
            row["scope"]
                .as_str()
                .unwrap()
                .starts_with("grant unavailable"),
            "no window is offered, so the row says so: {row}"
        );
        assert_eq!(row["grant_available"], false, "{row}");
        assert!(
            row["at_ms"].as_u64().unwrap() > 0,
            "the row is dated: {row}"
        );

        clear_awaiting(&later);
        assert!(!later.awaiting.is_file(), "a settled question is forgotten");
    }

    /// The record is authoritative: a row whose call the record no longer shows as
    /// pending is not read as a suspension — neither after that call settled
    /// successfully nor when the row names a call the record never asked.
    #[test]
    fn an_awaiting_row_the_record_has_settled_is_not_a_suspension() {
        let dir = workdir("settled");
        let session = Session::locate(&dir.0.display().to_string(), "s-test").unwrap();
        let request = question("secret.txt", 1);
        write_awaiting(&session, &request);

        assert!(
            read_awaiting(&session, None).is_none(),
            "no pending call in the record: nothing is awaiting"
        );
        let other = PendingCall {
            call_id: "call_something_else".into(),
            ..pending_for(&request)
        };
        assert!(
            read_awaiting(&session, Some(&other)).is_none(),
            "the row names another call, so the record does not corroborate it"
        );
        assert!(
            read_awaiting(&session, Some(&pending_for(&request))).is_some(),
            "the record still shows the call, so the row stands"
        );
    }

    /// The answer source answers the call it is asked about and no other: an
    /// answer written by a second process for `call_write` resumes the dispatch
    /// asking about `call_write`, and is invisible to one asking about any other
    /// call.
    #[test]
    fn the_answer_source_answers_only_the_call_it_names() {
        let dir = workdir("source");
        let session = Session::locate(&dir.0.display().to_string(), "s-test").unwrap();
        let call = PendingCall {
            call_id: "call_write".into(),
            turn: 1,
            name: "write".into(),
            target: "write secret.txt".into(),
        };
        let mut source = answer_source(session.clone());
        assert!(
            source(&question("secret.txt", 1)).is_none(),
            "nobody has answered yet"
        );

        let row = answer_row(&call, true, None, None);
        append_answer(&session, &row).unwrap();
        let asked = PendingRequest::new(
            &ApprovalRequest {
                turn: 1,
                call_id: "call_other".into(),
                name: "write".into(),
                args: json!({"path": "other.txt", "content": "x"}),
                rule: "guarded".into(),
                requirement: telos_agent::approvals::HumanRequirement::Any,
            },
            &dir.0,
            GrantAvailability::Unavailable {
                reason: "the project offers no window",
            },
        );
        assert!(
            source(&asked).is_none(),
            "the answer names call_write, not call_other"
        );
        let answered = source(&question("secret.txt", 1)).expect("the answer is for this call");
        assert_eq!(
            answered,
            OperatorVerdict::Allow {
                target: "write secret.txt".into()
            },
            "the row's verdict, bound to the asked call"
        );

        // A refusal carries the operator's own reason, which is what the model
        // reads back on the denial.
        append_answer(
            &session,
            &answer_row(
                &PendingCall {
                    call_id: "call_refused".into(),
                    ..call.clone()
                },
                false,
                None,
                Some("not this file"),
            ),
        )
        .unwrap();
        let refused = PendingRequest::new(
            &ApprovalRequest {
                turn: 2,
                call_id: "call_refused".into(),
                name: "write".into(),
                args: json!({"path": "secret.txt", "content": "x"}),
                rule: "guarded".into(),
                requirement: telos_agent::approvals::HumanRequirement::Any,
            },
            &dir.0,
            GrantAvailability::Unavailable {
                reason: "the project offers no window",
            },
        );
        assert_eq!(
            source(&refused),
            Some(OperatorVerdict::Deny("not this file".into()))
        );
    }

    /// The `--until settle` re-drive path: an answer on disk is submitted INTO the
    /// channel, bound to its own call, and reported as submitted. No answer is
    /// not a submission — the wait then decides, and a wait that runs out refuses
    /// by name rather than inventing a verdict.
    #[test]
    fn a_submitted_answer_reaches_the_channel_bound_to_its_call() {
        let dir = workdir("bound");
        let session = Session::locate(&dir.0.display().to_string(), "s-test").unwrap();
        let host = telos_agent::SessionHost::open(
            &session.events,
            &dir.0,
            "mock/recorded",
            telos_agent::approvals::NamedMode::new(None),
            telos_agent::types::Toolset::Coding,
            "s-test",
            None,
        )
        .unwrap();
        let call = PendingCall {
            call_id: "call_write".into(),
            turn: 2,
            name: "write".into(),
            target: "write secret.txt".into(),
        };
        assert!(
            !submit_answer(&host, &session, &call).unwrap(),
            "no answer on disk is not a submission"
        );
        assert_eq!(host.pending_verdicts(), 0, "nothing was queued");

        append_answer(&session, &answer_row(&call, true, Some(2), None)).unwrap();
        assert!(
            submit_answer(&host, &session, &call).unwrap(),
            "the answer on disk is submitted"
        );
        assert_eq!(host.pending_verdicts(), 1, "one answer reached the channel");
    }
}
