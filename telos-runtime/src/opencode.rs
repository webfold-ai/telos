//! INTENT-SUP-W2-T5 (`docs/SWARM.md` §8) — the OpenCode dispatch the fleet
//! supervisor launches through.
//!
//! The §8 contract, read authenticated (`supervisor_opencode.rs`), gives four
//! capabilities; the same document gives a fifth, `session.create`, that the
//! deploy path needs. This module uses four of them over HTTP Basic, user
//! `opencode`:
//!
//! - **`session.list`** — `GET /api/session?search=<task>&limit=20` resolves
//!   the worker session for a task. The task id is carried in the session title;
//!   that is the operator's naming convention, and it is also how a new session
//!   is titled.
//! - **`session.create`** — `POST /api/session` creates the session a brand-new
//!   worker is deployed in, titled with the task id. The `200` body is
//!   `{ data: Session.Info }`; `data.id` (`^ses…`) is the correlation.
//! - **`session.active`** — `GET /api/session/active` reports the running
//!   sessions, so a surface can show what the fleet is holding.
//! - **`session.prompt`** — `POST /api/session/{sessionID}/prompt` dispatches,
//!   `text` the only required field. A `200` is the durable admission; the
//!   caller is not blocked on the run.
//! - **`agent.list`** — `GET /api/agent?location.directory=<directory>` reports
//!   the agents the server will accept in `session.create`'s `agent`. The
//!   selector matches an **`Agent.Info.id`**, case-sensitively: measured on
//!   opencode 2.0.22, `agent: "Build"` — the display `name` — fails in 4 ms with
//!   `AgentNotFoundError`, 0 tokens and an empty error body, while
//!   `agent: "build"` runs. [`OpenCodeRoute::check_agent`] is the pre-flight that
//!   turns that into a refusal naming the agent, taken before any session is
//!   created.
//!
//! **The deploy route.** §8's table lists `session.prompt` but not the route
//! that creates the session it prompts. The authenticated document
//! (`GET /openapi.json`, read in `supervisor_opencode.rs`) carries it: `POST
//! /api/session`, `operationId` `session.create`, summary "Create session",
//! request `{ title?, … }`, `200` `{ data: Session.Info }` (`id ^ses…`). This
//! module uses it: a task with no session titled by its id is deployed by
//! creating one titled with the task id, then prompted. The returned session id
//! is the task↔session correlation the caller records durably in the ledger
//! (`fleet_lease`). Creating a session is not inventing a route: it is the route
//! the document gives.
//!
//! The credential is HTTP Basic, user `opencode`, password from
//! `$INTENT_OPENCODE_PASSWORD` or `~/.config/opencode/service.json`. The server
//! address is `$INTENT_OPENCODE_SERVER`, default `127.0.0.1:49374`. The password
//! is never echoed.
//!
//! Trust boundary: this is a tested transport, not a proved one. The connect,
//! read, chunked decode and credential live in `transport`; a connect, read or
//! parse failure there is a `String` refusal, never a panic and never a hang
//! past the timeout.

use std::collections::BTreeSet;
use std::time::Duration;

use crate::fleet::{LaunchError, LaunchRequest};

mod transport;

pub use transport::basic_auth;
use transport::{credential, http, preview, url_encode};

/// `$INTENT_OPENCODE_SERVER` default (`docs/SWARM.md` §8).
pub const DEFAULT_SERVER: &str = "127.0.0.1:49374";
/// The credential file under `$HOME` (`docs/SWARM.md` §8).
pub const SERVICE_JSON: &str = ".config/opencode/service.json";
/// The default connect/read/write timeout for one request.
pub const DEFAULT_TIMEOUT: Duration = Duration::from_secs(15);

/// The launch route the supervisor dispatches through. The §8 client when a
/// credential is available; a named refusal otherwise, so a missing credential
/// is one start-up line and a closed-set blocker per task rather than a panic.
pub enum LaunchRoute {
    /// The §8 client.
    OpenCode(OpenCodeRoute),
    /// Supervised Orca workers ([`crate::orca`]), selected by
    /// `INTENT_FLEET_ROUTE=orca`.
    Orca(crate::orca::OrcaRoute),
    /// No credential, or no server: every launch is this named refusal.
    Refused(String),
}

impl LaunchRoute {
    /// Build the route from the environment (`docs/SWARM.md` §8):
    /// `INTENT_FLEET_ROUTE=orca` selects the Orca route, anything else (or
    /// unset) keeps the OpenCode route.
    pub fn from_env() -> Self {
        if std::env::var("INTENT_FLEET_ROUTE").as_deref() == Ok("orca") {
            return match crate::orca::OrcaRoute::from_env() {
                Ok(route) => Self::Orca(route),
                Err(why) => Self::Refused(why),
            };
        }
        match OpenCodeRoute::from_env() {
            Ok(route) => Self::OpenCode(route),
            Err(why) => Self::Refused(why),
        }
    }

    /// Dispatch one launch, naming the session it deployed through. The `Ok` is
    /// the session id when the route names one (`None` for a route that
    /// dispatched without a session); the `Err` carries the closed-set cause
    /// (`opencode_unavailable` or `dispatch_error: <e>`).
    pub fn launch(&mut self, request: &LaunchRequest) -> Result<Option<String>, LaunchError> {
        match self {
            Self::OpenCode(route) => route.launch(request),
            Self::Orca(route) => route.launch(request),
            Self::Refused(why) => Err(LaunchError::Unavailable(why.clone())),
        }
    }
}

/// The §8 OpenCode dispatch: `session.list` resolves the worker session,
/// `session.create` deploys a brand-new one titled with the task id when none
/// exists, `session.active` reports live state, and `session.prompt` dispatches.
/// A task with no resolvable session is deployed by creating it —
/// `POST /api/session` is the route the authenticated document gives
/// (`docs/SWARM.md` §8) — never by inventing one.
pub struct OpenCodeRoute {
    server: String,
    auth: String,
    timeout: Duration,
}

impl OpenCodeRoute {
    /// A client over an explicit server and HTTP Basic credential string (the
    /// Base64 `user:password` value), for a test or an embedder.
    pub fn new(server: impl Into<String>, auth: impl Into<String>, timeout: Duration) -> Self {
        Self {
            server: server.into(),
            auth: auth.into(),
            timeout,
        }
    }

    /// The client from the environment: server from `$INTENT_OPENCODE_SERVER`,
    /// credential from `$INTENT_OPENCODE_PASSWORD` or the service file.
    pub fn from_env() -> Result<Self, String> {
        let server =
            std::env::var("INTENT_OPENCODE_SERVER").unwrap_or_else(|_| DEFAULT_SERVER.to_string());
        let auth = credential()?;
        Ok(Self {
            server,
            auth,
            timeout: DEFAULT_TIMEOUT,
        })
    }

    /// A one-line description naming the server and the auth shape, never the
    /// password.
    pub fn describe(&self) -> String {
        format!("{} (HTTP Basic, user `opencode`)", self.server)
    }

    /// Dispatch one task: resolve its worker session and prompt it; when no
    /// session is titled with the task id, create one first and prompt that. The
    /// `Ok` names the session the dispatch used, so the caller can record the
    /// task↔session correlation. A create the server refuses is a
    /// [`LaunchError::Dispatch`]; a route that cannot be reached is
    /// [`LaunchError::Unavailable`] — both named, never a fabricated session.
    pub fn launch(&mut self, request: &LaunchRequest) -> Result<Option<String>, LaunchError> {
        let session = match self
            .resolve_session(&request.task)
            .map_err(LaunchError::Unavailable)?
        {
            Some(session) => session,
            None => self.create_session(&request.task)?,
        };
        self.prompt(&session, &dispatch_text(request))
            .map_err(LaunchError::Dispatch)?;
        Ok(Some(session))
    }

    /// `POST /api/session` with `{ "title": <task> }` — deploy a brand-new
    /// worker session for a task whose id names no existing session
    /// (`docs/SWARM.md` §8, `session.create`). The `200` body is
    /// `{ data: Session.Info }`; `data.id` (`^ses…`) is the session.
    ///
    /// A reachability failure is [`LaunchError::Unavailable`]; a `400`
    /// `InvalidRequestError`, a `401`, a parse failure or a `200` without a
    /// usable `data.id` is [`LaunchError::Dispatch`] with what was observed.
    /// Never a session id this route made up.
    pub fn create_session(&self, title: &str) -> Result<String, LaunchError> {
        let payload = serde_json::json!({ "title": title }).to_string();
        let (status, body) = self
            .request(
                "POST",
                "/api/session",
                Some(("application/json", payload.as_bytes())),
            )
            .map_err(LaunchError::Unavailable)?;
        if status != 200 {
            return Err(LaunchError::Dispatch(format!(
                "POST /api/session -> {status}: {}",
                preview(&body)
            )));
        }
        let value: serde_json::Value = serde_json::from_slice(&body).map_err(|error| {
            LaunchError::Dispatch(format!("session.create is not json: {error}"))
        })?;
        value
            .get("data")
            .and_then(|data| data.get("id"))
            .and_then(|id| id.as_str())
            .map(str::to_string)
            .ok_or_else(|| {
                LaunchError::Dispatch(format!(
                    "session.create 200 has no `data.id`: {}",
                    preview(&body)
                ))
            })
    }

    /// `GET /api/session/active` — the ids of the running sessions.
    pub fn active(&self) -> Result<BTreeSet<String>, String> {
        let (status, body) = self.get("/api/session/active")?;
        if status != 200 {
            return Err(format!(
                "GET /api/session/active -> {status}: {}",
                preview(&body)
            ));
        }
        let value: serde_json::Value = serde_json::from_slice(&body)
            .map_err(|error| format!("session/active is not json: {error}"))?;
        let data = value
            .get("data")
            .and_then(|data| data.as_object())
            .ok_or_else(|| "session/active has no `data` object".to_string())?;
        Ok(data.keys().cloned().collect())
    }

    /// `GET /api/session?search=<task>&limit=20`: the first exact-title match,
    /// else the first title containing the task id. The title is the operator's
    /// convention for naming a worker session; it is not state this route
    /// stores.
    pub fn resolve_session(&self, task: &str) -> Result<Option<String>, String> {
        let query = url_encode(task);
        let (status, body) = self.get(&format!("/api/session?search={query}&limit=20"))?;
        if status != 200 {
            return Err(format!("GET /api/session -> {status}: {}", preview(&body)));
        }
        let value: serde_json::Value = serde_json::from_slice(&body)
            .map_err(|error| format!("session list is not json: {error}"))?;
        let rows = value
            .get("data")
            .and_then(|data| data.as_array())
            .ok_or_else(|| "session list has no `data` array".to_string())?;
        let mut containing: Option<String> = None;
        for row in rows {
            let (Some(id), Some(title)) = (
                row.get("id").and_then(|id| id.as_str()),
                row.get("title").and_then(|title| title.as_str()),
            ) else {
                continue;
            };
            if title == task {
                return Ok(Some(id.to_string()));
            }
            if containing.is_none() && title.contains(task) {
                containing = Some(id.to_string());
            }
        }
        Ok(containing)
    }

    /// `POST /api/session/{sessionID}/prompt` with `text`. A 200 is the durable
    /// admission (`docs/SWARM.md` §8: the caller is not blocked on the run); a
    /// 404 or 409 is a named refusal, never a false success.
    pub fn prompt(&self, session: &str, text: &str) -> Result<(), String> {
        let payload = serde_json::json!({ "text": text }).to_string();
        let (status, body) = self.request(
            "POST",
            &format!("/api/session/{session}/prompt"),
            Some(("application/json", payload.as_bytes())),
        )?;
        match status {
            200 => Ok(()),
            404 => Err(format!(
                "session `{session}` not found (404): {}",
                preview(&body)
            )),
            409 => Err(format!(
                "session `{session}` conflict (409): {}",
                preview(&body)
            )),
            other => Err(format!("POST prompt -> {other}: {}", preview(&body))),
        }
    }

    fn get(&self, path: &str) -> Result<(u16, Vec<u8>), String> {
        self.request("GET", path, None)
    }

    fn request(
        &self,
        method: &str,
        path: &str,
        body: Option<(&str, &[u8])>,
    ) -> Result<(u16, Vec<u8>), String> {
        http(
            &self.server,
            method,
            path,
            Some(&self.auth),
            body,
            self.timeout,
        )
    }
}

// ---------------------------------------------------------------------------
// Deploy and observe (`POST /api/session`, `…/prompt`,
// `POST /api/experimental/session/{id}/wait`, `GET /api/session/{id}`)
// ---------------------------------------------------------------------------

/// One deployment's outcome: the session it went into, the inbox message that
/// admitted it, and what the wait observed when the caller asked to observe.
///
/// Every field is an *observation of the server*, not an inference: `session`
/// and `message` are the two `id`s the server returned, `outcome` is
/// `Session.Info.outcome`, `idle` is `Session.Info.time.idle`, and the token
/// figures are `Session.Info.tokens`. A field the server did not carry stays
/// `None`, so "not reported" and "zero" are different answers.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Deployment {
    /// `data.id` of `POST /api/session` (`^ses…`) — the session the agent runs in.
    pub session: String,
    /// `data.id` of `POST /api/session/{id}/prompt` (`^msg_…`) — the admitted
    /// inbox message, `None` for a deployment whose prompt the server accepted
    /// without naming one.
    pub message: Option<String>,
    /// `Session.Inbox.Delivery` of that message: `steer` or `queue`.
    pub delivery: Option<String>,
    /// Whether this deployment created its session rather than resolving one
    /// already titled with the task.
    pub created: bool,
    /// `Session.Info.outcome`: `succeeded`, `failed` or `interrupted`, `None`
    /// while the run has not finished or when the caller did not wait.
    pub outcome: Option<String>,
    /// `Session.Info.time.idle`, in the server's epoch milliseconds.
    pub idle: Option<u64>,
    /// Whether a wait was requested at all.
    pub waited: bool,
    /// Milliseconds spent inside `experimental.session.wait`. Measured here with
    /// a monotonic clock around the one blocking call, so a wait that returned
    /// in 0 ms and a wait that blocked for a run are different numbers.
    pub waited_ms: u64,
    /// The assistant's text, last `type: "text"` part of the last assistant
    /// message. `None` when there is none or the caller did not ask.
    pub reply: Option<String>,
    /// `Session.Info.tokens.input` / `.output` / `.reasoning`, when reported.
    pub tokens: Option<Tokens>,
    /// `Session.Info.cost` in USD, when the server reported a figure.
    pub cost: Option<String>,
}

/// The three `Session.Info.tokens` counters a deployment reports.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Tokens {
    /// Prompt tokens charged, cache fields excluded.
    pub input: u64,
    /// Completion tokens.
    pub output: u64,
    /// Reasoning tokens.
    pub reasoning: u64,
}

/// What one deployment is asked to do. The caller supplies the parts that vary;
/// everything else is this route's.
///
/// `directory` is the session's `location.directory` (`Location.PublicRef`,
/// `{ directory }`, required). It is an argument rather than this route's
/// business because the agent's working directory is the caller's decision, and
/// because an absent directory is refused by the caller before any call: the
/// server answers `POST /api/session/{id}/prompt` with a `500` and an **empty
/// body** for a session whose `location.directory` does not exist, which is
/// measured, not assumed.
#[derive(Clone, Copy, Debug)]
pub struct Deploy<'a> {
    /// The text sent to the child session (`session.prompt`'s required `text`).
    pub text: &'a str,
    /// The agent's working directory, absolute and existing.
    pub directory: &'a str,
    /// `session.create`'s optional `agent`: the agent's **`Agent.Info.id`**, as
    /// `agent.list` reports it — `build`, `general`, `explore`, `sol`,
    /// `space-bunny` on opencode 2.0.22 — matched **case-sensitively**.
    /// `Agent.Info.name` (`Build`, `General`) is a display name and is not an id.
    /// See [`OpenCodeRoute::check_agent`], which refuses a name the server does
    /// not hold before a session exists.
    pub agent: Option<&'a str>,
    /// `session.create`'s optional `model`, as `Model.Ref`'s
    /// `(providerID, id)`.
    pub model: Option<(&'a str, &'a str)>,
    /// `session.create`'s optional `parentID` (`^ses…`): the caller's own
    /// session, so the deployed agent is a *child* of it in OpenCode's own
    /// session tree rather than a sibling. This is the field that makes the
    /// deployment the same shape as a harness's own child-session tool.
    pub parent: Option<&'a str>,
    /// The title, and the operator's naming convention a later resolve reads.
    pub title: &'a str,
    /// Wait for the agent loop to become idle before returning. `false` is
    /// fire-and-forget and leaves `outcome` and `idle` unobserved — the shape
    /// this route's own `launch` has always had, kept for the supervisor.
    pub wait: bool,
    /// How long `experimental.session.wait` may block. A wait that outruns it
    /// is a named refusal, never an unbounded read: the transport refuses past
    /// its timeout and so must this.
    pub wait_timeout: Duration,
    /// Read the assistant's last text back after the wait.
    pub read_reply: bool,
}

impl OpenCodeRoute {
    /// Deploy one agent request and, when asked, observe its completion.
    ///
    /// The four calls, in order, each read from the authenticated document
    /// (`GET /openapi.json`, opencode 2.0.22):
    ///
    /// 1. `POST /api/session` (`session.create`, "Create session") — a **new**
    ///    child session, body `{title?, parentID?, agent?, model?,
    ///    location:{directory}}`, `200 { data: Session.Info }` and `data.id` is
    ///    `^ses…`. A brand-new deployment always creates: a caller asking to
    ///    launch is asking for a new run, and reusing a session by title would
    ///    silently continue an older conversation.
    /// 2. `POST /api/session/{id}/prompt` (`session.prompt`, "Send message"),
    ///    body `{ text }`, `200 { data: Session.Inbox.User }`. **This is not
    ///    completion.** Measured on opencode 2.0.22: it answered `200` in
    ///    2.9 ms while the run was in flight, returning the inbox message id
    ///    (`^msg_…`) and its `delivery` (`steer`). Treating it as the run's end
    ///    is the fire-and-forget bug this deployment path exists to remove.
    /// 3. `POST /api/experimental/session/{id}/wait`
    ///    (`experimental.session.wait`, "Wait for a session agent loop to
    ///    become idle") — `204 No Content` on idle, nothing else. **This is the
    ///    completion observation**: measured, it blocked 20.008 s for a run that
    ///    the prompt call above had already answered in 2.9 ms.
    /// 4. `GET /api/session/{id}` (`session.get`) — `Session.Info.outcome`
    ///    (`succeeded` / `failed` / `interrupted`), `.time.idle`, `.cost` and
    ///    `.tokens`, and `GET /api/session/{id}/message?type=assistant` for the
    ///    reply text when `read_reply`.
    ///
    /// A failure at any step is a `String` refusal naming the route and status,
    /// and never a session or an outcome this route made up.
    ///
    /// Cost: two unconditional round trips plus, when `wait`, one blocking call
    /// bounded by `wait_timeout` and one status read, plus one message read when
    /// `read_reply`. Time is O(run) when waiting and O(1) in round trips when
    /// not; resident cost is O(largest response body).
    pub fn deploy(&self, deploy: &Deploy<'_>) -> Result<Deployment, String> {
        let session = self.create_child(deploy)?;
        let mut outcome = Deployment {
            session,
            created: true,
            ..Deployment::default()
        };
        let (message, delivery) = self.send_prompt(&outcome.session, deploy.text)?;
        outcome.message = message;
        outcome.delivery = delivery;
        if !deploy.wait {
            return Ok(outcome);
        }
        let started = std::time::Instant::now();
        self.wait_idle(&outcome.session, deploy.wait_timeout)?;
        outcome.waited = true;
        outcome.waited_ms = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);
        let status = self.session_status(&outcome.session)?;
        outcome.outcome = status.outcome;
        outcome.idle = status.idle;
        outcome.cost = status.cost;
        outcome.tokens = status.tokens;
        if deploy.read_reply {
            outcome.reply = self.reply_text(&outcome.session)?;
        }
        Ok(outcome)
    }

    /// `POST /api/session` with the full `session.create` body: a new child
    /// session titled for the task, optionally with an `agent`, a `model`, a
    /// `parentID` and a `location.directory`.
    ///
    /// Every field but the title is omitted when absent, so the request carries
    /// exactly what the caller named. `location` is always sent, because the
    /// agent's working directory is required for the prompt to be admissible at
    /// all (see [`Deploy`]). The `200` body is `{ data: Session.Info }`;
    /// `data.id` (`^ses…`) is the session.
    ///
    /// A reachability failure is a `String` refusal naming the route; a non-200,
    /// a parse failure or a `200` without a usable `data.id` is a refusal that
    /// quotes what was observed. Never a session id this route made up.
    pub fn create_child(&self, deploy: &Deploy<'_>) -> Result<String, String> {
        let mut payload = serde_json::Map::new();
        payload.insert(
            "title".to_string(),
            serde_json::Value::String(deploy.title.to_string()),
        );
        if let Some(agent) = deploy.agent {
            payload.insert(
                "agent".to_string(),
                serde_json::Value::String(agent.to_string()),
            );
        }
        if let Some((provider, id)) = deploy.model {
            payload.insert(
                "model".to_string(),
                serde_json::json!({ "providerID": provider, "id": id }),
            );
        }
        if let Some(parent) = deploy.parent {
            payload.insert(
                "parentID".to_string(),
                serde_json::Value::String(parent.to_string()),
            );
        }
        payload.insert(
            "location".to_string(),
            serde_json::json!({ "directory": deploy.directory }),
        );
        let payload = serde_json::Value::Object(payload).to_string();
        let (status, body) = self
            .request(
                "POST",
                "/api/session",
                Some(("application/json", payload.as_bytes())),
            )
            .map_err(|error| format!("session.create: {error}"))?;
        if status != 200 {
            return Err(format!("POST /api/session -> {status}: {}", preview(&body)));
        }
        let value: serde_json::Value = serde_json::from_slice(&body)
            .map_err(|error| format!("session.create is not json: {error}"))?;
        value
            .get("data")
            .and_then(|data| data.get("id"))
            .and_then(|id| id.as_str())
            .map(str::to_string)
            .ok_or_else(|| format!("session.create 200 has no `data.id`: {}", preview(&body)))
    }

    /// `POST /api/session/{id}/prompt` with `{ text }`, answering the inbox
    /// message's `data.id` (`^msg_…`) and its `delivery`
    /// (`Session.Inbox.Delivery`: `steer` or `queue`).
    ///
    /// **A `200` here is admission, not completion.** The route returns the
    /// message identity so a caller can tell "the prompt was accepted" from
    /// "the run finished"; [`OpenCodeRoute::wait_idle`] is the second call and
    /// the one that blocks.
    pub fn send_prompt(
        &self,
        session: &str,
        text: &str,
    ) -> Result<(Option<String>, Option<String>), String> {
        let payload = serde_json::json!({ "text": text }).to_string();
        let (status, body) = self
            .request(
                "POST",
                &format!("/api/session/{session}/prompt"),
                Some(("application/json", payload.as_bytes())),
            )
            .map_err(|error| format!("session.prompt `{session}`: {error}"))?;
        match status {
            200 => {
                let value: serde_json::Value = serde_json::from_slice(&body)
                    .map_err(|error| format!("session.prompt `{session}` is not json: {error}"))?;
                let id = value
                    .get("data")
                    .and_then(|data| data.get("id"))
                    .and_then(|id| id.as_str())
                    .map(str::to_string);
                let delivery = value
                    .get("data")
                    .and_then(|data| data.get("delivery"))
                    .and_then(|delivery| delivery.as_str())
                    .map(str::to_string);
                Ok((id, delivery))
            }
            404 => Err(format!(
                "session `{session}` not found (404): {}",
                preview(&body)
            )),
            409 => Err(format!(
                "session `{session}` conflict (409): {}",
                preview(&body)
            )),
            // A 500 with an empty body is what the server answers for a session
            // whose `location.directory` does not exist. It is named here
            // because an empty body is otherwise indistinguishable from a
            // transport that hung up.
            500 if body.is_empty() => Err(format!(
                "session.prompt `{session}` -> 500 with no body: the session's \
                 location.directory `{}` does not exist on this host",
                self.directory_of(session)
                    .unwrap_or_else(|| "<unknown>".to_string())
            )),
            other => Err(format!(
                "session.prompt `{session}` -> {other}: {}",
                preview(&body)
            )),
        }
    }

    /// `POST /api/experimental/session/{id}/wait` — block until the session's
    /// agent loop is idle, then `Ok(())` on `204`.
    ///
    /// **This is the notification the caller waits on.** The transport refuses
    /// past `timeout`, so a wait that outruns it is a `String` refusal naming
    /// the bound rather than an unbounded read; the caller decides what to do
    /// with it.
    ///
    /// The route is `experimental` by the server's own naming and is read from
    /// its authenticated document, not invented. If it is withdrawn, a
    /// deployment that needs the observation fails by name and a
    /// `wait: false` deployment is unaffected.
    pub fn wait_idle(&self, session: &str, timeout: Duration) -> Result<(), String> {
        let path = format!("/api/experimental/session/{session}/wait");
        let (status, body) = self
            .request_with_timeout("POST", &path, None, timeout)
            .map_err(|error| format!("session.wait `{session}`: {error}"))?;
        match status {
            204 => Ok(()),
            404 => Err(format!("session `{session}` not found (404): {}", preview(&body))),
            503 => Err(format!(
                "session.wait `{session}` -> 503: the server is not serving that session's loop: {}",
                preview(&body)
            )),
            other => Err(format!("session.wait `{session}` -> {other}: {}", preview(&body))),
        }
    }

    /// `GET /api/session/{id}` — `Session.Info`'s `outcome`, `time.idle`,
    /// `cost` and `tokens`. The observation, read once, after the wait.
    pub fn session_status(&self, session: &str) -> Result<SessionStatus, String> {
        let (status, body) = self
            .get(&format!("/api/session/{session}"))
            .map_err(|error| format!("session.get `{session}`: {error}"))?;
        if status != 200 {
            return Err(format!(
                "GET /api/session/{session} -> {status}: {}",
                preview(&body)
            ));
        }
        let value: serde_json::Value = serde_json::from_slice(&body)
            .map_err(|error| format!("session.get `{session}` is not json: {error}"))?;
        let data = value
            .get("data")
            .ok_or_else(|| format!("session.get `{session}` has no `data`"))?;
        let outcome = data
            .get("outcome")
            .and_then(|outcome| outcome.as_str())
            .map(str::to_string);
        let idle = data
            .get("time")
            .and_then(|time| time.get("idle"))
            .and_then(|idle| idle.as_u64());
        let cost = data.get("cost").and_then(cost_text);
        let tokens = data.get("tokens").map(|tokens| Tokens {
            input: tokens.get("input").and_then(|n| n.as_u64()).unwrap_or(0),
            output: tokens.get("output").and_then(|n| n.as_u64()).unwrap_or(0),
            reasoning: tokens
                .get("reasoning")
                .and_then(|n| n.as_u64())
                .unwrap_or(0),
        });
        Ok(SessionStatus {
            session: session.to_string(),
            outcome,
            idle,
            cost,
            tokens,
        })
    }

    /// `GET /api/session/{id}/message?type=assistant&limit=20` — the last
    /// `type: "text"` part of the last assistant message. `Ok(None)` when the
    /// session produced no assistant text, which is a real answer and not a
    /// failure.
    pub fn reply_text(&self, session: &str) -> Result<Option<String>, String> {
        let query = format!("/api/session/{session}/message?type=assistant&limit=20");
        let (status, body) = self
            .get(&query)
            .map_err(|error| format!("session.message.list `{session}`: {error}"))?;
        if status != 200 {
            return Err(format!("GET {query} -> {status}: {}", preview(&body)));
        }
        let value: serde_json::Value = serde_json::from_slice(&body)
            .map_err(|error| format!("session message list is not json: {error}"))?;
        let Some(rows) = value.get("data").and_then(|data| data.as_array()) else {
            return Ok(None);
        };
        Ok(rows.iter().rev().find_map(|row| {
            row.get("content")
                .and_then(|content| content.as_array())
                .and_then(|parts| {
                    parts
                        .iter()
                        .rev()
                        .find(|part| {
                            part.get("type").and_then(serde_json::Value::as_str) == Some("text")
                        })
                        .and_then(|part| part.get("text"))
                        .and_then(serde_json::Value::as_str)
                        .map(str::to_string)
                })
        }))
    }

    /// `Session.Info.location.directory` for a session, for the one diagnostic
    /// that needs it. A read whose failure is not itself reported: it only
    /// fills in a refusal sentence.
    fn directory_of(&self, session: &str) -> Option<String> {
        let (status, body) = self.get(&format!("/api/session/{session}")).ok()?;
        if status != 200 {
            return None;
        }
        let value: serde_json::Value = serde_json::from_slice(&body).ok()?;
        value
            .get("data")
            .and_then(|data| data.get("location"))
            .and_then(|location| location.get("directory"))
            .and_then(|directory| directory.as_str())
            .map(str::to_string)
    }

    fn request_with_timeout(
        &self,
        method: &str,
        path: &str,
        body: Option<(&str, &[u8])>,
        timeout: Duration,
    ) -> Result<(u16, Vec<u8>), String> {
        http(&self.server, method, path, Some(&self.auth), body, timeout)
    }
}

/// `Session.Info`'s reported state for one session: `outcome` (`succeeded`,
/// `failed`, `interrupted`) and `time.idle` are the completion; `cost` and
/// `tokens` are what the run cost. `outcome` is `None` while the loop has not
/// settled, which is different from `Some("failed")`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SessionStatus {
    /// The session read.
    pub session: String,
    /// `Session.Info.outcome`, absent while the run has not finished.
    pub outcome: Option<String>,
    /// `Session.Info.time.idle`, epoch milliseconds.
    pub idle: Option<u64>,
    /// `Session.Info.cost`, as the server's own text so no float is invented.
    pub cost: Option<String>,
    /// `Session.Info.tokens`.
    pub tokens: Option<Tokens>,
}

/// `Session.Info.cost` as the server's own text. `Money.USD` is a number in the
/// document and a string in some builds; both are carried verbatim rather than
/// rounded through an `f64`.
fn cost_text(value: &serde_json::Value) -> Option<String> {
    match value {
        serde_json::Value::Number(number) => Some(number.to_string()),
        serde_json::Value::String(text) => Some(text.clone()),
        _ => None,
    }
}

/// What an observed dispatch observed. This is the supervisor's launch result
/// beside the session id: whether the run finished inside the bound and what it
/// ended as.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Observed {
    /// The session the task was dispatched into.
    pub session: String,
    /// Whether the session was created for this dispatch or resolved from a
    /// session already titled with the task.
    pub created: bool,
    /// Whether a wait was requested and returned inside its bound.
    pub observed: bool,
    /// `Session.Info.outcome` after the wait: `succeeded`, `failed` or
    /// `interrupted`; `None` when the wait was skipped or the server reported no
    /// outcome yet.
    pub outcome: Option<String>,
    /// `Session.Info.time.idle`, epoch milliseconds, when reported.
    pub idle: Option<u64>,
    /// Milliseconds spent inside `experimental.session.wait`.
    pub waited_ms: u64,
    /// `Session.Info.tokens`, when reported.
    pub tokens: Option<Tokens>,
    /// Why the observation did not complete, when it did not. `None` for an
    /// observation that completed, so `observed: false` always names a cause.
    pub refusal: Option<String>,
}

impl Observed {
    /// The line a surface prints for one observed dispatch.
    pub fn line(&self, task: &str) -> String {
        let mut line = format!(
            "fleet: task `{task}` session {} {} observed={} outcome={} idle={} waited_ms={} tokens={}",
            self.session,
            if self.created { "created" } else { "reused" },
            self.observed,
            self.outcome.as_deref().unwrap_or("none"),
            self.idle.map(|idle| idle.to_string()).unwrap_or_else(|| "none".to_string()),
            self.waited_ms,
            self.tokens
                .map(|tokens| format!("{}/{}/{}", tokens.input, tokens.output, tokens.reasoning))
                .unwrap_or_else(|| "none".to_string()),
        );
        if let Some(why) = &self.refusal {
            line.push_str(&format!(" observation_refused={why}"));
        }
        line
    }
}

impl OpenCodeRoute {
    /// Dispatch one [`LaunchRequest`] **and observe its completion** — the
    /// supervisor's launch, with the wait this task requires.
    ///
    /// The order is [`OpenCodeRoute::launch`]'s, unchanged: resolve the session
    /// titled with the task id, create one when none is titled, prompt it with
    /// [`dispatch_text`]. Then, where `launch` returned after the prompt's
    /// `200`, this waits on `experimental.session.wait` for the agent loop to go
    /// idle and reads `Session.Info.outcome` once. The `200` on the prompt is
    /// admission; without the wait a supervisor's launch is fire-and-forget and
    /// its ledger row claims a run nobody watched.
    ///
    /// `directory` is the agent's working directory; it is required and is
    /// passed through, not defaulted, so the caller states it.
    ///
    /// A refusal at the prompt stage is [`LaunchError::Dispatch`] and a route
    /// that cannot be reached is [`LaunchError::Unavailable`] — the same two the
    /// existing launch reports, so the tick's blocker causes are unchanged. A
    /// wait that outruns `wait_timeout` is a **recorded observation failure, not
    /// a refused launch**: the dispatch happened and is durable, so this reports
    /// `observed: false` with the reason and returns `Ok`, because a launch whose
    /// worker is still running has been launched.
    ///
    /// Cost: two round trips plus one blocking call bounded by `wait_timeout`
    /// plus one status read. Time is O(run) up to the bound; resident cost is
    /// O(largest response body).
    pub fn launch_observed(
        &self,
        request: &LaunchRequest,
        directory: &str,
        wait_timeout: Duration,
    ) -> Result<Observed, LaunchError> {
        let resolved = self
            .resolve_session(&request.task)
            .map_err(LaunchError::Unavailable)?;
        let created = resolved.is_none();
        let session = match resolved {
            Some(session) => session,
            None => self.create_session_with(&request.task, directory)?,
        };
        self.send_prompt(&session, &dispatch_text(request))
            .map_err(LaunchError::Dispatch)?;
        let started = std::time::Instant::now();
        match self.wait_idle(&session, wait_timeout) {
            Ok(()) => {
                let waited_ms = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);
                let status = self
                    .session_status(&session)
                    .map_err(LaunchError::Dispatch)?;
                Ok(Observed {
                    session,
                    created,
                    observed: true,
                    outcome: status.outcome,
                    idle: status.idle,
                    waited_ms,
                    tokens: status.tokens,
                    refusal: None,
                })
            }
            // The dispatch is durable; the observation is what failed. Reported,
            // never discarded, and never turned into a refusal the tick would
            // release a lease over.
            Err(why) => Ok(Observed {
                session,
                created,
                observed: false,
                outcome: None,
                idle: None,
                waited_ms: u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX),
                tokens: None,
                refusal: Some(why),
            }),
        }
    }

    /// `POST /api/session` with `{ title, location: { directory } }` — the
    /// existing [`OpenCodeRoute::create_session`] plus the working directory the
    /// prompt stage requires. Kept separate from `create_session` so the §8
    /// dispatch's own call, and the test that asserts its exact body, do not
    /// move.
    pub fn create_session_with(&self, title: &str, directory: &str) -> Result<String, LaunchError> {
        let deploy = Deploy {
            text: "",
            directory,
            agent: None,
            model: None,
            parent: None,
            title,
            wait: false,
            wait_timeout: DEFAULT_TIMEOUT,
            read_reply: false,
        };
        self.create_child(&deploy).map_err(LaunchError::Dispatch)
    }
}

// ---------------------------------------------------------------------------
// The agent pre-flight (`GET /api/agent`, `agent.list`)
// ---------------------------------------------------------------------------

/// One row of `agent.list` (`Agent.Info`), reduced to the two fields a caller
/// can act on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AgentInfo {
    /// `Agent.Info.id` — what `session.create`'s `agent` is matched against,
    /// exactly, including case.
    pub id: String,
    /// `Agent.Info.name` — the display name. **Not** the selector: measured on
    /// opencode 2.0.22, `agent: "Build"` answers `AgentNotFoundError` while
    /// `agent: "build"` runs, so a caller who read the display name is refused
    /// here rather than four milliseconds into a run that cannot start.
    pub name: Option<String>,
}

/// What `agent.list` returned: the `location.directory` the server answered for,
/// and the agents it holds there.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AgentList {
    /// `Location.PublicRef.directory` of the answer — the server's own location
    /// when it does not honour the request's directory.
    pub location: Option<String>,
    /// `data`, one entry per registered agent.
    pub agents: Vec<AgentInfo>,
}

impl AgentList {
    /// `id (name)` per row, one line, for a refusal a caller can act on. A row
    /// whose display name differs from its id is where the case trap shows, so
    /// the difference is kept visible.
    pub fn rows(&self) -> String {
        self.agents
            .iter()
            .map(|agent| match &agent.name {
                Some(name) if name != &agent.id => format!("{} ({name})", agent.id),
                _ => agent.id.clone(),
            })
            .collect::<Vec<String>>()
            .join(", ")
    }
}

impl OpenCodeRoute {
    /// `GET /api/agent?location.directory=<directory>` (`agent.list`, "Retrieve
    /// currently registered agents") — the agents this server will accept in
    /// `session.create`'s `agent`.
    ///
    /// The query is the document's own: `location` is a `deepObject` whose only
    /// field is `directory` (`GET /openapi.json`, opencode 2.0.22), and the `200`
    /// body is `{ location: Location.PublicRef, data: Agent.Info[] }`.
    ///
    /// **Measured on opencode 2.0.22** (`127.0.0.1:49374`): the parameter is
    /// accepted but does not scope the answer — the returned
    /// `location.directory` is the server's own (`/home/socol`) whatever is
    /// asked, and a directory carrying its own `opencode.json` added no row. So
    /// this is the server's registered set, not a per-directory one; the receipt
    /// records that, and it bounds what the pre-flight can promise.
    ///
    /// A row without an `id` string is a refusal rather than a dropped row: a
    /// silently skipped row could hide the requested agent and turn a valid name
    /// into a false refusal.
    ///
    /// Cost: one round trip; O(rows) time and space in the response, and the
    /// refusal text is O(rows · name length).
    pub fn agents(&self, directory: &str) -> Result<AgentList, String> {
        let query = format!("/api/agent?location.directory={}", url_encode(directory));
        let (status, body) = self
            .get(&query)
            .map_err(|error| format!("agent.list: {error}"))?;
        if status != 200 {
            return Err(format!("GET {query} -> {status}: {}", preview(&body)));
        }
        let value: serde_json::Value = serde_json::from_slice(&body)
            .map_err(|error| format!("agent.list is not json: {error}"))?;
        let data = value
            .get("data")
            .and_then(|data| data.as_array())
            .ok_or_else(|| format!("agent.list has no `data` array: {}", preview(&body)))?;
        let mut agents = Vec::with_capacity(data.len());
        for (index, row) in data.iter().enumerate() {
            let Some(id) = row.get("id").and_then(|id| id.as_str()) else {
                return Err(format!(
                    "agent.list row {index} has no `id` string: {}",
                    preview(&body)
                ));
            };
            agents.push(AgentInfo {
                id: id.to_string(),
                name: row
                    .get("name")
                    .and_then(|name| name.as_str())
                    .map(str::to_string),
            });
        }
        Ok(AgentList {
            location: value
                .get("location")
                .and_then(|location| location.get("directory"))
                .and_then(|directory| directory.as_str())
                .map(str::to_string),
            agents,
        })
    }

    /// The pre-flight: `Ok(())` when `agent` is one of the server's registered
    /// ids, matched exactly, so a display name or a wrong case is refused by
    /// name **before any session is created**. It is one read, not a call in the
    /// deploy sequence: it reserves nothing, appends nothing and creates no
    /// session.
    ///
    /// The refusal names the agent, states that the match is case-sensitive, and
    /// lists the ids the server holds with their display names, so the caller
    /// can see the difference it made. A `location.directory` the server did not
    /// honour is stated too: the list is the server's own, and a caller whose
    /// directory-scoped agent is missing from it needs to know that is what the
    /// refusal rests on.
    ///
    /// **Fail-closed.** An unreachable or non-`200` `agent.list` is this same
    /// refusal naming the failure: a validation that is skipped when the check
    /// cannot run is the silent-`failed` shape this exists to remove.
    pub fn check_agent(&self, agent: &str, directory: &str) -> Result<(), String> {
        let list = self.agents(directory)?;
        if list.agents.iter().any(|row| row.id == agent) {
            return Ok(());
        }
        let read_for = match &list.location {
            Some(location) => format!(", read for `{location}`"),
            None => String::new(),
        };
        Err(format!(
            "agent `{agent}` is not one this server registered: `session.create`'s `agent` is \
             matched against an `agent.list` `id` and the match is case-sensitive, so `Build` is \
             a display name and `build` is the id. The ids are [{}]{read_for}",
            list.rows()
        ))
    }
}

/// The prompt a dispatch sends: enough for a worker to find its task, its
/// reservation and its owned paths without reading the supervisor's own state.
pub fn dispatch_text(request: &LaunchRequest) -> String {
    let paths: Vec<String> = request
        .paths
        .iter()
        .map(|path| path.display().to_string())
        .collect();
    format!(
        "fleet dispatch: run task `{}` under lease generation {}.\nbase_revision = {}\nownerd_paths \
         = [{}]\nReturn by writing a receipt and marking the task integrated in the fleet state.",
        request.task,
        request.generation,
        request.base_revision,
        paths.join(", ")
    )
}
