//! INTENT-THINK-W1-T2 — the Intent side of `POST /decide`: the blocking client
//! for the local decision service in `/home/socol/Workspace/gliner-local/`.
//!
//! **The contract is the service's own wire schema**, documented in
//! `/home/socol/Workspace/gliner-local/SCHEMA.md` and served by `GET /schema`
//! from the same constants the validator uses, so the documented and enforced
//! forms cannot drift. The caller supplies the labels and their descriptions on
//! every request; no task, question or vocabulary is built in here either. This
//! module is the transport plus the two call-site defaults the service
//! deliberately leaves to its caller (`/home/socol/oc-tmp/gliner-local/receipt.md`
//! §"Follow-up").
//!
//! **Blocking, over `std::net`: no async runtime, and no new dependency edge.**
//! The MCP server is a blocking NDJSON loop (`bin/telos-runtime-mcp/main.rs`), and no async
//! runtime is in this workspace or may be added for a stdio loop. `ureq` is a
//! workspace dependency, but `telos-agent` and `telos-core` are its only
//! declarers; adding an edge here moves the committed `Cargo.lock`, and this
//! repository's gate runs `--locked`.
//!
//! **The response is read to its declared `Content-Length`, not to EOF.** The
//! service is `protocol_version = "HTTP/1.1"` with a `Content-Length` on every
//! response (`decide_service.py:445-452`), so it holds the connection open. A
//! read-to-EOF loop would therefore block for the whole timeout on every call
//! and turn a 13.2 ms decision into a 15 s one.
//!
//! **The three decisions the service leaves open, with their evidence.**
//!
//! 1. **Default `threshold` is [`DEFAULT_THRESHOLD`] = 0.5, and it is sent
//!    explicitly on every request** rather than inherited by omission. 0.5 is the
//!    service's own default (`decide_service.py:48`), so stating it changes no
//!    behaviour and makes the number in force reportable. Any other default would
//!    be a calibration claim, and calibration is unassessed here (§Trust below).
//! 2. **Default `mode` is [`Mode::Classify`].** Measured through this client
//!    against the real service on a 960-char input: 46.1 ms extract against
//!    14.6 ms classify at n=1 (3.2×), and 588 ms against 62 ms at n=16 (9.5×),
//!    because extract decodes a span per token. A decision returns one label per
//!    input and needs no offsets, so the cheaper mode is the default and
//!    `extract` is opt-in. (The backend's own receipt measured 70.5/12.5 and
//!    903.4/76.6 ms for the same two shapes with a different harness — the same
//!    direction, and a ratio that is machine state rather than a constant.)
//! 3. **A below-threshold answer is a normal outcome, not an error.** The service
//!    answers HTTP 200 with `refused: true`, `best: null` and `matches: []`
//!    (`SCHEMA.md` §"Refusal domain"), so [`Outcome::to_json`] carries that row
//!    with `refused: true` and the tool answers `isError: false`. No score is
//!    rendered for a refused row: the service sends none, and a fabricated "best
//!    score" would be an invented number. A failure to *ask* is a different thing
//!    and is named — see the closed cause set.
//!
//! **A described schema and a bare one are different requests, and the answer
//! says which was sent.** The service passes a label to the model as a bare name
//! unless *every* label carries a description: its classify branch uses the
//! description map only when `described and len(described) == len(labels)`
//! (`decide_service.py:346-350`), and its extract branch keeps only the described
//! labels (`decide_service.py:334-336`). So one bare label discards the
//! descriptions of all of them. Measured here on one scene, three labels, mode
//! `classify`: all-described scores `give 0.8081` and answers; all-bare **and**
//! mixed score an identical `give 0.4802` and **fall under the default threshold,
//! so the same input refuses**. The schema, not the input, decides the answer at
//! the default. [`Request::bare_labels`] and [`Request::all_described`] therefore
//! travel with every answer: they report what this surface sent, which is the part
//! a caller can act on. Which form the model then received is the service's rule
//! and is stated above rather than recomputed here, because a second copy of it
//! could drift from the one in force.
//!
//! **The closed refusal set.** [`Cause`] is exhaustive, and each variant is one
//! named reason a caller can match on: `bad_arguments`,
//! `threshold_out_of_range`, `mode_unknown`, `service_unreachable`,
//! `service_error`, `response_malformed`, `response_too_large`. A refusal is a
//! value, never a panic and never a wait past [`DEFAULT_TIMEOUT`].
//!
//! **What is checked here and what is checked there.** This module validates the
//! *shape* of its own arguments — enough to build a body — and the two values it
//! owns a default for (`threshold`, `mode`). Every other bound belongs to the
//! service's validator, which is the single authority for them
//! (`decide_service.py:136-236`). Duplicating them here would be a second source
//! of truth free to drift from the one the service enforces.
//!
//! Trust boundary: a tested transport, not a proved one. It inherits the parent
//! process's uid and authenticates nothing to the service, which is itself
//! unauthenticated on loopback. Nothing here measures the model's accuracy or its
//! calibration: a `score` is the checkpoint's output on one input, not a
//! calibrated probability, and the answer carries that non-claim as
//! `calibration: "unassessed"`.

use std::io::{Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::time::Duration;

use serde_json::{json, Value};

/// The address this module dials when nothing names another, and the service's
/// own bind default (`SCHEMA.md` §Configuration).
pub const DEFAULT_SERVER: &str = "127.0.0.1:8765";
/// The one route this module calls. Any other path is the service's `404`
/// `not_found` (`decide_service.py:464-467`).
pub const DECIDE_PATH: &str = "/decide";
/// The default `threshold` this call site sends. See the module header, decision 1.
pub const DEFAULT_THRESHOLD: f64 = 0.5;
/// The default `mode` this call site sends. See the module header, decision 2.
pub const DEFAULT_MODE: Mode = Mode::Classify;
/// Connect and read ceiling for one call. The measured p50 over HTTP is 13.2 ms,
/// so this is a liveness bound, not a budget.
pub const DEFAULT_TIMEOUT: Duration = Duration::from_secs(15);
/// Ceiling on one response, head included. The service bounds its own request at
/// 4 MiB and its answers by `inputs × labels`, so this is read insurance rather
/// than an expected size.
pub const MAX_RESPONSE_BYTES: usize = 8 << 20;

/// The four arguments this tool accepts. Anything else is `bad_arguments`: the
/// surface does not ignore an argument it was sent.
pub const ARGUMENTS: [&str; 4] = ["entities", "inputs", "threshold", "mode"];

/// The two modes the service serves (`decide_service.py:49`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    /// One label for the whole input, no span. The default; see decision 2.
    Classify,
    /// Spans with offsets. Opt-in, because a caller that wants offsets asks.
    Extract,
}

impl Mode {
    /// The wire names, in the order a refusal quotes them.
    pub const NAMES: [&'static str; 2] = ["classify", "extract"];

    /// The string this mode is sent and reported as.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Classify => "classify",
            Self::Extract => "extract",
        }
    }
}

/// Why a call produced no answer. Exhaustive by construction: each arm is one
/// named cause, and [`Refusal::message`] is the only rendering, so the cause
/// prefix cannot drift between two call sites.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cause {
    /// A required argument is absent, an argument is of the wrong type, or an
    /// argument this tool does not declare was sent.
    BadArguments,
    /// `threshold` is not a number in `[0, 1]`.
    ThresholdOutOfRange,
    /// `mode` is not one of [`Mode::NAMES`].
    ModeUnknown,
    /// The address did not resolve, or no connect, write or read completed inside
    /// [`DEFAULT_TIMEOUT`]. The service being down is this cause: never a panic,
    /// never an empty success.
    ServiceUnreachable,
    /// The service answered a non-200 status. Its `error` code and `detail` are
    /// carried verbatim, so an `invalid_schema` reads as the service's own named
    /// refusal rather than as this module's paraphrase of it.
    ServiceError,
    /// A 200 whose body is not the documented shape: no `results`, a
    /// `results`/`inputs` length disagreement, a `results[i].index` that is not
    /// `i`, or a row whose `refused`, `best` and `matches` disagree.
    ResponseMalformed,
    /// The response exceeded [`MAX_RESPONSE_BYTES`].
    ResponseTooLarge,
}

impl Cause {
    /// The name a caller matches on. Stable vocabulary, published in the catalog.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::BadArguments => "bad_arguments",
            Self::ThresholdOutOfRange => "threshold_out_of_range",
            Self::ModeUnknown => "mode_unknown",
            Self::ServiceUnreachable => "service_unreachable",
            Self::ServiceError => "service_error",
            Self::ResponseMalformed => "response_malformed",
            Self::ResponseTooLarge => "response_too_large",
        }
    }
}

/// A refusal: one [`Cause`] and the detail observed, with no score or count
/// invented in the detail.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Refusal {
    /// The named cause.
    pub cause: Cause,
    /// What was observed.
    pub detail: String,
}

impl Refusal {
    fn new(cause: Cause, detail: impl Into<String>) -> Self {
        Self {
            cause,
            detail: detail.into(),
        }
    }

    /// The one-line rendering: `intent_decide: <cause>: <detail>`.
    pub fn message(&self) -> String {
        format!("intent_decide: {}: {}", self.cause.as_str(), self.detail)
    }
}

/// One caller-supplied candidate: a label and, optionally, its description.
///
/// An absent or empty `description` is **not** cosmetic. The service passes such
/// a label to the model as a bare label name, and the two forms score
/// differently: on the sample scene `action=give` measures 0.8950 bare against
/// 0.8550 described (`SCHEMA.md` §The two modes). The description is therefore
/// forwarded verbatim, and the answer reports which labels went bare
/// ([`Request::bare_labels`]) so a caller comparing two scores can see that the
/// label set changed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entity {
    /// The candidate label, forwarded verbatim.
    pub label: String,
    /// The description, forwarded verbatim. `None` when the caller omitted the key.
    pub description: Option<String>,
}

/// One decision request: the four arguments plus this call site's two defaults.
#[derive(Clone, Debug, PartialEq)]
pub struct Request {
    /// The candidates. Every request carries its own; none is built in.
    pub entities: Vec<Entity>,
    /// The texts to decide on, in order. `results[i]` answers `inputs[i]`.
    pub inputs: Vec<String>,
    /// Always sent, never inherited by omission.
    pub threshold: f64,
    /// [`DEFAULT_MODE`] unless the caller named the other one.
    pub mode: Mode,
}

impl Request {
    /// Build the request from the tool's four arguments, applying this call
    /// site's defaults for the two optional ones.
    ///
    /// **Shape is checked here; bounds are checked by the service.** A missing
    /// argument, a wrong JSON type, an entity that is not an object, a
    /// `description` that is not a string, an undeclared key, a non-numeric or
    /// out-of-range `threshold` and an unknown `mode` are all refused before any
    /// dial. An empty `entities`, a duplicate label, an over-long label and an
    /// over-long input are **not** refused here: they are the service validator's
    /// (`decide_service.py:136-236`), and forwarding them is what lets a caller
    /// read the service's own `invalid_schema` detail instead of this module's
    /// paraphrase of it.
    ///
    /// Cost: O(entities + inputs) in argument elements — two passes, one to
    /// validate and one to copy — and O(bytes) resident in the strings copied.
    pub fn from_arguments(arguments: &Value) -> Result<Self, Refusal> {
        let Some(object) = arguments.as_object() else {
            return Err(Refusal::new(
                Cause::BadArguments,
                "arguments must be a JSON object",
            ));
        };
        for key in object.keys() {
            if !ARGUMENTS.contains(&key.as_str()) {
                return Err(Refusal::new(
                    Cause::BadArguments,
                    format!(
                        "this tool takes only {}; `{key}` is not one of them, and it does not \
                         ignore an argument it was sent",
                        ARGUMENTS.join(", ")
                    ),
                ));
            }
        }

        let entities = object
            .get("entities")
            .ok_or_else(|| Refusal::new(Cause::BadArguments, "needs `entities`"))?
            .as_array()
            .ok_or_else(|| Refusal::new(Cause::BadArguments, "`entities` must be an array"))?;
        let mut built = Vec::with_capacity(entities.len());
        for (index, entity) in entities.iter().enumerate() {
            let fields = entity.as_object().ok_or_else(|| {
                Refusal::new(
                    Cause::BadArguments,
                    format!("`entities[{index}]` must be an object"),
                )
            })?;
            let label = fields
                .get("label")
                .ok_or_else(|| {
                    Refusal::new(
                        Cause::BadArguments,
                        format!("`entities[{index}]` needs a `label`"),
                    )
                })?
                .as_str()
                .ok_or_else(|| {
                    Refusal::new(
                        Cause::BadArguments,
                        format!("`entities[{index}].label` must be a string"),
                    )
                })?;
            let description = match fields.get("description") {
                None | Some(Value::Null) => None,
                Some(value) => Some(value.as_str().ok_or_else(|| {
                    Refusal::new(
                        Cause::BadArguments,
                        format!("`entities[{index}].description` must be a string"),
                    )
                })?),
            };
            built.push(Entity {
                label: label.to_string(),
                description: description.map(str::to_string),
            });
        }

        let inputs = object
            .get("inputs")
            .ok_or_else(|| Refusal::new(Cause::BadArguments, "needs `inputs`"))?
            .as_array()
            .ok_or_else(|| Refusal::new(Cause::BadArguments, "`inputs` must be an array"))?;
        let mut texts = Vec::with_capacity(inputs.len());
        for (index, text) in inputs.iter().enumerate() {
            let text = text.as_str().ok_or_else(|| {
                Refusal::new(
                    Cause::BadArguments,
                    format!("`inputs[{index}]` must be a string"),
                )
            })?;
            texts.push(text.to_string());
        }

        // The threshold is read and kept as f64: the service's own bound is
        // `[0, 1]` inclusive (`decide_service.py:194-197`), and this module's
        // default is the number the service defaults to.
        let threshold = match object.get("threshold") {
            None | Some(Value::Null) => DEFAULT_THRESHOLD,
            Some(value) => {
                let number = value.as_f64().ok_or_else(|| {
                    Refusal::new(
                        Cause::ThresholdOutOfRange,
                        format!("`threshold` must be a number in [0, 1], got {value}"),
                    )
                })?;
                if !(0.0..=1.0).contains(&number) {
                    return Err(Refusal::new(
                        Cause::ThresholdOutOfRange,
                        format!("`threshold` must lie in [0, 1], got {number}"),
                    ));
                }
                number
            }
        };

        let mode = match object.get("mode") {
            None | Some(Value::Null) => DEFAULT_MODE,
            Some(value) => {
                let name = value.as_str().ok_or_else(|| {
                    Refusal::new(
                        Cause::ModeUnknown,
                        format!("`mode` must be one of {:?}, got {value}", Mode::NAMES),
                    )
                })?;
                match name {
                    "classify" => Mode::Classify,
                    "extract" => Mode::Extract,
                    other => {
                        return Err(Refusal::new(
                            Cause::ModeUnknown,
                            format!("`mode` must be one of {:?}, got `{other}`", Mode::NAMES),
                        ))
                    }
                }
            }
        };

        Ok(Self {
            entities: built,
            inputs: texts,
            threshold,
            mode,
        })
    }

    /// The body this module sends: exactly the four wire fields, with `threshold`
    /// and `mode` always present, so the answer can report the numbers in force
    /// instead of the ones a service-side default might change.
    ///
    /// Cost: O(entities + inputs) — one pass building the object graph; the
    /// strings themselves are borrowed, not copied.
    pub fn to_body(&self) -> Value {
        let entities: Vec<Value> = self
            .entities
            .iter()
            .map(|entity| {
                let mut fields = json!({ "label": entity.label });
                if let Some(description) = &entity.description {
                    fields["description"] = json!(description);
                }
                fields
            })
            .collect();
        json!({
            "entities": entities,
            "inputs": self.inputs,
            "threshold": self.threshold,
            "mode": self.mode.as_str(),
        })
    }

    /// The labels the model saw as a bare name, because their description was
    /// absent or empty.
    ///
    /// Cost: O(entities), one pass; the returned names borrow the request.
    pub fn bare_labels(&self) -> Vec<&str> {
        self.entities
            .iter()
            .filter(|entity| {
                entity
                    .description
                    .as_deref()
                    .is_none_or(|description| description.is_empty())
            })
            .map(|entity| entity.label.as_str())
            .collect()
    }

    /// Whether **every** label carried a description.
    ///
    /// This is the field that decides whether the descriptions were used at all,
    /// and it is not derivable from [`Request::bare_labels`] alone: a schema with
    /// three described labels and one bare one reports one bare label, yet the
    /// service discards all three descriptions and scores the whole schema bare
    /// (module header, "A described schema and a bare one are different
    /// requests"). An empty `entities` is vacuously `true`; the service refuses it
    /// before this is ever read.
    ///
    /// Cost: O(entities), one pass, no allocation.
    pub fn all_described(&self) -> bool {
        self.entities
            .iter()
            .all(|entity| entity.description.as_deref().is_some_and(|d| !d.is_empty()))
    }
}

/// A served answer, held as the service's own validated rows.
///
/// The rows stay [`Value`] rather than a re-typed struct so that a field this
/// module does not know about reaches the caller instead of being dropped, and
/// so the answer carries the service's bytes rather than a reconstruction.
#[derive(Clone, Debug, PartialEq)]
pub struct Outcome {
    /// The mode this module sent; the service echoes it.
    pub mode: Mode,
    /// The threshold this module sent; the service echoes it.
    pub threshold: f64,
    /// `results[i]`, in order, each already checked against `inputs[i]`.
    pub rows: Vec<Value>,
    /// The labels the service reports it scored, verbatim.
    pub labels: Vec<String>,
    /// The service's `timing_ms`, verbatim: `decode` and `total`.
    pub timing_ms: Value,
    /// The service's `model` identity block, verbatim.
    pub model: Value,
}

impl Outcome {
    /// Whether any input was refused. A refusal here is a normal outcome: the
    /// service answered 200, and [`Refusal`] is reserved for a call that produced
    /// no answer at all.
    pub fn refused(&self) -> bool {
        self.rows
            .iter()
            .any(|row| row.get("refused").and_then(Value::as_bool) == Some(true))
    }

    /// The structured answer: the service's rows verbatim, under the call-site
    /// facts a caller needs to read them — the endpoint, the mode and threshold in
    /// force, the defaults this surface applied, which labels went bare, and the
    /// one non-claim.
    ///
    /// `calibration` states what *this surface* knows, not what the model is: no
    /// accuracy or calibration measurement exists here, so the answer says
    /// `unassessed` rather than reporting a score as a probability.
    ///
    /// Cost: O(rows × matches) in the carried rows, which the service already
    /// bounded by `max_matches`.
    pub fn to_json(&self, server: &str, request: &Request) -> Value {
        json!({
            "server": server,
            "service": format!("http://{server}{DECIDE_PATH}"),
            "mode": self.mode.as_str(),
            "threshold": self.threshold,
            "defaults": { "threshold": DEFAULT_THRESHOLD, "mode": DEFAULT_MODE.as_str() },
            "refused": self.refused(),
            "results": self.rows,
            "labels": self.labels,
            "bare_labels": request.bare_labels(),
            "all_described": request.all_described(),
            "calibration": "unassessed",
            "timing_ms": self.timing_ms,
            "model": self.model,
        })
    }

    /// The `content[0].text` rendering: one line per input, then one trailer
    /// carrying the mode, the threshold in force, whether anything was refused,
    /// and the service's own total.
    ///
    /// A refused row renders as `refused` with the threshold that refused it and
    /// **no score**, because the service sends none. The remaining matches stay in
    /// the structured answer; the text carries the best.
    ///
    /// The threshold prints with `Display`, not to four decimals: a caller who set
    /// `0.999999` must read back `0.999999` and not `1.0000`, which would name a
    /// threshold that was not in force. A score prints to four decimals — it is a
    /// binary fraction with no short exact form, and its exact value is in the
    /// structured answer.
    ///
    /// Cost: O(rows) in result rows, each formatted once.
    pub fn render(&self) -> String {
        let mut lines = Vec::with_capacity(self.rows.len() + 1);
        for row in &self.rows {
            let index = row.get("index").and_then(Value::as_u64).unwrap_or_default();
            match row.get("best").filter(|best| !best.is_null()) {
                None => lines.push(format!(
                    "input {index}: refused (no candidate cleared threshold {})",
                    self.threshold
                )),
                Some(best) => {
                    let label = best.get("label").and_then(Value::as_str).unwrap_or("");
                    let score = best
                        .get("score")
                        .and_then(Value::as_f64)
                        .unwrap_or_default();
                    let mut line = format!("input {index}: {label} {score:.4}");
                    if let Some(span) = best.get("span").filter(|span| !span.is_null()) {
                        let start = span
                            .get("start")
                            .and_then(Value::as_u64)
                            .unwrap_or_default();
                        let end = span.get("end").and_then(Value::as_u64).unwrap_or_default();
                        let text = span.get("text").and_then(Value::as_str).unwrap_or("");
                        line.push_str(&format!(" [{start},{end}) {text:?}"));
                    }
                    lines.push(line);
                }
            }
        }
        let total = self
            .timing_ms
            .get("total")
            .and_then(Value::as_f64)
            .unwrap_or_default();
        lines.push(format!(
            "mode={} threshold={} refused={} service_total_ms={total}",
            self.mode.as_str(),
            self.threshold,
            self.refused()
        ));
        lines.join("\n")
    }
}

/// Ask one decision, over a blocking HTTP/1.1 `POST` to [`DECIDE_PATH`].
///
/// A 200 is an [`Outcome`], including when every row is refused. Every other
/// outcome is a [`Refusal`] carrying one of the seven named causes; none panics
/// and none waits past `timeout`.
///
/// **Cost:** one address resolution, one `connect_timeout`, one request write and
/// one bounded response read — O(request bytes + response bytes), with a hard
/// ceiling of [`MAX_RESPONSE_BYTES`] on the response. There is no retry: the
/// service serializes requests on one GPU lock, and a caller that wants a second
/// opinion asks again.
pub fn call(server: &str, request: &Request, timeout: Duration) -> Result<Outcome, Refusal> {
    let body = serde_json::to_vec(&request.to_body()).map_err(|error| {
        Refusal::new(
            Cause::BadArguments,
            format!("cannot serialize the request: {error}"),
        )
    })?;
    let response = post(server, &body, timeout)?;
    if response.status != 200 {
        return Err(Refusal::new(
            Cause::ServiceError,
            format!("{} {}", response.status, named_error(&response.body)),
        ));
    }
    let value: Value = serde_json::from_slice(&response.body).map_err(|error| {
        Refusal::new(
            Cause::ResponseMalformed,
            format!("200 body is not json: {error}"),
        )
    })?;
    parse_outcome(&value, request)
}

/// One response: the status and the body, already read to its declared length.
struct Response {
    status: u16,
    body: Vec<u8>,
}

/// Read a served answer and check it against the request it answers.
///
/// The checks are the ones the wire contract states and this tool's own rendering
/// depends on: `results[i]` answers `inputs[i]` (`index` is present so a caller
/// can assert the order), `refused` is true exactly when `matches` is empty, and a
/// refused row carries `best: null`. A row that breaks one of those is
/// `response_malformed` rather than an answer this module would render.
///
/// Cost: O(rows × matches), one pass over the served rows, plus one copy of them.
fn parse_outcome(value: &Value, request: &Request) -> Result<Outcome, Refusal> {
    // **The served mode and threshold are read back from the body, not carried
    // over from the request.** The service echoes both, and an echo that
    // disagrees with what was sent is the one place a proxy could change the
    // number the answer is read against — so the echo is the authority and a
    // disagreement is `response_malformed` rather than a silently accepted
    // answer. Equality is exact: both are `f64` values that made a JSON round
    // trip, which is lossless.
    let threshold = value
        .get("threshold")
        .and_then(Value::as_f64)
        .ok_or_else(|| {
            Refusal::new(
                Cause::ResponseMalformed,
                format!("200 body has no numeric `threshold`: {}", preview(value)),
            )
        })?;
    if threshold != request.threshold {
        return Err(Refusal::new(
            Cause::ResponseMalformed,
            format!(
                "sent threshold {} and the service answered under {}: {}",
                request.threshold,
                threshold,
                preview(value)
            ),
        ));
    }
    let mode_name = value.get("mode").and_then(Value::as_str).ok_or_else(|| {
        Refusal::new(
            Cause::ResponseMalformed,
            format!("200 body has no `mode`: {}", preview(value)),
        )
    })?;
    let mode = match mode_name {
        "classify" => Mode::Classify,
        "extract" => Mode::Extract,
        other => {
            return Err(Refusal::new(
                Cause::ResponseMalformed,
                format!(
                    "sent mode {} and the service answered `{other}`, which is not one of {:?}",
                    request.mode.as_str(),
                    Mode::NAMES
                ),
            ))
        }
    };
    if mode != request.mode {
        return Err(Refusal::new(
            Cause::ResponseMalformed,
            format!(
                "sent mode {} and the service answered `{mode_name}`: {}",
                request.mode.as_str(),
                preview(value)
            ),
        ));
    }
    let rows = value
        .get("results")
        .and_then(Value::as_array)
        .ok_or_else(|| {
            Refusal::new(
                Cause::ResponseMalformed,
                format!("200 body has no `results` array: {}", preview(value)),
            )
        })?;
    if rows.len() != request.inputs.len() {
        return Err(Refusal::new(
            Cause::ResponseMalformed,
            format!(
                "200 body carries {} result(s) for {} input(s): {}",
                rows.len(),
                request.inputs.len(),
                preview(value)
            ),
        ));
    }
    for (index, row) in rows.iter().enumerate() {
        check_row(index, row)?;
    }
    Ok(Outcome {
        mode,
        threshold,
        rows: rows.clone(),
        labels: value
            .get("labels")
            .and_then(Value::as_array)
            .map(|labels| {
                labels
                    .iter()
                    .filter_map(Value::as_str)
                    .map(str::to_string)
                    .collect()
            })
            .unwrap_or_default(),
        timing_ms: value.get("timing_ms").cloned().unwrap_or(Value::Null),
        model: value.get("model").cloned().unwrap_or(Value::Null),
    })
}

/// One `results[i]`: its order, its refusal flag, and the agreement of `best`
/// with that flag.
fn check_row(index: usize, row: &Value) -> Result<(), Refusal> {
    let at = row.get("index").and_then(Value::as_u64).ok_or_else(|| {
        Refusal::new(
            Cause::ResponseMalformed,
            format!("results[{index}] has no `index`: {}", preview(row)),
        )
    })?;
    if at != index as u64 {
        return Err(Refusal::new(
            Cause::ResponseMalformed,
            format!("results[{index}] carries index {at}: {}", preview(row)),
        ));
    }
    let refused = row.get("refused").and_then(Value::as_bool).ok_or_else(|| {
        Refusal::new(
            Cause::ResponseMalformed,
            format!(
                "results[{index}] has no boolean `refused`: {}",
                preview(row)
            ),
        )
    })?;
    let matches = row
        .get("matches")
        .and_then(Value::as_array)
        .ok_or_else(|| {
            Refusal::new(
                Cause::ResponseMalformed,
                format!("results[{index}] has no `matches` array: {}", preview(row)),
            )
        })?;
    if refused != matches.is_empty() {
        return Err(Refusal::new(
            Cause::ResponseMalformed,
            format!(
                "results[{index}] is refused={refused} with {} match(es), and the contract says \
                 refused is true exactly when matches is empty: {}",
                matches.len(),
                preview(row)
            ),
        ));
    }
    let best = row.get("best").ok_or_else(|| {
        Refusal::new(
            Cause::ResponseMalformed,
            format!("results[{index}] has no `best` key: {}", preview(row)),
        )
    })?;
    if refused {
        return if best.is_null() {
            Ok(())
        } else {
            Err(Refusal::new(
                Cause::ResponseMalformed,
                format!(
                    "results[{index}] is refused and carries a best match, and a refusal means no \
                     candidate cleared the threshold: {}",
                    preview(row)
                ),
            ))
        };
    }
    check_match(index, best)
}

/// A served match: a label, a score, and a span that is absent in `classify` mode
/// (`SCHEMA.md` §Response). A span this module cannot read is a malformed row
/// rather than a silently dropped offset.
fn check_match(index: usize, best: &Value) -> Result<(), Refusal> {
    if best.get("label").and_then(Value::as_str).is_none() {
        return Err(Refusal::new(
            Cause::ResponseMalformed,
            format!("results[{index}].best has no `label`: {}", preview(best)),
        ));
    }
    if best.get("score").and_then(Value::as_f64).is_none() {
        return Err(Refusal::new(
            Cause::ResponseMalformed,
            format!(
                "results[{index}].best has no numeric `score`: {}",
                preview(best)
            ),
        ));
    }
    let Some(span) = best.get("span").filter(|span| !span.is_null()) else {
        return Ok(());
    };
    let offsets = span
        .get("start")
        .and_then(Value::as_u64)
        .zip(span.get("end").and_then(Value::as_u64));
    match offsets {
        None => Err(Refusal::new(
            Cause::ResponseMalformed,
            format!(
                "results[{index}].best.span has no integer start/end: {}",
                preview(span)
            ),
        )),
        Some(_) => Ok(()),
    }
}

/// The service's own error code and detail for a non-200, verbatim. A body that
/// is not the documented `{"error", "detail"}` is previewed rather than dropped:
/// that the shape was unexpected is itself information.
fn named_error(raw: &[u8]) -> String {
    let Ok(value) = serde_json::from_slice::<Value>(raw) else {
        return format!("(body is not json) {}", preview_bytes(raw));
    };
    match (
        value.get("error").and_then(Value::as_str),
        value.get("detail").and_then(Value::as_str),
    ) {
        (Some(error), Some(detail)) => format!("{error}: {detail}"),
        (Some(error), None) => error.to_string(),
        _ => preview(&value),
    }
}

/// One blocking HTTP/1.1 `POST`, answered with the body read to the length the
/// response head declares.
///
/// The address is resolved first and each resolved address is tried inside
/// `timeout`, so an address that drops rather than refuses is a refusal at the
/// deadline instead of a hang: `TcpStream::connect` on its own takes no timeout
/// and sits in the kernel's retry schedule.
fn post(server: &str, body: &[u8], timeout: Duration) -> Result<Response, Refusal> {
    let mut stream = None;
    let mut first = format!("no address resolved for {server}");
    for address in server
        .to_socket_addrs()
        .map_err(|error| unreachable(format!("resolve {server}: {error}")))?
    {
        match TcpStream::connect_timeout(&address, timeout) {
            Ok(connected) => {
                stream = Some(connected);
                break;
            }
            Err(error) => {
                if first.starts_with("no address") {
                    first = format!("connect {address}: {error}");
                }
            }
        }
    }
    let mut stream = stream.ok_or_else(|| unreachable(first))?;
    stream
        .set_read_timeout(Some(timeout))
        .map_err(|error| unreachable(format!("read timeout: {error}")))?;
    stream
        .set_write_timeout(Some(timeout))
        .map_err(|error| unreachable(format!("write timeout: {error}")))?;

    let head = format!(
        "POST {DECIDE_PATH} HTTP/1.1\r\nHost: {server}\r\nConnection: close\r\nAccept: \
         application/json\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n",
        body.len()
    );
    stream
        .write_all(head.as_bytes())
        .and_then(|()| stream.write_all(body))
        .and_then(|()| stream.flush())
        .map_err(|error| unreachable(format!("write to {server}: {error}")))?;

    read_response(stream, server)
}

/// `service_unreachable` for every transport failure, so a caller never has to
/// read the `Display` of an `io::Error` to learn what happened.
fn unreachable(detail: impl Into<String>) -> Refusal {
    Refusal::new(Cause::ServiceUnreachable, detail)
}

/// Read one response: the head to its blank line, then the body to the length the
/// head declares.
///
/// Three endings are handled because a caller may point this at anything on
/// loopback: `Content-Length`, which is what the decide service sends;
/// `Transfer-Encoding: chunked`, which is refused by name rather than half-decoded;
/// and neither, a body to end-of-stream, still bounded by
/// [`MAX_RESPONSE_BYTES`] and by the read timeout.
///
/// Cost: O(response bytes), one pass, with the response held in memory up to
/// [`MAX_RESPONSE_BYTES`].
fn read_response(mut stream: TcpStream, server: &str) -> Result<Response, Refusal> {
    let mut raw = Vec::new();
    let mut buf = [0u8; 8 * 1024];
    let split = loop {
        if let Some(at) = raw.windows(4).position(|window| window == b"\r\n\r\n") {
            break at;
        }
        if raw.len() > MAX_RESPONSE_BYTES {
            return Err(Refusal::new(
                Cause::ResponseTooLarge,
                format!("response head from {server} exceeds {MAX_RESPONSE_BYTES} bytes"),
            ));
        }
        match stream.read(&mut buf) {
            Ok(0) => {
                // No status line arrived at all, so there is no response to be
                // malformed: this is a transport failure, and it is named as one.
                return Err(unreachable(format!(
                    "{server} closed the connection before sending a response head"
                )));
            }
            Ok(read) => raw.extend_from_slice(&buf[..read]),
            Err(error) => return Err(unreachable(format!("read {server}: {error}"))),
        }
    };
    let head = String::from_utf8_lossy(&raw[..split]).to_string();
    let mut lines = head.split("\r\n");
    let status_line = lines.next().unwrap_or_default();
    let status: u16 = status_line
        .split_whitespace()
        .nth(1)
        .and_then(|token| token.parse().ok())
        .ok_or_else(|| {
            Refusal::new(
                Cause::ResponseMalformed,
                format!("no status code in `{status_line}`"),
            )
        })?;
    if head
        .to_ascii_lowercase()
        .contains("transfer-encoding: chunked")
    {
        return Err(Refusal::new(
            Cause::ResponseMalformed,
            format!(
                "{server} answered `Transfer-Encoding: chunked`, which this client does not \
                 decode; refusing rather than half-reading the body"
            ),
        ));
    }
    let declared = head.lines().find_map(|line| {
        let (name, value) = line.split_once(':')?;
        name.trim()
            .eq_ignore_ascii_case("content-length")
            .then_some(value.trim())
    });
    let mut body = raw[split + 4..].to_vec();
    match declared {
        Some(length) => {
            let wanted: usize = length.parse().map_err(|_| {
                Refusal::new(
                    Cause::ResponseMalformed,
                    format!("{server} sent an unreadable Content-Length `{length}`"),
                )
            })?;
            fill_to(&mut stream, &mut body, wanted, server)?;
        }
        None => read_to_end(&mut stream, &mut body, server)?,
    }
    if body.len() > MAX_RESPONSE_BYTES {
        return Err(Refusal::new(
            Cause::ResponseTooLarge,
            format!(
                "response body from {server} is {} bytes, bound is {MAX_RESPONSE_BYTES}",
                body.len()
            ),
        ));
    }
    Ok(Response { status, body })
}

/// Read until `wanted` bytes are held. A connection closed short of `wanted` is
/// `response_malformed`, never a silent truncation.
fn fill_to(
    stream: &mut TcpStream,
    body: &mut Vec<u8>,
    wanted: usize,
    server: &str,
) -> Result<(), Refusal> {
    let mut buf = [0u8; 8 * 1024];
    while body.len() < wanted {
        let missing = wanted - body.len();
        match stream.read(&mut buf) {
            Ok(0) => {
                return Err(Refusal::new(
                    Cause::ResponseMalformed,
                    format!(
                        "{server} closed after {} of {wanted} declared body bytes",
                        body.len()
                    ),
                ))
            }
            Ok(read) => body.extend_from_slice(&buf[..read.min(missing)]),
            Err(error) => return Err(unreachable(format!("read {server}: {error}"))),
        }
    }
    Ok(())
}

/// Read a body that declared no length, to end-of-stream, under the same ceiling.
fn read_to_end(stream: &mut TcpStream, body: &mut Vec<u8>, server: &str) -> Result<(), Refusal> {
    let mut buf = [0u8; 8 * 1024];
    loop {
        match stream.read(&mut buf) {
            Ok(0) => return Ok(()),
            Ok(read) => {
                body.extend_from_slice(&buf[..read]);
                if body.len() > MAX_RESPONSE_BYTES {
                    return Err(Refusal::new(
                        Cause::ResponseTooLarge,
                        format!("response body from {server} exceeds {MAX_RESPONSE_BYTES} bytes"),
                    ));
                }
            }
            Err(error) => return Err(unreachable(format!("read {server}: {error}"))),
        }
    }
}

/// A bounded one-line preview of a JSON value, for a refusal detail. Nothing
/// rendered here is parsed back, so a reader of the message cannot mistake a
/// preview for the answer.
fn preview(value: &Value) -> String {
    serde_json::to_string(value)
        .unwrap_or_default()
        .chars()
        .take(200)
        .collect()
}

/// The same, for bytes that may not be JSON at all.
fn preview_bytes(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).chars().take(200).collect()
}
