//! W47/T2 — the five conversation tools: `session_open`, `session_send`,
//! `session_events`, `session_answer` and `session_status`.
//!
//! **The layout is `telos-runtime session`'s, not this surface's.** W47/T1
//! (`crates/intent-cli/src/session_cmd.rs`) landed the directory shape and this
//! file is conformed to it, so a session opened over MCP and a session opened
//! over the CLI are the same session and either surface can drive it:
//!
//! ```text
//! <work>/sessions/<id>/
//!   session.json    the launch choices (T1 writes it in `open`, reads `mock` in `send`)
//!   events.jsonl    the W04 record, through the one append seam, so its digest
//!                   chain is the chain `telos-runtime resume --last` verifies
//!   answers.jsonl   operator answers, one bound to one `call_id`
//!   state.json      the lifecycle the last writer recorded (`idle`/`running`/
//!                   `awaiting_approval`)
//!   closed.json     the close marker `telos-runtime session close` writes
//! ```
//!
//! `session_open` takes `work` (the tools' working directory, as `telos-runtime
//! session open --work` does) and answers the **leaf** id — `s-<epoch
//! seconds>-<pid>`, T1's `mint_id` shape — not a path. Every other verb takes
//! `{session_id, work}` and resolves `<work>/sessions/<session_id>`, with `work`
//! defaulting to this server's own working directory. An id is one directory
//! name: it may not be empty, contain a separator, or be `.`/`..`/a flag, which
//! is T1's `session_dir` check unchanged.
//!
//! **There is no registry here, and no in-memory channel.** T2's first draft
//! held a process-wide `HashMap<String, SessionHost>` and refused any session
//! the process had not opened (`session_not_open`). The landed CLI has no such
//! registry, so that refusal was a second store with its own lifetime, and it
//! made an MCP session unreachable from the CLI and a CLI session unreachable
//! from MCP. Instead every verb reads the record and re-opens it through
//! [`SessionHost::reopen`] for as long as it writes — T1's `reopen`, the same
//! seam `-c` / `--session` continues — and drops it. The operator channel is
//! not in the record and cannot be reconstructed from it, which is why
//! `session_send` re-opens rather than holds: a turn is driven by whoever is
//! driving it now.
//!
//! **One writer per record.** T1 runs one verb per process, so its appends are
//! serial by construction. This server is long-lived, so the appends are
//! serialised by a lock *on the record's own directory* ([`WriterLock`]): a
//! second writer is refused by name (`session_locked`, carrying the holding
//! pid) rather than allowed to interleave into the digest chain. That is the
//! whole refusal set for concurrency — `session_locked`, plus `session_closed`
//! when `closed.json` says the conversation is over. No lock is a refusal for
//! anything else. `telos-runtime session`'s own verbs do not take this lock, so an MCP
//! `session_send` concurrent with a CLI `telos-runtime session send` is serial by
//! accident rather than by rule; making T1 take the same lock is a change in
//! `crates/intent-cli`, which this file does not own.
//!
//! **What `session_answer` can and cannot reach.** The verdict is written to
//! `answers.jsonl` bound to one `call_id` — exactly what T1's `session answer`
//! writes and what `session send --until settle` submits to the channel it
//! re-opened. `session_send` ARMs that channel the way T1 does, so the ask reads
//! the answers record for the exact `call_id` it names; it does not **poll** for
//! an answer, because T1's `--answer-timeout` poll is safe in a process about to
//! exit and would refuse every other tool of a long-lived server. Without that
//! poll the loop is `approval`-shaped: a turn that stops at a decision is answered
//! `awaiting_approval`, the operator answers, and the next `session_send` settles
//! it. **Durable suspension is not this surface's, and stays out.**
//!
//! **A denied call still owes its decision, here as on the CLI.** The pending
//! computation below is T1's `pending_call` rule — a `tool_result_appended`
//! settles an asked call only when its own `ok` says the call ran — so
//! `session_status` and `telos-runtime session status` read ONE record the same way and
//! `session_answer` can resolve a call the record shows as denied. Reading a
//! refusal as a settlement is what left the documented sequence unable to reach
//! an allow, and W47/T4's case 3 is the record of it.
//!
//! **The refusal set is named, and every refusal is a tool result** — the house
//! idiom on this surface (`launch.rs`), never a panic and never an empty
//! success: `unknown_session`, `already_open`, `session_closed`,
//! `session_locked`, `call_mismatch`, `already_settled`, `no_pending_request`,
//! `session_unknown_id`, and an argument outside a tool's closed set.
//!
//! **Cost.** The two readers are one `resume` of the record each — O(bytes)
//! time, O(events) resident — and `session_events` stops at
//! [`MAX_EVENTS_BYTES`] of rendered rows. A `session_send` is the turn: one
//! write-ahead claim, one `run_session_with_prior_turns` under a wall-clock
//! deadline of [`SEND_WAIT_MS`]. No thread, no second loop.

use std::fs::OpenOptions;
use std::io::Write as _;
use std::path::{Path, PathBuf};

use telos_agent::eventlog::Resumed;
use telos_agent::host::SessionHost;
use telos_agent::types::{ApprovalMode, Event, EventKind, Toolset};
use serde_json::{json, Value};

use crate::options::Options;

/// The sessions directory under a `work`, T1's own layout: `session_dir` in
/// `crates/intent-cli/src/session_cmd.rs:235` is `<work>/sessions/<id>`.
const SESSIONS_SUBDIR: &str = "sessions";
/// The one record's file name, T1's `Session::events`.
const RECORD_NAME: &str = "events.jsonl";
/// T1's `Session::descriptor`: the launch choices `session open` writes.
const DESCRIPTOR_NAME: &str = "session.json";
/// T1's `Session::answers`: one operator verdict, bound to one `call_id`.
const ANSWERS_NAME: &str = "answers.jsonl";
/// T1's `Session::state`: the lifecycle the last writer recorded.
const STATE_NAME: &str = "state.json";
/// T1's `Session::closed`: the close marker `session close` writes.
const CLOSED_NAME: &str = "closed.json";

/// The sidecar that serialises this surface's appends over one record. Not one
/// of the five durable files: it exists only while a writer holds it, and it is
/// removed on release.
const WRITER_LOCK: &str = ".writer.lock";

/// The bound a `session_send` turn runs under, in milliseconds. Stated in the
/// catalog row and in the answer (`waited_ms`, `wait_bound_ms`), because a bound
/// a caller cannot see is not a bound. A turn still open at the bound is
/// answered with the cursor and `isError: false`, never as a failure: the claim
/// is durable and the record is readable, so the turn happened.
const SEND_WAIT_MS: u64 = 120_000;

/// The ceiling on one `session_events` answer, in bytes of rendered row. The walk
/// stops at the last whole row that fits and names the cursor to resume from, so
/// an unbounded record cannot become an unbounded answer.
const MAX_EVENTS_BYTES: usize = 64 * 1024;

/// One turn per answer, at most this many: a model that re-asks forever cannot
/// spin. T1's `MAX_REDRIVES` (`session_cmd.rs:47`), the same number for the
/// same reason.
const MAX_REDRIVES: u32 = 8;

/// The model a session records when `session_open` names no `agent` — the same
/// default `telos-runtime agent` and `telos-runtime session open` resolve.
const DEFAULT_MODEL: &str = "deepseek/deepseek-chat";

/// A mirror, not a second source: these bytes MUST equal
/// `intent_cli::drive::DEFAULT_SYSTEM_PROMPT`, or an MCP session is given a
/// prompt a CLI session is not. Copied, not imported, because `intent-cli`
/// depends on this crate's binary.
const DEFAULT_SYSTEM_PROMPT: &str = concat!(
    "You are intent, a workspace coding agent. Directory roles:\n1. Working directory: the provided tools run here and the task's deliverables are written here.\n",
    "2. Agent workspace: identity, instructions (AGENTS.md/CLAUDE.md, in the working directory, else in the home directory) and memory (.intent/memory.jsonl); read them, and write no deliverables there.\n",
    "3. Intent state: .intent/ and sessions/<id>/ hold intent's own records and configuration; never write deliverables into them.\n",
    "Prefer the smallest set of tool calls that finishes the task; when the work is done, reply with a short summary of what you did and stop calling tools."
);

/// `session_open`'s closed argument set.
const OPEN_ARGUMENTS: [&str; 4] = ["title", "agent", "mode", "work"];
/// `session_send`'s closed argument set.
const SEND_ARGUMENTS: [&str; 4] = ["session_id", "work", "text", "until"];
/// `session_events`' closed argument set.
const EVENTS_ARGUMENTS: [&str; 3] = ["session_id", "work", "after"];
/// `session_answer`'s closed argument set.
const ANSWER_ARGUMENTS: [&str; 6] = [
    "session_id",
    "work",
    "call_id",
    "decision",
    "window",
    "reason",
];
/// `session_status`' closed argument set.
const STATUS_ARGUMENTS: [&str; 2] = ["session_id", "work"];

// ---------------------------------------------------------------------------
// Arguments
// ---------------------------------------------------------------------------

/// Refuse an argument outside a tool's closed set, naming what it does take. An
/// argument this surface ignored would leave a caller believing a flag was
/// honoured (`launch.rs:80-86`).
fn closed_set(tool: &str, arguments: &Value, accepted: &[&str]) -> Result<(), String> {
    let Some(object) = arguments.as_object() else {
        return Err(format!("{tool} arguments must be a JSON object"));
    };
    for key in object.keys() {
        if !accepted.contains(&key.as_str()) {
            return Err(format!(
                "{tool} does not take `{key}`; this tool holds a conversation and does not \
                 ignore arguments it was sent (accepted: {})",
                accepted.join(", ")
            ));
        }
    }
    Ok(())
}

fn required_text(tool: &str, arguments: &Value, name: &str) -> Result<String, String> {
    let Some(value) = arguments.get(name) else {
        return Err(format!("{tool} needs `{name}`"));
    };
    let Some(text) = value.as_str() else {
        return Err(format!("{tool} `{name}` must be a string, got {value}"));
    };
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return Err(format!("{tool} `{name}` must not be empty"));
    }
    Ok(trimmed.to_string())
}

fn optional_text(tool: &str, arguments: &Value, name: &str) -> Result<Option<String>, String> {
    match arguments.get(name) {
        None | Some(Value::Null) => Ok(None),
        Some(value) => {
            let text = value
                .as_str()
                .ok_or_else(|| format!("{tool} `{name}` must be a string, got {value}"))?;
            let trimmed = text.trim();
            if trimmed.is_empty() {
                return Err(format!("{tool} `{name}` must not be empty"));
            }
            Ok(Some(trimmed.to_string()))
        }
    }
}

/// `work` as this server sees it: the argument when named, else the server's
/// own working directory. Resolved per call, because a long-lived server's
/// directory is a mutable fact and a frozen one would answer for a tree nobody
/// is in.
fn work_of(tool: &str, arguments: &Value) -> Result<PathBuf, String> {
    let named = match optional_text(tool, arguments, "work")? {
        Some(work) => PathBuf::from(work),
        None => std::env::current_dir()
            .map_err(|error| format!("{tool}: read this server's working directory: {error}"))?,
    };
    if !named.is_absolute() {
        return Err(format!(
            "{tool} `work` `{}` is not an absolute path: a session resolved against a relative \
             directory is a different tree per caller",
            named.display()
        ));
    }
    Ok(named)
}

// ---------------------------------------------------------------------------
// The session — one directory, five files
// ---------------------------------------------------------------------------

/// Everything one verb addresses, exactly T1's `Session`: the `work` (the
/// tools' working directory), the leaf `id`, and the five files under
/// `<work>/sessions/<id>`. `Clone` because the channel's answer source owns the
/// session for as long as the channel is armed — T1's `answer_source(session.clone())`.
#[derive(Clone, Debug)]
struct Session {
    id: String,
    work: PathBuf,
    dir: PathBuf,
}

impl Session {
    /// `<work>/sessions/<id>`, refusing an id that is not ONE directory name.
    /// T1's `session_dir` (`session_cmd.rs:235`) unchanged, with the refusal
    /// named: `session_unknown_id` here, a typed refusal there.
    fn locate(work: &Path, id: &str) -> Result<Self, String> {
        if id.is_empty()
            || id.contains('/')
            || id.contains('\\')
            || id == "."
            || id == ".."
            || id.starts_with('-')
        {
            return Err(format!(
                "session_unknown_id: `{id}` must be one directory name under sessions/"
            ));
        }
        Ok(Session {
            id: id.to_string(),
            work: work.to_path_buf(),
            dir: work.join(SESSIONS_SUBDIR).join(id),
        })
    }

    fn events(&self) -> PathBuf {
        self.dir.join(RECORD_NAME)
    }

    fn descriptor(&self) -> PathBuf {
        self.dir.join(DESCRIPTOR_NAME)
    }

    fn answers(&self) -> PathBuf {
        self.dir.join(ANSWERS_NAME)
    }

    fn state(&self) -> PathBuf {
        self.dir.join(STATE_NAME)
    }

    fn closed(&self) -> PathBuf {
        self.dir.join(CLOSED_NAME)
    }

    fn is_closed(&self) -> bool {
        self.closed().is_file()
    }

    /// Refuse a closed session: `session close` ends the conversation, on this
    /// surface and on the CLI alike. T1's `Session::require_open`.
    fn require_open(&self) -> Result<(), String> {
        if self.is_closed() {
            return Err(format!(
                "session_closed: session {} is closed; open another session to continue",
                self.id
            ));
        }
        Ok(())
    }

    /// The verified record, checked against the session id: replay, digest
    /// chain, and the record's own `session_started` naming this id. T1's
    /// `Session::identified`; the verify itself is
    /// `telos_agent::eventlog::resume`, which is what `verify_record` calls
    /// (`agent_cmd.rs:437`).
    fn identified(&self) -> Result<Resumed, String> {
        let record = self.events();
        if !record.is_file() {
            return Err(format!(
                "unknown_session: session {} has no record at {}",
                self.id,
                record.display()
            ));
        }
        let resumed = telos_agent::eventlog::resume(&record)
            .map_err(|error| format!("{}: {error:#}", record.display()))?;
        match telos_agent::orchestrate::tasks::session_id(&resumed.events) {
            Some(recorded) if recorded == self.id => Ok(resumed),
            Some(recorded) => Err(format!(
                "unknown_session: {} records session {recorded:?}, not {:?}",
                record.display(),
                self.id
            )),
            None => Err(format!(
                "unknown_session: {} has no session_started event to identify a session",
                record.display()
            )),
        }
    }

    /// The located session AND its verified record.
    fn resolved(tool: &str, arguments: &Value) -> Result<(Self, Resumed), String> {
        let work = work_of(tool, arguments)?;
        let id = required_text(tool, arguments, "session_id")?;
        let session = Session::locate(&work, &id)?;
        let resumed = session.identified()?;
        Ok((session, resumed))
    }

    /// The mock fixture the session was opened with, if any — read out of the
    /// descriptor T1's `open` wrote, so a session opened over the CLI with
    /// `--mock` is driven over MCP by the same recorded turns. T1's
    /// `Session::mock`.
    fn mock(&self) -> Option<String> {
        std::fs::read_to_string(self.descriptor())
            .ok()
            .and_then(|text| serde_json::from_str::<Value>(&text).ok())
            .and_then(|value| value.get("mock")?.as_str().map(str::to_string))
    }

    /// The lifecycle row the last writer recorded, or `None`. T1's
    /// `read_state` reads the same file and defaults to `idle`; this surface
    /// reports the record's own fold beside it rather than substituting a
    /// default for it.
    fn read_state(&self) -> Option<String> {
        std::fs::read_to_string(self.state())
            .ok()
            .and_then(|text| serde_json::from_str::<Value>(&text).ok())
            .and_then(|value| value.get("state")?.as_str().map(str::to_string))
    }
}

/// The id `session_open` mints: the runtime's one canonical mint,
/// [`telos_runtime::session_endpoint::mint_session_id`]. The old local shape
/// (`s-<epoch seconds>-<pid>`) collided inside one process inside one second,
/// so a long-lived server that opened two sessions in the same second refused
/// its own second session as `already_open`.
fn mint_id() -> String {
    telos_runtime::session_endpoint::mint_session_id()
}

/// Wall-clock milliseconds for a receipt, T1's `now_ms`.
fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|elapsed| elapsed.as_millis() as i64)
        .unwrap_or(0)
}

/// Write a JSON file atomically (temp + rename), so a reader never sees a
/// half-written one. T1's `write_json` (`session_cmd.rs:262`).
fn write_json(path: &Path, value: &Value) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let tmp = path.with_extension(format!("tmp.{}", std::process::id()));
    let text = serde_json::to_string_pretty(value)
        .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
    std::fs::write(&tmp, text)?;
    std::fs::rename(&tmp, path)
}

/// The lifecycle row `session_send` writes and `session_status` reads: the
/// surface's own state, not a claim about a turn that may have died. T1's
/// `write_state`; a failure here is reported and never fatal, because the
/// record is the session and this row is advisory.
fn write_state(session: &Session, state: &str, call: Option<&str>) {
    let row = json!({"state": state, "call": call, "session": session.id, "updated_ms": now_ms()});
    if let Err(error) = write_json(&session.state(), &row) {
        eprintln!(
            "telos-runtime-mcp: write {}: {error} (the state row is advisory)",
            session.state().display()
        );
    }
}

// ---------------------------------------------------------------------------
// One writer per record
// ---------------------------------------------------------------------------

/// The sidecar that serialises this surface's appends over one record. Taken
/// with `create_new`, so acquisition is atomic across processes and a second
/// writer is *refused* rather than made to wait: a server that blocked on a
/// lock would refuse every other session tool instead of this one.
#[derive(Debug)]
struct WriterLock {
    path: PathBuf,
}

impl WriterLock {
    fn take(session: &Session) -> Result<Self, String> {
        let path = session.dir.join(WRITER_LOCK);
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)
            .map_err(|_error| {
                let holder = std::fs::read_to_string(&path)
                    .ok()
                    .and_then(|text| serde_json::from_str::<Value>(&text).ok())
                    .map(|row| {
                        match (row.get("pid").and_then(Value::as_u64), row.get("since_ms")) {
                            (Some(pid), Some(since)) => {
                                format!("held by pid {pid} since {since}ms")
                            }
                            _ => "held by an unnamed writer".to_string(),
                        }
                    })
                    .unwrap_or_else(|| "held by a writer this build cannot identify".to_string());
                format!(
                    "session_locked: another writer holds {} for session {} ({holder}); a record \
                     takes one writer at a time",
                    path.display(),
                    session.id
                )
            })?;
        let row = json!({"pid": std::process::id(), "since_ms": now_ms()});
        // A lock whose holder could not write its own name is still a lock.
        let _ = file.write_all(serde_json::to_string(&row).unwrap_or_default().as_bytes());
        let _ = file.flush();
        Ok(WriterLock { path })
    }
}

impl Drop for WriterLock {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.path);
    }
}

// ---------------------------------------------------------------------------
// The fold — what a record says about a session
// ---------------------------------------------------------------------------

/// The newest asked call and whether the record settled it. T1's `PendingCall`
/// plus the settled flag, which T1 derives from `!settled` and this surface
/// needs as its own value so `already_settled` stays reachable.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Asked {
    call_id: String,
    turn: u64,
    name: String,
    /// The cut-in: the tool name plus the one argument naming the action
    /// (`seam::target_of`), the string an answer binds to.
    target: String,
    /// A result row with `ok: true` settled this call; a refusal did not, and the
    /// decision it owed is still owed. T1's rule, `session_cmd_awaiting.rs:63`.
    settled: bool,
}

/// The record's own pending decision: the newest asked call, and only when no
/// successful result settled it. T1's `pending_call` (`session_cmd_awaiting.rs:46`)
/// unchanged, on the same events: a `tool_call_requested` resets the answer, and
/// the `tool_result_appended` naming it settles it **only when its own `ok` says
/// the call ran** — a refused call still owes the decision it was asked for, so
/// `session answer` can resolve it after the refusal (`session_cmd_awaiting.rs:41-45`).
/// Both surfaces therefore read ONE record the same way, which is what makes
/// `session_answer` usable over MCP: this surface's `Fold` used to settle a call
/// on any result row, so a guarded turn that asked and was denied read as
/// `pending_call: null` here while `telos-runtime session status` named the asked call.
fn pending_call(fold: &Fold) -> Option<&Asked> {
    fold.asked.as_ref().filter(|asked| !asked.settled)
}

/// What one session's record states. Every field is read from the record or is
/// absent: this fold invents no model, turn or cost, exactly as `intent-tui`'s
/// own session fold does (`agents/session.rs:335-390`).
struct Fold {
    id: Option<String>,
    title: Option<String>,
    model: Option<String>,
    approval: Option<ApprovalMode>,
    open_turn: Option<u64>,
    finished: bool,
    turns: u64,
    events: usize,
    /// The newest asked call, from the record's own `tool_call_requested`.
    asked: Option<Asked>,
    /// Micro-USD summed over the `response` rows that carry a cost.
    spend_micro_usd: u64,
    /// `response` rows carrying no cost: counted so an absent cost reads as
    /// unknown rather than as free.
    uncosted: usize,
    /// The censor cause the record carries, when one turn was cut short.
    censored: Option<String>,
}

impl Fold {
    fn of(events: &[Event]) -> Self {
        let mut fold = Self {
            id: None,
            title: None,
            model: None,
            approval: None,
            open_turn: None,
            finished: false,
            turns: 0,
            events: events.len(),
            asked: None,
            spend_micro_usd: 0,
            uncosted: 0,
            censored: None,
        };
        for event in events {
            match &event.kind {
                EventKind::SessionStarted(started) => {
                    fold.id.get_or_insert_with(|| started.session_id.clone());
                    fold.model.get_or_insert_with(|| started.model.clone());
                    fold.approval = Some(started.approval);
                    if let Some(title) = &started.title {
                        fold.title = Some(title.clone());
                    }
                }
                EventKind::TurnStarted(turn) => {
                    fold.turns = fold.turns.max(turn.turn);
                    fold.open_turn = Some(turn.turn);
                }
                EventKind::TurnFinished(finished) if fold.open_turn == Some(finished.turn) => {
                    fold.open_turn = None;
                }
                EventKind::SessionFinished(_) => fold.finished = true,
                EventKind::ToolCallRequested(call) => {
                    fold.asked = Some(Asked {
                        call_id: call.call_id.clone(),
                        turn: call.turn,
                        name: call.name.clone(),
                        target: telos_agent::seam::target_of(&call.name, &call.args),
                        settled: false,
                    });
                }
                EventKind::ToolResultAppended(result) => {
                    // T1's `settled = result.ok` (`session_cmd_awaiting.rs:63`): a
                    // REFUSED result leaves the asked call owing its decision, so
                    // this fold names the same pending call T1 does on the same
                    // record. Reading any result as a settlement is what made
                    // `session_answer` refuse the call the session asked.
                    if let Some(asked) = fold
                        .asked
                        .as_mut()
                        .filter(|asked| asked.call_id == result.call_id)
                    {
                        asked.settled = result.ok;
                    }
                }
                EventKind::Censored(censored) => {
                    fold.censored = Some(format!("{:?}", censored.reason).to_lowercase());
                }
                EventKind::Response(response) => match response.cost.as_ref() {
                    Some(cost) => {
                        fold.spend_micro_usd =
                            fold.spend_micro_usd.saturating_add(usd_to_micro(&cost.usd));
                    }
                    None => fold.uncosted += 1,
                },
                _ => {}
            }
        }
        fold
    }

    /// `running | idle`, from the record alone: a turn opened and never closed,
    /// with no `session_finished` after it. `awaiting_approval` needs the
    /// record's own pending call and is applied by the caller.
    fn record_state(&self) -> &'static str {
        if self.open_turn.is_some() && !self.finished {
            "running"
        } else {
            "idle"
        }
    }
}

/// The `mode` a session records, as the catalog names the three.
fn mode_name(mode: ApprovalMode) -> &'static str {
    match mode {
        ApprovalMode::Sovereign => "sovereign",
        ApprovalMode::Guarded => "guarded",
        ApprovalMode::Plan => "plan",
    }
}

/// The exact micro-USD of a recorded decimal USD string, or zero for a shape
/// this build cannot read. String arithmetic, not a float: a cost is an
/// accounting fact and `0.1 + 0.2` is not one.
fn usd_to_micro(usd: &str) -> u64 {
    let text = usd.trim();
    let (whole, fraction) = match text.split_once('.') {
        Some((whole, fraction)) => (whole, fraction),
        None => (text, ""),
    };
    let Ok(whole) = whole.parse::<u64>() else {
        return 0;
    };
    // Six places is micro-USD; anything further is truncated, and the record
    // keeps its own string for the exact figure.
    let mut fraction = fraction.chars().take(6).collect::<String>();
    while fraction.len() < 6 {
        fraction.push('0');
    }
    let micros: u64 = fraction.parse().unwrap_or(0);
    whole.saturating_mul(1_000_000).saturating_add(micros)
}

/// Micro-USD in the record's own decimal shape, so a caller reads the same
/// number in the notation it was recorded in.
fn micro_to_usd(micro: u64) -> String {
    format!("{}.{:06}", micro / 1_000_000, micro % 1_000_000)
}

/// The asked call as the tool reports it. T1's `session status` `pending_call`
/// row, field for field.
fn asked_json(asked: &Asked) -> Value {
    json!({
        "call_id": asked.call_id, "turn": asked.turn,
        "name": asked.name, "target": asked.target,
    })
}

// ---------------------------------------------------------------------------
// `session_open`
// ---------------------------------------------------------------------------

/// `session_open` — mint a session id, create `<work>/sessions/<id>/`, open the
/// record and write the descriptor and the state row. T1's `open_verb`
/// (`session_cmd.rs:323`): the same six refusals in the same order, the same
/// `SessionHost::open_titled` call with the `work` as the tools' working
/// directory, the same controller-derived deployment authority every
/// production route installs (`drive.rs:264-270`), the same descriptor fields.
///
/// The configured MCP servers are bound before the first model call, exactly as
/// `drive.rs:272-288` does — T2's addition and the reason a session opened here
/// can call an MCP tool at all.
///
/// The host is **dropped**, not held: there is no registry on this surface, so a
/// later `session_send` re-opens the record through the same seam T1's
/// `reopen` uses.
pub(crate) fn session_open(
    _options: &Options,
    arguments: &Value,
) -> Result<(Value, String), String> {
    closed_set("session_open", arguments, &OPEN_ARGUMENTS)?;
    let title = optional_text("session_open", arguments, "title")?;
    let agent = optional_text("session_open", arguments, "agent")?;
    let mode = match optional_text("session_open", arguments, "mode")?.as_deref() {
        None => ApprovalMode::default(),
        Some("sovereign") => ApprovalMode::Sovereign,
        Some("guarded") => ApprovalMode::Guarded,
        Some("plan") => ApprovalMode::Plan,
        Some(other) => {
            return Err(format!(
                "session_open: unknown mode `{other}` (sovereign|guarded|plan)"
            ))
        }
    };
    let work = work_of("session_open", arguments)?;
    std::fs::create_dir_all(&work)
        .map_err(|error| format!("session_open: create {}: {error}", work.display()))?;
    let session = Session::locate(&work, &mint_id())?;
    if session.events().exists() {
        return Err(format!(
            "already_open: session {} already has a record at {}",
            session.id,
            session.events().display()
        ));
    }

    // The model is resolved BEFORE the record is opened, from the same merged
    // layer stack `telos-runtime model switch` admits against, so a role outside the
    // registry is a refusal and not a recorded `session_started` nobody can
    // drive.
    let model = match agent.as_deref() {
        None => DEFAULT_MODEL.to_string(),
        Some(role) => role_model(&work, role)?,
    };

    let record = session.events();
    std::fs::create_dir_all(&session.dir)
        .map_err(|error| format!("session_open: create {}: {error}", session.dir.display()))?;
    let mut host = SessionHost::open_titled(
        &record,
        &work,
        &model,
        telos_agent::approvals::NamedMode::new(Some(mode)),
        Toolset::Coding,
        &session.id,
        title.clone(),
        None,
    )
    .map_err(|error| format!("session_open: open {}: {error:#}", record.display()))?;
    let (deployment, authority) = telos_agent::host::DeploymentController::current()
        .map_err(|error| format!("session_open: derive deployment authority: {error}"))?;
    host.set_deployment(deployment, authority);
    let mut servers = Vec::new();
    for report in host
        .connect_mcp_configured_servers()
        .map_err(anyhow::Error::msg)
        .map_err(|error| format!("session_open: connect the MCP layer: {error:#}"))?
    {
        servers.push(json!({ "server": report.server, "tools": report.tools }));
    }
    drop(host);

    let descriptor = json!({
        "id": session.id,
        "title": title,
        "agent": agent,
        "mode": mode_name(mode),
        "model": model,
        "work": work.display().to_string(),
        "events": record.display().to_string(),
        "mock": Value::Null,
        "created_ms": now_ms(),
        "surface": "intent-mcp",
    });
    write_json(&session.descriptor(), &descriptor).map_err(|error| {
        format!(
            "session_open: write {}: {error}",
            session.descriptor().display()
        )
    })?;
    write_state(&session, "idle", None);

    let answer = json!({
        "session_id": session.id,
        "work": work.display().to_string(),
        "session_dir": session.dir.display().to_string(),
        "record_path": record.display().to_string(),
        "state": "idle",
        "title": descriptor["title"],
        "model": model,
        "mode": mode_name(mode),
        "event_cursor": 0,
        "mcp_servers": servers,
        "layout": format!(
            "{}/{SESSIONS_SUBDIR}/{id}/{{{RECORD_NAME},{DESCRIPTOR_NAME},{ANSWERS_NAME},{STATE_NAME},{CLOSED_NAME}}}",
            work.display(),
            id = session.id,
        ),
    });
    let text = format!(
        "opened {} · {} · model {model} · mode {} · 0 events",
        session.id,
        session.dir.display(),
        mode_name(mode),
    );
    Ok((answer, text))
}

/// The model a role names, through the merged config layers — the same
/// `resolve_role` `telos-runtime model switch` admits against, read from the session's
/// own work directory. A layer this build cannot parse is refused by name,
/// never skipped: fail-closed in every direction.
fn role_model(work: &Path, role: &str) -> Result<String, String> {
    let mut layers = Vec::new();
    for (id, path) in [
        (
            telos_core::settings::LayerId::Project,
            telos_core::settings::project_path(work),
        ),
        (
            telos_core::settings::LayerId::Local,
            telos_core::settings::local_path(work),
        ),
    ] {
        let Ok(text) = std::fs::read_to_string(&path) else {
            continue;
        };
        let layer = telos_core::settings::parse_layer(id, Some(&path), &text)
            .map_err(|error| format!("session_open: {}: {error}", path.display()))?;
        layers.push(layer);
    }
    let effective = telos_core::settings::merge_effective(&layers)
        .map_err(|error| format!("session_open: merge config layers: {error}"))?;
    telos_core::settings::resolve_role(&effective, role)
        .map_err(|error| format!("session_open: role `{role}`: {error}"))
}

// ---------------------------------------------------------------------------
// `session_events`
// ---------------------------------------------------------------------------

/// `session_events` — the events after a cursor, and the cursor to resume from.
///
/// **`after` is exclusive and never repeats itself.** `after: N` answers the
/// events at index `N+1…`, so a caller that feeds the returned `event_cursor`
/// back reads every event exactly once; `after` past the record's end answers an
/// empty list at the record's own last index, and `after` absent answers the
/// whole record. The same contract T1's `events --after` carries
/// (`session_cmd.rs:824`), so one cursor convention serves both surfaces.
///
/// **The answer is bounded at [`MAX_EVENTS_BYTES`] of rendered rows.** The rows
/// are the record's own JSON form, byte-identical to the JSONL lines they mirror
/// (`drive.rs:126-129`), and the walk stops at the last whole row that fits: a
/// partial row is never rendered, and `truncated` names the cursor to resume
/// from.
pub(crate) fn session_events(
    _options: &Options,
    arguments: &Value,
) -> Result<(Value, String), String> {
    closed_set("session_events", arguments, &EVENTS_ARGUMENTS)?;
    let after = match arguments.get("after") {
        None | Some(Value::Null) => None,
        Some(value) => Some(value.as_u64().ok_or_else(|| {
            format!("session_events `after` must be a non-negative event index, got {value}")
        })? as usize),
    };
    let (session, resumed) = Session::resolved("session_events", arguments)?;
    let total = resumed.events.len();
    let start = after
        .map_or(0, |cursor| cursor.saturating_add(1))
        .min(total);

    let mut rows: Vec<Value> = Vec::new();
    let mut bytes = 0usize;
    let mut cursor = start.saturating_sub(1);
    let mut truncated = false;
    for event in resumed.events.iter().skip(start) {
        let rendered = serde_json::to_value(event)
            .map_err(|error| format!("session_events: render event: {error}"))?;
        let row_bytes = serde_json::to_string(&rendered)
            .map(|line| line.len() + 1)
            .map_err(|error| format!("session_events: render event: {error}"))?;
        if !rows.is_empty() && bytes.saturating_add(row_bytes) > MAX_EVENTS_BYTES {
            truncated = true;
            break;
        }
        bytes = bytes.saturating_add(row_bytes);
        rows.push(rendered);
        cursor = start + rows.len() - 1;
    }
    let answer = json!({
        "session_id": session.id,
        "record_path": session.events().display().to_string(),
        "after": after,
        "events": rows,
        "event_cursor": cursor,
        "total_events": total,
        "truncated": truncated,
        "bytes": bytes,
        "byte_bound": MAX_EVENTS_BYTES,
        "truncation_note": format!(
            "at most {MAX_EVENTS_BYTES} bytes of rows per call; resume with `after: {cursor}`, \
             which is exclusive"
        ),
    });
    let text = format!(
        "{} event(s) after {} · cursor {cursor} of {total} · {bytes} byte(s){}",
        rows.len(),
        after.map_or_else(|| "nothing".to_string(), |cursor| cursor.to_string()),
        if truncated { " · truncated" } else { "" }
    );
    Ok((answer, text))
}

// ---------------------------------------------------------------------------
// `session_answer`
// ---------------------------------------------------------------------------

/// The answer bound to `call_id`, or `None` when the operator has not answered
/// it. T1's `answer_for` (`session_cmd.rs:491`): the LAST row for that call
/// wins, and a row this build cannot read is refused with its line number
/// rather than skipped.
fn answer_for(session: &Session, call_id: &str) -> Result<Option<Value>, String> {
    let Ok(text) = std::fs::read_to_string(session.answers()) else {
        return Ok(None);
    };
    let mut found = None;
    for (index, line) in text.lines().enumerate() {
        if line.trim().is_empty() {
            continue;
        }
        let row = serde_json::from_str::<Value>(line).map_err(|error| {
            format!(
                "{} line {}: {error}",
                session.answers().display(),
                index + 1
            )
        })?;
        if row.get("call_id").and_then(Value::as_str) == Some(call_id) {
            found = Some(row);
        }
    }
    Ok(found)
}

/// Append one answer and flush it: an answer a waiting writer cannot see is not
/// an answer. T1's `append_answer` (`session_cmd.rs:480`).
fn append_answer(session: &Session, row: &Value) -> std::io::Result<()> {
    let mut file = OpenOptions::new()
        .create(true)
        .append(true)
        .open(session.answers())?;
    writeln!(file, "{}", serde_json::to_string(row)?)?;
    file.flush()?;
    file.sync_all()
}

/// Re-open the record for append: the same seam `-c` / `--session` continues,
/// with the deployment authority every production route installs. T1's
/// `reopen` (`session_cmd.rs:620`).
fn reopen(session: &Session, mode: ApprovalMode) -> Result<SessionHost, String> {
    let mut host = SessionHost::reopen(
        &session.events(),
        &session.work,
        telos_agent::approvals::NamedMode::new(Some(mode)),
        Toolset::Coding,
        Box::new(telos_core::clock::OsClock::new()),
    )
    .map_err(|error| format!("session_send: reopen session {}: {error:#}", session.id))?;
    // INTENT-W43: a re-opened host carries no authority of its own, and every
    // dispatched call is refused for want of one. T1's `reopen` installs the
    // controller-derived pair on the same call (`session_cmd.rs:631`).
    let (deployment, authority) = telos_agent::host::DeploymentController::current()
        .map_err(|error| format!("session_send: derive deployment authority: {error:#}"))?;
    host.set_deployment(deployment, authority);
    Ok(host)
}

/// Submit the operator's recorded answer for one asked call to the channel the
/// caller re-opened, so the next ask of that same `call_id` takes it. T1's
/// `submit_answer` (`session_cmd_awaiting.rs:156`), on the same rows, and it
/// reads the row for `call.call_id` — the call the turn actually stopped at — so
/// a verdict recorded against one call is never read back for another.
///
/// **One deliberate strengthening of T1.** T1 queues with `submit_verdict`,
/// which is unbounded: whatever verdict is queued answers whatever is asked
/// next. This queues with `submit_verdict_for_call`, so the seam refuses the
/// verdict with both ids named if any other call reaches the ask first. For
/// the call the answer was written for the two are identical; the difference
/// only shows on the mismatched path, where fail-open is the wrong answer for
/// an allow.
///
/// The armed answer source reads the SAME row, so submitting it as well is not a
/// second decision and not a second allow: the channel drops a verdict it
/// consumes, so at most one of the two reaches any call — W47/T3's property
/// (`operator_channel.rs`, `await_answer`), not a rule enforced here.
fn submit_answer(host: &mut SessionHost, session: &Session, call: &Asked) -> Result<bool, String> {
    let Some(row) = answer_for(session, &call.call_id)? else {
        return Ok(false);
    };
    host.submit_verdict_for_call(write::verdict_of(&row), call.call_id.clone());
    Ok(true)
}

/// `session_answer` — bind one operator verdict to one asked call, in the
/// session's own `answers.jsonl`.
///
/// **The binding is the whole point, and the record is the arbiter.** An allow
/// or a grant is written against the exact `call_id` the record asked, and
/// `session_send` submits it to the channel it re-opens; the seam then refuses
/// it if any other call reaches the ask first (`operator_channel.rs` names the
/// mismatch). A `call_id` that is not the call this session asked is refused
/// here by name (`call_mismatch`), a call the record shows RUN — a result row
/// whose own `ok` settled it — is refused by name (`already_settled`), because a
/// second answer to a question the record shows ran is not a decision — and a
/// record that asked no call resolves nothing (`no_pending_request`). A call the
/// record asked and REFUSED is answerable, which is T1's rule and the only shape
/// in which this sequence reaches an allow at all.
///
/// `window` puts a standing grant in force instead of a one-call allow. The
/// window's target is the asked call's own cut-in, so a grant cannot be aimed at
/// a different call than the one it was named for.
///
/// `resolved: true` means exactly what it says: the named call is the one this
/// session asked, it is not settled, and the verdict is bound to that
/// `call_id` on this session's `answers.jsonl`. Consuming it is the next
/// `session_send`'s job — see the module head on why this surface does not
/// poll for it.
pub(crate) fn session_answer(
    _options: &Options,
    arguments: &Value,
) -> Result<(Value, String), String> {
    closed_set("session_answer", arguments, &ANSWER_ARGUMENTS)?;
    let call_id = required_text("session_answer", arguments, "call_id")?;
    let decision = required_text("session_answer", arguments, "decision")?;
    let window =
        match arguments.get("window") {
            None | Some(Value::Null) => None,
            Some(value) => Some(value.as_u64().ok_or_else(|| {
                format!("session_answer `window` must be a turn count, got {value}")
            })?),
        };
    let reason = optional_text("session_answer", arguments, "reason")?;
    if !matches!(decision.as_str(), "allow" | "deny") {
        return Err(format!(
            "session_answer: unknown decision `{decision}` (allow|deny); a decision this build \
             cannot read authorises nothing"
        ));
    }
    if window.is_some_and(|turns| turns == 0) {
        return Err("session_answer: window 0 is not a window; it would grant nothing".to_string());
    }

    let (session, resumed) = Session::resolved("session_answer", arguments)?;
    session.require_open()?;
    // One writer over this record's read-modify-append: the pending decision is
    // read from the record and the verdict is appended against it.
    let _writer = WriterLock::take(&session)?;
    let fold = Fold::of(&resumed.events);
    let asked = bind_answer(&fold, &call_id, &decision)?;

    // T1's `answer_row` field for field, so a row written here is a row
    // `session answer` and `session send --until settle` both read.
    let row = json!({
        "call_id": asked.call_id,
        "target": asked.target,
        "verdict": decision,
        "window": window,
        "reason": reason,
        "at_ms": now_ms(),
        "surface": "intent-mcp",
    });
    append_answer(&session, &row)
        .map_err(|error| format!("write {}: {error}", session.answers().display()))?;

    let answer = json!({
        "session_id": session.id,
        "answers_path": session.answers().display().to_string(),
        "resolved": true,
        "call_id": asked.call_id,
        "decision": decision,
        "target": asked.target,
        "window": window,
        "reason": reason,
        "record_state": fold.record_state(),
        "note": "bound to this call_id in answers.jsonl: the seam refuses the verdict for any \
                 other call, and the next session_send submits it to the channel it re-opens",
    });
    let text = format!(
        "resolved {decision} · call {} · {}",
        asked.call_id, asked.target
    );
    Ok((answer, text))
}

/// The refusal set of one answer, in the order a caller meets it. **This is the
/// function the control mutates**: binding the answer to a call the session did
/// not ask must redden the `call_mismatch` refusal, and skipping the settled
/// check must redden `already_settled`.
fn bind_answer(fold: &Fold, call_id: &str, decision: &str) -> Result<Asked, String> {
    let _ = decision;
    let Some(asked) = fold.asked.as_ref() else {
        return Err(format!(
            "no_pending_request: session's record asked no call, so an answer to {call_id} \
             resolves nothing; send a turn that reaches a guard first"
        ));
    };
    if asked.call_id != call_id {
        return Err(format!(
            "call_mismatch: this session asked call {}, not {call_id} ({} {} on turn {}); an \
             answer names the call it resolves",
            asked.call_id, asked.name, asked.target, asked.turn
        ));
    }
    if asked.settled {
        return Err(format!(
            "already_settled: call {call_id} is settled in this session's record; a second \
             answer to a settled question is not a decision"
        ));
    }
    Ok(asked.clone())
}

// ---------------------------------------------------------------------------
// `session_status`
// ---------------------------------------------------------------------------

/// `session_status` — `closed | idle | running | awaiting_approval`, with the
/// model, the mode, the turn and event counts, the pending call and the spend.
///
/// The state is the strongest of the three the layout supports: `closed.json`
/// when `telos-runtime session close` has run, then the record's own pending call
/// (T1's `pending_call`, so `awaiting_approval` means a decision is genuinely
/// owed — including a decision a refusal left owed), then `state.json`'s own row
/// which the last writer on EITHER surface wrote — and only then the record's
/// fold. Nothing here guesses from a channel this process does not hold, because
/// it holds none.
pub(crate) fn session_status(
    _options: &Options,
    arguments: &Value,
) -> Result<(Value, String), String> {
    closed_set("session_status", arguments, &STATUS_ARGUMENTS)?;
    let (session, resumed) = Session::resolved("session_status", arguments)?;
    let fold = Fold::of(&resumed.events);
    let closed = session.is_closed();
    let pending = pending_call(&fold);
    let state = if closed {
        "closed".to_string()
    } else if pending.is_some() {
        "awaiting_approval".to_string()
    } else {
        session
            .read_state()
            .unwrap_or_else(|| fold.record_state().to_string())
    };
    let mut value = json!({
        "session_id": session.id,
        "session_dir": session.dir.display().to_string(),
        "record_path": session.events().display().to_string(),
        "state": state,
        "record_state": fold.record_state(),
        "recorded_state": session.read_state(),
        "closed": closed,
        "recorded_session_id": fold.id,
        "model": fold.model,
        "mode": fold.approval.map(mode_name),
        "title": fold.title,
        "turns": fold.turns,
        "events": fold.events,
        "open_turn": fold.open_turn,
        "last_call_id": fold.asked.as_ref().map(|asked| asked.call_id.clone()),
        "censored": fold.censored,
        "pending_call": pending.map(asked_json),
        "spend": {
            "micro_usd": fold.spend_micro_usd,
            "usd": micro_to_usd(fold.spend_micro_usd),
            "uncosted_responses": fold.uncosted,
            "note": "summed over the record's response rows that carry a cost; a row with no \
                     cost is counted in uncosted_responses, never priced at zero"
        }
    });
    if let Some(object) = value.as_object_mut() {
        object.insert("event_cursor".into(), json!(fold.events.saturating_sub(1)));
    }
    let text = format!(
        "{state} · {} · {} event(s) · {} micro-USD",
        fold.model.as_deref().unwrap_or("<no model recorded>"),
        fold.events,
        fold.spend_micro_usd
    );
    Ok((value, text))
}

/// The write side: `session_send`, the turn it drives and the channel arming that
/// makes an operator answer a decision. A module so the layout, the fold and the
/// four reader verbs stay one readable file under the per-file cap.
#[path = "session_write.rs"]
mod write;

pub(crate) use write::session_send;

#[cfg(test)]
#[path = "session_tools_tests.rs"]
mod tests;
