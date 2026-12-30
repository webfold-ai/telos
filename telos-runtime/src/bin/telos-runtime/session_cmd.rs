//! `telos-runtime session` — the agent-first conversation surface (W47/T1). The brief's design
//! law, as code: the session store (W04) is the one record, the turn engine is the existing
//! agent loop, and the operator channel (IL4/A1) is the one decision surface. A session is a
//! directory under `<work>/sessions/<id>/`: `session.json` (the launch choices),
//! `events.jsonl` (the W04 store record, written only by [`telos_agent::SessionHost`]
//! through the one append seam, so its digest chain is the chain `telos-runtime resume --last`
//! verifies), `answers.jsonl` (operator answers, one bound to one `call_id`), `state.json`
//! (the lifecycle this surface last wrote) and `closed.json` (the close marker). Every read
//! goes through [`crate::verify_record`]; the mutable fields never touch the record.
//!
//! Exit codes: 0 settled; 1 I/O, log or provider failure; 2 usage; 3 a typed refusal, named;
//! 4 the turn stopped awaiting an operator decision. The last two are this surface's own —
//! [`telos_agent::types::exit`] carries only `OK`, `FAILURE`, `USAGE`, `CANCELLED`.
//!
//! **`awaiting approval`** is read from the operator channel's OWN settled decisions
//! ([`SessionHost::decisions`], [`telos_agent::host::DecidedBy::NoAnswer`]), not from a log
//! substring: the seam records exactly one result per asked call, so an empty channel is a
//! denial by the absent verdict, not a suspension. `session answer` binds its verdict to the
//! `call_id` it was refused against.
//!
//! **W47/T3 — the suspension.** `send` arms the channel to SUSPEND on a guarded call
//! ([`SessionHost::set_approval_wait`], [`SessionHost::set_answer_source`]): the dispatch
//! blocks inside the verdict waiting for an answer bound to that `call_id`, the question
//! stays visible through [`SessionHost::pending_request`], and `--answer-timeout` bounds the
//! wait — a bound that runs out refuses BY NAME (`timeout`), never a silent grant.
//! `--until approval` arms a zero wait, so the turn returns at once with the durable awaiting
//! row written on the way out; `--until settle` arms `--answer-timeout` and holds the turn
//! open instead. The answers file is what another process writes, so an answer resolves a call
//! the first process is holding, and a restart reads the same durable row: the RECORD
//! (`events.jsonl`) is authoritative, so a row the record no longer corroborates is not a
//! suspension.
#[path = "session_cmd_awaiting.rs"]
mod awaiting;
#[path = "session_cmd_census.rs"]
mod census;
#[path = "session_cmd_list.rs"]
mod list;
#[path = "session_cmd_watch.rs"]
mod watch;
use crate::drive_turn;
use crate::run_config;
use crate::verify_record;
use awaiting::{
    answer_for, answer_row, answer_source, append_answer, awaiting_decision, clear_awaiting,
    pending_call, read_awaiting, submit_answer, PendingCall,
};
use telos_agent::types::{exit, Event, EventKind, SessionOutcome, Toolset};
use telos_agent::{model_loop, providers, SessionHost};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
/// A typed refusal: the named reason a verb exits [`EXIT_REFUSED`] (3) on.
#[derive(Debug, PartialEq, Eq)]
struct Refused(String);
impl std::fmt::Display for Refused {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}
impl Refused {
    fn new(message: impl Into<String>) -> Self {
        Refused(message.into())
    }
}
/// A turn refused by the loop or the record, as opposed to an I/O failure.
const EXIT_REFUSED: i32 = 3;
/// The turn stopped awaiting an operator decision.
const EXIT_AWAITING: i32 = 4;
/// One turn per answer, at most this many: a model that re-asks forever cannot spin
const MAX_REDRIVES: u32 = 8;
/// One verb's argv, parsed before any side effect. An unknown flag or a value flag with
#[derive(Default)]
struct Flags {
    values: Vec<(&'static str, String)>,
    booleans: Vec<String>,
    positionals: Vec<String>,
}
impl Flags {
    fn parse(
        args: &[String],
        values: &[&'static str],
        bools: &[&'static str],
    ) -> Result<Self, String> {
        let mut flags = Flags::default();
        let mut rest = args.iter().map(String::as_str);
        while let Some(arg) = rest.next() {
            match values.iter().find(|flag| **flag == arg) {
                Some(flag) => {
                    let value = rest
                        .next()
                        .filter(|value| !value.starts_with("--"))
                        .ok_or_else(|| format!("missing value for {flag}"))?;
                    flags.values.push((*flag, value.to_string()));
                }
                None if bools.contains(&arg) => flags.booleans.push(arg.to_string()),
                None if arg.starts_with('-') => return Err(format!("unknown argument {arg}")),
                None => flags.positionals.push(arg.to_string()),
            }
        }
        Ok(flags)
    }
    /// The value of `name`, last occurrence winning.
    fn value(&self, name: &str) -> Option<&str> {
        self.values
            .iter()
            .rev()
            .find(|(flag, _)| *flag == name)
            .map(|(_, value)| value.as_str())
    }
    fn is_set(&self, name: &str) -> bool {
        self.booleans.iter().any(|flag| flag == name)
    }
    /// A value flag as a non-negative integer; a malformed number names the flag.
    fn count(&self, name: &str) -> Result<Option<u64>, String> {
        match self.value(name) {
            None => Ok(None),
            Some(raw) => raw
                .parse::<u64>()
                .map(Some)
                .map_err(|_| format!("{name} must be a non-negative integer, not {raw:?}")),
        }
    }
    /// Exactly one positional — the session id, on every verb but `send`.
    fn id(&self) -> Result<String, String> {
        match (self.positionals.len(), self.positionals.first()) {
            (1, Some(id)) => Ok(id.clone()),
            (len, _) => Err(format!("expected the session ID, got {len} arguments")),
        }
    }
    /// At most `n` positionals.
    fn at_most(&self, n: usize) -> Result<(), String> {
        match self.positionals.get(n) {
            Some(extra) => Err(format!("unexpected argument {extra:?}")),
            None => Ok(()),
        }
    }
}
/// Print a usage diagnostic and return the frozen usage code (2).
fn usage(message: impl std::fmt::Display) -> i32 {
    eprintln!("telos-runtime: {message}");
    exit::USAGE
}
/// Print a typed refusal and return [`EXIT_REFUSED`].
fn refusal(refused: Refused) -> i32 {
    eprintln!("telos-runtime: {refused}");
    EXIT_REFUSED
}
/// `telos-runtime session` — dispatch.
pub fn run(args: &[String]) -> i32 {
    let Some(verb) = args.first().map(String::as_str) else {
        return usage("telos-runtime session <open|send|events|answer|status|list|watch|close>");
    };
    let rest = &args[1..];
    match verb {
        "open" => open_verb(rest),
        "send" => send_verb(rest),
        "events" => events_verb(rest),
        "answer" => answer_verb(rest),
        "status" => status_verb(rest),
        "list" => list::list_verb(rest),
        "watch" => watch::watch_verb(rest),
        "close" => close_verb(rest),
        "help" | "--help" | "-h" => {
            println!(
                "telos-runtime session open [--title T] [--agent ROLE] [--mode sovereign|guarded|plan] \
                 [--work DIR] [--id ID] [--mock FIXTURE] [--json]\n\
                 telos-runtime session send ID \"text\" [--events FILE] [--mock FIXTURE] \
                 [--until approval|settle] [--answer-timeout SECS] [--work DIR]\n\
                 telos-runtime session events ID [--after N] [--follow] [--work DIR]\n\
                 telos-runtime session answer ID --call CALL_ID (--allow [--window N] | --deny [REASON]) \
                 [--reason R] [--work DIR] [--json]\n\
                 telos-runtime session status ID [--work DIR] [--json]\n\
                 telos-runtime session list [--work DIR] [--json]\n\
                 telos-runtime session watch ID [--work DIR] [--json]\n\
                 telos-runtime session close ID [--work DIR] [--json]"
            );
            exit::OK
        }
        other => usage(format!(
            "unknown session verb {other:?} (open|send|events|answer|status|list|watch|close)"
        )),
    }
}
/// Everything one verb addresses. `work` is the tools' working directory (what `telos-runtime
#[derive(Clone)]
struct Session {
    id: String,
    work: PathBuf,
    events: PathBuf,
    answers: PathBuf,
    state: PathBuf,
    awaiting: PathBuf,
    closed: PathBuf,
    descriptor: PathBuf,
}
impl Session {
    fn locate(work: &str, id: &str) -> Result<Self, Refused> {
        let dir = session_dir(&PathBuf::from(work), id)?;
        Ok(Session {
            id: id.to_string(),
            work: PathBuf::from(work),
            events: dir.join("events.jsonl"),
            answers: dir.join("answers.jsonl"),
            state: dir.join("state.json"),
            awaiting: dir.join("awaiting.json"),
            closed: dir.join("closed.json"),
            descriptor: dir.join("session.json"),
        })
    }
    /// The verified record, checked against the session id: replay, digest chain,
    fn identified(&self) -> Result<(telos_agent::eventlog::Resumed, Vec<Event>), Refused> {
        if !self.events.is_file() {
            return Err(Refused::new(format!(
                "session {} has no record at {}",
                self.id,
                self.events.display()
            )));
        }
        let resumed = verify_record(&self.events)
            .map_err(|e| Refused::new(format!("{}: {e:#}", self.events.display())))?;
        match telos_agent::orchestrate::tasks::session_id(&resumed.events) {
            Some(record) if record == self.id => {}
            Some(record) => {
                return Err(Refused::new(format!(
                    "{} records session {record:?}, not {:?}",
                    self.events.display(),
                    self.id
                )))
            }
            None => {
                return Err(Refused::new(format!(
                    "{} has no session_started event to identify a session",
                    self.events.display()
                )))
            }
        }
        let events = resumed.events.clone();
        Ok((resumed, events))
    }
    /// The located session AND its verified record.
    fn resolved(work: &str, id: &str) -> Result<(Self, Vec<Event>), Refused> {
        let session = Session::locate(work, id)?;
        let events = session.identified()?.1;
        Ok((session, events))
    }
    /// Refuse a closed session: `session close` ends the conversation.
    fn require_open(&self) -> Result<(), Refused> {
        if self.closed.is_file() {
            return Err(Refused::new(format!(
                "session {} is closed; open another session to continue",
                self.id
            )));
        }
        Ok(())
    }
    /// The mock fixture the session was opened with, if any. An absent descriptor is no
    fn mock(&self) -> Option<String> {
        let value = std::fs::read_to_string(&self.descriptor)
            .ok()
            .and_then(|text| serde_json::from_str::<Value>(&text).ok())?;
        value.get("mock")?.as_str().map(str::to_string)
    }
}
/// `<work>/sessions/<id>` — the one place a session id becomes a path. The id must be ONE
fn session_dir(work: &Path, id: &str) -> Result<PathBuf, Refused> {
    if id.is_empty() {
        return Err(Refused::new("a session id is required"));
    }
    if id.contains('/') || id.contains('\\') || id == "." || id == ".." || id.starts_with('-') {
        return Err(Refused::new(format!(
            "session id {id:?} must be one directory name under sessions/"
        )));
    }
    Ok(work.join("sessions").join(id))
}
/// The id `session open` mints: the runtime's one canonical mint,
/// `telos_runtime::session_endpoint::mint_session_id`. The old local shape
/// (`s-<epoch seconds>-<pid>`) collided inside one process inside one second,
/// so it is the canonical mint now and every surface issues the same shape.
fn mint_id() -> String {
    telos_runtime::session_endpoint::mint_session_id()
}
/// Wall-clock milliseconds for a receipt. `0` when the clock cannot be read: a receipt
fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}
/// Write a JSON file atomically (temp + rename), so a reader never sees a half-written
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
/// Print one JSON value on stdout; a serialization failure is an error, never an empty
fn print_json(value: &Value) -> i32 {
    match serde_json::to_string(value) {
        Ok(text) => {
            println!("{text}");
            exit::OK
        }
        Err(e) => {
            eprintln!("telos-runtime: serialize row: {e}");
            exit::FAILURE
        }
    }
}
/// The lifecycle row `send` writes and `status` reads: the surface's own state, not a
fn write_state(session: &Session, state: &str, call: Option<&str>) {
    let row = json!({"state": state, "call": call, "session": session.id, "updated_ms": now_ms()});
    if let Err(e) = write_json(&session.state, &row) {
        eprintln!(
            "telos-runtime: write {}: {e} (the state row is advisory)",
            session.state.display()
        );
    }
}
/// The state row as read back, or `idle`: absence of data is not a running turn.
fn read_state(session: &Session) -> String {
    std::fs::read_to_string(&session.state)
        .ok()
        .and_then(|text| serde_json::from_str::<Value>(&text).ok())
        .and_then(|value| value.get("state")?.as_str().map(str::to_string))
        .unwrap_or_else(|| "idle".into())
}
/// `sovereign|guarded|plan`, defaulting to the mode an invocation naming none resolves
fn parse_mode(name: Option<&str>) -> Result<telos_agent::types::ApprovalMode, String> {
    use telos_agent::types::ApprovalMode;
    match name {
        None => Ok(ApprovalMode::default()),
        Some("sovereign") => Ok(ApprovalMode::Sovereign),
        Some("guarded") => Ok(ApprovalMode::Guarded),
        Some("plan") => Ok(ApprovalMode::Plan),
        Some(other) => Err(format!("unknown --mode {other:?} (sovereign|guarded|plan)")),
    }
}
/// The record's own `session_started` row: the session's mode and model. A later model
fn session_started(events: &[Event]) -> Option<&telos_agent::types::SessionStarted> {
    events.iter().find_map(|event| match &event.kind {
        EventKind::SessionStarted(started) => Some(started),
        _ => None,
    })
}
// `session open`
/// `session open [--title T] [--agent ROLE] [--mode M] [--work DIR] [--mock FIXTURE]
fn open_verb(args: &[String]) -> i32 {
    let flags = match Flags::parse(
        args,
        &["--title", "--agent", "--mode", "--work", "--id", "--mock"],
        &["--json"],
    ) {
        Ok(f) => f,
        Err(message) => return usage(message),
    };
    if let Err(message) = flags.at_most(0) {
        return usage(message);
    }
    let id = flags
        .value("--id")
        .map(str::to_string)
        .unwrap_or_else(mint_id);
    let session = match Session::locate(flags.value("--work").unwrap_or("."), &id) {
        Ok(s) => s,
        Err(r) => return refusal(r),
    };
    if session.events.exists() {
        return refusal(Refused::new(format!(
            "session {id} already has a record at {}",
            session.events.display()
        )));
    }
    let mode = match parse_mode(flags.value("--mode")) {
        Ok(mode) => mode,
        Err(message) => return usage(message),
    };
    // Resolved exactly as `telos-runtime agent --agent` resolves it: a role outside the finite
    // registry of `[model.roles]` is refused by name, never a fallback model.
    let model = match flags.value("--agent") {
        None => "deepseek/deepseek-chat".to_string(),
        Some(role) => {
            let resolved = crate::load_effective(&session.work, &[]).and_then(|effective| {
                telos_core::settings::resolve_role(&effective, role).map_err(|e| e.to_string())
            });
            match resolved {
                Ok(model) => model,
                Err(message) => return usage(message),
            }
        }
    };
    let mock = match flags.value("--mock").map(Path::new) {
        None => None,
        // Recorded absolute, so a later `send` resolves it whatever its cwd is.
        Some(path) => match providers::mock::MockProvider::from_fixture(path) {
            Ok(_) => Some(
                std::fs::canonicalize(path)
                    .unwrap_or_else(|_| path.to_path_buf())
                    .display()
                    .to_string(),
            ),
            Err(e) => return usage(format!("--mock {}: {e:#}", path.display())),
        },
    };
    if let Some(dir) = session.events.parent() {
        if let Err(e) = std::fs::create_dir_all(dir) {
            eprintln!("telos-runtime: create {}: {e}", dir.display());
            return exit::FAILURE;
        }
    }
    let opened = SessionHost::open_titled(
        &session.events,
        &session.work,
        &model,
        telos_agent::approvals::NamedMode::new(Some(mode)),
        Toolset::Coding,
        &session.id,
        flags.value("--title").map(str::to_string),
        None,
    );
    let mut host = match opened {
        Ok(host) => host,
        Err(e) => {
            eprintln!("telos-runtime: open session {}: {e}", session.id);
            return exit::FAILURE;
        }
    };
    // INTENT-W43: the controller-derived deployment authority every other fresh-record
    // route installs, so the session's turns execute instead of recording a denial.
    match telos_agent::host::DeploymentController::current() {
        Ok((deployment, authority)) => host.set_deployment(deployment, authority),
        Err(e) => {
            eprintln!("telos-runtime: derive the session's deployment authority: {e:#}");
            return exit::FAILURE;
        }
    }
    drop(host);
    let descriptor = json!({
        "id": session.id,
        "title": flags.value("--title"),
        "agent": flags.value("--agent"),
        "mode": format!("{mode:?}").to_lowercase(),
        "model": model,
        "work": session.work.display().to_string(),
        "events": session.events.display().to_string(),
        "mock": mock,
        "created_ms": now_ms(),
    });
    if let Err(e) = write_json(&session.descriptor, &descriptor) {
        eprintln!("telos-runtime: write {}: {e}", session.descriptor.display());
        return exit::FAILURE;
    }
    write_state(&session, "idle", None);
    if flags.is_set("--json") {
        return print_json(&descriptor);
    }
    println!("{}", session.id);
    exit::OK
}
/// Where `send` stops watching for a decision.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Until {
    /// Return as soon as the turn stops at an unanswered cut-in (exit 4).
    Approval,
    /// Wait for the operator's answer and re-drive until the turn settles, or until
    Settle,
}
fn parse_until(name: Option<&str>) -> Result<Until, String> {
    match name {
        None | Some("approval") => Ok(Until::Approval),
        Some("settle") => Ok(Until::Settle),
        Some(other) => Err(format!("unknown --until {other:?} (approval|settle)")),
    }
}
/// The exit code for a turn that settled with no decision owed: the frozen mapping
fn settled_exit(outcome: SessionOutcome) -> i32 {
    match outcome {
        SessionOutcome::Complete => exit::OK,
        SessionOutcome::Cancelled => exit::CANCELLED,
        SessionOutcome::Error => exit::FAILURE,
    }
}
/// The providers one turn is driven against: a recorded mock fixture (`--mock`, named at
enum Provider {
    Mock(providers::mock::MockProvider),
    Real(providers::openai_compat::OpenAiCompat),
}
impl providers::ChatProvider for Provider {
    fn stream_turn(
        &mut self,
        request: &providers::TurnRequest,
    ) -> Result<providers::TurnResponse, providers::retry::ProviderError> {
        match self {
            Provider::Mock(p) => p.stream_turn(request),
            Provider::Real(p) => p.stream_turn(request),
        }
    }
}
/// The provider for `model`, or the exit code and diagnostic a refusal carries: a bad
fn connect(
    model: &str,
    mock: Option<&str>,
    work: &Path,
) -> Result<(Provider, String), (i32, String)> {
    if let Some(fixture) = mock {
        return match providers::mock::MockProvider::from_fixture(Path::new(fixture)) {
            Ok(p) => Ok((Provider::Mock(p), "mock/recorded".to_string())),
            Err(e) => Err((exit::USAGE, format!("--mock {fixture}: {e:#}"))),
        };
    }
    let model_ref = providers::ModelRef::parse(model).map_err(|e| (exit::USAGE, e.to_string()))?;
    let opt_in = providers::credentials::ResolverOptIn {
        allow_auth_json: true,
        intent_toml: work
            .join("intent.toml")
            .is_file()
            .then(|| work.join("intent.toml")),
    };
    let endpoint_ctx = providers::EndpointCtx {
        google_project: std::env::var("GOOGLE_CLOUD_PROJECT").ok(),
        google_location: std::env::var("GOOGLE_CLOUD_LOCATION").ok(),
        xiaomi_base_url: std::env::var("XIAOMI_BASE_URL").ok(),
        gateway_base_url: None,
    };
    match providers::openai_compat::OpenAiCompat::connect(&model_ref, &endpoint_ctx, &opt_in) {
        Ok((client, provenance)) => {
            eprintln!("telos-runtime: credential {provenance}");
            Ok((Provider::Real(client), model.to_string()))
        }
        Err(e) => Err((exit::FAILURE, format!("connect {model}: {e:#}"))),
    }
}
/// Re-open the session's record for append: the same seam `-c` / `--session` continues
fn reopen(
    session: &Session,
    mode: telos_agent::types::ApprovalMode,
) -> anyhow::Result<SessionHost> {
    let mut host = SessionHost::reopen(
        &session.events,
        &session.work,
        telos_agent::approvals::NamedMode::new(Some(mode)),
        Toolset::Coding,
        Box::new(telos_core::clock::OsClock::new()),
    )?;
    let (deployment, authority) = telos_agent::host::DeploymentController::current()?;
    host.set_deployment(deployment, authority);
    Ok(host)
}
/// Wait for an answer bound to `call`, polling every 100 ms up to `timeout` seconds.
fn wait_for_answer(session: &Session, call: &PendingCall, timeout: u64) -> bool {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(timeout);
    loop {
        if answer_for(session, &call.call_id).is_ok_and(|row| row.is_some()) {
            return true;
        }
        if std::time::Instant::now() >= deadline {
            return false;
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
}
/// `session send ID "text"` — admit one turn and stream that turn's events to stdout as
fn send_verb(args: &[String]) -> i32 {
    let flags = match Flags::parse(
        args,
        &[
            "--work",
            "--events",
            "--mock",
            "--until",
            "--answer-timeout",
        ],
        &["--json"],
    ) {
        Ok(f) => f,
        Err(message) => return usage(message),
    };
    if flags.is_set("--json") {
        return usage("session send streams its events as JSONL on stdout already; drop --json");
    }
    if flags.at_most(2).is_err() {
        return usage("telos-runtime session send takes ID \"text\" — quote the turn text");
    }
    let id = flags.positionals.first().cloned().unwrap_or_default();
    let text = flags.positionals.get(1).cloned().unwrap_or_default();
    let until = match parse_until(flags.value("--until")) {
        Ok(until) => until,
        Err(message) => return usage(message),
    };
    let timeout = match flags.count("--answer-timeout") {
        Ok(seconds) => seconds.unwrap_or(60),
        Err(message) => return usage(message),
    };
    let mut session = match Session::locate(flags.value("--work").unwrap_or("."), &id) {
        Ok(s) => s,
        Err(r) => return refusal(r),
    };
    if let Some(path) = flags.value("--events") {
        session.events = PathBuf::from(path);
    }
    if let Err(r) = session.require_open() {
        return refusal(r);
    }
    let events = match session.identified() {
        Ok((_, events)) => events,
        Err(r) => return refusal(r),
    };
    let Some(started) = session_started(&events) else {
        return refusal(Refused::new(format!(
            "{} has no session_started to name a mode and model",
            session.events.display()
        )));
    };
    let (mode, model) = (started.approval, started.model.clone());
    let mock = flags
        .value("--mock")
        .map(str::to_string)
        .or_else(|| session.mock());
    let (mut provider, model_str) = match connect(&model, mock.as_deref(), &session.work) {
        Ok(pair) => pair,
        Err((code, message)) => {
            eprintln!("telos-runtime: {message}");
            return code;
        }
    };
    let mut host = match reopen(&session, mode) {
        Ok(host) => host,
        Err(e) => {
            eprintln!("telos-runtime: reopen session {}: {e}", session.id);
            return exit::FAILURE;
        }
    };
    // W47/T3: the channel SUSPENDS on a guarded call instead of refusing the empty
    // queue. The source records the question durably and re-reads the answers file on
    // every poll, so an answer written by ANOTHER process resumes the dispatch
    // suspended here. `--until settle` names the bound (`--answer-timeout`) and holds
    // the turn open for it; `--until approval` asks the source exactly once, so the
    // awaiting row lands on disk and the turn returns at once.
    host.set_answer_source(Some(answer_source(session.clone())));
    host.set_approval_wait(match until {
        Until::Settle => Some(std::time::Duration::from_secs(timeout)),
        Until::Approval => Some(std::time::Duration::ZERO),
    });
    write_state(&session, "running", None);
    let stream_from = host.events().len();
    let mut redrives = 0u32;
    let (outcome, awaiting) = loop {
        let prior = match model_loop::project_prior_turns(host.events()) {
            Ok(prior) => prior,
            Err(e) => {
                drop(host);
                print_turn_rows(&session, stream_from);
                eprintln!("telos-runtime: project the session's prior turns: {e:#}");
                return exit::FAILURE;
            }
        };
        let ordinal = host.events().len() as u64;
        let driven = drive_turn(
            &mut host,
            &run_config(&model_str, &session.work),
            ordinal,
            &prior,
            text.clone(),
            &mut provider,
        );
        let driven = match driven {
            Ok(driven) => driven,
            // The turn's own rows are the record up to the failure, so a consumer reads
            // the run up to the point it stopped.
            Err(e) => {
                drop(host);
                print_turn_rows(&session, stream_from);
                eprintln!("telos-runtime: run turn: {e:#}");
                return EXIT_REFUSED;
            }
        };
        let (outcome, _, _, _) = driven;
        let Some((call, reason)) = awaiting_decision(&host) else {
            break (outcome, None);
        };
        write_state(&session, "awaiting_approval", Some(&call.call_id));
        if until == Until::Approval {
            break (outcome, Some((call, reason)));
        }
        // `--until settle`: the wait above already held the turn open for an answer.
        // One that arrives after the wait ran out is still submitted here, so the
        // re-asked call is settled by it rather than asked a third time.
        redrives += 1;
        let answered = match submit_answer(&host, &session, &call) {
            Ok(answered) => answered,
            Err(r) => {
                drop(host);
                print_turn_rows(&session, stream_from);
                return refusal(r);
            }
        };
        if redrives > MAX_REDRIVES || !(answered || wait_for_answer(&session, &call, timeout)) {
            break (outcome, Some((call, reason)));
        }
    };
    drop(host);
    print_turn_rows(&session, stream_from);
    // The message links to the store: after a run the transcript is at a known path,
    // not a convention the caller has to reconstruct.
    eprintln!(
        "telos-runtime: session {} store {}",
        session.id,
        store_dir(&session)
    );
    match awaiting {
        Some((call, reason)) => {
            // The decision is still owed, so the session is still awaiting it: a
            // timeout names the wait that ran out, and it is the refusal that is on
            // the record — never a grant and never a settled turn.
            write_state(&session, "awaiting_approval", Some(&call.call_id));
            eprintln!(
                "telos-runtime: session {} awaits a decision on call {} ({} on turn {}): {reason}",
                session.id, call.call_id, call.target, call.turn
            );
            EXIT_AWAITING
        }
        None => {
            // Settled with nothing owed: the suspension, if there was one, is over.
            clear_awaiting(&session);
            write_state(&session, "idle", None);
            settled_exit(outcome)
        }
    }
}
/// This invocation's rows: the record past `stream_from`, each printed as the record's own
fn print_turn_rows(session: &Session, stream_from: usize) {
    let replayed = match telos_agent::eventlog::replay(&session.events) {
        Ok(replayed) => replayed,
        Err(e) => {
            eprintln!("telos-runtime: replay {}: {e:#}", session.events.display());
            return;
        }
    };
    for event in replayed.events.iter().skip(stream_from) {
        match serde_json::to_string(event) {
            Ok(line) => println!("{line}"),
            Err(e) => eprintln!("telos-runtime: serialize event row: {e}"),
        }
    }
}
/// The rows `--after N` prints, each with the index the cursor names. `index` is the row's
fn rows_after(events: &[Event], after: u64) -> Vec<(u64, Event)> {
    events
        .iter()
        .enumerate()
        .filter(|(position, _)| (*position as u64) + 1 > after)
        .map(|(position, event)| ((position as u64) + 1, event.clone()))
        .collect()
}
/// `session events ID [--after N] [--follow] [--idle-ms MS]` — the incremental read,
fn events_verb(args: &[String]) -> i32 {
    let flags = match Flags::parse(args, &["--work", "--after"], &["--follow"]) {
        Ok(f) => f,
        Err(message) => return usage(message),
    };
    let id = match flags.id() {
        Ok(id) => id,
        Err(message) => return usage(message),
    };
    let after = match flags.count("--after") {
        Ok(after) => after.unwrap_or(0),
        Err(message) => return usage(message),
    };
    // Refused BEFORE the read: a usage error writes nothing to stdout, and `watch` is
    // this surface's live tail.
    if flags.is_set("--follow") {
        return usage("session events --follow is `telos-runtime session watch ID --json`");
    }
    let (_, events) = match Session::resolved(flags.value("--work").unwrap_or("."), &id) {
        Ok(pair) => pair,
        Err(r) => return refusal(r),
    };
    for (index, event) in rows_after(&events, after) {
        if let Err(e) = print_indexed(index, &event) {
            eprintln!("telos-runtime: serialize event row: {e}");
            return exit::FAILURE;
        }
    }
    exit::OK
}
/// Print one indexed row: the record's own event plus the `index` the cursor names, so a
/// consumer resumes with `--after <index>`.
fn print_indexed(index: u64, event: &Event) -> serde_json::Result<()> {
    let mut value = serde_json::to_value(event)?;
    if let Value::Object(map) = &mut value {
        map.insert("index".to_string(), json!(index));
    }
    println!("{}", serde_json::to_string(&value)?);
    Ok(())
}
/// `session answer ID --call CALL_ID (--allow [--window N] | --deny [REASON])` — resolve
fn answer_verb(args: &[String]) -> i32 {
    let flags = match Flags::parse(
        args,
        &["--work", "--call", "--reason", "--window"],
        &["--json", "--allow", "--deny"],
    ) {
        Ok(f) => f,
        Err(message) => return usage(message),
    };
    if let Err(message) = flags.at_most(2) {
        return usage(message);
    }
    let allow = flags.is_set("--allow");
    if allow == flags.is_set("--deny") {
        return usage("session answer needs exactly one of --allow or --deny");
    }
    let Some(call) = flags.value("--call") else {
        return usage("session answer requires --call CALL_ID");
    };
    let window = match flags.count("--window") {
        Ok(window) => window,
        Err(message) => return usage(message),
    };
    if !allow && window.is_some() {
        return usage("--window grants a window; a refusal grants none, so drop it");
    }
    let id = match flags.id() {
        Ok(id) => id,
        Err(message) => return usage(message),
    };
    let reason = flags
        .value("--reason")
        .map(str::to_string)
        .or_else(|| flags.positionals.get(1).cloned());
    let (session, events) = match Session::resolved(flags.value("--work").unwrap_or("."), &id) {
        Ok(pair) => pair,
        Err(r) => return refusal(r),
    };
    if let Err(r) = session.require_open() {
        return refusal(r);
    }
    let pending = match check_answer(&session.id, &events, call) {
        Ok(pending) => pending,
        Err(r) => return refusal(r),
    };
    let row = answer_row(&pending, allow, window, reason.as_deref());
    if let Err(e) = append_answer(&session, &row) {
        eprintln!("telos-runtime: write {}: {e}", session.answers.display());
        return exit::FAILURE;
    }
    if flags.is_set("--json") {
        return print_json(&row);
    }
    let granted = match window {
        Some(turns) => format!(" window={turns}"),
        None => String::new(),
    };
    println!(
        "answer: session={} call={} target={} {}{granted}",
        session.id,
        pending.call_id,
        pending.target,
        if allow { "allow" } else { "deny" },
    );
    exit::OK
}
/// The call an answer names, or the refusal that stops it. Pure over the record, so
fn check_answer(session: &str, events: &[Event], call: &str) -> Result<PendingCall, Refused> {
    let Some(pending) = pending_call(events) else {
        return Err(Refused::new(format!(
            "session {session} has no pending decision: every asked call settled"
        )));
    };
    if pending.call_id != call {
        return Err(Refused::new(format!(
            "call {call:?} does not match the pending decision {:?} ({} {} on turn {})",
            pending.call_id, pending.name, pending.target, pending.turn
        )));
    }
    Ok(pending)
}
/// What a record has spent, folded from its own `response` rows: the responses answered
/// and the tokens the provider reported. A response reporting no usage is still counted:
/// absent usage is unknown, never a priced total.
fn spend_of(events: &[Event]) -> (u64, u64, u64) {
    let (mut responses, mut tokens_in, mut tokens_out) = (0u64, 0u64, 0u64);
    for event in events {
        let EventKind::Response(response) = &event.kind else {
            continue;
        };
        responses += 1;
        tokens_in += response.in_tokens.unwrap_or(0);
        tokens_out += response.out_tokens.unwrap_or(0);
    }
    (responses, tokens_in, tokens_out)
}
/// `session status ID` — state, model and spend. `state` is `idle`, `running` or
/// The session's store directory — the one place every artefact is written
/// (`session.json`, `events.jsonl` and its `.chain`, `state.json`, `answers.jsonl`).
/// The status output names it so a caller finds the transcript without knowing the
/// `sessions/<id>/` convention.
fn store_dir(session: &Session) -> String {
    session
        .events
        .parent()
        .map(|dir| dir.display().to_string())
        .unwrap_or_default()
}

/// The `status --json` row, pure over the session record so the field set is
/// unit-testable. A mutation that drops `store` or `events_path` reddens
/// `status_row_names_the_session_store`.
fn status_row(session: &Session, events: &[Event]) -> Value {
    let (responses, in_tokens, out_tokens) = spend_of(events);
    let pending = pending_call(events);
    let model = session_started(events).map(|started| started.model.clone());
    // W47/T3: the durable awaiting row, admitted only while the RECORD still shows
    // the call it names — the record is authoritative, so a settled question is never
    // read as a suspension. It outlives the process that is suspended on it, so a
    // second process (and a restart of the first) reads the same question.
    let awaiting = read_awaiting(session, pending.as_ref());
    let state = match &awaiting {
        Some(_) => "awaiting_approval".to_string(),
        None => read_state(session),
    };
    json!({
        "session": session.id,
        "state": state,
        "model": model,
        "events": events.len(),
        "closed": session.closed.is_file(),
        "store": store_dir(session),
        "events_path": session.events.display().to_string(),
        "census": census::counts(events),
        "awaiting": awaiting,
        "pending_call": pending.as_ref().map(|call| json!({
            "call_id": call.call_id, "turn": call.turn,
            "name": call.name, "target": call.target,
        })),
        "spend": {"responses": responses, "in_tokens": in_tokens, "out_tokens": out_tokens},
    })
}

fn status_verb(args: &[String]) -> i32 {
    let flags = match Flags::parse(args, &["--work"], &["--json"]) {
        Ok(f) => f,
        Err(message) => return usage(message),
    };
    let id = match flags.id() {
        Ok(id) => id,
        Err(message) => return usage(message),
    };
    let (session, events) = match Session::resolved(flags.value("--work").unwrap_or("."), &id) {
        Ok(pair) => pair,
        Err(r) => return refusal(r),
    };
    let row = status_row(&session, &events);
    if flags.is_set("--json") {
        return print_json(&row);
    }
    println!(
        "session: {} state={} model={} events={} spend=in:{} out:{} responses={}",
        session.id,
        row["state"],
        row["model"].as_str().unwrap_or("<unknown>"),
        events.len(),
        row["spend"]["in_tokens"],
        row["spend"]["out_tokens"],
        row["spend"]["responses"],
    );
    println!("store: {}", row["store"].as_str().unwrap_or("-"));
    if let Value::Object(census) = &row["census"] {
        let line = census
            .iter()
            .map(|(kind, count)| format!("{kind}={count}"))
            .collect::<Vec<_>>()
            .join(" ");
        println!("census: {line}");
    }
    if let Some(call) = pending_call(&events) {
        println!(
            "pending: call={} turn={} {} target={}",
            call.call_id, call.turn, call.name, call.target
        );
    }
    if let Some(awaiting) = row["awaiting"].as_object() {
        let field = |name: &str| {
            awaiting
                .get(name)
                .and_then(Value::as_str)
                .unwrap_or("-")
                .to_string()
        };
        println!(
            "awaiting: request={} call={} rule={} cwd={}",
            field("request_id"),
            field("call_id"),
            field("rule"),
            field("cwd"),
        );
    }
    exit::OK
}
/// `session close ID` — end the conversation: the record is verified, its fold hash
fn close_verb(args: &[String]) -> i32 {
    let flags = match Flags::parse(args, &["--work"], &["--json"]) {
        Ok(f) => f,
        Err(message) => return usage(message),
    };
    let id = match flags.id() {
        Ok(id) => id,
        Err(message) => return usage(message),
    };
    let (session, events) = match Session::resolved(flags.value("--work").unwrap_or("."), &id) {
        Ok(pair) => pair,
        Err(r) => return refusal(r),
    };
    if session.closed.is_file() {
        return refusal(Refused::new(format!(
            "session {} is already closed",
            session.id
        )));
    }
    let fold = session.identified().map(|(resumed, _)| resumed.recovered);
    let fold = match fold {
        Ok(fold) => fold,
        Err(r) => return refusal(r),
    };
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
#[cfg(test)]
mod tests {
    use super::*;
    fn argv(args: &[&str]) -> Vec<String> {
        args.iter().map(|arg| (*arg).to_string()).collect()
    }
    fn asked(call_id: &str) -> Event {
        Event::new(
            0,
            EventKind::ToolCallRequested(telos_agent::types::ToolCallRequested {
                turn: 1,
                call_id: call_id.into(),
                name: "write".into(),
                args: json!({"path": "greeting.txt"}),
            }),
        )
    }
    fn settled(call_id: &str, ok: bool) -> Event {
        Event::new(
            1,
            EventKind::ToolResultAppended(telos_agent::types::ToolResultAppended {
                turn: 1,
                call_id: call_id.into(),
                ok,
                output: String::new(),
                error: None,
            }),
        )
    }
    /// The cursor contract, and the falsifiable control: `--after N` prints STRICTLY the
    /// rows after N, so event N is never repeated. Making the filter `>= after` reddens
    /// the second and fourth assertions here.
    #[test]
    fn after_cursor_never_repeats_the_cursor_event() {
        let events = vec![asked("a"), asked("b"), asked("c")];
        let indices = |after: u64| {
            rows_after(&events, after)
                .into_iter()
                .map(|(index, _)| index)
                .collect::<Vec<u64>>()
        };
        assert_eq!(
            indices(0),
            vec![1, 2, 3],
            "--after 0 prints the whole record"
        );
        assert_eq!(indices(1), vec![2, 3], "--after 1 must not repeat event 1");
        assert!(!indices(1).contains(&1), "event 1 was already read");
        assert_eq!(
            indices(3),
            Vec::<u64>::new(),
            "--after the last row prints nothing"
        );
    }
    /// An answer is bound to the record's own pending call, and the refusal for any other
    /// call names both ids.
    #[test]
    fn an_answer_for_another_call_is_refused_by_name() {
        let mut events = vec![asked("call_ok"), settled("call_ok", true), asked("call_x")];
        assert_eq!(
            pending_call(&events).map(|c| c.call_id),
            Some("call_x".into())
        );
        assert_eq!(
            check_answer("s1", &events, "call_x").map(|c| c.call_id),
            Ok("call_x".into())
        );
        let refusal =
            check_answer("s1", &events, "call_ok").expect_err("a settled call owes nothing");
        assert!(
            refusal.0.contains("call_ok") && refusal.0.contains("call_x"),
            "the refusal names both ids: {}",
            refusal.0
        );
        events.push(settled("call_x", false));
        assert_eq!(
            check_answer("s1", &events, "call_x").map(|c| c.call_id),
            Ok("call_x".into())
        );
        events.push(settled("call_x", true));
        assert!(
            pending_call(&events).is_none(),
            "a settled call owes no decision"
        );
    }
    /// Usage errors are the frozen code 2, the exits are 0/1/3/4, and a session id is one
    /// directory name under `sessions/`.
    #[test]
    fn usage_exit_codes_and_ids_are_the_named_families() {
        assert!(Flags::parse(&argv(&["--after", "2"]), &["--after"], &[]).is_ok());
        assert!(
            Flags::parse(&argv(&["--after"]), &["--after"], &[]).is_err(),
            "dangling value"
        );
        assert!(
            Flags::parse(&argv(&["--mdoe", "x"]), &["--mode"], &[]).is_err(),
            "typo"
        );
        let stray = Flags::parse(&argv(&["--json", "extra"]), &[], &["--json"]).unwrap();
        assert!(
            stray.at_most(0).is_err(),
            "a stray positional is a usage error"
        );
        assert_eq!(
            (
                settled_exit(SessionOutcome::Complete),
                settled_exit(SessionOutcome::Error),
                EXIT_REFUSED,
                EXIT_AWAITING,
                exit::USAGE
            ),
            (0, 1, 3, 4, 2)
        );
        assert!(
            session_dir(Path::new("w"), "../escape").is_err(),
            "one directory name"
        );
    }
    /// The `status` row names the store a caller reads the transcript from, and
    /// `events_path` points at the authoritative event log. `status_row` is the pure
    /// seam: dropping either field reddens this test.
    #[test]
    fn status_row_names_the_session_store() {
        let session = Session::locate("w", "s-1").expect("one directory name");
        let row = status_row(&session, &[]);
        assert_eq!(row["store"].as_str(), Some("w/sessions/s-1"));
        assert_eq!(
            row["events_path"].as_str(),
            Some("w/sessions/s-1/events.jsonl"),
            "the status row points at the record"
        );
    }
    /// The census names every mechanism that emitted a row, so "did feature X run" is
    /// answerable from the record. A mutation that stops walking the events reddens the
    /// counts, and an absent key is an explicit "did not run".
    #[test]
    fn census_counts_each_mechanism() {
        let counts = census::counts(&[asked("a"), asked("b"), settled("a", true)]);
        assert_eq!(counts.get("tool_call_requested"), Some(&2));
        assert_eq!(counts.get("tool_result_appended"), Some(&1));
        assert!(
            !counts.contains_key("compaction"),
            "a mechanism with no row is absent, not zero"
        );
    }
}
