//! W03b/T4 — the daemon's decision endpoint: a guard decision delivered
//! without a terminal.
//!
//! The question is the seam's (`telos_agent::seam`): a `Guarded` mutating call
//! asks, and [`telos_agent::host::OperatorApprover`] answers from the session's
//! operator channel. Until now the only things that wrote into that channel were
//! surfaces a person was sitting at — the TUI's guard cut-in, `telos-runtime session
//! answer`, the MCP `session_answer` — so a decision needed a keyboard. This
//! module is that same channel reached over a wire: an HTTP-shaped request, a
//! JSON body, a JSON outcome, and **no second route to the seam**. Delivery is
//! [`SessionHost::submit_verdict_for_call`], the one function the terminal
//! surfaces use, bound to the exact `call_id` the record asked.
//!
//! Four properties the brief names, and where each is enforced:
//!
//! 1. **Idempotent by decision id.** [`DecisionEndpoint::submit`] writes one
//!    durable row per accepted decision into the ledger beside the session
//!    record ([`DecisionEndpoint::ledger`], `<work>/decisions.jsonl`), keyed on
//!    `decision_id`. A repeat of the same id with the same decision returns the
//!    recorded outcome and **submits nothing**: a redelivered allow must not put
//!    a second verdict on the channel. A repeat of the same id with a
//!    *different* decision is refused by name ([`Refusal::DecisionIdConflict`]) —
//!    an id is one decision, so a second body under it is not a correction.
//! 2. **Authorised by the daemon's own posture.** Two checks, both before any
//!    record is written: the caller presents the credential the daemon was
//!    configured with ([`DecisionEndpoint::new`]; an endpoint configured with
//!    none refuses every decision by name — [`Refusal::NoCredential`], the
//!    fail-closed direction [`telos_agent::approvals::NoApprover`] takes), and
//!    the decision must be one this daemon's posture can answer. `Sovereign`
//!    asks nothing, so nothing is decided here ([`Refusal::NothingToDecide`]);
//!    `Plan` executes nothing, so an allow is refused by name
//!    ([`Refusal::PlanMode`]) while a deny is answered, because a refusal is
//!    safe in either direction.
//! 3. **Bound to the question the record shows.** The fold is [`asked`] — the
//!    newest `tool_call_requested` with no successful `tool_result_appended`,
//!    the rule `telos-runtime session answer` and the MCP `session_answer` already
//!    state. A decision naming another call is refused naming both
//!    ([`Refusal::CallMismatch`]); an allow that names a target other than the
//!    cut-in's is refused naming both ([`Refusal::TargetMismatch`]). The channel
//!    checks both again when it consumes the verdict; neither check replaces
//!    the other — this one answers the *caller*, that one is the authority.
//! 4. **Named in `docs/TRUST.md`** — row 21, with the residuals stated there:
//!    the ledger is beside the digest chain and not in it, the credential is
//!    compared here and nowhere else, and no transport is bound by this module.
//!
//! **What this module is not.** It binds no socket. A listener on the daemon
//! would be a second loop and a thread (`docs/ARCHITECTURE.md` principle 1: the
//! daemon is a synchronous pump with neither), so the endpoint is the request →
//! outcome core and a transport is a caller: [`DecisionEndpoint::respond`] takes
//! a method, a path and a body and answers with a status and a body, which is
//! what an HTTP route, an MCP tool and a CLI verb each wrap. Nothing here reads
//! a socket, a header or an environment variable.
//!
//! **What the record cannot say.** The seam appends the `guard_trip` row for an
//! ask with `grant_window: None` and appends the window only once a grant has
//! been made, so the record never says whether a window was *offered* — that is
//! the channel's rule at consumption (`OperatorApprover`), where an offer that
//! cannot be kept is recorded as `allowed_without_standing_window` and no
//! standing authority is claimed. This module therefore admits a well-formed
//! window and does not second-guess the offer.
//!
//! **No `#[pure_core]` here, and so no `proof/register.toml` row.** The
//! admission reads a credential, a posture, the durable ledger and the session
//! record, and it writes a file; `docs/PROOF.md` §2's cone is the closed
//! decision over integer and enum inputs, which this is not. The trust row is
//! **Named trust** and says so — the same limit rows 19 and 20 state.

use std::fs::OpenOptions;
use std::io::Write as _;
use std::path::{Path, PathBuf};

use serde_json::{json, Value};
use telos_agent::host::OperatorVerdict;
use telos_agent::seam::{target_of, GrantWindow};
use telos_agent::types::{ApprovalMode, Event, EventKind};
use telos_agent::SessionHost;

/// The one route this endpoint answers. Any other path is [`Refusal::NotFound`].
pub const DECISION_PATH: &str = "/decision";

/// The method the route answers. Any other method is
/// [`Refusal::MethodNotAllowed`].
pub const DECISION_METHOD: &str = "POST";

/// The body bound. A body over this is refused whole
/// ([`Refusal::BodyTooLarge`]) rather than read to the end and then judged, so a
/// client cannot make the daemon allocate what it likes. 64 KiB is far above
/// the largest well-formed decision (five short fields).
pub const MAX_BODY_BYTES: usize = 64 * 1024;

/// An id — `decision_id` or `call_id` — is bounded here.
pub const MAX_ID_BYTES: usize = 64;

/// A token or a reason is bounded here, so one request cannot put an unbounded
/// string on the channel or in the ledger.
pub const MAX_TEXT_BYTES: usize = 1024;

/// The decisions this endpoint accepts: the three the brief names, and no
/// fourth. A decision that is not one of these is a refusal, never a default.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Choice {
    /// Run the call this decision names, for this call alone.
    AllowOnce,
    /// Run the call and put a window over the same target in force for `turns`
    /// more turns. A zero-turn window grants nothing, so it is refused by name
    /// ([`Refusal::WindowEmpty`]) rather than quietly downgraded to an
    /// `allow once`.
    AllowWindow { turns: u64 },
    /// Refuse the call, with the operator's own reason as the denial text.
    Deny { reason: String },
}

/// The decision as it arrives.
///
/// `target` is optional and **narrows, never widens**: absent, the decision is
/// for the cut-in the record shows; present, it must be that cut-in's own text
/// or the decision is refused. Either way the binding that carries authority is
/// `call_id`, and `call_id` is checked against the record on every submission.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DecisionRequest {
    /// The idempotency key. One id is one decision.
    pub decision_id: String,
    /// The `call_id` the `tool_call_requested` row carries.
    pub call_id: String,
    /// The cut-in target as the operator saw it (`write secret.txt`).
    pub target: Option<String>,
    /// The credential the daemon was configured with.
    pub token: String,
    /// What the operator decided.
    pub choice: Choice,
}

/// The closed refusal set. Every arm is one named cause a caller can match on
/// and a test can assert on: no free-form string to pattern-match, and no
/// refusal is an empty success.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// The path is not [`DECISION_PATH`].
    NotFound,
    /// The method is not [`DECISION_METHOD`].
    MethodNotAllowed,
    /// The body is over [`MAX_BODY_BYTES`].
    BodyTooLarge,
    /// The body is not a decision this build reads: not JSON, an unknown field,
    /// a missing field, or a field of the wrong type. The message names the
    /// field or the parse error by path.
    Malformed(String),
    /// The daemon was configured with no credential, so the endpoint decides
    /// nothing. Fail-closed: an endpoint with no credential is not an authority.
    NoCredential,
    /// The presented credential is not the daemon's.
    Unauthorized,
    /// The daemon's posture is `Sovereign`: no call is asked, so there is no
    /// question for a decision to answer.
    NothingToDecide,
    /// The daemon's posture is `Plan`, which executes nothing. An allow and a
    /// window are refused here; a deny is answered.
    PlanMode,
    /// The record shows no asked call still owing a decision.
    NoPendingQuestion,
    /// The decision names another call. Both ids travel with the refusal.
    CallMismatch { named: String, pending: String },
    /// The decision's target is not the cut-in target the record shows. Both
    /// travel with the refusal.
    TargetMismatch { named: String, pending: String },
    /// `allow window` named a zero-turn window, which grants nothing.
    WindowEmpty,
    /// This `decision_id` already carries a different decision.
    DecisionIdConflict { decision_id: String },
    /// The ledger could not be read or written. A decision whose idempotency
    /// cannot be established is not applied.
    Ledger(String),
}

impl Refusal {
    /// The cause's stable name: the string a caller matches on, the `refusal`
    /// field of the JSON outcome, and the name a control reddens on.
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::NotFound => "not_found",
            Self::MethodNotAllowed => "method_not_allowed",
            Self::BodyTooLarge => "body_too_large",
            Self::Malformed(_) => "malformed",
            Self::NoCredential => "no_credential",
            Self::Unauthorized => "unauthorized",
            Self::NothingToDecide => "nothing_to_decide",
            Self::PlanMode => "plan_mode",
            Self::NoPendingQuestion => "no_pending_question",
            Self::CallMismatch { .. } => "call_mismatch",
            Self::TargetMismatch { .. } => "target_mismatch",
            Self::WindowEmpty => "window_empty",
            Self::DecisionIdConflict { .. } => "decision_id_conflict",
            Self::Ledger(_) => "ledger",
        }
    }

    /// The HTTP status this cause answers with. The mapping is total and lives
    /// here so no caller invents one: a malformed body is the caller's `400`, a
    /// credential is `401`, a posture that cannot answer is `403`, a conflict
    /// with the record or the ledger is `409`, and what stopped the request
    /// before the body was read is `404`/`405`/`413`.
    pub fn status(&self) -> u16 {
        match self {
            Self::NotFound => 404,
            Self::MethodNotAllowed => 405,
            Self::BodyTooLarge => 413,
            Self::Malformed(_) => 400,
            Self::NoCredential => 503,
            Self::Unauthorized => 401,
            Self::NothingToDecide | Self::PlanMode => 403,
            Self::NoPendingQuestion
            | Self::CallMismatch { .. }
            | Self::TargetMismatch { .. }
            | Self::WindowEmpty
            | Self::DecisionIdConflict { .. } => 409,
            Self::Ledger(_) => 500,
        }
    }

    /// The human-readable half of the refusal, beside [`Refusal::as_str`]. It
    /// is a diagnostic: a caller branches on the name, never on this text.
    pub fn message(&self) -> String {
        match self {
            Self::Malformed(detail) | Self::Ledger(detail) => detail.clone(),
            Self::CallMismatch { named, pending } => format!(
                "decision names call {named}, the record's pending decision is owed on {pending}"
            ),
            Self::TargetMismatch { named, pending } => {
                format!("decision names target {named}, the cut-in target is {pending}")
            }
            Self::DecisionIdConflict { decision_id } => {
                format!("decision id {decision_id} already carries a different decision")
            }
            other => other.as_str().to_string(),
        }
    }
}

/// The asked call a decision is still owed on, folded from the session record:
/// the newest `tool_call_requested` with no successful `tool_result_appended`.
///
/// This is `telos-runtime session answer`'s `pending_call` rule
/// (`crates/intent-cli/src/session_cmd_awaiting.rs:46`) restated over the same
/// record, because neither that fold nor the MCP surface's is reachable from
/// this crate; a third copy of one fold is a residual obligation, named in the
/// module doc rather than hidden. A refused call still owes its decision: a
/// `tool_result_appended` with `ok: false` is a refusal, not a settlement.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Asked {
    /// The `call_id` a decision binds to.
    pub call_id: String,
    /// The turn the question was put on.
    pub turn: u64,
    /// The cut-in target the seam derived from the call (`write secret.txt`),
    /// read through [`target_of`] — the same function the channel and the seam
    /// use, so the target a decision is checked against cannot be a second
    /// spelling of it.
    pub target: String,
    /// The rule text the `guard_trip` row carried, or empty when the record
    /// shows the ask with no cut-in beside it.
    pub rule: String,
}

/// The question the record still owes a decision on, or `None`. Pure over the
/// record.
///
/// The cut-in is paired by position: the seam appends the `guard_trip` for the
/// ask it is blocking, so the most recent one belongs to the most recent ask.
pub fn asked(events: &[Event]) -> Option<Asked> {
    let mut pending: Option<Asked> = None;
    let mut settled = false;
    for event in events {
        match &event.kind {
            EventKind::ToolCallRequested(call) => {
                settled = false;
                pending = Some(Asked {
                    call_id: call.call_id.clone(),
                    turn: call.turn,
                    target: target_of(&call.name, &call.args),
                    rule: String::new(),
                });
            }
            EventKind::GuardTrip(cut_in) => {
                if let Some(asked) = pending.as_mut() {
                    asked.rule = cut_in.rule.clone();
                }
            }
            EventKind::ToolResultAppended(result)
                if pending
                    .as_ref()
                    .is_some_and(|asked| asked.call_id == result.call_id) =>
            {
                settled = result.ok;
            }
            _ => {}
        }
    }
    pending.filter(|_| !settled)
}

/// The verdict this decision puts on the channel, or the refusal that keeps it
/// off. Pure over the request and the question the record shows — the bindings
/// and the window, with no I/O, no credential read and no posture. The posture
/// is [`posture_admits`], which the caller runs first, so one rule decides each
/// refusal and the order they are reported in is the order they are checked.
///
/// The order here is the order the refusals are reported in, and each is decided
/// by a rule no later step relaxes: the call binding first (a decision answers
/// the question the record shows, not one it names), then the target, then the
/// window's own arithmetic.
fn admit(request: &DecisionRequest, pending: &Asked) -> Result<OperatorVerdict, Refusal> {
    if request.call_id != pending.call_id {
        return Err(Refusal::CallMismatch {
            named: request.call_id.clone(),
            pending: pending.call_id.clone(),
        });
    }
    if let Some(target) = request.target.as_deref() {
        if target != pending.target {
            return Err(Refusal::TargetMismatch {
                named: target.to_string(),
                pending: pending.target.clone(),
            });
        }
    }
    let window = match &request.choice {
        Choice::Deny { reason } => {
            // A denial is safe in either direction, so no posture refuses it.
            return Ok(OperatorVerdict::Deny(reason.clone()));
        }
        Choice::AllowOnce => None,
        Choice::AllowWindow { turns } => {
            if *turns == 0 {
                return Err(Refusal::WindowEmpty);
            }
            // `GrantWindow::new` refuses a zero-turn window, so the check above
            // is what makes this total rather than an `expect`.
            Some(GrantWindow::new(pending.target.clone(), *turns).ok_or(Refusal::WindowEmpty)?)
        }
    };
    Ok(match window {
        Some(window) => OperatorVerdict::Grant { window },
        None => OperatorVerdict::Allow {
            target: pending.target.clone(),
        },
    })
}

/// Whether this daemon's posture can answer this decision at all, checked
/// **before the record is read**: a daemon that asks nothing has nothing to
/// decide whatever the log shows, and a daemon that executes nothing cannot be
/// the one an allow authorises.
///
/// `Plan` answers a denial, because refusing a call `Plan` would not have run
/// widens nothing — the same reason the channel's bound denial is safe in either
/// direction (`telos_agent::host::operator_channel`). Pure over two enums.
fn posture_admits(posture: ApprovalMode, choice: &Choice) -> Result<(), Refusal> {
    if posture == ApprovalMode::Sovereign {
        return Err(Refusal::NothingToDecide);
    }
    if posture == ApprovalMode::Plan && !matches!(choice, Choice::Deny { .. }) {
        return Err(Refusal::PlanMode);
    }
    Ok(())
}

/// Length-independent credential comparison. `a == b` on `&str` is not a
/// constant-time comparison, and a caller that can time it learns the prefix it
/// guessed; this folds the differences over both, so the work is a function of
/// the lengths and not of where they first differ.
///
/// It is still **Named trust**: the credential's secrecy, its entropy and every
/// path that reaches this endpoint are outside this function. O(bytes).
pub(crate) fn credential_matches(presented: &str, configured: &str) -> bool {
    let (presented, configured) = (presented.as_bytes(), configured.as_bytes());
    if presented.len() != configured.len() {
        return false;
    }
    let mut difference = 0u8;
    for (left, right) in presented.iter().zip(configured) {
        difference |= left ^ right;
    }
    difference == 0
}

/// What the endpoint did with a decision.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// The decision reached the channel, bound to the call it named.
    Accepted {
        decision_id: String,
        call_id: String,
        choice: Choice,
    },
    /// The same id and the same decision, already on the ledger: the recorded
    /// outcome, and nothing submitted.
    Duplicate {
        decision_id: String,
        call_id: String,
        choice: Choice,
    },
    /// Refused by name. Nothing was written and nothing was submitted.
    Refused(Refusal),
}

impl Outcome {
    /// `true` when the decision is on the channel, or already was.
    pub fn is_accepted(&self) -> bool {
        matches!(self, Self::Accepted { .. } | Self::Duplicate { .. })
    }

    /// The JSON outcome a transport returns, carrying the decision's own fields
    /// so a client can key its record on them without parsing prose.
    pub fn to_json(&self) -> Value {
        match self {
            Self::Accepted {
                decision_id,
                call_id,
                choice,
            } => json!({
                "outcome": "accepted",
                "decision_id": decision_id,
                "call_id": call_id,
                "choice": choice_of(choice),
            }),
            Self::Duplicate {
                decision_id,
                call_id,
                choice,
            } => json!({
                "outcome": "duplicate",
                "decision_id": decision_id,
                "call_id": call_id,
                "choice": choice_of(choice),
            }),
            Self::Refused(refusal) => json!({
                "outcome": "refused",
                "refusal": refusal.as_str(),
                "message": refusal.message(),
            }),
        }
    }
}

/// The three choices as a ledger row and a wire body carry them: one spelling,
/// written here and read back by [`read_choice`], so what reached the channel
/// and the row that records it cannot disagree about what it was.
fn choice_of(choice: &Choice) -> Value {
    match choice {
        Choice::AllowOnce => json!({"kind": "allow_once"}),
        Choice::AllowWindow { turns } => json!({"kind": "allow_window", "turns": turns}),
        Choice::Deny { reason } => json!({"kind": "deny", "reason": reason}),
    }
}

/// The decision endpoint of one daemon session.
///
/// Constructed with the daemon's own posture: the credential an authorised
/// caller presents, and the approval mode **this invocation named** — never one
/// read back from a record, because a recorded `session_started.approval` says
/// what a past run ran under and is not authority (`docs/TRUST.md` §Notes;
/// `approvals::mode_for_invocation`). `credential: None` configures an endpoint
/// that decides nothing, which is the honest reading of a daemon nobody
/// configured.
pub struct DecisionEndpoint {
    credential: Option<String>,
    posture: ApprovalMode,
    ledger: PathBuf,
}

impl DecisionEndpoint {
    /// The endpoint for one session. `credential` is the daemon's own, and
    /// `None` refuses every decision by name. `posture` is the approval mode
    /// this daemon invocation named. The ledger is `<work>/decisions.jsonl`.
    pub fn new(credential: Option<String>, posture: ApprovalMode, work_dir: &Path) -> Self {
        Self {
            credential,
            posture,
            ledger: work_dir.join("decisions.jsonl"),
        }
    }

    /// The idempotency ledger this endpoint writes: beside the session record,
    /// outside its digest chain (`docs/TRUST.md` #21).
    pub fn ledger(&self) -> &Path {
        &self.ledger
    }

    /// The wire entry: a method, a path and a body in; a status and a body out.
    ///
    /// The route and the method are answered before the body is read, so a
    /// request to the wrong path costs no parse, and the body is bounded before
    /// it is parsed ([`MAX_BODY_BYTES`]).
    pub fn respond(
        &self,
        host: &SessionHost,
        method: &str,
        path: &str,
        body: &[u8],
    ) -> (u16, Value) {
        if path != DECISION_PATH {
            return refused(&Refusal::NotFound);
        }
        if method != DECISION_METHOD {
            return refused(&Refusal::MethodNotAllowed);
        }
        if body.len() > MAX_BODY_BYTES {
            return refused(&Refusal::BodyTooLarge);
        }
        let request = match parse_request(body) {
            Ok(request) => request,
            Err(refusal) => return refused(&refusal),
        };
        match self.submit(host, request) {
            Ok(outcome) => (200, outcome.to_json()),
            Err(refusal) => refused(&refusal),
        }
    }

    /// The decision core: credential, posture, idempotency, record, then the
    /// one submit into the operator channel.
    ///
    /// The order is the order the refusals are reported in and no step is
    /// skipped by a later one. The ledger row is written **before** the channel
    /// is touched, so a crash between the two leaves a decision the next
    /// delivery reports as a duplicate rather than a decision nobody recorded;
    /// a duplicate submits nothing, so a redelivery cannot spend a second
    /// verdict on the channel.
    pub fn submit(&self, host: &SessionHost, request: DecisionRequest) -> Result<Outcome, Refusal> {
        let Some(configured) = self.credential.as_deref() else {
            return Err(Refusal::NoCredential);
        };
        if !credential_matches(&request.token, configured) {
            return Err(Refusal::Unauthorized);
        }
        // The posture answers before the record is consulted: a daemon that
        // asks nothing has nothing to decide, whatever the log shows.
        posture_admits(self.posture, &request.choice)?;
        // Idempotency is read before the question is: a redelivery of a
        // decision this daemon already applied answers with the recorded outcome
        // even when the call it named has since settled, which is the whole
        // point of an id.
        if let Some(recorded) =
            read_decision(&self.ledger, &request.decision_id).map_err(Refusal::Ledger)?
        {
            if recorded.call_id != request.call_id || recorded.choice != request.choice {
                return Err(Refusal::DecisionIdConflict {
                    decision_id: request.decision_id,
                });
            }
            return Ok(Outcome::Duplicate {
                decision_id: recorded.decision_id,
                call_id: recorded.call_id,
                choice: recorded.choice,
            });
        }
        let Some(pending) = asked(host.events()) else {
            return Err(Refusal::NoPendingQuestion);
        };
        let verdict = admit(&request, &pending)?;
        append_decision(&self.ledger, &request, &pending.target)?;
        let call_id = request.call_id;
        host.submit_verdict_for_call(verdict, call_id.clone());
        Ok(Outcome::Accepted {
            decision_id: request.decision_id,
            call_id,
            choice: request.choice,
        })
    }
}

fn refused(refusal: &Refusal) -> (u16, Value) {
    (
        refusal.status(),
        Outcome::Refused(refusal.clone()).to_json(),
    )
}

/// One decision as the ledger holds it.
#[derive(Clone, Debug, PartialEq, Eq)]
struct RecordedDecision {
    decision_id: String,
    call_id: String,
    choice: Choice,
}

/// The decision this id already carries, or `None` when it carries none.
///
/// A line this build cannot read is refused by its own line number rather than
/// skipped: a half-written row is a decision whose identity is unknown, and
/// reading it as absent would let the same id be applied twice. O(bytes of the
/// ledger), one pass, last row for the id wins as everywhere else.
fn read_decision(path: &Path, decision_id: &str) -> Result<Option<RecordedDecision>, String> {
    let Ok(text) = std::fs::read_to_string(path) else {
        return Ok(None);
    };
    let mut found = None;
    for (index, line) in text.lines().enumerate() {
        if line.trim().is_empty() {
            continue;
        }
        let row: Value = serde_json::from_str(line)
            .map_err(|error| format!("{} line {}: {error}", path.display(), index + 1))?;
        if row.get("decision_id").and_then(Value::as_str) != Some(decision_id) {
            continue;
        }
        let call_id = row
            .get("call_id")
            .and_then(Value::as_str)
            .ok_or_else(|| format!("{} line {}: no call_id", path.display(), index + 1))?
            .to_string();
        let choice = read_choice(row.get("choice")).ok_or_else(|| {
            format!(
                "{} line {}: no choice this build reads",
                path.display(),
                index + 1
            )
        })?;
        found = Some(RecordedDecision {
            decision_id: decision_id.to_string(),
            call_id,
            choice,
        });
    }
    Ok(found)
}

/// One spelling of a choice, read and written by the same two functions: the
/// wire body and the ledger row are the same shape, so a decision that reached
/// the channel and the row that records it cannot disagree about what it was.
///
/// Strict in both directions — an unknown `kind`, a missing field, a field of
/// the wrong type, or a key the variant does not have is `None` (a refusal at
/// the wire, an unrecognisable row in the ledger), never a default. `deny` is
/// the one variant whose reason may be absent, and it takes
/// [`DEFAULT_DENIAL_REASON`]; the other two variants carry exactly the keys
/// they need and nothing else.
fn read_choice(value: Option<&Value>) -> Option<Choice> {
    let choice = value?;
    let fields = choice.as_object()?;
    match choice.get("kind")?.as_str()? {
        "allow_once" => (fields.len() == 1).then_some(Choice::AllowOnce),
        "allow_window" => (fields.len() == 2).then(|| {
            Some(Choice::AllowWindow {
                turns: fields.get("turns")?.as_u64()?,
            })
        })?,
        "deny" => (fields.len() <= 2).then(|| {
            Some(Choice::Deny {
                reason: fields
                    .get("reason")
                    .and_then(Value::as_str)
                    .filter(|reason| !reason.trim().is_empty())
                    .unwrap_or(DEFAULT_DENIAL_REASON)
                    .to_string(),
            })
        })?,
        _ => None,
    }
}

/// Append one decision and flush it: a decision a redelivery cannot see is not
/// idempotent, it is lost. Opened for append and never truncated.
fn append_decision(path: &Path, request: &DecisionRequest, target: &str) -> Result<(), Refusal> {
    let row = json!({
        "decision_id": request.decision_id,
        "call_id": request.call_id,
        "target": target,
        "choice": choice_of(&request.choice),
    });
    let refuse =
        |error: std::io::Error| Refusal::Ledger(format!("append {}: {error}", path.display()));
    let mut file = OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
        .map_err(refuse)?;
    writeln!(file, "{row}").map_err(refuse)?;
    file.flush().map_err(refuse)?;
    file.sync_all().map_err(refuse)
}

/// The reason a `deny` carries when the caller named none. Named rather than
/// empty so the denial text the model reads back is never the empty string,
/// which is what an absent reason would otherwise produce.
pub const DEFAULT_DENIAL_REASON: &str = "denied by the operator through the decision endpoint";

/// The wire body: five fields, no more. An unknown field is refused rather than
/// ignored, because a field this build does not read is a decision this build
/// cannot honour. The choice is read by [`read_choice`], the same function the
/// ledger row goes through.
#[derive(Clone, Debug, serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct WireRequest {
    decision_id: String,
    call_id: String,
    token: String,
    #[serde(default)]
    target: Option<String>,
    choice: Value,
}

/// Parse one wire body into a decision, refusing every shape this build does not
/// read. Bounds are checked here so the admission core never sees an unbounded
/// string.
pub fn parse_request(body: &[u8]) -> Result<DecisionRequest, Refusal> {
    let wire: WireRequest = serde_json::from_slice(body)
        .map_err(|error| Refusal::Malformed(format!("decision body: {error}")))?;
    bounded("decision_id", &wire.decision_id, MAX_ID_BYTES)?;
    bounded("call_id", &wire.call_id, MAX_ID_BYTES)?;
    bounded("token", &wire.token, MAX_TEXT_BYTES)?;
    if let Some(target) = wire.target.as_deref() {
        bounded("target", target, MAX_TEXT_BYTES)?;
    }
    let choice = read_choice(Some(&wire.choice)).ok_or_else(|| {
        Refusal::Malformed(format!(
            "choice: {} is not a decision this build reads",
            wire.choice
        ))
    })?;
    Ok(DecisionRequest {
        decision_id: wire.decision_id,
        call_id: wire.call_id,
        target: wire.target,
        token: wire.token,
        choice,
    })
}

fn bounded(field: &str, value: &str, max: usize) -> Result<(), Refusal> {
    if value.trim().is_empty() {
        return Err(Refusal::Malformed(format!("{field} is empty")));
    }
    if value.len() > max {
        return Err(Refusal::Malformed(format!(
            "{field} is {} bytes, over the {max}-byte bound",
            value.len()
        )));
    }
    Ok(())
}

#[cfg(test)]
#[path = "decision_endpoint_tests.rs"]
mod tests;
