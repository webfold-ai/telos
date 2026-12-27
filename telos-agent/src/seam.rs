//! The single dispatch seam (T2/T3): the ONE path every tool call takes —
//! `validate → policy → execute → record`. Native, MCP and subagent calls
//! all pass through [`dispatch`]; no parallel dispatch stack may exist
//! (`docs/DIRECTION.md` non-negotiable 2).
//!
//! Never-orphan is structural here: whatever happens below (ask, denial,
//! unknown tool, cancellation), exactly one `ToolResultAppended` event is
//! appended for every `ToolCallRequested`.
//!
//! Three public names, ONE pipeline: [`dispatch_core`] holds the body and the
//! single [`approvals::decide`] call site, and the three entries differ only in
//! who answers a question and what a standing grant covers:
//!
//! | entry | approver | standing grants | production use |
//! |---|---|---|---|
//! | [`dispatch`] | [`NoApprover`] | none | fail-closed default |
//! | [`dispatch_asking`] | the caller's [`Approver`] | none | scripted callers |
//! | [`dispatch_gated`] | an [`Operator`] | the operator's windows | a session with an operator |
//!
//! Model switching has the same shape one layer up: [`admit_recorded_switch`] is
//! what a surface calls, and [`admit_model_switch`] is the ONE append path that it
//! and the CLI's `telos-runtime model switch` both reach, so the evaluation freeze and the
//! single `model_switch` event are the same code on every route.

use crate::approvals::{
    self, admit, ApprovalAnswer, ApprovalRequest, Approver, Decision, FixedVerdict,
    HumanRequirement, NoApprover, Verdict,
};
use crate::host::{AuthorityRefusal, AuthoritySource};
use crate::model_switch::{
    self, BreakPricer, ModelSwitchEvent, SwitchCtx, SwitchError, POLICY_ROLE,
};
use crate::types::{
    AgentError, ApprovalDenied, AuthorityCause, Event, EventKind, GuardTripEvent, Host,
    PlanProposedEvent, ToolCall, ToolResult, ToolResultAppended,
};
use telos_harness::task_binding::{self, BindingReceipt, CallClass, ReceiptKind};

/// Dispatch one tool call through the boundary. `turn` labels the events.
///
/// This is the ONE pipeline (`docs/ARCHITECTURE.md` §1.3):
/// 1. **validate** — the name must be in the session toolset (unknown tools are
///    fail-closed, before policy);
/// 2. **authority** — [`check_current_authority`], the current deployment's
///    authority must be present, bound to the current deployment and passing
///    every hard axis. This stage is mandatory in EVERY mode, and it runs before
///    policy, so `Sovereign`, a standing grant and an always-allow approver are
///    all downstream of it and none of them substitutes for it;
/// 3. **policy** — [`approvals::decide`] over the mode and the tool's danger;
/// 4. **sandbox** — applied by [`crate::host::run_tool_once`] before execution
///    (shell spawn only; file tools are contained by the path jail);
/// 5. **execute** — [`Host::execute`], the raw executor below the seam;
/// 6. **record** — exactly one [`EventKind::ToolResultAppended`], always.
///
/// A run with no approver attached uses [`NoApprover`], so an asked call is
/// denied; a host that carries an operator dispatches through
/// [`dispatch_gated`], which is the same pipeline with the operator wired.
///
/// Order of events on the wire, always:
/// 1. `tool_call_requested`
/// 2. `guard_trip` (only when policy asks and no standing grant covers it)
/// 3. `approval_denied` (only when policy denies, or an ask is denied, or the
///    authority gate refuses), or `plan_proposed` in its place under
///    [`ApprovalMode::Plan`](crate::types::ApprovalMode::Plan)
/// 4. `tool_result_appended` (always — exactly one)
pub fn dispatch(
    host: &mut impl Host,
    call: &ToolCall,
    turn: u64,
) -> Result<ToolResult, AgentError> {
    dispatch_asking(host, call, turn, &mut NoApprover)
}

/// [`dispatch`] with an approver on the ask arm: `Decision::Ask` appends the
/// `guard_trip` cut-in and blocks on [`Approver::verdict`] before the call can
/// run. `Verdict::Allow` executes; `Verdict::Deny(reason)` records the denial
/// with that reason. Nothing else about the pipeline changes, so the never-orphan
/// invariant covers the ask arm like every other.
///
/// An [`Approver`] answers per call and holds no window, so a call a standing
/// grant would cover is asked about anyway. [`dispatch_gated`] is the entry for
/// an operator that both answers and grants.
pub fn dispatch_asking<H: Host, A: Approver>(
    host: &mut H,
    call: &ToolCall,
    turn: u64,
    approver: &mut A,
) -> Result<ToolResult, AgentError> {
    dispatch_core(host, call, turn, &mut AskingOnly { approver })
}

/// Dispatch one tool call with the session's operator wired (G2-T2). The
/// operator's answer decides an asked call: [`Verdict::Allow`] runs it,
/// `Verdict::Deny(reason)` records `approval_denied` with that reason, and an
/// operator that granted a window has that window on the record and covers a
/// later call with the same target without asking again.
///
/// This is the ONE path an always-allow approver can be wired into, and it is
/// reached only by naming it — `SessionHost::operator` hands out the handle:
///
/// ```ignore
/// let mut operator = host.operator();
/// seam::dispatch_gated(&mut host, &call, turn, &mut operator)?;
/// ```
///
/// The handle is taken before the `&mut host` borrow (the verdicts live behind
/// the host's own `Arc`), so a surface can submit between dispatches. The gated
/// [`dispatch`] stays fail-closed: it supplies [`NoApprover`] and no standing
/// grant, so a host that never names this path denies every asked call.
pub fn dispatch_gated<H: Host, O: Operator>(
    host: &mut H,
    call: &ToolCall,
    turn: u64,
    operator: &mut O,
) -> Result<ToolResult, AgentError> {
    dispatch_core(host, call, turn, operator)
}

/// The ONE pipeline, generic over who answers a question: every event, every arm
/// and the single policy call site live here, so the entries above cannot drift
/// apart and the never-orphan invariant is one piece of code rather than three.
fn dispatch_core<H: Host, O: Operator>(
    host: &mut H,
    call: &ToolCall,
    turn: u64,
    operator: &mut O,
) -> Result<ToolResult, AgentError> {
    host.append(EventKind::ToolCallRequested(
        crate::types::ToolCallRequested {
            turn,
            call_id: call.call_id.clone(),
            name: call.name.clone(),
            args: call.args.clone(),
        },
    ))?;

    // Stage 1 — validate the tool name against the session toolset.
    // Aliases (e.g. the W01 `bash` spelling of `shell`) are registry-only and
    // never enter the wire array; resolve before the toolset check.
    let canonical = crate::tools::canonical_name(&call.name);
    let known = host.tool_specs().iter().any(|spec| spec.name == canonical);
    let class = task_binding::classify_call(canonical, &call.args);
    let bound = bound_task(host);
    let binding_refusal = if host.worker_seat() {
        task_binding::refusal(class, bound.as_deref())
    } else {
        None
    };
    let result = if !known {
        ToolResult::denied(
            &call.call_id,
            &format!("unknown tool {:?} for this toolset", call.name),
        )
    } else if let Err(refusal) = check_current_authority(host) {
        // Stage 2 — the current deployment's authority (INTENT-W44). It is read
        // before policy, so this is the ONE place a dispatch can be refused for
        // want of authority and every arm below it runs only under one: mode,
        // standing grant and approver are all downstream. The refusal is recorded
        // as a denial carrying the missing-authority rule, so exactly one result
        // per call still holds and the loop reads back which axis or identity is
        // missing.
        deny(
            host,
            call,
            turn,
            &refusal.reason(),
            Some(cause_of(&refusal)),
        )?
    } else if let Some(reason) = binding_refusal {
        // Item 996 — the shared worker-binding floor runs after deployment
        // authority and before every approval or execution arm. The refusal
        // receipt is durable before the model-visible denial is appended.
        record_receipt(host, call, ReceiptKind::WriteRefused, None)?;
        deny(host, call, turn, &reason, None)?
    } else {
        // Stage 3 — policy at the boundary that executes.
        match approvals::decide(host.approval_mode(), &call.name) {
            // Stages 4-5 (sandbox, execute) happen inside the executor.
            Decision::Allow => execute_admitted(host, call, class, bound.as_deref())?,
            Decision::Deny(reason) => deny(host, call, turn, &reason, None)?,
            // Plan mode (G2-T4): nothing executes, and the record is a proposal
            // rather than a refusal — the operator is asked to approve a plan,
            // not to consider an error. `plan_proposed` carries the model's own
            // plan output and the policy text that withheld execution; the call
            // is settled with the same plan-mode reason the model already reads
            // back, so the loop's "present a plan instead" feedback is unchanged
            // and exactly one result per call still holds.
            Decision::Propose { rule } => {
                host.append(EventKind::PlanProposed(PlanProposedEvent {
                    rule: rule.clone(),
                    target: plan_output(host.events(), turn)
                        .unwrap_or_else(|| target_of(&call.name, &call.args)),
                    // Plan mode grants nothing and offers no window, so the field
                    // is absent — the surface renders `—` (unknown), never a
                    // constant.
                    grant_window: None,
                }))?;
                ToolResult::denied(&call.call_id, &rule)
            }
            Decision::Ask { rule } => {
                let mut request = ApprovalRequest {
                    turn,
                    call_id: call.call_id.clone(),
                    name: call.name.clone(),
                    args: call.args.clone(),
                    rule,
                    // Filled from the policy below, before the approver is
                    // asked: the requirement is part of the question.
                    requirement: HumanRequirement::Any,
                };
                // The policy's demand belongs to the question, so it is read
                // before the answer is: an approver that puts a grant in force
                // can apply it before the side effect, not after.
                let requirement = operator.requirement(&request);
                request.requirement = requirement;
                let target = target_of(&call.name, &call.args);
                // A window the operator already granted covers this exact
                // target: run it. Read before the cut-in, because a call that
                // was not blocked and not asked must not raise a question.
                if operator.standing_grant(&request).is_some() {
                    execute_admitted(host, call, class, bound.as_deref())?
                } else {
                    host.append(EventKind::GuardTrip(GuardTripEvent {
                        rule: request.rule.clone(),
                        target: target.clone(),
                        // No policy fixes a window, so the cut-in carries none
                        // and the surface renders `—` (unknown), never a
                        // constant. The window a grant chose is appended below.
                        grant_window: None,
                    }))?;
                    let answer = operator.verdict(&request);
                    match admit(&request, answer, requirement) {
                        Verdict::Allow => {
                            // A grant answers the question with a window. The
                            // question above carries none because none was
                            // offered; the window the operator chose is
                            // recorded as this same cut-in carrying it, which is
                            // what the surface then shows in force. One
                            // execution either way.
                            if let Some(window) = operator.take_granted(&request) {
                                host.append(EventKind::GuardTrip(GuardTripEvent {
                                    rule: request.rule.clone(),
                                    target: target.clone(),
                                    grant_window: Some(window.label()),
                                }))?;
                            }
                            execute_admitted(host, call, class, bound.as_deref())?
                        }
                        Verdict::Deny(reason) => deny(host, call, turn, &reason, None)?,
                    }
                }
            }
        }
    };
    // Stage 5 — record exactly one result.
    host.append(EventKind::ToolResultAppended(ToolResultAppended {
        turn,
        call_id: result.call_id.clone(),
        ok: result.ok,
        output: result.output.clone(),
        error: result.error.clone(),
    }))?;
    Ok(result)
}

/// The binding established by durable receipts, never by launch identity,
/// brief prose or a tool argument. An empty session identity establishes none.
fn bound_task<H: Host>(host: &H) -> Option<String> {
    if !host.worker_seat() || host.session_id().trim().is_empty() {
        return None;
    }
    let receipts: Vec<BindingReceipt> = host
        .events()
        .iter()
        .filter_map(|event| match &event.kind {
            EventKind::BindingReceipt(receipt) => Some((**receipt).clone()),
            _ => None,
        })
        .collect();
    task_binding::bound_task(&receipts, host.session_id())
}

/// Append one shared receipt through the host's durable event log.
fn record_receipt<H: Host>(
    host: &mut H,
    call: &ToolCall,
    kind: ReceiptKind,
    task_id: Option<String>,
) -> Result<(), AgentError> {
    let session_id = host.session_id();
    if kind != ReceiptKind::WriteRefused && session_id.trim().is_empty() {
        return Err(AgentError::Log(
            "a binding receipt requires a stable session identity".into(),
        ));
    }
    let at_unix_ms = task_binding::now_unix_ms()
        .map_err(|error| AgentError::Log(format!("binding receipt clock: {error}")))?;
    let receipt = BindingReceipt::new(
        kind,
        session_id,
        task_id,
        Some(call.call_id.clone()),
        &call.name,
        at_unix_ms,
    );
    host.append(EventKind::BindingReceipt(Box::new(receipt)))?;
    Ok(())
}

/// The single execution arm after every policy answer. A write is journalled
/// before it can execute; a bind is journalled only after its verified tool
/// returns success. A receipt failure stops the operation fail-closed.
fn execute_admitted<H: Host>(
    host: &mut H,
    call: &ToolCall,
    class: CallClass,
    bound: Option<&str>,
) -> Result<ToolResult, AgentError> {
    if host.worker_seat() && class == CallClass::Write {
        record_receipt(
            host,
            call,
            ReceiptKind::WriteAccepted,
            bound.map(str::to_string),
        )?;
    }
    let result = host.execute(call);
    if host.worker_seat() && class == CallClass::Bind && result.ok {
        let task_id = call
            .args
            .get("task_id")
            .and_then(serde_json::Value::as_str)
            .map(str::trim)
            .filter(|task| task_binding::valid_task_id(task))
            .map(str::to_string);
        let Some(task_id) = task_id else {
            return Ok(ToolResult::denied(
                &call.call_id,
                "bind_task returned success without a valid task id; no binding was recorded",
            ));
        };
        record_receipt(host, call, ReceiptKind::TaskBound, Some(task_id))?;
    }
    Ok(result)
}

/// [`dispatch_asking`]'s view of an [`Operator`]: the caller's approver answers
/// and nothing is ever covered by a standing grant. Wrapping the caller's
/// approver rather than widening `dispatch_asking`'s signature keeps one
/// pipeline for both entry points and leaves the caller's own approver usable
/// after the call (it is borrowed, never moved).
struct AskingOnly<'a, A> {
    approver: &'a mut A,
}

impl<A: Approver> Approver for AskingOnly<'_, A> {
    fn verdict(&mut self, request: &ApprovalRequest) -> ApprovalAnswer {
        self.approver.verdict(request)
    }

    // The requirement is the wrapped approver's: wrapping for the ask arm
    // must not silently drop a policy the caller stated.
    fn requirement(&self, request: &ApprovalRequest) -> HumanRequirement {
        self.approver.requirement(request)
    }
}

impl<A: Approver> Operator for AskingOnly<'_, A> {
    fn standing_grant(&self, _request: &ApprovalRequest) -> Option<GrantWindow> {
        None
    }

    fn take_granted(&mut self, _request: &ApprovalRequest) -> Option<GrantWindow> {
        None
    }
}

/// Who answers a [`Decision::Ask`] and may hold standing grants: an [`Approver`]
/// (one answer per question) plus the two reads the ask arm needs around it.
///
/// The two methods bracket [`Approver::verdict`] and are read in that order:
/// `standing_grant` BEFORE the cut-in is appended, `take_granted` AFTER an
/// [`Verdict::Allow`]. An implementation that answers per call only (see
/// [`FixedVerdict`]) returns `None` for both and behaves exactly like
/// [`dispatch_asking`].
///
/// [`SessionHost::operator`](crate::host::SessionHost::operator) is the
/// production implementation: it answers from the session's operator channel
/// and holds the windows granted in that session.
pub trait Operator: Approver {
    /// A live window that already covers this request, if any. Consulted before
    /// the `guard_trip` cut-in, so a covered call never raises a question and
    /// never blocks.
    fn standing_grant(&self, request: &ApprovalRequest) -> Option<GrantWindow>;

    /// The window the answer just granted, when the answer was a grant.
    /// Consulted after [`Approver::verdict`] returned [`Verdict::Allow`], to put
    /// the window now in force on the record with the question it answers.
    fn take_granted(&mut self, request: &ApprovalRequest) -> Option<GrantWindow>;
}

impl Operator for FixedVerdict {
    /// A fixed verdict is per call: it mints no window, so it cannot cover a
    /// later call and every asked call still raises its cut-in.
    fn standing_grant(&self, _request: &ApprovalRequest) -> Option<GrantWindow> {
        None
    }

    fn take_granted(&mut self, _request: &ApprovalRequest) -> Option<GrantWindow> {
        None
    }
}

/// What one operator grant covers: later calls whose target matches it, for a
/// bounded number of turns counted from the turn the grant was answered. Turns,
/// not wall-clock, because the seam has no clock and the event log labels every
/// event with its turn — so a window expires deterministically, and G2-T3's
/// persisted window can widen the unit (a deadline) without changing the seam.
///
/// A window of zero turns is a denial wearing a grant's name, so
/// [`GrantWindow::new`] refuses it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GrantWindow {
    target: String,
    turns: u64,
}

impl GrantWindow {
    /// A window over `target` for the next `turns` turns, or `None` for a
    /// zero-turn window.
    pub fn new(target: impl Into<String>, turns: u64) -> Option<Self> {
        if turns == 0 {
            return None;
        }
        Some(Self {
            target: target.into(),
            turns,
        })
    }

    /// The exact cut-in target the window covers (`write secret.txt`), so a
    /// grant is read back as the action the operator was shown.
    pub fn target(&self) -> &str {
        &self.target
    }

    /// The turns the window covers, counted from the turn it was granted.
    pub fn turns(&self) -> u64 {
        self.turns
    }

    /// The window as the cut-in renders it. `grant_window` is free text on the
    /// wire (`Option<String>`), so the label is built once, here, in the surface's
    /// own units (turns); O(1) in the digits of `turns`.
    pub fn label(&self) -> String {
        if self.turns == 1 {
            "1 turn".to_string()
        } else {
            format!("{} turns", self.turns)
        }
    }

    /// Whether this window covers `target` at `turn`, given it was granted at
    /// `granted_at`. The end is exclusive: a two-turn window granted at turn 7
    /// covers turns 7 and 8, and turn 7's successor asks again.
    pub fn covers(&self, target: &str, turn: u64, granted_at: u64) -> bool {
        self.target == target && turn >= granted_at && turn < granted_at.saturating_add(self.turns)
    }
}

/// INTENT-W44 — the mandatory current-authority gate, checked on EVERY dispatch
/// before policy. One function, called once per dispatch from the ONE pipeline,
/// so no entry (`dispatch`, `dispatch_asking`, `dispatch_gated`) and no mode can
/// reach an executor without one.
///
/// A dispatch is admitted only when all of the following hold, and the order is
/// the order the refusals are reported in:
/// 1. the host names a current deployment (else [`AuthorityRefusal::NoCurrentDeployment`]);
/// 2. that deployment carries an authority (else [`AuthorityRefusal::NoAuthority`]);
/// 3. the authority came from a contract check, never from planning (else
///    [`AuthorityRefusal::PlanningEvidence`] — planning evidence is never
///    executable authority, and no plan row on the log can supply one);
/// 4. the authority's epoch equals the current one, so a stale incumbent, a
///    superseded candidate and an expired authority all refuse (else
///    [`AuthorityRefusal::EpochMismatch`]);
/// 5. its contract identity is the current one (else [`AuthorityRefusal::ContractMismatch`]);
/// 6. [`telos_core::selection::hard_axis_eligible`] holds on its evidence, every
///    hard axis an effective `Pass` (else [`AuthorityRefusal::AxisRefused`],
///    naming the axis — `Fail` and `Unknown` alike).
///
/// This is outer containment for the axis predicate, not a substitute for it
/// (D17): the predicate's own necessity is W42's gate, which mutates one conjunct
/// at a time, and this gate's necessity is its own control, which substitutes an
/// unconditional pass here. Neither verdict is borrowed from the other.
///
/// Cost: one `Option` read on the host, at most five axis reads over at most
/// five records, and no allocation beyond the refusal's reason string when one is
/// built — O(1) in the host's authority, since both axis lists are fixed-length.
/// Read once per dispatch, before policy, never inside a tool.
pub fn check_current_authority<H: Host>(host: &H) -> Result<(), AuthorityRefusal> {
    let current = host
        .current_deployment()
        .ok_or(AuthorityRefusal::NoCurrentDeployment)?;
    let authority = host
        .deployment_authority()
        .ok_or(AuthorityRefusal::NoAuthority)?;
    let (epoch, contract) = match authority.source() {
        AuthoritySource::Planning => return Err(AuthorityRefusal::PlanningEvidence),
        AuthoritySource::Contract { epoch, contract } => (*epoch, contract),
    };
    if epoch != current.epoch() {
        return Err(AuthorityRefusal::EpochMismatch {
            authority: epoch,
            current: current.epoch(),
        });
    }
    if contract != current.contract() {
        return Err(AuthorityRefusal::ContractMismatch {
            authority: Box::new(contract.clone()),
            current: Box::new(current.contract().clone()),
        });
    }
    if !telos_core::selection::hard_axis_eligible(authority.evidence()) {
        let (axis, verdict) = crate::host::first_refused_axis(authority.evidence())
            .expect("hard_axis_eligible refuses on an axis first_refused_axis names");
        return Err(AuthorityRefusal::AxisRefused { axis, verdict });
    }
    Ok(())
}

/// The refusal as the value a surface branches on: one closed-set arm per
/// [`AuthorityRefusal`] variant, so the wire carries the cause rather than the
/// prose of [`AuthorityRefusal::reason`].
///
/// Total by construction — the match covers every arm and the enum has no other
/// so a refusal cannot reach the wire with its cause flattened into a string.
/// `AxisVerdict` has no `Serialize`, so it travels as its `Debug` spelling, the
/// same text the reason quotes; the axis travels as [`Axis::label`](telos_core::selection::Axis::label),
/// the id reports already use.
fn cause_of(refusal: &AuthorityRefusal) -> AuthorityCause {
    match refusal {
        AuthorityRefusal::NoCurrentDeployment => AuthorityCause::NoCurrentDeployment,
        AuthorityRefusal::NoAuthority => AuthorityCause::NoAuthority,
        AuthorityRefusal::PlanningEvidence => AuthorityCause::PlanningEvidence,
        AuthorityRefusal::EpochMismatch { authority, current } => AuthorityCause::EpochMismatch {
            authority: *authority,
            current: *current,
        },
        AuthorityRefusal::ContractMismatch { authority, current } => {
            AuthorityCause::ContractMismatch {
                authority: authority.to_string(),
                current: current.to_string(),
            }
        }
        AuthorityRefusal::AxisRefused { axis, verdict } => AuthorityCause::AxisRefused {
            axis: axis.label().to_string(),
            verdict: format!("{verdict:?}"),
        },
    }
}

/// Record a denial as data with its reason: one `approval_denied` event and the
/// denied result the model reads back. `cause` is the gate's closed-set cause
/// when it has one and `None` for a policy or approver denial, which names a rule
/// rather than a cause.
fn deny(
    host: &mut impl Host,
    call: &ToolCall,
    turn: u64,
    reason: &str,
    cause: Option<AuthorityCause>,
) -> Result<ToolResult, AgentError> {
    host.append(EventKind::ApprovalDenied(ApprovalDenied::new(
        turn,
        &call.call_id,
        &call.name,
        host.approval_mode(),
        reason,
        cause,
    )))?;
    Ok(ToolResult::denied(&call.call_id, reason))
}

/// The cut-in target: the tool name plus the one argument that names the action
/// (`path` for `write`/`edit`/`patch`, `command` for `shell`), read verbatim.
/// One allocation per asked call, copying at most `name + " " + argument` bytes,
/// so it is O(bytes of that argument) and never a scan of the whole argument
/// value.
///
/// Public because a grant is keyed on it: the operator answers about a target
/// the cut-in rendered, and the operator channel recomputes the same string from
/// an [`ApprovalRequest`] rather than keeping a second naming rule.
pub fn target_of(name: &str, args: &serde_json::Value) -> String {
    for key in ["path", "command"] {
        if let Some(subject) = args.get(key).and_then(|value| value.as_str()) {
            return format!("{name} {subject}");
        }
    }
    name.to_string()
}

/// The model's own plan output for `turn`: the content of the last
/// `assistant_message` this turn recorded, or `None` when it recorded none.
///
/// The plan an operator approves is the model's text, so it is read off the
/// record the turn already wrote rather than carried on a second channel. The
/// turn loop appends its `assistant_message` before it dispatches the tool calls
/// that message asked for (`model_loop.rs`: the `AssistantMessage` append
/// precedes the transition into `TurnState::Dispatching`), so the last
/// assistant message at this turn IS the plan this call is answering.
///
/// `None` is the honest answer for a turn whose first act is a tool call: there
/// is no plan to show, and the caller names the blocked action instead rather
/// than inventing text.
///
/// Scans backwards and stops at the first match, so the cost is the events
/// between here and the turn's last assistant message, plus a copy of that
/// message's bytes: O(events since the plan + plan bytes). Worst case, over a
/// turn with no assistant message at all, O(events in the log). Read once per
/// proposed call — never on the `Allow`, `Deny` or `Ask` arms.
fn plan_output(events: &[Event], turn: u64) -> Option<String> {
    events.iter().rev().find_map(|event| match &event.kind {
        EventKind::AssistantMessage(message) if message.turn == turn => {
            Some(message.content.clone())
        }
        _ => None,
    })
}

/// Settle a call that must NOT execute (cancellation is accepted-then-settled):
/// record the request and its synthetic result without executing. Still
/// exactly one result per call — the invariant holds across cancellation.
pub fn settle_cancelled(
    host: &mut impl Host,
    call: &ToolCall,
    turn: u64,
) -> Result<ToolResult, AgentError> {
    host.append(EventKind::ToolCallRequested(
        crate::types::ToolCallRequested {
            turn,
            call_id: call.call_id.clone(),
            name: call.name.clone(),
            args: call.args.clone(),
        },
    ))?;
    let result = ToolResult::denied(&call.call_id, "cancelled before execution");
    host.append(EventKind::ToolResultAppended(ToolResultAppended {
        turn,
        call_id: result.call_id.clone(),
        ok: false,
        output: String::new(),
        error: result.error.clone(),
    }))?;
    Ok(result)
}

/// Settle a call whose `tool_call_requested` is ALREADY on the wire — the
/// mid-flight half of accepted-then-settled. Appends exactly the canonical
/// non-executed result and never a second request, so the never-orphan pairing
/// (`one result per tool_use`) holds when a stream is cancelled mid-tool.
pub fn settle_requested_cancelled(
    host: &mut impl Host,
    call: &ToolCall,
    turn: u64,
) -> Result<ToolResult, AgentError> {
    let result = ToolResult::denied(&call.call_id, "cancelled before execution");
    host.append(EventKind::ToolResultAppended(ToolResultAppended {
        turn,
        call_id: result.call_id.clone(),
        ok: false,
        output: String::new(),
        error: result.error.clone(),
    }))?;
    Ok(result)
}

// ═══════════════════════════════════════════════
// W25 — model switching at the same seam
// ═══════════════════════════════════════════════

/// W25 T3 — the evaluation freeze at the dispatch seam. While a process-owned
/// evaluation job is active the policy model is frozen: a switch whose role is
/// `policy` is a typed refusal naming the job (`docs/ARCHITECTURE.md` §5).
/// Every other role (and every switch with no active job) passes.
///
/// The job is read from the process-owned [`crate::model_switch::EvalGuard`],
/// never from a caller-supplied field, so a caller cannot omit it.
pub fn check_eval_freeze(role: &str) -> Result<(), SwitchError> {
    if role == POLICY_ROLE {
        if let Some(job) = crate::model_switch::active_eval_job() {
            return Err(SwitchError::EvalFrozen {
                job: job.id.clone(),
                role: role.to_string(),
            });
        }
    }
    Ok(())
}

/// W25 T2 — admit one model switch through the single dispatch seam. This is
/// the ONE admission path for a model change: it validates the role (T1), then
/// checks the evaluation freeze (T3), then validates and prices the switch and
/// appends exactly one `model_switch` event carrying old/new/reason (T2) and the
/// price (T4).
///
/// A refusal appends nothing: a frozen policy model leaves the record
/// unchanged, so the switch is impossible while the job runs.
pub fn admit_model_switch<H: Host>(
    host: &mut H,
    current: &str,
    new_model: &str,
    ctx: &SwitchCtx<'_>,
    pricer: &dyn BreakPricer,
) -> Result<ModelSwitchEvent, SwitchError> {
    model_switch::validate_role(ctx.role)?;
    check_eval_freeze(ctx.role)?;
    if ctx.role == POLICY_ROLE {
        if let Some(holder) = model_switch::active_eval_holder(host.events()) {
            if holder.pid != std::process::id() && model_switch::is_process_alive(holder.pid) {
                return Err(SwitchError::ForeignEvalHolder {
                    pid: holder.pid,
                    job: holder.job_id,
                    opened_at: holder.opened_at,
                });
            }
        }
    }
    model_switch::admit_switch(
        &mut |kind| host.append(kind),
        current,
        new_model,
        ctx,
        pricer,
    )
}

/// A refusal from [`admit_recorded_switch`]: the two preconditions the
/// primitive above does not carry, plus whatever the seam itself refused.
///
/// The primitive takes `current` and a pricer from its caller, so a caller
/// that reads either wrongly admits a switch the record does not support. This
/// entry owns both, and therefore owns the refusals only it can produce.
/// Everything the seam refuses arrives whole as [`Self::Switch`], so a caller
/// pattern-matches one vocabulary and reads the freeze, the live foreign
/// holder, the unknown role and the bad reference by name inside it.
#[derive(Debug)]
pub enum SwitchRefusal {
    /// The rate-table directory named for the price could not be read or
    /// parsed. A broken rate set is an error the operator must see, never a
    /// silently empty registry (`RegistryPricer::from_rates_dir`).
    Rates(String),
    /// The record carries no `session_started`. `current_model_for_role` folds
    /// a dangling `model_switch`, so without this check a log carrying only a
    /// switch would be switched from — a corrupt or hand-edited log is not a
    /// switchable session (the rule `telos-runtime model switch` enforces).
    NoSessionStart,
    /// The ONE seam refused: unknown role, frozen policy model, live foreign
    /// evaluation holder, an unparseable reference, or a failed append.
    Switch(SwitchError),
}

impl std::fmt::Display for SwitchRefusal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            SwitchRefusal::Rates(detail) => {
                write!(f, "model switch refused: rate tables {detail}")
            }
            SwitchRefusal::NoSessionStart => write!(
                f,
                "model switch refused: the record carries no session_started event to switch from"
            ),
            SwitchRefusal::Switch(e) => write!(f, "{e}"),
        }
    }
}

impl std::error::Error for SwitchRefusal {}

impl From<SwitchError> for SwitchRefusal {
    fn from(e: SwitchError) -> Self {
        SwitchRefusal::Switch(e)
    }
}

/// G5-T3 — admit one role's model switch with the **record** as its provenance,
/// priced through the same [`RegistryPricer`] the CLI builds. This is what a
/// surface calls; [`admit_model_switch`] above stays the ONE append path, so
/// the freeze, the live-holder refusal, the role check, the price and the single
/// `model_switch` event are the same code on every route.
///
/// `old` is this role's model **on the log**, never a value the caller asserts.
/// `configured` is the caller's resolved role model and is consulted only for a
/// role with no switch of its own — the same fallback `telos-runtime model switch`
/// makes, for the same reason: `session_started.model` is the policy baseline,
/// so a critic switch must never move the policy model.
///
/// `rates` is the CLI's `--rates`: an explicit directory, else
/// [`RATES_DIR_ENV`](crate::model_switch::RATES_DIR_ENV), else an empty registry
/// and an admitted **unpriced** switch. A named directory that cannot be read
/// refuses; it is never treated as empty, and an unmeasured price is never
/// written as zero.
///
/// Cost: three linear scans of the record (`validate_role` is a lookup in a
/// 5-element table, the two folds are O(events)) plus one walk of the rate-table
/// directory, and O(1) extra space beyond the `old` string copied out of the
/// record. It closes on those scans and the directory walk; a switch is one
/// operator action, not a per-token path.
pub fn admit_recorded_switch<H: Host>(
    host: &mut H,
    role: &str,
    new_model: &str,
    reason: &str,
    configured: &str,
    rates: Option<&std::path::Path>,
) -> Result<ModelSwitchEvent, SwitchRefusal> {
    // 1. The role first (W25 T1), so an unknown role is refused as an unknown
    //    role and never reaches the record read.
    model_switch::validate_role(role)?;
    // 2. A session to switch FROM. Checked before the fold, because the fold
    //    alone would accept a log whose only model row is a dangling switch.
    if model_switch::session_start_model(host.events()).is_none() {
        return Err(SwitchRefusal::NoSessionStart);
    }
    // 3. The record's model for THIS role; the caller's resolved role model only
    //    where the record names none.
    let current = model_switch::current_model_for_role(host.events(), role)
        .unwrap_or_else(|| configured.to_string());
    // 4. The W20 rate tables, built exactly as the CLI builds them.
    let pricer = model_switch::RegistryPricer::from_rates_dir(rates)
        .map_err(|e| SwitchRefusal::Rates(e.to_string()))?;
    admit_model_switch(
        host,
        &current,
        new_model,
        &SwitchCtx::new(role, reason),
        &pricer,
    )
    .map_err(SwitchRefusal::Switch)
}

#[cfg(test)]
#[path = "seam_tests.rs"]
mod tests;
