//! What the operator channel is WAITING on, and what it SETTLED — the decision
//! state a surface reads.
//!
//! The two answer-carrying types are both refusals with no subject: a
//! [`Verdict`](crate::approvals::Verdict) is `Allow | Deny(String)`, and
//! [`OperatorVerdict`](super::operator_channel::OperatorVerdict) is `Allow |
//! Grant | Deny(String)`. A question no human has answered and a question a
//! human refused therefore differ only in the wording of a reason string, so a
//! reader of the channel cannot tell a suspended approval from a completed
//! denial. That is the gap this module closes, with two types in two homes
//! rather than one state enum that could hold either:
//!
//! - [`PendingRequest`] — one asked call the channel is **suspended** on:
//!   request id, the exact command/action, the working directory, the rule that
//!   fired, and the scope a grant could take ([`GrantAvailability`]). It
//!   carries no outcome, because no answer has been read yet.
//! - [`SettledDecision`] — one **answered** call: its outcome, and the
//!   `call_id` it settled, so a retry binds to the exact recorded call instead
//!   of to a position in the log.
//!
//! Permission semantics are untouched. A [`PendingRequest`] authorises nothing
//! and no arm of it reaches a permission check: it is the record that a question
//! was put, and the existing fail-closed answer to a question nobody answered
//! still stands.

use std::collections::VecDeque;
use std::path::{Path, PathBuf};

use telos_receipt::{
    ApprovalDecision, ApprovalReceipt, ApprovalSurface, ApproverKind, ApproverView,
};

use crate::approvals::{AnswerSurface, AnsweredBy, ApprovalRequest};

use super::operator_channel::OperatorState;

/// Settled decisions the channel keeps for a surface to read back, oldest
/// dropped first. Bounded because the channel lives for the session and a
/// surface reads the recent tail, not the whole run: O(1) amortised per settle
/// and O(1) memory.
const DECISION_HISTORY: usize = 16;

/// Whether a question can offer a standing grant at all, and if so for how
/// long.
///
/// The honest default is [`GrantAvailability::Unavailable`]: a window the
/// project does not offer, or one that cannot be dated, offers NO grant option.
/// A surface then omits or disables `grant` — it MUST NOT render a grant with
/// an unknown window (`grant —`), because a window that cannot be named cannot
/// be kept, and the promise is kept only if it can be kept.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum GrantAvailability {
    /// No grant option. `reason` names why, in the surface's own words.
    Unavailable { reason: &'static str },
    /// A grant option: the operator may put a window in force from this call
    /// that ends at `expires_at` (epoch milliseconds), `ttl_minutes` after the
    /// clock reading this dispatch judged it against.
    Offered { ttl_minutes: u64, expires_at: i64 },
}

impl GrantAvailability {
    /// The availability for `ttl_minutes` on the clock reading `now_ms`.
    ///
    /// Fail-closed in each direction, and each refusal names its own reason
    /// rather than rendering as an empty window: an unreadable clock, an
    /// unoffered window, and a span that is not a readable number all offer
    /// nothing.
    pub fn offer(ttl_minutes: u64, now_ms: Option<i64>) -> Self {
        let Some(now) = now_ms else {
            return Self::Unavailable {
                reason: "the clock could not be read",
            };
        };
        if ttl_minutes == 0 {
            return Self::Unavailable {
                reason: "the project offers no window",
            };
        }
        let Some(minutes) = i64::try_from(ttl_minutes).ok() else {
            return Self::Unavailable {
                reason: "the offered window is not a readable span",
            };
        };
        Self::Offered {
            ttl_minutes,
            expires_at: now.saturating_add(minutes.saturating_mul(60_000)),
        }
    }

    /// Whether a `grant` option may be offered for this question.
    pub fn is_offered(&self) -> bool {
        matches!(self, Self::Offered { .. })
    }

    /// The instant the window would end, or `None` when no grant is offered.
    pub fn expires_at(&self) -> Option<i64> {
        match self {
            Self::Offered { expires_at, .. } => Some(*expires_at),
            Self::Unavailable { .. } => None,
        }
    }

    /// The availability as the decision rectangle reads it: the target span and
    /// its expiry when one is offered, and an explicit refusal when none is.
    pub fn describe(&self) -> String {
        match self {
            Self::Unavailable { reason } => format!("grant unavailable: {reason}"),
            Self::Offered { ttl_minutes, .. } if *ttl_minutes == 1 => {
                "grant · 1 minute from now".to_string()
            }
            Self::Offered { ttl_minutes, .. } => {
                format!("grant · {ttl_minutes} minutes from now")
            }
        }
    }
}

/// One asked call the operator channel is suspended on: the exact question, and
/// nothing about its answer.
///
/// Read through [`SessionHost::pending_request`](super::SessionHost::pending_request).
/// It is present from the moment the question is put to the approver until the
/// answer settles it, so its presence IS the "awaiting a human" state and its
/// absence is not a denial — a settled decision is a different record
/// ([`SettledDecision`], read through
/// [`SessionHost::decisions`](super::SessionHost::decisions)).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PendingRequest {
    request_id: String,
    call_id: String,
    turn: u64,
    name: String,
    command: String,
    /// the session's CURRENT directory, as the session was opened
    /// with it. Named `cwd` because with the root concepts split apart this is
    /// one of them — it is not the attached-root list and not the exploration
    /// scope, and a readout that prints it as any of those shows the operator
    /// the wrong directory.
    cwd: PathBuf,
    rule: String,
    scope: GrantAvailability,
}

impl PendingRequest {
    /// The record of one [`ApprovalRequest`], placed with the `scope` a grant
    /// could take. Pure: it reads the request and the two arguments, and writes
    /// nothing.
    ///
    /// `command` is the cut-in target the guard recorded — the tool name plus
    /// the one argument naming the action (`pwd; whoami`, `write secret.txt`) —
    /// so the surface shows the action the policy blocked rather than the whole
    /// argument value.
    pub fn new(request: &ApprovalRequest, cwd: &Path, scope: GrantAvailability) -> Self {
        Self {
            request_id: request_id(&request.call_id, request.turn),
            call_id: request.call_id.clone(),
            turn: request.turn,
            name: request.name.clone(),
            command: crate::seam::target_of(&request.name, &request.args),
            cwd: cwd.to_path_buf(),
            rule: request.rule.clone(),
            scope,
        }
    }

    /// The stable id of this question, `apr-<call_id>-<turn>`.
    ///
    /// Derived rather than counted, so it names the exact recorded call and
    /// needs no counter: a call id is one call, and the turn says which
    /// question of it. O(bytes of the call id).
    pub fn request_id(&self) -> &str {
        &self.request_id
    }

    /// The `call_id` this question is about, so an answer or a retry can be
    /// bound to the exact recorded call.
    pub fn call_id(&self) -> &str {
        &self.call_id
    }

    /// The turn the question was put on.
    pub fn turn(&self) -> u64 {
        self.turn
    }

    /// The tool name, as the model wrote it.
    pub fn name(&self) -> &str {
        &self.name
    }

    /// The exact command/action the policy blocked, verbatim.
    pub fn command(&self) -> &str {
        &self.command
    }

    /// The session's working directory as the session was opened with it: the
    /// CURRENT directory (`cwd`), which today is also the only attached root
    /// and the whole exploration scope.
    ///
    /// It is exactly one of the three root concepts, not "the root": with a
    /// second root attached, `work_dir()` still reports the cwd and the operator
    /// readout is right to call it that.
    pub fn work_dir(&self) -> &Path {
        &self.cwd
    }

    /// The policy text that fired, verbatim.
    pub fn rule(&self) -> &str {
        &self.rule
    }

    /// What a grant could take for this question, or that nothing is offered.
    pub fn scope(&self) -> &GrantAvailability {
        &self.scope
    }

    /// Whether this question can offer a `grant` option at all.
    pub fn grant_available(&self) -> bool {
        self.scope.is_offered()
    }
}

/// The stable id of one question about `call_id` on `turn`.
pub fn request_id(call_id: &str, turn: u64) -> String {
    format!("apr-{call_id}-{turn}")
}

/// Who settled a refused call. The distinction is the lane's whole point: the
/// policy's fail-closed denial when nobody answered is not a human's refusal,
/// and a surface that draws one as the other has invented a decision.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DecidedBy {
    /// No answer was queued when the question was asked. The call was refused by
    /// the absent verdict, not by a person.
    NoAnswer,
    /// An operator answered the question.
    Operator,
}

/// How one asked call settled. Each arm is one thing that happened; none of them
/// is a question.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// Allowed, and only for this call.
    Allowed,
    /// Allowed, with a standing window in force from this call, labelled with
    /// the window the cut-in record carries.
    Granted { window: String },
    /// Allowed, but no standing window is in force: the operator's promise could
    /// not be kept (the project offered none, or the window could not be
    /// persisted), so no authority is claimed beyond this call. Distinct from
    /// [`Outcome::Granted`] so the record never claims a window that is not in
    /// force, and from a question that is still open.
    AllowedWithoutStandingWindow,
    /// Refused, with the reason the record carries and who decided it.
    Denied {
        reason: String,
        decided_by: DecidedBy,
    },
}

impl Outcome {
    /// The settled state as the decision rectangle reads it. A settled record
    /// never renders as `awaiting`.
    pub fn label(&self) -> &'static str {
        match self {
            Self::Allowed => "ALLOWED",
            Self::Granted { .. } => "GRANTED",
            Self::AllowedWithoutStandingWindow => "ALLOWED (no standing window)",
            Self::Denied { .. } => "DENIED",
        }
    }

    /// Whether this call was refused.
    pub fn is_denied(&self) -> bool {
        matches!(self, Self::Denied { .. })
    }

    /// Who decided a refusal, or `None` when the call was not refused.
    pub fn decided_by(&self) -> Option<DecidedBy> {
        match self {
            Self::Denied { decided_by, .. } => Some(*decided_by),
            _ => None,
        }
    }
}

/// One answered call: the outcome, the exact call it settled, and who answered.
///
/// `rule` and `answered_by` are what make the record auditable rather than
/// merely readable: without them a denial nobody answered and a human's refusal
/// differ only in a reason string, and nothing records which surface let a call
/// run. They default to the safe reading (no rule known, an agent on no
/// surface) so a record built without them never claims a human.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SettledDecision {
    call_id: String,
    turn: u64,
    outcome: Outcome,
    /// The policy text that fired, when the record knows it.
    rule: Option<String>,
    /// Who answered, when the record knows it. [`AnsweredBy::default`] is an
    /// agent on the absent surface, never a human.
    answered_by: AnsweredBy,
}

impl SettledDecision {
    fn new(call_id: String, turn: u64, outcome: Outcome) -> Self {
        Self {
            call_id,
            turn,
            outcome,
            rule: None,
            answered_by: AnsweredBy::default(),
        }
    }

    /// A refused call.
    pub fn denied(call_id: String, turn: u64, reason: String, decided_by: DecidedBy) -> Self {
        Self::new(call_id, turn, Outcome::Denied { reason, decided_by })
    }

    /// A call allowed for itself alone.
    pub fn allowed(call_id: String, turn: u64) -> Self {
        Self::new(call_id, turn, Outcome::Allowed)
    }

    /// A call allowed with a standing window in force.
    pub fn granted(call_id: String, turn: u64, window: String) -> Self {
        Self::new(call_id, turn, Outcome::Granted { window })
    }

    /// A call allowed, whose promised window is not in force.
    pub fn allowed_without_standing_window(call_id: String, turn: u64) -> Self {
        Self::new(call_id, turn, Outcome::AllowedWithoutStandingWindow)
    }

    /// Record the rule that fired.
    #[must_use]
    pub fn with_rule(mut self, rule: impl Into<String>) -> Self {
        self.rule = Some(rule.into());
        self
    }

    /// Record who answered.
    #[must_use]
    pub fn with_answered_by(mut self, answered_by: AnsweredBy) -> Self {
        self.answered_by = answered_by;
        self
    }

    /// The call this settled, so a retry binds to the recorded call rather than
    /// to a position in the log.
    pub fn call_id(&self) -> &str {
        &self.call_id
    }

    /// The turn it settled on.
    pub fn turn(&self) -> u64 {
        self.turn
    }

    /// How it settled.
    pub fn outcome(&self) -> &Outcome {
        &self.outcome
    }

    /// The policy text that fired, when the record carries it.
    pub fn rule(&self) -> Option<&str> {
        self.rule.as_deref()
    }

    /// Who answered. Absence reads as an agent, never as a human.
    pub fn answered_by(&self) -> &AnsweredBy {
        &self.answered_by
    }

    /// The audit receipt of this decision: the call, the rule, the decision,
    /// and the approver. Replayable and hashable after the fact.
    pub fn receipt(&self) -> ApprovalReceipt {
        let decision = match &self.outcome {
            Outcome::Allowed => ApprovalDecision::Allow,
            Outcome::Granted { .. } => ApprovalDecision::Grant,
            Outcome::AllowedWithoutStandingWindow => ApprovalDecision::AllowWithoutStandingWindow,
            Outcome::Denied { .. } => ApprovalDecision::Deny,
        };
        ApprovalReceipt::new(
            self.call_id.clone(),
            self.turn,
            self.rule.clone().unwrap_or_default(),
            decision,
            approver_view(&self.answered_by),
        )
        .sealed()
    }
}

/// The approver as the receipt's closed vocabulary spells it. Total by
/// construction: both enums are exhaustive, so no principal is flattened into
/// a string nobody validated.
fn approver_view(answered_by: &AnsweredBy) -> ApproverView {
    let kind = match answered_by.principal() {
        telos_policy::StaffPrincipalKind::Human => ApproverKind::Human,
        telos_policy::StaffPrincipalKind::Agent => ApproverKind::Agent,
    };
    let surface = match answered_by.surface() {
        AnswerSurface::OperatorChannel => ApprovalSurface::OperatorChannel,
        AnswerSurface::AnswerSource => ApprovalSurface::AnswerSource,
        AnswerSurface::Scripted => ApprovalSurface::Scripted,
        AnswerSurface::AgentTool => ApprovalSurface::AgentTool,
        AnswerSurface::Absent => ApprovalSurface::Absent,
    };
    ApproverView::new(kind, surface)
}

impl OperatorState {
    /// Put the channel into the suspended state on `pending`, replacing any
    /// earlier suspension. Called at the point the question is put to the
    /// approver, which is where the call stops being able to proceed — so the
    /// record's presence is exactly "this call is waiting for a human".
    pub(super) fn suspend(&mut self, pending: PendingRequest) {
        self.suspended = Some(pending);
    }

    /// The call this channel is suspended on, or `None` when nothing is.
    /// Never a settled decision: those live in [`OperatorState::decisions`].
    pub(super) fn pending_request(&self) -> Option<&PendingRequest> {
        self.suspended.as_ref()
    }

    /// Settle the suspended call: clear the question and record `decision`,
    /// annotated with the rule that fired and the principal that answered.
    /// Settling without a question is not a bug — a channel that was never
    /// asked has nothing pending — so the record stands on its own; its
    /// annotation is then the safe default (no rule, an agent on no surface),
    /// never a human.
    pub(super) fn settle(&mut self, decision: SettledDecision) {
        let rule = self.suspended.take().map(|q| q.rule().to_string());
        let answered_by = std::mem::take(&mut self.answering);
        let decision = match rule {
            Some(rule) => decision.with_rule(rule).with_answered_by(answered_by),
            None => decision.with_answered_by(answered_by),
        };
        self.decisions.push_back(decision);
        while self.decisions.len() > DECISION_HISTORY {
            self.decisions.pop_front();
        }
    }

    /// The settled outcomes, oldest first, bounded by [`DECISION_HISTORY`].
    pub(super) fn decisions(&self) -> &VecDeque<SettledDecision> {
        &self.decisions
    }
}

#[cfg(test)]
mod operator_decision_tests {
    use super::*;
    use crate::approvals::ApprovalRequest;

    fn asked(command: &str) -> ApprovalRequest {
        ApprovalRequest {
            turn: 7,
            call_id: "call_shell_1".into(),
            name: "shell".into(),
            args: serde_json::json!({ "command": command }),
            rule: "shell writes outside the jail".into(),
            requirement: crate::approvals::HumanRequirement::Any,
        }
    }

    #[test]
    fn a_pending_request_carries_the_exact_question() {
        let request = asked("pwd; whoami");
        let pending = PendingRequest::new(
            &request,
            Path::new("/work/repo"),
            GrantAvailability::Unavailable {
                reason: "the project offers no window",
            },
        );

        assert_eq!(pending.request_id(), "apr-call_shell_1-7", "a request id");
        assert_eq!(pending.call_id(), "call_shell_1", "the recorded call");
        assert_eq!(pending.turn(), 7);
        assert_eq!(pending.name(), "shell", "the tool");
        assert_eq!(
            pending.command(),
            "shell pwd; whoami",
            "the exact command/action, verbatim"
        );
        assert_eq!(
            pending.work_dir(),
            Path::new("/work/repo"),
            "the working directory"
        );
        assert_eq!(pending.rule(), "shell writes outside the jail", "the rule");
        assert!(
            !pending.grant_available(),
            "no window was offered, so no grant option exists"
        );
    }

    #[test]
    fn a_questioned_channel_is_suspended_and_an_answered_one_is_settled() {
        let request = asked("rm -rf build");
        let mut state = OperatorState::default();

        state.suspend(PendingRequest::new(
            &request,
            Path::new("/work/repo"),
            GrantAvailability::Unavailable {
                reason: "the project offers no window",
            },
        ));
        assert!(
            state.pending_request().is_some(),
            "a asked call is suspended, not settled"
        );
        assert!(
            state.decisions().is_empty(),
            "a suspension is not a decision: {:?}",
            state.decisions()
        );

        state.settle(SettledDecision::denied(
            request.call_id.clone(),
            request.turn,
            "operator refused".into(),
            DecidedBy::Operator,
        ));
        assert!(
            state.pending_request().is_none(),
            "a settled call is no longer waiting"
        );
        let decided = state.decisions();
        assert_eq!(decided.len(), 1, "{decided:?}");
        assert_eq!(decided[0].call_id(), "call_shell_1", "the recorded call");
        assert_eq!(decided[0].turn(), 7);
        assert_eq!(decided[0].outcome().label(), "DENIED");
        assert!(decided[0].outcome().is_denied());
        assert_eq!(
            decided[0].outcome().decided_by(),
            Some(DecidedBy::Operator),
            "a human decided this one"
        );
    }

    #[test]
    fn a_denial_nobody_answered_is_not_a_humans_refusal() {
        let mut state = OperatorState::default();
        state.settle(SettledDecision::denied(
            "call_r".into(),
            3,
            "guarded and no operator verdict is queued".into(),
            DecidedBy::NoAnswer,
        ));
        let decided = state.decisions();
        assert_eq!(
            decided[0].outcome().decided_by(),
            Some(DecidedBy::NoAnswer),
            "the absence of an answer is not an operator's decision"
        );
        assert_eq!(decided[0].outcome().label(), "DENIED");
        assert!(
            state.pending_request().is_none(),
            "an absent verdict is not a suspension either"
        );
    }

    #[test]
    fn a_missing_window_offers_no_grant_option() {
        assert_eq!(
            GrantAvailability::offer(0, Some(1_767_225_600_000)),
            GrantAvailability::Unavailable {
                reason: "the project offers no window"
            },
            "the built-in default offers nothing"
        );
        assert!(
            !GrantAvailability::offer(0, Some(1_767_225_600_000)).is_offered(),
            "no grant option"
        );
        assert_eq!(
            GrantAvailability::offer(5, None).expires_at(),
            None,
            "a window that cannot be dated covers nothing"
        );
        assert!(
            GrantAvailability::offer(5, None)
                .describe()
                .starts_with("grant unavailable"),
            "{}",
            GrantAvailability::offer(5, None).describe()
        );

        let offered = GrantAvailability::offer(5, Some(1_767_225_600_000));
        assert!(offered.is_offered());
        assert_eq!(
            offered.expires_at(),
            Some(1_767_225_600_000 + 5 * 60_000),
            "five minutes from the reading"
        );
        assert_eq!(
            offered.describe(),
            "grant · 5 minutes from now",
            "the label names the span, never an unknown window"
        );
    }

    #[test]
    fn the_settled_history_is_bounded() {
        let mut state = OperatorState::default();
        for n in 0..DECISION_HISTORY + 4 {
            state.settle(SettledDecision::allowed(format!("call_{n}"), n as u64));
        }
        let decided = state.decisions();
        assert_eq!(
            decided.len(),
            DECISION_HISTORY,
            "the channel does not grow for the session"
        );
        assert_eq!(
            decided[0].call_id(),
            "call_4",
            "oldest first, oldest dropped"
        );
    }

    #[test]
    fn an_allowed_call_is_not_recorded_as_awaiting_or_as_denied() {
        let mut state = OperatorState::default();
        state.settle(SettledDecision::granted(
            "call_w".into(),
            2,
            "2 turns".into(),
        ));
        state.settle(SettledDecision::allowed_without_standing_window(
            "call_u".into(),
            4,
        ));
        state.settle(SettledDecision::allowed("call_a".into(), 5));

        let decided = state.decisions();
        let labels: Vec<&str> = decided.iter().map(|d| d.outcome().label()).collect();
        assert_eq!(
            labels,
            vec!["GRANTED", "ALLOWED (no standing window)", "ALLOWED",],
            "each settled state is its own label"
        );
        assert!(
            decided.iter().all(|d| !d.outcome().is_denied()),
            "none of these was a refusal"
        );
        assert!(
            decided.iter().all(|d| d.outcome().decided_by().is_none()),
            "a non-refusal has no decider"
        );
    }
}
