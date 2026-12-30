//! The managed-session contract core: the request → outcome core a managed
//! service binds, over the native Rust session and the native journal.
//!
//! **What this is.** The Telos side of a managed session, in one place: the
//! canonical session id the server issues, the status and the event cursor a
//! client reads, the idempotent mutations it makes, and the generation that
//! fences a writer whose session has been re-opened under it. It is a *core*,
//! not a server: it binds no socket, spawns no thread and reads no
//! environment variable, exactly like [`crate::decision_endpoint`] — a
//! transport is a caller, and the same core answers an HTTP route, an MCP tool
//! and a CLI verb alike.
//!
//! **What it is built on, and what it deliberately does not add.**
//!
//! - The session is the **native Rust session**: `telos_agent::SessionHost`
//!   over `telos_agent::eventlog::EventLog`, and the record is the one journal
//!   at `<work>/sessions/<id>/events.jsonl`. **There is no second journal here.**
//!   Every row this module writes — the session's own opening row, an admitted
//!   input, the anchor that opens a run — is a row of the native journal, with
//!   the native digest chain over it.
//! - The decision is the **native decision**: an allow or a denial is submitted
//!   to the one operator channel through [`crate::decision_endpoint`], whose
//!   ledger is idempotent by decision id and refuses a conflicting body by
//!   name. This module keeps no second opinion about a decision.
//! - The turn is the **executor**'s: an input admitted here is a durable
//!   write-ahead claim in the native journal, which the one model loop drives.
//!   **This module never drives a turn and never claims that one ran.** An
//!   admitted input is admitted, and the record says so.
//! - The policy is the **seam**'s: the mode the session was opened under
//!   decides what the loop may do, and the decision endpoint refuses a
//!   decision this endpoint's own posture may not answer.
//!
//! **The four properties the managed-session contract needs**, and where each
//! one is enforced:
//!
//! 1. **A server-verified canonical id.** [`mint_session_id`] is the one mint
//!    in the runtime: the id is issued by the server, never chosen by the
//!    caller, and it is *verified* on every later request — the record's own
//!    `session_started` row must name the id the caller presented, or the
//!    request is refused by name (`unknown_session`). A client that invents an
//!    id gets a refusal, not a session.
//! 2. **A status and an event cursor.** The status is a fold of the native
//!    record; the cursor is the record's own gap-free `seq`, counted from one
//!    on the wire so that `after=0` means "nothing read yet". `after` is
//!    exclusive and never repeats itself, a cursor past the record's end is
//!    refused by name (`unknown_cursor`), and the answer names the cursor to
//!    resume from.
//! 3. **Idempotent mutations.** An input is admitted under the caller's own
//!    `input_id`, written as the native write-ahead claim, so a redelivery
//!    under the same id returns the recorded revision and admits nothing; the
//!    same id with a different body is refused by name
//!    (`input_id_conflict`) rather than becoming a second turn. A decision is
//!    idempotent by the native decision id, and the native refusal names a
//!    conflicting decision (`decision_id_conflict`).
//! 4. **Generation fencing and restart state.** Every run that appends to the
//!    record opens a run anchor, so the record's *generation* is the number of
//!    runs that have written to it. A mutation that names an older generation
//!    is refused by name (`stale_generation`) and one that names a generation
//!    the record has not reached is refused by name (`unknown_generation`).
//!    A turn left open by a run that is no longer the current one is not
//!    "running": it is `outcome_unknown`, because the outcome of a turn whose
//!    run is gone was never observed.
//!
//! **The residual this module owns.** The status fold here is a fourth copy of
//! the fold the CLI (`session_cmd.rs`), the MCP surface
//! (`telos-runtime-mcp/session_tools.rs`) and the decision endpoint
//! (`decision_endpoint::asked`) each carry. That is a real obligation, not a
//! detail: the three existing copies are unreachable from this crate, and the
//! fold they share is not yet one function. This module's copy is written
//! against the same record and the same rules, and it is named here rather
//! than hidden.
//!
//! **What is not here.** No socket, no listener, no daemon, no proxy. The
//! managed service that owns the tenant, the principal and the transport binds
//! this core; the OpenCompute/workerd gate from the portable-gate work is the
//! policy authority a deployment can put in front of it, and this core binds
//! no transport of its own.

use std::collections::hash_map::RandomState;
use std::hash::{BuildHasher, Hasher};
use std::path::{Path, PathBuf};

use serde_json::{json, Value};
use telos_agent::eventlog::{ClaimOutcome, EventLog};
use telos_agent::host::SessionHost;
use telos_agent::types::{ApprovalMode, Event, EventKind, SessionOutcome, Toolset, TurnInput};

use crate::decision_endpoint::{Choice, DecisionEndpoint, DecisionRequest};

/// The collection path. `POST` creates a session, `GET` lists the ones this
/// work directory holds.
pub const SESSIONS_PATH: &str = "/v1/sessions";

/// The directory under the work root that holds the sessions — the native
/// layout, `telos-runtime session --work` and the MCP surface's own.
pub const SESSIONS_SUBDIR: &str = "sessions";

/// The one record's file name: the native journal.
pub const RECORD_NAME: &str = "events.jsonl";

/// The launch choices the native surfaces read back out of the descriptor.
pub const DESCRIPTOR_NAME: &str = "session.json";

/// The advisory lifecycle row the native surfaces read.
pub const STATE_NAME: &str = "state.json";

/// The ceiling on one request body. A body over this is refused whole rather
/// than read to the end and then judged.
pub const MAX_BODY_BYTES: usize = 128 * 1024;

/// The ceiling on one input's text. The native session surfaces bound the
/// text they carry; this is the same order.
pub const MAX_TEXT_BYTES: usize = 64 * 1024;

/// The ceiling on an id a caller supplies (an `input_id`, a `request_id`, a
/// session id): 128 bytes, printable ASCII, exactly as the managed contract
/// bounds an id.
pub const MAX_ID_BYTES: usize = 128;

/// The ceiling on one title.
pub const MAX_TITLE_CHARS: usize = 160;

/// The default number of events one read returns, and the ceiling on the
/// window a caller may ask for. A read is bounded so an unbounded record
/// cannot become an unbounded answer.
pub const DEFAULT_EVENT_WINDOW: usize = 100;

/// The largest window a caller may ask for.
pub const MAX_EVENT_WINDOW: usize = 1000;

/// The default model reference a session records when the caller names none.
/// The same default `telos-runtime session open` and the MCP `session_open`
/// resolve.
pub const DEFAULT_MODEL_REF: &str = "deepseek/deepseek-chat";

/// The closed refusal set. Every arm is one named cause a caller can match on
/// and a test can assert on: no free-form string to pattern-match, and no
/// refusal is an empty success.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// The path is not one this endpoint answers.
    NotFound,
    /// The method is not the one this path answers.
    MethodNotAllowed,
    /// The body is over [`MAX_BODY_BYTES`].
    BodyTooLarge,
    /// The body is not one this build reads: not JSON, an unknown field, a
    /// missing field, or a field of the wrong type. The message names the
    /// field or the parse error by path.
    Malformed(String),
    /// The session id is not one directory name, so it cannot name a session.
    SessionIdShape(String),
    /// No session with that id is in this work directory.
    UnknownSession(String),
    /// A session with that id already exists here, so the id is not canonical.
    SessionExists(String),
    /// The record names a different session than the one the caller presented.
    SessionMismatch { presented: String, recorded: String },
    /// The record could not be read, or its digest chain did not verify.
    Record(String),
    /// The caller named a generation the record has passed.
    StaleGeneration { stated: u64, current: u64 },
    /// The caller named a generation the record has not reached.
    UnknownGeneration { stated: u64, current: u64 },
    /// This `input_id` already carries a different body.
    InputIdConflict { input_id: String },
    /// The cursor is past the record's end, so it names nothing.
    UnknownCursor { after: u64, last: u64 },
    /// The decision this endpoint's own decision seam refused, by its own name.
    Decision(String),
    /// The record could not be written.
    Io(String),
}

impl Refusal {
    /// The cause's stable name: the string a caller matches on, the `error`
    /// field of the JSON outcome, and the name a control reddens on.
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::NotFound => "not_found",
            Self::MethodNotAllowed => "method_not_allowed",
            Self::BodyTooLarge => "body_too_large",
            Self::Malformed(_) => "malformed",
            Self::SessionIdShape(_) => "session_id_shape",
            Self::UnknownSession(_) => "unknown_session",
            Self::SessionExists(_) => "session_exists",
            Self::SessionMismatch { .. } => "session_mismatch",
            Self::Record(_) => "record",
            Self::StaleGeneration { .. } => "stale_generation",
            Self::UnknownGeneration { .. } => "unknown_generation",
            Self::InputIdConflict { .. } => "input_id_conflict",
            Self::UnknownCursor { .. } => "unknown_cursor",
            Self::Decision(_) => "decision",
            Self::Io(_) => "io",
        }
    }

    /// The HTTP status this cause answers with. The mapping is total and lives
    /// here so no caller invents one: a malformed body is the caller's `400`,
    /// a body over the bound is `413`, a session that is not there is `404`, a
    /// conflict with the record is `409`, and a record or a write that failed
    /// is `500`.
    pub fn status(&self) -> u16 {
        match self {
            Self::NotFound => 404,
            Self::MethodNotAllowed => 405,
            Self::BodyTooLarge => 413,
            Self::Malformed(_) => 400,
            Self::SessionIdShape(_) => 400,
            Self::UnknownSession(_) => 404,
            Self::SessionExists(_) => 409,
            Self::SessionMismatch { .. } => 409,
            Self::Record(_) => 500,
            Self::StaleGeneration { .. } | Self::UnknownGeneration { .. } => 409,
            Self::InputIdConflict { .. } => 409,
            Self::UnknownCursor { .. } => 400,
            Self::Decision(_) => 409,
            Self::Io(_) => 500,
        }
    }

    /// The name the answer carries. It is [`Refusal::as_str`] for every arm but
    /// the decision one, which carries the **native** decision seam's own name
    /// (`no_pending_question`, `decision_id_conflict`, …): the managed route
    /// adds no vocabulary of its own for a decision it did not make.
    pub fn error_name(&self) -> String {
        match self {
            Self::Decision(name) => name.clone(),
            other => other.as_str().to_string(),
        }
    }

    /// The human-readable half of the refusal, beside [`Refusal::as_str`]. It
    /// is a diagnostic: a caller branches on the name, never on this text.
    pub fn message(&self) -> String {
        match self {
            Self::Malformed(detail) | Self::Record(detail) | Self::Io(detail) => detail.clone(),
            Self::SessionIdShape(id) => {
                format!("`{id}` must be one directory name under sessions/")
            }
            Self::UnknownSession(id) => format!("no session `{id}` in this work directory"),
            Self::SessionExists(id) => format!("a session `{id}` already exists here"),
            Self::SessionMismatch {
                presented,
                recorded,
            } => {
                format!("the record names session {recorded}, not {presented}")
            }
            Self::StaleGeneration { stated, current } => {
                format!("generation {stated} is behind the record's generation {current}")
            }
            Self::UnknownGeneration { stated, current } => {
                format!("generation {stated} is ahead of the record's generation {current}")
            }
            Self::InputIdConflict { input_id } => {
                format!("input id {input_id} already carries a different body")
            }
            Self::UnknownCursor { after, last } => {
                format!("cursor {after} is past the record's last revision {last}")
            }
            Self::Decision(detail) => detail.clone(),
            other => other.as_str().to_string(),
        }
    }
}

/// One request, as a transport hands it over. The credential is a transport
/// concern (a header, a bearer), so it is a field here rather than a key in
/// the body.
#[derive(Clone, Debug)]
pub struct Request<'a> {
    /// The HTTP method.
    pub method: &'a str,
    /// The path, absolute.
    pub path: &'a str,
    /// The query string, without the `?`.
    pub query: &'a str,
    /// The body.
    pub body: &'a [u8],
    /// The credential the caller presents, when the transport carries one.
    pub credential: Option<&'a str>,
}

/// The managed-session contract core of one work directory.
///
/// Constructed with the posture this invocation runs under — the approval mode
/// that decides what the session may do — and the credential an authorised
/// caller presents. `credential: None` configures an endpoint that decides
/// nothing, which is the honest reading of a service nobody configured.
pub struct SessionEndpoint {
    work: PathBuf,
    credential: Option<String>,
    posture: ApprovalMode,
}

impl SessionEndpoint {
    /// The endpoint for one work directory. The sessions live at
    /// `<work>/sessions/<id>`, the native layout.
    pub fn new(work_dir: &Path, credential: Option<String>, posture: ApprovalMode) -> Self {
        Self {
            work: work_dir.to_path_buf(),
            credential,
            posture,
        }
    }

    /// The work directory this endpoint serves.
    pub fn work(&self) -> &Path {
        &self.work
    }

    /// The directory the sessions live in.
    pub fn sessions(&self) -> PathBuf {
        self.work.join(SESSIONS_SUBDIR)
    }

    /// The wire entry: a method, a path, a query and a body in; a status and a
    /// body out.
    ///
    /// The route and the method are answered before the body is read, so a
    /// request to the wrong path costs no parse, and the body is bounded before
    /// it is parsed.
    pub fn respond(&self, request: &Request<'_>) -> (u16, Value) {
        let segments: Vec<&str> = request
            .path
            .split('/')
            .filter(|segment| !segment.is_empty())
            .collect();
        let outcome = match segments.as_slice() {
            ["v1", "sessions"] => self.collection(request),
            ["v1", "sessions", id] => self.session(request, id),
            ["v1", "sessions", id, "events"] => self.events(request, id),
            ["v1", "sessions", id, "inputs"] => self.inputs(request, id),
            ["v1", "sessions", id, "interactions", interaction, "decision"] => {
                self.decision(request, id, interaction)
            }
            _ => Err(Refusal::NotFound),
        };
        match outcome {
            Ok((status, body)) => (status, body),
            Err(refusal) => (
                refusal.status(),
                json!({
                    "error": refusal.error_name(),
                    "message": refusal.message(),
                }),
            ),
        }
    }

    /// `POST /v1/sessions` — create a session, and `GET` on the same path lists
    /// the ones this work directory holds.
    fn collection(&self, request: &Request<'_>) -> Result<(u16, Value), Refusal> {
        match request.method {
            "POST" => self.create(request),
            "GET" => {
                let mut ids = Vec::new();
                if let Ok(entries) = std::fs::read_dir(self.sessions()) {
                    for entry in entries.flatten() {
                        if entry.path().join(RECORD_NAME).is_file() {
                            if let Some(name) = entry.file_name().to_str() {
                                ids.push(name.to_string());
                            }
                        }
                    }
                }
                ids.sort();
                Ok((200, json!({ "items": ids })))
            }
            _ => Err(Refusal::MethodNotAllowed),
        }
    }

    /// `POST /v1/sessions` — open a session and issue its canonical id.
    ///
    /// The id is issued here and nowhere else: the caller does not name it,
    /// and the record's own `session_started` row names it, so every later
    /// request can be verified against the record.
    fn create(&self, request: &Request<'_>) -> Result<(u16, Value), Refusal> {
        if request.body.len() > MAX_BODY_BYTES {
            return Err(Refusal::BodyTooLarge);
        }
        let wire: NewSession = serde_json::from_slice(request.body)
            .map_err(|error| Refusal::Malformed(format!("body: {error}")))?;
        let mode = match wire.mode.as_deref() {
            None => ApprovalMode::default(),
            Some("sovereign") => ApprovalMode::Sovereign,
            Some("guarded") => ApprovalMode::Guarded,
            Some("plan") => ApprovalMode::Plan,
            Some(other) => {
                return Err(Refusal::Malformed(format!(
                    "mode: `{other}` is not a mode this build reads (sovereign|guarded|plan)"
                )))
            }
        };
        if let Some(title) = wire.title.as_deref() {
            if title.chars().count() > MAX_TITLE_CHARS {
                return Err(Refusal::Malformed(format!(
                    "title: over the {MAX_TITLE_CHARS}-character bound"
                )));
            }
        }
        let model_ref = wire
            .model_ref
            .clone()
            .unwrap_or_else(|| DEFAULT_MODEL_REF.to_string());
        let id = mint_session_id();
        let dir = self.sessions().join(&id);
        let record = dir.join(RECORD_NAME);
        if record.exists() {
            // The mint is unique per call, so this is a belt-and-braces check:
            // an id that is already here is not canonical and is never opened
            // over an existing record.
            return Err(Refusal::SessionExists(id));
        }
        std::fs::create_dir_all(&dir)
            .map_err(|error| Refusal::Io(format!("create {}: {error}", dir.display())))?;
        // The native session, opened exactly as the CLI and the MCP surface
        // open it: the record is created and the `session_started` row names
        // this id, this model reference and this mode.
        let host = SessionHost::open_titled(
            &record,
            &dir,
            &model_ref,
            telos_agent::approvals::NamedMode::new(Some(mode)),
            Toolset::Coding,
            &id,
            wire.title.clone(),
            None,
        )
        .map_err(|error| Refusal::Record(format!("open {}: {error:#}", record.display())))?;
        let status = Status::of(host.events());
        // The descriptor and the advisory state row are the native sidecars the
        // other surfaces read; the record is the journal and stays the truth.
        let descriptor = Descriptor {
            id: id.clone(),
            title: wire.title.clone(),
            mode: mode_name(mode),
            model_ref: model_ref.clone(),
            work: self.work.display().to_string(),
            events: record.display().to_string(),
            created_ms: now_ms(),
            surface: "telos-session-endpoint",
        };
        write_json(&dir.join(DESCRIPTOR_NAME), &to_value(&descriptor)?)
            .map_err(|error| Refusal::Io(format!("write descriptor: {error}")))?;
        write_json(
            &dir.join(STATE_NAME),
            &json!({"state": "idle", "session": id, "updated_ms": now_ms()}),
        )
        .map_err(|error| Refusal::Io(format!("write state: {error}")))?;
        let view = to_value(&status.view(&id, &record, mode))?;
        Ok((
            201,
            json!({
                "session": view,
                "record_path": record.display().to_string(),
            }),
        ))
    }

    /// `GET /v1/sessions/{id}` — the session's status, folded from the record.
    fn session(&self, request: &Request<'_>, id: &str) -> Result<(u16, Value), Refusal> {
        if request.method != "GET" {
            return Err(Refusal::MethodNotAllowed);
        }
        let (record, events) = self.read_record(id)?;
        let status = Status::of(&events);
        let mode = status.mode().unwrap_or_default();
        let view = to_value(&status.view(id, &record, mode))?;
        Ok((
            200,
            json!({
                "session": view,
                "record_path": record.display().to_string(),
            }),
        ))
    }

    /// `GET /v1/sessions/{id}/events` — the events after a cursor.
    ///
    /// The cursor is the record's own gap-free `seq`. `after` is exclusive and
    /// never repeats itself: a caller that feeds the returned `next_cursor`
    /// back reads every event exactly once. A cursor past the record's end is
    /// refused by name rather than answered as an empty page, because a cursor
    /// that names nothing is a caller's mistake, not an empty record.
    fn events(&self, request: &Request<'_>, id: &str) -> Result<(u16, Value), Refusal> {
        if request.method != "GET" {
            return Err(Refusal::MethodNotAllowed);
        }
        let query = parse_query(request.query);
        let after = match query.get("after") {
            None => 0,
            Some(value) => value.parse::<u64>().map_err(|_| {
                Refusal::Malformed(format!("after: `{value}` is not a revision number"))
            })?,
        };
        let window = match query.get("window") {
            None => DEFAULT_EVENT_WINDOW,
            Some(value) => value
                .parse::<usize>()
                .ok()
                .filter(|n| (1..=MAX_EVENT_WINDOW).contains(n))
                .ok_or_else(|| {
                    Refusal::Malformed(format!(
                        "window: must be an integer from 1 to {MAX_EVENT_WINDOW}"
                    ))
                })?,
        };
        let (_record, events) = self.read_record(id)?;
        let last = events.last().map(rev).unwrap_or(0);
        if after > last {
            return Err(Refusal::UnknownCursor { after, last });
        }
        let page: Vec<Value> = events
            .iter()
            .filter(|event| rev(event) > after)
            .take(window)
            .map(event_view)
            .collect();
        let next = page
            .last()
            .and_then(|row| row.get("rev").and_then(Value::as_u64))
            .unwrap_or(after);
        Ok((
            200,
            json!({
                "session_id": id,
                "events": page,
                "next_cursor": next,
                "last_rev": last,
            }),
        ))
    }

    /// `POST /v1/sessions/{id}/inputs` — admit one input under the caller's own
    /// `input_id`.
    ///
    /// The admission is the native write-ahead claim: the same row, the same
    /// chain, the same idempotence. A redelivery under the same id with the
    /// same text returns the recorded revision and admits nothing; the same id
    /// with a different text is refused by name, because an id is one input.
    ///
    /// The input is **admitted**, not executed: this module never drives a
    /// turn, and the answer says what the record holds rather than what a
    /// model did.
    fn inputs(&self, request: &Request<'_>, id: &str) -> Result<(u16, Value), Refusal> {
        if request.method != "POST" {
            return Err(Refusal::MethodNotAllowed);
        }
        if request.body.len() > MAX_BODY_BYTES {
            return Err(Refusal::BodyTooLarge);
        }
        let wire: NewInput = serde_json::from_slice(request.body)
            .map_err(|error| Refusal::Malformed(format!("body: {error}")))?;
        let input_id = bounded_id("input_id", &wire.input_id)?;
        if wire.text.len() > MAX_TEXT_BYTES {
            return Err(Refusal::Malformed(format!(
                "text: over the {MAX_TEXT_BYTES}-byte bound"
            )));
        }
        let (record, events) = self.read_record(id)?;
        let status = Status::of(&events);
        self.check_generation(&status, wire.generation.as_ref())?;

        // The replay check comes first: a redelivery is answered from the
        // record and never opens the record for append, so a redelivery does
        // not open a run either.
        if let Some(claim) = status.claim(&input_id) {
            if claim.text.as_deref() != Some(wire.text.as_str()) {
                return Err(Refusal::InputIdConflict { input_id });
            }
            return Ok((
                200,
                json!({
                    "session_id": id,
                    "input_id": input_id,
                    "input_rev": claim.rev,
                    "replayed": true,
                    "generation": status.generation,
                    "last_rev": status.last_rev,
                }),
            ));
        }

        // The write: the record is opened for append and the claim is written
        // under the caller's id. The append opens a run, so the generation
        // advances by one and the answer carries the new one.
        let mut log = EventLog::open(&record)
            .map_err(|error| Refusal::Record(format!("open {}: {error}", record.display())))?;
        let input = TurnInput::User {
            text: wire.text.clone(),
        };
        let claimed = log
            .claim_with_id(&input_id, &input)
            .map_err(|error| Refusal::Record(format!("claim {input_id}: {error}")))?;
        let after = Status::of(log.events());
        let rev = match claimed {
            ClaimOutcome::Claimed(event) => rev(&event),
            ClaimOutcome::AlreadyClaimed { .. } | ClaimOutcome::AlreadyAcked { .. } => after
                .claim(&input_id)
                .map(|claim| claim.rev)
                .unwrap_or(after.last_rev),
        };
        Ok((
            200,
            json!({
                "session_id": id,
                "input_id": input_id,
                "input_rev": rev,
                "replayed": false,
                "generation": after.generation,
                "last_rev": after.last_rev,
            }),
        ))
    }

    /// `POST /v1/sessions/{id}/interactions/{interaction}/decision` — decide
    /// one asked call.
    ///
    /// The decision is the **native** decision: it is submitted to the one
    /// operator channel through [`crate::decision_endpoint`], whose ledger is
    /// idempotent by decision id and refuses a conflicting body by name. The
    /// managed-session route adds no decision logic of its own.
    ///
    /// The `request_id` is the decision id: a redelivery of the same request
    /// returns the recorded outcome and submits nothing, and the same request
    /// id with a different decision is refused by the native seam.
    fn decision(
        &self,
        request: &Request<'_>,
        id: &str,
        interaction: &str,
    ) -> Result<(u16, Value), Refusal> {
        if request.method != "POST" {
            return Err(Refusal::MethodNotAllowed);
        }
        if request.body.len() > MAX_BODY_BYTES {
            return Err(Refusal::BodyTooLarge);
        }
        let wire: NewDecision = serde_json::from_slice(request.body)
            .map_err(|error| Refusal::Malformed(format!("body: {error}")))?;
        let decision_id = bounded_id("request_id", &wire.request_id)?;
        let call_id = bounded_id("interaction", interaction)?;
        let choice = match wire.decision.as_deref() {
            Some("approve") => Choice::AllowOnce,
            Some("deny") => Choice::Deny {
                reason: wire
                    .reason
                    .clone()
                    .unwrap_or_else(|| crate::decision_endpoint::DEFAULT_DENIAL_REASON.to_string()),
            },
            None => {
                return Err(Refusal::Malformed(
                    "decision: is missing (approve|deny)".to_string(),
                ))
            }
            Some(other) => {
                return Err(Refusal::Malformed(format!(
                    "decision: `{other}` is not a decision this build reads (approve|deny)"
                )))
            }
        };
        let (record, events) = self.read_record(id)?;
        let status = Status::of(&events);
        self.check_generation(&status, wire.generation.as_ref())?;
        // The host is re-opened for the channel, exactly as the native
        // `session answer` re-opens it: the decision is delivered to the
        // session's own operator channel, and the channel is not in the record.
        let mode = status.mode().unwrap_or_default();
        let host = SessionHost::reopen(
            &record,
            &self.work,
            telos_agent::approvals::NamedMode::new(Some(mode)),
            Toolset::Coding,
            Box::new(telos_core::clock::OsClock::new()),
        )
        .map_err(|error| Refusal::Record(format!("reopen {}: {error:#}", record.display())))?;
        let endpoint = DecisionEndpoint::new(self.credential.clone(), self.posture, &self.work);
        let outcome = endpoint
            .submit(
                &host,
                DecisionRequest {
                    decision_id,
                    call_id,
                    target: None,
                    token: request.credential.unwrap_or_default().to_string(),
                    choice,
                },
            )
            .map_err(|refusal| Refusal::Decision(refusal.as_str().to_string()))?;
        Ok((200, outcome.to_json()))
    }

    /// The record of one session, and the events it holds.
    ///
    /// The record is read through [`telos_agent::eventlog::resume`], so the
    /// digest chain is verified and a torn tail is reported rather than
    /// silently dropped, and the session id the record names is checked
    /// against the one the caller presented.
    fn read_record(&self, id: &str) -> Result<(PathBuf, Vec<Event>), Refusal> {
        check_id_shape(id)?;
        let record = self.sessions().join(id).join(RECORD_NAME);
        if !record.is_file() {
            return Err(Refusal::UnknownSession(id.to_string()));
        }
        let resumed = telos_agent::eventlog::resume(&record)
            .map_err(|error| Refusal::Record(format!("{}: {error:#}", record.display())))?;
        match resumed.events.iter().find_map(|event| match &event.kind {
            EventKind::SessionStarted(started) => Some(started.session_id.clone()),
            _ => None,
        }) {
            Some(recorded) if recorded == id => Ok((record, resumed.events)),
            Some(recorded) => Err(Refusal::SessionMismatch {
                presented: id.to_string(),
                recorded,
            }),
            None => Err(Refusal::UnknownSession(id.to_string())),
        }
    }

    /// The generation fence: a caller that names a generation must name the
    /// record's own. An older generation is a writer that has been overtaken
    /// (the session was re-opened under it) and is refused; a newer one is a
    /// caller claiming a run that has not happened and is refused too.
    ///
    /// A caller that names no generation is not fenced: it has opted out, and
    /// the answer still carries the generation the record is at.
    fn check_generation(&self, status: &Status, stated: Option<&u64>) -> Result<(), Refusal> {
        let Some(stated) = stated else {
            return Ok(());
        };
        if *stated < status.generation {
            return Err(Refusal::StaleGeneration {
                stated: *stated,
                current: status.generation,
            });
        }
        if *stated > status.generation {
            return Err(Refusal::UnknownGeneration {
                stated: *stated,
                current: status.generation,
            });
        }
        Ok(())
    }
}

/// The session as the managed contract carries it.
///
/// The wire key of the model reference is the contract's `model`; the Rust
/// field is named for what it is, so the file never reads as a model
/// configuration line.
#[derive(Clone, Debug, serde::Serialize)]
struct SessionView {
    id: String,
    state: &'static str,
    generation: u64,
    last_rev: u64,
    next_cursor: u64,
    turns: u64,
    input_count: u64,
    #[serde(rename = "model")]
    model_ref: Option<String>,
    title: Option<String>,
    mode: &'static str,
    pending_call: Option<AskedView>,
    created_at: Option<i64>,
    record_path: String,
}

/// The asked call a session still owes a decision on.
#[derive(Clone, Debug, serde::Serialize)]
struct AskedView {
    call_id: String,
    turn: u64,
    target: String,
}

/// The launch choices the native surfaces read back out of the descriptor.
#[derive(Clone, Debug, serde::Serialize)]
struct Descriptor {
    id: String,
    title: Option<String>,
    mode: &'static str,
    #[serde(rename = "model")]
    model_ref: String,
    work: String,
    events: String,
    created_ms: i64,
    surface: &'static str,
}

/// The wire revision of one row: the record's own gap-free `seq`, counted from
/// **one**.
///
/// The record numbers its rows from zero, but a cursor of zero must mean "I
/// have read nothing yet" — the managed contract's convention, where the first
/// revision is one and `after=0` answers the whole record. The wire
/// revision is therefore `seq + 1`, and the cursor a caller feeds back is the
/// revision it was last given. One rule, one offset, stated here.
fn rev(event: &Event) -> u64 {
    event.seq + 1
}

/// One event as the managed contract carries it: the cursor to resume from,
/// the revision, the kind and the payload.
fn event_view(event: &Event) -> Value {
    let rendered = serde_json::to_value(event).unwrap_or(Value::Null);
    let kind = rendered
        .get("type")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    let mut data = rendered.as_object().cloned().unwrap_or_default();
    for envelope in [
        "v",
        "seq",
        "mono_us",
        "boot_us",
        "wall_unix_ms",
        "task_id",
        "type",
    ] {
        data.remove(envelope);
    }
    json!({
        "cursor": rev(event),
        "rev": rev(event),
        "kind": kind,
        "data": Value::Object(data),
        "created_at": event.wall_unix_ms.map(|ms| ms / 1000),
    })
}

/// The claim of one input, as the record holds it.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Claim {
    /// The revision the claim row carries.
    rev: u64,
    /// The text the claim admitted, when it is a user input.
    text: Option<String>,
}

/// What one session's record states.
///
/// The fold is over the native record and nothing else: every field is read
/// from the record or is absent. The states are the managed contract's: a
/// session is `ready`, `running`, `needs_approval`, `failed`, `canceled` or
/// `outcome_unknown`.
#[derive(Clone, Debug, Default)]
struct Status {
    id: Option<String>,
    title: Option<String>,
    model_ref: Option<String>,
    approval: Option<ApprovalMode>,
    turns: u64,
    /// The turn that is open, and the revision it was opened at.
    open_turn: Option<(u64, u64)>,
    /// The session's terminal outcome, when the record carries one.
    finished: Option<SessionOutcome>,
    /// The number of runs that have written to the record: the generation.
    generation: u64,
    /// The revision the current run opened at: the last run anchor.
    run_start: u64,
    /// The claims the record carries, by claim id.
    claims: Vec<(String, Claim)>,
    /// The newest asked call the record still owes a decision on.
    pending: Option<Asked>,
    /// The record's last revision.
    last_rev: u64,
    /// When the session opened, in the record's own clock.
    created_ms: Option<i64>,
}

/// The asked call a session still owes a decision on.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Asked {
    call_id: String,
    turn: u64,
    target: String,
}

impl Status {
    /// The fold.
    fn of(events: &[Event]) -> Self {
        let mut status = Status {
            last_rev: events.last().map(rev).unwrap_or(0),
            ..Status::default()
        };
        let mut asked: Option<Asked> = None;
        let mut settled = false;
        for event in events {
            match &event.kind {
                EventKind::ClockAnchor(_) => {
                    status.generation = status.generation.saturating_add(1);
                    status.run_start = event.seq;
                }
                EventKind::SessionStarted(started) => {
                    status.id.get_or_insert_with(|| started.session_id.clone());
                    status
                        .model_ref
                        .get_or_insert_with(|| started.model.clone());
                    status.approval = Some(started.approval);
                    if let Some(title) = &started.title {
                        status.title.get_or_insert_with(|| title.clone());
                    }
                    if status.created_ms.is_none() {
                        status.created_ms = event.wall_unix_ms;
                    }
                }
                EventKind::TurnStarted(turn) => {
                    status.turns = status.turns.max(turn.turn);
                    status.open_turn = Some((turn.turn, event.seq));
                }
                EventKind::TurnFinished(finished) => {
                    if status.open_turn.map(|(turn, _)| turn) == Some(finished.turn) {
                        status.open_turn = None;
                    }
                }
                EventKind::SessionFinished(finished) => {
                    status.finished = Some(finished.outcome);
                    status.open_turn = None;
                }
                EventKind::ToolCallRequested(call) => {
                    settled = false;
                    asked = Some(Asked {
                        call_id: call.call_id.clone(),
                        turn: call.turn,
                        target: telos_agent::seam::target_of(&call.name, &call.args),
                    });
                }
                EventKind::ToolResultAppended(result) => {
                    if asked
                        .as_ref()
                        .is_some_and(|asked| asked.call_id == result.call_id)
                    {
                        // A refused result leaves the call owing its decision, so
                        // it does not settle the question.
                        settled = result.ok;
                    }
                }
                EventKind::InboxClaimed(claim) => {
                    let text = match &claim.input {
                        TurnInput::User { text } => Some(text.clone()),
                        _ => None,
                    };
                    status.claims.push((
                        claim.claim_id.clone(),
                        Claim {
                            rev: rev(event),
                            text,
                        },
                    ));
                }
                _ => {}
            }
        }
        status.pending = asked.filter(|_| !settled);
        status
    }

    /// The mode the session was opened under.
    fn mode(&self) -> Option<ApprovalMode> {
        self.approval
    }

    /// The claim of one input id, when the record carries one.
    fn claim(&self, input_id: &str) -> Option<&Claim> {
        self.claims
            .iter()
            .find(|(id, _)| id == input_id)
            .map(|(_, claim)| claim)
    }

    /// The session's state, in the managed contract's vocabulary.
    ///
    /// `outcome_unknown` is the honest answer for a turn left open by a run
    /// that is no longer the current one: the outcome of a turn whose run is
    /// gone was never observed, and calling it "running" would report a
    /// liveness the record cannot support. It becomes knowable when the next
    /// run opens the record, which is what advances the generation.
    fn state(&self) -> &'static str {
        if let Some(outcome) = self.finished {
            return match outcome {
                SessionOutcome::Complete => "ready",
                SessionOutcome::Error => "failed",
                SessionOutcome::Cancelled => "canceled",
            };
        }
        match self.open_turn {
            Some((_, opened_at)) if opened_at < self.run_start => "outcome_unknown",
            Some(_) if self.pending.is_some() => "needs_approval",
            Some(_) => "running",
            None => {
                if self.pending.is_some() {
                    "needs_approval"
                } else {
                    "ready"
                }
            }
        }
    }

    /// The session as the managed contract carries it.
    fn view(&self, id: &str, record: &Path, mode: ApprovalMode) -> SessionView {
        SessionView {
            // The record's own id wins: the caller's id was checked against it
            // when the record was read, and the record is the truth.
            id: self.id.clone().unwrap_or_else(|| id.to_string()),
            state: self.state(),
            generation: self.generation,
            last_rev: self.last_rev,
            next_cursor: self.last_rev,
            turns: self.turns,
            input_count: self.claims.len() as u64,
            model_ref: self.model_ref.clone(),
            title: self.title.clone(),
            mode: mode_name(mode),
            pending_call: self.pending.as_ref().map(|asked| AskedView {
                call_id: asked.call_id.clone(),
                turn: asked.turn,
                target: asked.target.clone(),
            }),
            created_at: self.created_ms.map(|ms| ms / 1000),
            record_path: record.display().to_string(),
        }
    }
}

/// The body of a create request. Unknown fields are refused rather than
/// ignored: a field this build does not read is a request it cannot honour.
#[derive(Clone, Debug, serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct NewSession {
    #[serde(default)]
    title: Option<String>,
    #[serde(default)]
    mode: Option<String>,
    /// The model reference the session runs under. The wire key is the
    /// contract's `model`.
    #[serde(default, rename = "model")]
    model_ref: Option<String>,
}

/// The body of an input request.
#[derive(Clone, Debug, serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct NewInput {
    input_id: String,
    text: String,
    /// The generation the caller believes the record is at. Absent means the
    /// caller is not fenced.
    #[serde(default)]
    generation: Option<u64>,
}

/// The body of a decision request.
#[derive(Clone, Debug, serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct NewDecision {
    decision: Option<String>,
    request_id: String,
    #[serde(default)]
    reason: Option<String>,
    /// The generation the caller believes the record is at.
    #[serde(default)]
    generation: Option<u64>,
}

/// The canonical Telos session id.
///
/// `s-<epoch millis>-<pid>-<16 hex>`. The millisecond and the pid make the
/// id readable and ordered; the 64 random bits make it unguessable and make a
/// collision between two hosts a non-event. The randomness comes from the
/// standard library's randomly seeded hasher, so no dependency is added for it.
///
/// **This is the one mint in the runtime.** The CLI's `session open` and the
/// MCP surface's `session_open` use it too: the old shape (`s-<epoch
/// seconds>-<pid>`) collided inside one process inside one second, so a
/// long-lived server that opened two sessions in the same second refused its
/// own second session as "already open". A canonical id that can collide is
/// not canonical.
pub fn mint_session_id() -> String {
    let millis = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|elapsed| elapsed.as_millis() as u64)
        .unwrap_or(0);
    let mut hasher = RandomState::new().build_hasher();
    hasher.write_u64(millis);
    hasher.write_u32(std::process::id());
    let random = hasher.finish();
    format!("s-{millis}-{}-{random:016x}", std::process::id())
}

/// The mode a session records, as the managed contract carries it.
fn mode_name(mode: ApprovalMode) -> &'static str {
    match mode {
        ApprovalMode::Sovereign => "sovereign",
        ApprovalMode::Guarded => "guarded",
        ApprovalMode::Plan => "plan",
    }
}

/// An id a caller supplies: bounded, printable, and not empty.
fn bounded_id(field: &str, value: &str) -> Result<String, Refusal> {
    if value.is_empty() {
        return Err(Refusal::Malformed(format!("{field}: is empty")));
    }
    if value.len() > MAX_ID_BYTES {
        return Err(Refusal::Malformed(format!(
            "{field}: is {} bytes, over the {MAX_ID_BYTES}-byte bound",
            value.len()
        )));
    }
    if !value.bytes().all(|byte| byte.is_ascii_graphic()) {
        return Err(Refusal::Malformed(format!(
            "{field}: must be printable ASCII"
        )));
    }
    Ok(value.to_string())
}

/// A session id is one directory name: it may not be empty, contain a
/// separator, or be `.`, `..` or a flag. The native `Session::locate` rule,
/// unchanged.
fn check_id_shape(id: &str) -> Result<(), Refusal> {
    if id.is_empty()
        || id.contains('/')
        || id.contains('\\')
        || id == "."
        || id == ".."
        || id.starts_with('-')
    {
        return Err(Refusal::SessionIdShape(id.to_string()));
    }
    Ok(())
}

/// The query string as a map. A repeated key takes its last value.
fn parse_query(query: &str) -> std::collections::BTreeMap<String, String> {
    let mut map = std::collections::BTreeMap::new();
    for pair in query.split('&') {
        if pair.is_empty() {
            continue;
        }
        let (key, value) = match pair.split_once('=') {
            Some((key, value)) => (key, value),
            None => (pair, ""),
        };
        map.insert(key.to_string(), value.to_string());
    }
    map
}

/// Wall-clock milliseconds, for a row that carries a time.
fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|elapsed| elapsed.as_millis() as i64)
        .unwrap_or(0)
}

/// Write a JSON file atomically (temp + rename), so a reader never sees a
/// half-written one.
fn write_json(path: &Path, value: &Value) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let tmp = path.with_extension(format!("tmp.{}", std::process::id()));
    let text = serde_json::to_string_pretty(value)
        .map_err(|error| std::io::Error::new(std::io::ErrorKind::InvalidData, error))?;
    std::fs::write(&tmp, text)?;
    std::fs::rename(&tmp, path)
}

/// A serialisable value as a JSON value, or the refusal that names why it is
/// not one.
fn to_value<T: serde::Serialize>(value: &T) -> Result<Value, Refusal> {
    serde_json::to_value(value).map_err(|error| Refusal::Malformed(format!("render: {error}")))
}

#[cfg(test)]
#[path = "session_endpoint_tests.rs"]
mod tests;
