//! `vent` — a bounded, structured friction report from a worker lane.
//!
//! A vent is **recorded, not sent**: it is appended to the lane's sibling vent
//! log in the keyed harness store, and the coordinator reads it on its next
//! status pass. It mutates no work product, writes no item status and wakes
//! nobody. The six guarantees:
//!
//! 1. no reward for venting (the acknowledgement is fixed; no praise, no score);
//! 2. no penalty for not venting (nothing reads the vent count);
//! 3. no effect on the lane's verdict or review (the log is advisory output);
//! 4. one vent per turn (a second call is `rate_limited` and writes nothing);
//! 5. never a substitute for `ask` (a question-shaped vent is refused, and the
//!    tool returns no answer);
//! 6. a bounded payload ([`VentPayload`]: four fields, 500 characters each).
//!
//! There is deliberately no retract operation: a vent is append-only history,
//! and the 43-vent spiral in the source post is the reason the turn bound
//! exists.

use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use agent_loop::action::ActionResult;
use telos_harness::{lane_key, repo_identity, HarnessStore, KeyedLogStore, Vent, VentPayload};

use super::ToolCtx;
use crate::types::EventKind;

/// Validated `vent` arguments: the bounded payload and nothing else.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VentRequest {
    pub payload: VentPayload,
}

impl VentRequest {
    /// Parse the tool arguments. The payload rules are the store's
    /// ([`VentPayload::parse`]); the one rule added here is guarantee 5: a vent
    /// that is shaped like a question is refused with the pointer to `ask`,
    /// because a vent returns no answer.
    pub fn parse(args: &serde_json::Value) -> Result<Self, String> {
        let payload = VentPayload::parse(args)?;
        if payload
            .entries()
            .any(|(_, text)| looks_like_a_question(text))
        {
            return Err(
                "vent is not a question: it returns no answer and wakes nobody. If you need an \
                 answer to proceed, use `worker ask` / `orca orchestration ask`; vent only \
                 friction that needs no answer."
                    .into(),
            );
        }
        Ok(Self { payload })
    }
}

/// Whether one vent field reads as a question rather than a friction note.
///
/// Deliberately narrow: only a TRUE interrogative is refused - a clause that
/// ends with `?`, or one carrying an explicit request stem (`should i`,
/// `can you`, `may i`). A leading interrogative word is NOT enough, because a
/// vent that opens with a negation or a quoted error ("is not a directory",
/// "can not open the socket", "Is a directory (os error 21)") is a report, not
/// a question, and refusing it would send the lane to `ask` about friction
/// that has no question in it.
pub fn looks_like_a_question(text: &str) -> bool {
    let trimmed = text.trim();
    if trimmed.ends_with('?') {
        return true;
    }
    let lower = trimmed.to_ascii_lowercase();
    const STEMS: &[&str] = &["should i ", "can you ", "may i "];
    STEMS.iter().any(|stem| lower.contains(stem))
}

fn failed(error: String) -> (ActionResult, Option<EventKind>) {
    (
        ActionResult {
            ok: false,
            data: String::new(),
            error: Some(error),
        },
        None,
    )
}

/// Run one validated vent: the turn bound, then one append.
pub fn run(req: &VentRequest, ctx: &ToolCtx) -> (ActionResult, Option<EventKind>) {
    // One canonical key: the fleet task id the status pass looks up, else the
    // session id. Both the write and the read spell it through `lane_key`.
    //
    // Where the task id comes from, most authoritative first: the launch record
    // the worker spawn wrote for this work directory (no environment needed),
    // the launch environment (`TELOS_TASK_ID`), then the session id. A record
    // is a fact about this lane; the environment can be shared or absent.
    let launch = telos_harness::launch::read(ctx.vent.dir, ctx.work_dir);
    let task = launch
        .as_ref()
        .map(|record| record.task_id.as_str())
        .or(ctx.vent.task_id);
    let key = lane_key(repo_identity(ctx.work_dir), task, ctx.vent.session_id);
    let store = KeyedLogStore::new(ctx.vent.dir);

    // Guarantee 4. The check is durable (it reads the log, not a field of this
    // process), and it is per session as well as per turn: turn numbers restart
    // at 0 in a new session, and an old session's vent must not bound a new one.
    let existing = match store.vents(&key) {
        Ok(vents) => vents,
        Err(error) => return failed(format!("vent store unreadable: {error}")),
    };
    if existing
        .iter()
        .any(|vent| vent.turn == ctx.vent.turn && vent.session_id == ctx.vent.session_id)
    {
        return failed(format!(
            "rate_limited: one vent per turn; turn {} already vented. The earlier vent stands \
             and is never retracted.",
            ctx.vent.turn
        ));
    }

    let ts = telos_harness::store::now_unix();
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let vent = Vent {
        id: format!("vent-{}-{}-{nanos}", ctx.vent.session_id, ctx.vent.turn),
        ts,
        task_id: task.map(str::to_string),
        dispatch_id: launch
            .as_ref()
            .and_then(|record| record.dispatch_id.clone())
            .or_else(|| {
                std::env::var("ORCA_DISPATCH_ID")
                    .ok()
                    .filter(|id| !id.trim().is_empty())
            }),
        session_id: ctx.vent.session_id.to_string(),
        agent: ctx.vent.agent.to_string(),
        turn: ctx.vent.turn,
        payload: req.payload.clone(),
        transcript_path: Some(ctx.vent.transcript_path.display().to_string()),
    };
    let sink = key.vents_log_path(ctx.vent.dir);
    match store.append_vent(&key, vent.clone()) {
        // Guarantee 1: a fixed acknowledgement carrying the id and the sink.
        // Never advice, never a score, never an answer, never praise.
        Ok(_) => (
            ActionResult {
                ok: true,
                data: format!("vent recorded: {} (sink: {})", vent.id, sink.display()),
                error: None,
            },
            None,
        ),
        Err(error) => failed(format!("vent not recorded: {error}")),
    }
}

/// True when `path` is the vent sink for any key under `dir` — the property
/// the "absent from the work product" test reads.
pub fn is_vent_sink(dir: &Path, path: &Path) -> bool {
    path.starts_with(dir)
        && path
            .file_name()
            .and_then(|name| name.to_str())
            .is_some_and(|name| name.ends_with(".vents.log"))
}
