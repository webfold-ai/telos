//! The session's operator channel: the verdicts a surface submits for asked
//! calls, the grant windows those verdicts put in force, and the
//! [`OperatorApprover`] the dispatch seam answers against.
//!
//! The channel state itself is one `Arc<Mutex<OperatorState>>` on
//! [`SessionHost`](super::SessionHost); this module owns the verdict and window
//! types, the approver, and the four accessors that read and feed that state.
//! Every public item is re-exported by the parent `host` module, so no path
//! changes by the split, and the tests that cover the channel travel with it.
//!
//! **W47/T3 — the suspension.** A surface that asked for it
//! ([`SessionHost::set_approval_wait`]) has its asked call SUSPEND inside
//! [`Approver::verdict`] rather than be refused by the empty queue: the
//! [`PendingRequest`] stays visible the whole time, the dispatch waits for an
//! answer bound to that `call_id`, and a wait that runs out refuses by name
//! (`timeout`) — never a silent grant, and never a refusal that reads as an
//! empty queue. Answers can arrive from outside the process
//! ([`SessionHost::set_answer_source`]), which is what lets a second process
//! resolve a decision the first one is holding.
//!
//! **G2-T3 — the persisted window.** A window granted in this session lives in
//! the channel. A window granted for the whole offered window
//! (`permissions.grants.ttl` in the project config) is also written to
//! `.intent/config.toml`, keyed on the cut-in target, and read back once per
//! session so a later session in the same project honours it. This module is
//! the only place in the agent that touches the project config, and only for
//! these keys: a read of the merged project/local layers once per session, and
//! one bounded write per grant, both O(bytes of the project config).

use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use telos_core::settings::merge::{LayerId, LeafVal, Patch};
use telos_core::settings::model::decode_grant_key;
use telos_core::settings::{
    apply_edit, config_change, local_path, merge_effective, parse_layer, parse_set_arg,
    project_path, Actor, ConfigChange,
};

use crate::approvals::{
    human_refusal, AnswerSurface, AnsweredBy, ApprovalAnswer, ApprovalRequest, Approver,
    HumanRequirement, Verdict,
};
use crate::seam::{GrantWindow, Operator};

use super::operator_decision::{DecidedBy, GrantAvailability, PendingRequest, SettledDecision};
use super::SessionHost;

/// How often a suspended channel looks for an answer. Short enough that an
/// answer lands promptly, long enough that a wait costs nothing measurable: 50
/// polls per second against one lock and one answer-source call each.
const ANSWER_POLL: Duration = Duration::from_millis(20);

/// The refusal a wait that ran out of time records: the rule that asked, the
/// call it was asked about, the target it was about, and `timeout` by name — so
/// no reader can take an unanswered wait for a human's refusal or, worse, for an
/// allowance. Pure over its four arguments.
fn timeout_reason(rule: &str, call_id: &str, wait_ms: u64, target: &str) -> String {
    format!(
        "{rule} for {target}: timeout after {wait_ms}ms waiting for an operator verdict on call {call_id}"
    )
}

/// One operator grant in force in this session: the window, and the turn it was
/// answered on (the window counts its turns from there).
struct Grant {
    window: GrantWindow,
    granted_at: u64,
}

/// One persisted grant window, restored from the project config: the exact
/// cut-in target it covers, and the wall-clock instant (epoch milliseconds)
/// after which it covers nothing.
///
/// Deliberately not a [`GrantWindow`]: that window counts turns, and a turn
/// number from a finished session means nothing in the next one. This is the
/// widened unit [`GrantWindow`]'s own documentation reserves for G2-T3.
#[derive(Clone, Debug, PartialEq, Eq)]
struct PersistedGrant {
    target: String,
    expires_at: i64,
}

/// The session's operator state: the verdicts a surface has submitted, in
/// arrival order, and the windows granted so far. Shared by `Arc` so
/// [`SessionHost::submit_verdict`] (a surface, between ticks) and
/// [`OperatorApprover`] (the seam, during a dispatch) reach the same queue.
///
/// `pub(super)` so the parent module can name the type in the one field it
/// holds; the state itself is read only through this module's accessors.
#[derive(Default)]
pub(super) struct OperatorState {
    /// Answers submitted and not yet consumed, each with the call it was bound
    /// to when the surface bound it (G2-T4 call binding).
    pending: VecDeque<QueuedVerdict>,
    grants: Vec<Grant>,
    /// The asked call this channel is suspended on: `Some` from the moment the
    /// question is put to [`Approver::verdict`] until the answer settles it.
    /// The question, never an outcome — a settled decision is
    /// `decisions`, a different record (IL4/A1). `pub(super)` because the
    /// state transitions that maintain it live with the types they carry.
    pub(super) suspended: Option<PendingRequest>,
    /// Settled outcomes, oldest first, bounded by the decision module. The
    /// `DENIED` end of a question's life, distinct from `suspended`.
    pub(super) decisions: VecDeque<SettledDecision>,
    /// The project's persisted windows, restored once per session from the
    /// merged project/local layers (`restored` is the guard).
    persisted: Vec<PersistedGrant>,
    /// `permissions.grants.ttl` in whole minutes: the window a grant is put in
    /// force for beyond this session. `0` — the built-in default — offers no
    /// window, so nothing is persisted and a grant is exactly what it was before
    /// G2-T3: a turn window in force in this session.
    ttl_minutes: u64,
    /// False until the project config has been read once for this session.
    restored: bool,
    /// How long one asked call suspends the verdict path waiting for an answer,
    /// in milliseconds. `None` — the default, and every surface that has not
    /// asked to wait — answers on the queue as it always has: an empty queue is
    /// the absent verdict and the call is refused (W47/T3).
    approval_wait_ms: Option<u64>,
    /// Where an answer may arrive from while the channel is suspended, asked
    /// with the exact [`PendingRequest`] so a surface sees the question it is
    /// answering and can record it durably. `None` for a surface that keeps its
    /// answers in this process ([`SessionHost::submit_verdict`]).
    answer_source: Option<AnswerSource>,
    /// Who the installed answer source can prove it is. Absence is an agent:
    /// a source that cannot prove a human wrote its answer answers as one.
    answer_source_from: AnsweredBy,
    /// Who answered the suspended call. Read by [`OperatorState::settle`] so
    /// every settled record carries its approver without each call site
    /// restating it. Absence is an agent, never a human.
    pub(super) answering: AnsweredBy,
    /// Whether this session's policy demands a human-provenanced answer for an
    /// asked call. Off by default, so the channel keeps its old behaviour until
    /// a policy says otherwise ([`SessionHost::set_require_human`]).
    require_human: bool,
}

/// Where a suspended channel asks for an answer: given the exact question, the
/// operator's verdict for it, or `None` while nobody has answered. The session
/// CLI installs one that reads the durable answers record, so an answer written
/// by a SECOND process resumes a dispatch suspended in this one (W47/T3).
///
/// `FnMut` because each poll asks again; `Send` because the session's operator
/// state crosses threads (the surface submits, the seam asks).
pub type AnswerSource = Box<dyn FnMut(&PendingRequest) -> Option<OperatorVerdict> + Send>;

/// The operator's answer to one asked call, submitted from a surface.
///
/// `Allow` and `Grant` carry the cut-in `target` the answer was given for, so a
/// verdict typed against one call cannot authorize a different one that happens
/// to reach the seam first; a mismatch denies. `Deny` carries no target because
/// a refusal is safe in either direction.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum OperatorVerdict {
    /// Run the call whose cut-in read `target` (`write secret.txt`).
    Allow { target: String },
    /// Refuse; the reason is the model-visible denial text and the log row.
    Deny(String),
    /// Run this call, and later calls with the same `window.target()` until the
    /// window covers no more turns.
    Grant { window: GrantWindow },
}

/// One submitted answer, and the call it was bound to when the surface bound it.
///
/// `call_id: None` is an unbound answer, exactly what [`SessionHost::submit_verdict`]
/// has always queued: it is matched on the cut-in `target` alone.
/// [`SessionHost::submit_verdict_for_call`] binds the answer to the exact
/// recorded call as well, so an answer typed against one call cannot be consumed
/// by a different call that reaches the seam first.
#[derive(Clone, Debug, PartialEq, Eq)]
struct QueuedVerdict {
    verdict: OperatorVerdict,
    call_id: Option<String>,
    /// Who gave this answer. Carried with it so the settled decision can say
    /// which principal on which surface allowed or refused the call.
    answered_by: AnsweredBy,
}

/// The [`Operator`] a [`SessionHost`] hands the seam: it answers from the
/// session's operator channel and holds the windows granted in that session.
///
/// Fail-closed in every direction — an empty queue denies with the rule and the
/// absent verdict named, and an answer for another target denies with the
/// mismatch named. Constructed by [`SessionHost::operator`]; it holds no
/// authority of its own.
pub struct OperatorApprover {
    state: Arc<Mutex<OperatorState>>,
    /// The window the last [`Approver::verdict`] granted, with the target it was
    /// granted for. Read once by [`Operator::take_granted`] on the same
    /// dispatch, to put the granted window on the record.
    last_granted: Option<(String, GrantWindow)>,
    /// The session's work directory, where a granted window is persisted.
    ///
    /// this is the PROJECT ROOT, taken from `SessionHost::work_dir()`
    /// when the handle is taken. It is not the attached-root list: a grant is
    /// persisted into the project, and every site below keeps naming this
    /// directory for exactly that reason.
    work_dir: PathBuf,
    /// The wall clock at the moment this handle was taken, in epoch
    /// milliseconds. `None` is an unreadable clock, which covers no window and
    /// dates no grant: a permission MUST NOT depend on a clock that cannot be
    /// read. One handle is taken per dispatch, so the reading is never stale
    /// within a dispatch.
    now_ms: Option<i64>,
}

impl Approver for OperatorApprover {
    fn verdict(&mut self, request: &ApprovalRequest) -> ApprovalAnswer {
        let target = crate::seam::target_of(&request.name, &request.args);
        // The field, not `&self`, so the guard does not borrow `last_granted`
        // and the grant recorded below can be written on the same path. A
        // poisoned channel (a panic inside a verdict) still answers, and the
        // directions it can take from there are denials.
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        // IL4/A1: the question is put BEFORE the answer is read, so the channel
        // carries the exact asked call — request id, command, working directory,
        // rule, and whether a grant is offered at all — for as long as this
        // dispatch is deciding it. The grant option follows the project's
        // offered window: an absent or undatable window offers NO grant, and a
        // surface renders it as unavailable rather than as a grant it cannot
        // honour. Recorded before the answer is popped, so a surface that reads
        // the channel mid-decision sees a question, never a refusal.
        let scope = GrantAvailability::offer(state.ttl_minutes, self.now_ms);
        state.suspend(PendingRequest::new(request, &self.work_dir, scope));
        // The wait is read here and taken with the lock RELEASED: a suspended
        // channel is the one moment a surface MUST be able to submit into it, so
        // nothing polls under this lock for longer than one poll.
        let wait_ms = state.approval_wait_ms;
        let suspended = state.pending_request().cloned();
        drop(state);
        let Some(answer) = self.await_answer(request, wait_ms, suspended.as_ref()) else {
            let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
            // No answer is not an answer: the call is refused by the ABSENT
            // verdict, and the record says so, so `DENIED` here is never read as
            // a human's refusal. A wait that ran out of time names ITSELF and the
            // call it was waiting on — a timeout is a refusal by name, never a
            // silent grant, and never a refusal that reads as an empty queue.
            let reason = match wait_ms {
                Some(wait_ms) => timeout_reason(&request.rule, &request.call_id, wait_ms, &target),
                None => format!(
                    "{} and no operator verdict is queued for {target}",
                    request.rule
                ),
            };
            let answered_by = AnsweredBy::agent(AnswerSurface::Absent);
            state.answering = answered_by.clone();
            state.settle(SettledDecision::denied(
                request.call_id.clone(),
                request.turn,
                reason.clone(),
                DecidedBy::NoAnswer,
            ));
            return ApprovalAnswer::new(Verdict::Deny(reason), answered_by);
        };
        let answered_by = answer.answered_by.clone();
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        state.answering = answered_by.clone();
        // The policy's provenance requirement is applied BEFORE any side
        // effect: a refused answer must leave no standing window in force
        // (nothing pushed, nothing persisted) and must not settle as ALLOWED.
        // This is the same `admit` the seam makes; doing it here is what keeps
        // the grants and the settled record consistent with the verdict the
        // seam can return.
        if !matches!(answer.verdict, OperatorVerdict::Deny(_)) {
            if let Some(reason) = human_refusal(request, &answered_by, request.requirement) {
                state.settle(SettledDecision::denied(
                    request.call_id.clone(),
                    request.turn,
                    reason.clone(),
                    DecidedBy::NoAnswer,
                ));
                return ApprovalAnswer::new(Verdict::Deny(reason), answered_by);
            }
        }
        // A bound answer authorises the call it was bound to and no other. A
        // `Deny` is not bound: a refusal is safe in either direction, exactly
        // as an unbound answer is.
        if let Some(answered) = answer.call_id.as_deref() {
            if answered != request.call_id && !matches!(answer.verdict, OperatorVerdict::Deny(_)) {
                let reason = format!(
                    "operator answered call {answered}, not the blocked call {}",
                    request.call_id
                );
                state.answering = answered_by.clone();
                state.settle(SettledDecision::denied(
                    request.call_id.clone(),
                    request.turn,
                    reason.clone(),
                    DecidedBy::Operator,
                ));
                return ApprovalAnswer::new(Verdict::Deny(reason), answered_by);
            }
        }
        let verdict = match answer.verdict {
            OperatorVerdict::Deny(reason) => {
                state.settle(SettledDecision::denied(
                    request.call_id.clone(),
                    request.turn,
                    reason.clone(),
                    DecidedBy::Operator,
                ));
                Verdict::Deny(reason)
            }
            OperatorVerdict::Allow { target: answered } => {
                if answered == target {
                    state.settle(SettledDecision::allowed(
                        request.call_id.clone(),
                        request.turn,
                    ));
                    Verdict::Allow
                } else {
                    let reason = format!("operator allowed {answered}, not the blocked {target}");
                    state.settle(SettledDecision::denied(
                        request.call_id.clone(),
                        request.turn,
                        reason.clone(),
                        DecidedBy::Operator,
                    ));
                    Verdict::Deny(reason)
                }
            }
            OperatorVerdict::Grant { window } => {
                if window.target() != target {
                    let reason = format!(
                        "operator granted {}, not the blocked {target}",
                        window.target()
                    );
                    state.answering = answered_by.clone();
                    state.settle(SettledDecision::denied(
                        request.call_id.clone(),
                        request.turn,
                        reason.clone(),
                        DecidedBy::Operator,
                    ));
                    return ApprovalAnswer::new(Verdict::Deny(reason), answered_by);
                }
                // A grant is a promise that the same call will not be asked
                // again. The promise is kept only if it can be KEPT. When the
                // project offers no window (`ttl == 0`) the promise is scoped to
                // this session, which is exactly the turn window below. When it
                // offers one, the promise is the deadline, and a window that
                // could not be persisted is NOT granted: the call still runs —
                // the operator's decision about THIS call is not in question —
                // but no standing authority is claimed for a window that dies at
                // the session boundary.
                let deadline = self.deadline_ms(state.ttl_minutes);
                let granted = match deadline {
                    None => state.ttl_minutes == 0,
                    Some(deadline) => self.persist_window(deadline, window.target()),
                };
                if granted {
                    // The grant is in force from this turn, before the call runs:
                    // the call the operator granted is itself covered.
                    state.grants.push(Grant {
                        window: window.clone(),
                        granted_at: request.turn,
                    });
                    if let Some(deadline) = deadline {
                        state.persisted.push(PersistedGrant {
                            target: window.target().to_string(),
                            expires_at: deadline,
                        });
                    }
                    let label = window.label();
                    self.last_granted = Some((target, window));
                    state.settle(SettledDecision::granted(
                        request.call_id.clone(),
                        request.turn,
                        label,
                    ));
                } else {
                    // The call ran, but the promised window is not in force and
                    // is not claimed as one. Recorded as its own settled state so
                    // the record cannot be read as a live grant.
                    state.settle(SettledDecision::allowed_without_standing_window(
                        request.call_id.clone(),
                        request.turn,
                    ));
                }
                Verdict::Allow
            }
        };
        ApprovalAnswer::new(verdict, answered_by)
    }

    /// What this session's policy demands: a human when the host set it, and a
    /// human too when the channel cannot be read (a poisoned lock proves
    /// nothing, so it must not relax the requirement).
    fn requirement(&self, _request: &ApprovalRequest) -> HumanRequirement {
        match self.state.lock() {
            Ok(state) if !state.require_human => HumanRequirement::Any,
            Ok(_) | Err(_) => HumanRequirement::Human,
        }
    }
}

impl Operator for OperatorApprover {
    /// A poisoned channel (a panic inside a verdict) is read as no grant at
    /// all, so the call is asked again rather than allowed on unread state.
    fn standing_grant(&self, request: &ApprovalRequest) -> Option<GrantWindow> {
        let target = crate::seam::target_of(&request.name, &request.args);
        let state = self.state.lock().ok()?;
        if let Some(grant) = state
            .grants
            .iter()
            .find(|grant| grant.window.covers(&target, request.turn, grant.granted_at))
        {
            return Some(grant.window.clone());
        }
        // A persisted window (G2-T3) covers the SAME target — never a prefix of
        // it, and never a different tool's call with the same path — until its
        // deadline, in this session and every later one in this project. The
        // comparison is `now < expires_at` against a clock read on this
        // dispatch; an unreadable clock is a window that covers nothing, so a
        // permission is never granted on a clock that could not be read.
        let now = self.now_ms?;
        state
            .persisted
            .iter()
            .find(|grant| grant.target == target && now < grant.expires_at)
            .map(|grant| {
                GrantWindow::new(grant.target.clone(), 1).expect("a one-turn window is non-zero")
            })
    }

    fn take_granted(&mut self, request: &ApprovalRequest) -> Option<GrantWindow> {
        let target = crate::seam::target_of(&request.name, &request.args);
        match &self.last_granted {
            // The window belongs to another call: the seam asked about this one.
            Some((granted_for, _)) if *granted_for != target => None,
            Some((_, window)) => Some(window.clone()),
            None => None,
        }
    }
}

impl SessionHost {
    /// Suspend each asked call for `wait` waiting for an operator answer
    /// (W47/T3). `None` — the default — keeps the pre-W47/T3 answer exactly: an
    /// empty channel refuses the call by the absent verdict without waiting.
    ///
    /// The wait is a bound on a question, not on the turn: it starts when the
    /// question is put and ends when an answer arrives or the bound expires, and
    /// an expiry refuses the call naming the timeout, the rule and the call.
    /// `&self`, like [`SessionHost::submit_verdict`], and read by the next
    /// [`SessionHost::operator`] handle the loop takes.
    ///
    /// Cost: one lock per call, and the wait itself only while a question is
    /// outstanding.
    pub fn set_approval_wait(&self, wait: Option<std::time::Duration>) {
        let mut state = self.operator.lock().unwrap_or_else(|e| e.into_inner());
        state.approval_wait_ms = wait.map(|wait| wait.as_millis() as u64);
    }

    /// Ask `source` for answers while this session's channel is suspended
    /// (W47/T3), so a decision taken in ANOTHER process — recorded in the durable
    /// answers file — resumes a dispatch waiting in this one. `None` (no source)
    /// leaves the channel as it was: answers queue in-process through
    /// [`SessionHost::submit_verdict`].
    ///
    /// The source is asked with the exact [`PendingRequest`] and its answer is
    /// bound to that call, so an answer for one call cannot authorise another.
    /// It runs with the operator channel unlocked and MUST NOT submit into it
    /// (that would deadlock); it returns the verdict instead.
    ///
    /// One source per session: a later call replaces the earlier one.
    pub fn set_answer_source(&self, source: Option<AnswerSource>) {
        self.set_answer_source_as(source, AnsweredBy::agent(AnswerSurface::AnswerSource));
    }

    /// [`Self::set_answer_source`] with the source's provenance declared. A
    /// source that reads a durable record a human wrote may declare a human;
    /// one the agent itself can drive MUST declare an agent, and a policy that
    /// demands a human will refuse its answers.
    pub fn set_answer_source_as(&self, source: Option<AnswerSource>, answered_by: AnsweredBy) {
        let mut state = self.operator.lock().unwrap_or_else(|e| e.into_inner());
        state.answer_source = source;
        state.answer_source_from = answered_by;
    }

    /// Make this session's policy demand a human-provenanced answer for every
    /// asked call. Off by default: the channel records provenance either way,
    /// and the requirement is the policy's explicit choice. When it is on, an
    /// agent answer stays refused with the rule and the principal named.
    pub fn set_require_human(&self, require: bool) {
        let mut state = self.operator.lock().unwrap_or_else(|e| e.into_inner());
        state.require_human = require;
    }

    /// The approver handle for [`crate::seam::dispatch_gated`]: it answers from
    /// this session's operator channel. One `Arc` clone per dispatch; the
    /// verdicts and the granted windows live in the host, so a surface's
    /// [`SessionHost::submit_verdict`] is seen by the next dispatch.
    ///
    /// Take the handle before borrowing the host mutably — the two borrow
    /// different things:
    ///
    /// ```ignore
    /// let mut operator = host.operator();
    /// let result = crate::seam::dispatch_gated(&mut host, &call, turn, &mut operator)?;
    /// ```
    ///
    /// G2-T2b: the turn loop (`model_loop.rs`) and the stream engine
    /// (`orchestrate/engine.rs`) reach this through
    /// [`crate::types::Host::operator`] rather than naming this inherent method,
    /// so the gate is consulted on the production route iff the host answers
    /// `Some`. This inherent method remains the direct handle for a caller that
    /// holds a concrete [`SessionHost`] and routes by hand.
    ///
    /// G2-T3: taking the handle reads the project's grant config once per
    /// session (see [`SessionHost::restore_grants`]) and samples the wall clock
    /// for this dispatch, so the two things a window is judged against — the
    /// project's persisted windows and the time — are both current.
    pub fn operator(&self) -> OperatorApprover {
        self.restore_grants();
        OperatorApprover {
            state: self.operator.clone(),
            last_granted: None,
            // GRANT PERSISTENCE takes the PROJECT ROOT, which today is the
            // session's cwd. A grant is a decision about a project: it must
            // land in that project's `.intent/config.toml` and be there when the
            // project is reopened, so it may never follow a transient
            // exploration directory. splits that directory from the
            // attached roots, and this site deliberately keeps naming the cwd
            // rather than the root list.
            work_dir: self.work_dir().to_path_buf(),
            now_ms: self.log.triad().map(|triad| triad.wall_unix_ms),
        }
    }

    /// Read `.intent/config.toml` and `.intent/config.local.toml` for this
    /// project ONCE per session, and seed the channel with the windows they
    /// carry. Called by [`SessionHost::operator`], the first of which is the
    /// session's first dispatch; later dispatches read memory.
    ///
    /// Fail-closed in every direction: a layer this build cannot parse
    /// contributes nothing, and a config that cannot be read at all is no
    /// window. A project config edited *after* this first read is not seen until
    /// the next session — the settings overlay is where an operator edits a
    /// window, and it re-reads the file itself.
    ///
    /// Cost: one read plus one strict parse and one merge per layer present,
    /// O(bytes of those files), once per session.
    fn restore_grants(&self) {
        let mut state = self.operator.lock().unwrap_or_else(|e| e.into_inner());
        if state.restored {
            return;
        }
        state.restored = true;
        let (ttl, persisted) = Self::project_grants(self.work_dir());
        state.ttl_minutes = ttl;
        state.persisted = persisted;
    }

    /// The offered window (`permissions.grants.ttl`) and the windows the project
    /// has granted, from the merged project and local layers. `ttl == 0` and an
    /// empty window list are the honest answer for a project that has configured
    /// neither.
    ///
    /// `work_dir` is the PROJECT ROOT — the cwd, deliberately. A window belongs
    /// to the project the operator is deciding about, and the root-policy land's second
    /// attached root is a place to read, never a place a grant is written.
    fn project_grants(work_dir: &Path) -> (u64, Vec<PersistedGrant>) {
        let mut layers = Vec::new();
        for (id, path) in [
            (LayerId::Project, project_path(work_dir)),
            (LayerId::Local, local_path(work_dir)),
        ] {
            let Ok(text) = std::fs::read_to_string(&path) else {
                continue;
            };
            let Ok(layer) = parse_layer(id, Some(&path), &text) else {
                continue;
            };
            layers.push(layer);
        }
        let Ok(effective) = merge_effective(&layers) else {
            return (0, Vec::new());
        };
        let ttl = match effective.get("permissions.grants.ttl") {
            Some(LeafVal::Int(minutes)) => u64::try_from(*minutes).unwrap_or(0),
            _ => 0,
        };
        let mut windows = Vec::new();
        for (path, value) in &effective.values {
            // `permissions.grants.windows.<encoded target>.expires_at`. The
            // encoded target carries no `.` (it is `%2E`), so exactly one suffix
            // strip can match and a target whose own text ends in
            // `.expires_at` is not mistaken for the key.
            let Some(key) = path
                .strip_prefix("permissions.grants.windows.")
                .and_then(|rest| rest.strip_suffix(".expires_at"))
            else {
                continue;
            };
            // A key this build cannot decode names no action, so it covers
            // nothing: a hand-edited key is not a grant.
            let (Some(target), LeafVal::Int(expires_at)) = (decode_grant_key(key), value) else {
                continue;
            };
            windows.push(PersistedGrant {
                target,
                expires_at: *expires_at,
            });
        }
        (ttl, windows)
    }

    /// Queue one verdict for the next asked call. `&self`, like
    /// [`SessionHost::push_steer`]: a surface answers between ticks, and a
    /// dispatch in flight reads the queue once.
    ///
    /// The answer is unbound: it is matched on the cut-in target alone. A
    /// surface that knows which call it is answering uses
    /// [`SessionHost::submit_verdict_for_call`].
    ///
    /// The provenance is the safe default, an agent on the operator channel:
    /// this path cannot prove a human answered. A surface that HAS proved one
    /// declares it with [`SessionHost::submit_verdict_as`].
    pub fn submit_verdict(&self, verdict: OperatorVerdict) {
        self.submit_verdict_as(verdict, AnsweredBy::agent(AnswerSurface::OperatorChannel));
    }

    /// Queue one verdict together with the principal and surface that gave it.
    /// This is the honest form for a surface that cannot prove a human answered:
    /// it submits as an agent, and a policy that demands a human refuses it.
    pub fn submit_verdict_as(&self, verdict: OperatorVerdict, answered_by: AnsweredBy) {
        self.submit(QueuedVerdict {
            verdict,
            call_id: None,
            answered_by,
        });
    }

    /// Queue one verdict bound to the exact `call_id` it was given for.
    ///
    /// The bound answer authorises that call and no other: if a different call
    /// reaches the seam first, the answer is refused and the mismatch is named,
    /// so an allow or a grant typed against one recorded call cannot be spent
    /// on another. A [`OperatorVerdict::Deny`] is not bound in the match — a
    /// refusal is safe in either direction — so it still answers whichever call
    /// comes.
    ///
    /// `call_id` is the value on the [`PendingRequest`] the surface read from
    /// [`SessionHost::pending_request`], which is the same id the log's
    /// `tool_call_requested` row carries.
    ///
    /// Like [`SessionHost::submit_verdict`], the provenance is the safe
    /// default (an agent on the operator channel); a surface that has proved a
    /// human uses [`SessionHost::submit_verdict_for_call_as`].
    pub fn submit_verdict_for_call(&self, verdict: OperatorVerdict, call_id: impl Into<String>) {
        self.submit_verdict_for_call_as(
            verdict,
            call_id,
            AnsweredBy::agent(AnswerSurface::OperatorChannel),
        );
    }

    /// [`Self::submit_verdict_for_call`] with the answer's provenance stated:
    /// the call binding and who answered, together.
    pub fn submit_verdict_for_call_as(
        &self,
        verdict: OperatorVerdict,
        call_id: impl Into<String>,
        answered_by: AnsweredBy,
    ) {
        self.submit(QueuedVerdict {
            verdict,
            call_id: Some(call_id.into()),
            answered_by,
        });
    }

    fn submit(&self, queued: QueuedVerdict) {
        let mut state = self.operator.lock().unwrap_or_else(|e| e.into_inner());
        state.pending.push_back(queued);
    }

    /// The asked call this session is suspended on: the exact question, with no
    /// answer. `None` when nothing is being asked right now.
    ///
    /// `Some` is the only state in which a surface may say it is AWAITING a
    /// human. A settled refusal is not this — it is the last entry of
    /// [`SessionHost::decisions`] — and absence of data is not a queued
    /// operation.
    pub fn pending_request(&self) -> Option<PendingRequest> {
        self.operator
            .lock()
            .ok()
            .and_then(|state| state.pending_request().cloned())
    }

    /// The settled decisions of this session, oldest first: each the outcome and
    /// the exact `call_id` it settled. Read-only; a poison is no decision.
    pub fn decisions(&self) -> Vec<SettledDecision> {
        match self.operator.lock() {
            Ok(state) => state.decisions().iter().cloned().collect(),
            Err(_) => Vec::new(),
        }
    }

    /// The windows in force in this session, oldest first. Read-only.
    ///
    /// The turn windows only, which is what the log records. A window granted
    /// for the whole offered window also has a deadline in the project config,
    /// and the Settings overlay reads THAT (as `permissions.grants.windows.*`
    /// rows, with the same provenance every other setting has) rather than this
    /// accessor: a turn count cannot show a deadline, and a surface has no
    /// `SessionHost` to ask.
    pub fn grants(&self) -> Vec<GrantWindow> {
        let Ok(state) = self.operator.lock() else {
            return Vec::new();
        };
        state.grants.iter().map(|g| g.window.clone()).collect()
    }

    /// The verdicts submitted and not yet consumed. Diagnostic: a surface reading
    /// a non-zero length knows an answer is waiting.
    pub fn pending_verdicts(&self) -> usize {
        self.operator
            .lock()
            .map(|state| state.pending.len())
            .unwrap_or(0)
    }
}

impl OperatorApprover {
    /// The answer for `request`, or `None` when the channel is left with none.
    ///
    /// The queue first — an answer submitted in this process is honoured exactly
    /// as it always was, and a bound answer for another call is returned UNMATCHED
    /// so the caller refuses it naming both ids rather than waiting out a wait for
    /// an answer that has already arrived.
    ///
    /// Then the answer source, once with no wait configured (`wait_ms == None`)
    /// and repeatedly while one is: the question handed to the source is the one
    /// the channel is suspended on, so a surface sees the exact asked call for as
    /// long as the wait lasts, and the answer it returns is bound to that call.
    ///
    /// The source is taken OUT of the state before it is called and put back
    /// after, so it runs with the channel unlocked: a surface asked here may
    /// read [`SessionHost::pending_request`] — which is how it learns it is
    /// awaiting — instead of deadlocking on the lock this channel holds.
    ///
    /// Cost per poll: one lock, one source call, one 20 ms sleep. Bounded by
    /// `wait_ms`, so a wait that nobody answers is finite and refuses by name.
    fn await_answer(
        &self,
        _request: &ApprovalRequest,
        wait_ms: Option<u64>,
        suspended: Option<&PendingRequest>,
    ) -> Option<QueuedVerdict> {
        if let Some(queued) = self.take_queued() {
            return Some(queued);
        }
        let deadline = Instant::now() + Duration::from_millis(wait_ms.unwrap_or(0));
        loop {
            if let Some(question) = suspended {
                if let Some(answer) = self.ask_source(question) {
                    return Some(answer);
                }
            }
            if wait_ms.is_none() || Instant::now() >= deadline {
                return None;
            }
            std::thread::sleep(ANSWER_POLL);
        }
    }

    /// The next queued answer, or `None` on an empty queue. A poisoned channel
    /// reads as empty, which is the fail-closed direction.
    fn take_queued(&self) -> Option<QueuedVerdict> {
        self.state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .pending
            .pop_front()
    }

    /// One question to the installed answer source, with the channel unlocked.
    /// `None` when no source is installed, or the source has no answer yet — both
    /// the same thing to the caller: keep waiting, or refuse when the wait is out.
    fn ask_source(&self, question: &PendingRequest) -> Option<QueuedVerdict> {
        let (mut source, answered_by) = {
            let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
            (
                state.answer_source.take()?,
                state.answer_source_from.clone(),
            )
        };
        let answered = source(question);
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        // Put back only while the answer is still outstanding: an answered
        // question is settled, so its source is spent.
        match answered {
            Some(verdict) => Some(QueuedVerdict {
                verdict,
                // Bound to the exact recorded call, so the call-binding check
                // still runs over an answer that arrived out of process.
                call_id: Some(question.call_id().to_string()),
                answered_by,
            }),
            None => {
                state.answer_source = Some(source);
                None
            }
        }
    }

    /// The instant `ttl` minutes from this dispatch's clock reading, or `None`
    /// when no window is offered (`ttl == 0`) or the clock is unreadable. A
    /// window that cannot be dated is not offered.
    fn deadline_ms(&self, ttl_minutes: u64) -> Option<i64> {
        if ttl_minutes == 0 {
            return None;
        }
        let minutes = i64::try_from(ttl_minutes).ok()?;
        self.now_ms
            .map(|now| now.saturating_add(minutes.saturating_mul(60_000)))
    }

    /// Write the granted window into the project config and receipt the change.
    ///
    /// Keyed on the target, so a second grant of the same target replaces the
    /// deadline rather than accumulating entries, and the write is the
    /// format-preserving `apply_edit` the CLI and the overlay use — comments
    /// outside the key survive. The result is parsed strictly BEFORE the rename,
    /// so a window is never written into a file this build would refuse to read.
    /// The write is atomic (temp file + rename), as `telos-runtime config set` writes.
    ///
    /// A failure withholds the grant: the operator sees the ABSENCE on the
    /// record (the call runs, no window is put in force, so the transcript shows
    /// the cut-in as unanswered), and the reason is not carried onto the log —
    /// there is no channel for it here, and inventing one is the next task's
    /// decision, not this one's.
    ///
    /// Cost: one read, one strict parse, one `toml_edit` edit, one re-parse and
    /// one atomic write, O(bytes of the project config), once per grant.
    fn persist_window(&self, expires_at: i64, target: &str) -> bool {
        let key = format!(
            "permissions.grants.windows.{}.expires_at",
            telos_core::settings::model::encode_grant_key(target)
        );
        // The PROJECT layer of the config, under the project root — the cwd,
        // deliberately, not the attached-root list: a grant the operator gave
        // for this project has to still be in this project's config when the
        // session reopens it.
        let path = project_path(&self.work_dir);
        let before = std::fs::read_to_string(&path).unwrap_or_default();
        let old = parse_layer(LayerId::Project, Some(&path), &before)
            .ok()
            .and_then(|layer| {
                layer
                    .entries
                    .into_iter()
                    .find(|entry| entry.path == key)
                    .and_then(|entry| match entry.patch {
                        Patch::Set(value) => Some(value),
                        Patch::Append(_) | Patch::Null => None,
                    })
            });
        // `Actor::Tui`: the verdict came from an operator's surface, which is
        // the only writer of a verdict there is. The file write itself happens
        // here, on the turn worker, which the receipt records as the layer and
        // file rather than as a second actor.
        let edited = parse_set_arg(&format!("{key}={expires_at}"), LayerId::Project, Actor::Tui)
            .and_then(|edit| apply_edit(&before, &edit))
            .and_then(|text| {
                parse_layer(LayerId::Project, Some(&path), &text)?;
                Ok(text)
            });
        let Ok(text) = edited else {
            return false;
        };
        if Self::write_atomic(&path, &text).is_err() {
            return false;
        }
        let change = config_change(
            &key,
            old.as_ref(),
            Some(&LeafVal::Int(expires_at)),
            LayerId::Project,
            Some(&path),
            Actor::Tui,
        );
        Self::emit_receipt(&self.work_dir, &change)
    }

    /// Replace `path` with `text` through a temp file and a rename, so a reader
    /// never sees a half-written config.
    fn write_atomic(path: &Path, text: &str) -> Result<(), ()> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|_| ())?;
        }
        let tmp = path.with_extension(format!("tmp.{}", std::process::id()));
        std::fs::write(&tmp, text).map_err(|_| ())?;
        std::fs::rename(&tmp, path).map_err(|_| ())
    }

    /// Append one `config_change` line to `.intent/config-events.jsonl`, the
    /// receipt stream `telos-runtime config set` writes. A grant is a change to
    /// `permissions`, a boundary class, so it MUST be receipted.
    ///
    /// The stream lives in the PROJECT root — the cwd, deliberately, and not the
    /// attached-root list: a receipt that landed in some other attached root
    /// would be invisible to `telos-runtime config show` for the project that earned
    /// the grant.
    fn emit_receipt(work_dir: &Path, change: &ConfigChange) -> bool {
        use std::io::Write;
        let dir = work_dir.join(".intent");
        if std::fs::create_dir_all(&dir).is_err() {
            return false;
        }
        let path = dir.join("config-events.jsonl");
        let mut file = match std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&path)
        {
            Ok(file) => file,
            Err(_) => return false,
        };
        writeln!(file, "{}", change.to_jsonl()).is_ok()
    }
}

#[cfg(test)]
#[path = "operator_channel_tests.rs"]
mod operator_channel_tests;
