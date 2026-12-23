use super::*;
use crate::host::{
    AuthoritySource, ContractIdentity, CurrentDeployment, DeploymentAuthority, DeploymentController,
};
use crate::types::{ApprovalDenied, ApprovalMode, AuthorityCause, Event, Toolset};
use telos_core::selection::{Axis, AxisEvidence, AxisRecord, AxisVerdict, HARD_AXES};
use std::cell::RefCell;

fn specs() -> &'static [crate::types::ToolSpec] {
    static SPECS: std::sync::OnceLock<Vec<crate::types::ToolSpec>> = std::sync::OnceLock::new();
    SPECS.get_or_init(|| {
        vec![crate::types::ToolSpec {
            name: "write".into(),
            description: String::new(),
            params: serde_json::json!({}),
            toolset: Toolset::Coding,
        }]
    })
}

/// INTENT-W44 — the deployment the authority fixtures bind to. One epoch, one
/// contract identity, chosen by the tests that need a mismatch to move.
fn deployment(epoch: u64, contract: &str) -> CurrentDeployment {
    CurrentDeployment::new(epoch, ContractIdentity::fixture(contract))
}

/// INTENT-W44 — every hard axis an effective `Pass`, each with the evidence
/// identity W42 requires. This is the evidence of a fully eligible deployment, so
/// a fixture that refuses while carrying it is refusing on authority, not on axes.
fn all_axes_pass(evidence: &str) -> AxisEvidence {
    AxisEvidence {
        records: HARD_AXES
            .iter()
            .map(|axis| AxisRecord::pass(*axis, evidence))
            .collect(),
    }
}

/// The authority [`all_axes_pass`] earns against `epoch`/`contract`: the one a
/// `FakeHost` carries by default, so every pre-W44 fixture keeps testing what it
/// was written to test and the authority gate is not what is under test there.
fn admitted(epoch: u64, contract: &str) -> DeploymentAuthority {
    DeploymentAuthority::admit(
        AuthoritySource::Contract {
            epoch,
            contract: ContractIdentity::fixture(contract),
        },
        all_axes_pass("check:0"),
    )
    .expect("all five hard axes pass with evidence")
}

/// Minimal recording host: denies nothing, executes nothing real. The event log
/// is a plain `Vec` rather than a `RefCell` because [`Host::events`] hands the
/// seam a `&[Event]` of the live log — the Plan arm reads its own turn's plan
/// output off it — and a `RefCell` borrow cannot outlive the accessor.
struct FakeHost {
    mode: ApprovalMode,
    events: Vec<Event>,
    executed: RefCell<Vec<String>>,
    /// INTENT-W44: the deployment this host claims to run under and the authority
    /// admitting it. `new` installs a current pair; [`FakeHost::unauthorised`]
    /// installs nothing, which is the `Host` trait default and the fail-closed
    /// case the authority fixtures exercise.
    deployment: Option<CurrentDeployment>,
    authority: Option<DeploymentAuthority>,
}

impl FakeHost {
    fn new(mode: ApprovalMode) -> Self {
        Self::with_deployment(
            mode,
            Some(deployment(7, "contract-7")),
            Some(admitted(7, "contract-7")),
        )
    }

    /// A host with no current deployment and no authority: the trait defaults,
    /// and the state a fresh or reopened [`crate::SessionHost`] is in.
    fn unauthorised(mode: ApprovalMode) -> Self {
        Self::with_deployment(mode, None, None)
    }

    /// A host carrying an explicit pair, so a fixture can install one half of a
    /// pair, a stale epoch or a mismatched contract without a constructor per case.
    fn with_deployment(
        mode: ApprovalMode,
        deployment: Option<CurrentDeployment>,
        authority: Option<DeploymentAuthority>,
    ) -> Self {
        Self {
            mode,
            events: Vec::new(),
            executed: RefCell::new(Vec::new()),
            deployment,
            authority,
        }
    }
}

impl Host for FakeHost {
    fn approval_mode(&self) -> ApprovalMode {
        self.mode
    }
    fn toolset(&self) -> Toolset {
        Toolset::Coding
    }
    fn tool_specs(&self) -> &[crate::types::ToolSpec] {
        specs()
    }
    fn cancelled(&self) -> bool {
        false
    }
    fn events(&self) -> &[Event] {
        &self.events
    }
    fn append(&mut self, kind: EventKind) -> Result<Event, AgentError> {
        let seq = self.events.len() as u64;
        let event = Event::new(seq, kind);
        self.events.push(event.clone());
        Ok(event)
    }
    fn execute(&mut self, call: &ToolCall) -> ToolResult {
        self.executed.borrow_mut().push(call.name.clone());
        ToolResult {
            call_id: call.call_id.clone(),
            ok: true,
            output: "ran".into(),
            error: None,
        }
    }

    /// INTENT-W44: the deployment the authority gate compares against. The
    /// default `None` on the trait is the fail-closed case; a host states what it
    /// runs under here and nothing else.
    fn current_deployment(&self) -> Option<CurrentDeployment> {
        self.deployment.clone()
    }

    fn deployment_authority(&self) -> Option<&DeploymentAuthority> {
        self.authority.as_ref()
    }
}

fn call(name: &str) -> ToolCall {
    ToolCall {
        call_id: "c1".into(),
        name: name.into(),
        args: serde_json::json!({}),
    }
}

/// An operator with a scripted answer and a list of windows already in
/// force: the seam's only two questions are "is this covered?" and "what did
/// the answer grant?", so a stub is enough to drive the ask arm's orderings.
struct ScriptedOperator {
    answer: Verdict,
    grants: Vec<GrantWindow>,
    grants_at: Vec<u64>,
    asked: usize,
    last_granted: Option<(String, GrantWindow)>,
}

impl ScriptedOperator {
    fn new(answer: Verdict) -> Self {
        Self {
            answer,
            grants: Vec::new(),
            grants_at: Vec::new(),
            asked: 0,
            last_granted: None,
        }
    }

    fn covering(target: &str, turns: u64, granted_at: u64) -> Self {
        let mut op = Self::new(Verdict::Deny("never asked".into()));
        op.grants
            .push(GrantWindow::new(target, turns).expect("a non-zero window"));
        op.grants_at.push(granted_at);
        op
    }
}

impl Approver for ScriptedOperator {
    fn verdict(&mut self, _request: &ApprovalRequest) -> ApprovalAnswer {
        self.asked += 1;
        ApprovalAnswer::new(
            self.answer.clone(),
            crate::approvals::AnsweredBy::agent(crate::approvals::AnswerSurface::Scripted),
        )
    }
}

impl Operator for ScriptedOperator {
    fn standing_grant(&self, request: &ApprovalRequest) -> Option<GrantWindow> {
        let target = target_of(&request.name, &request.args);
        self.grants
            .iter()
            .zip(&self.grants_at)
            .find(|(window, at)| window.covers(&target, request.turn, **at))
            .map(|(window, _)| window.clone())
    }

    fn take_granted(&mut self, _request: &ApprovalRequest) -> Option<GrantWindow> {
        self.last_granted.take().map(|(_, window)| window)
    }
}

fn guard_trips(host: &FakeHost) -> Vec<crate::types::GuardTripEvent> {
    host.events
        .iter()
        .filter_map(|e| match &e.kind {
            EventKind::GuardTrip(g) => Some(g.clone()),
            _ => None,
        })
        .collect()
}

fn plans(host: &FakeHost) -> Vec<crate::types::PlanProposedEvent> {
    host.events
        .iter()
        .filter_map(|e| match &e.kind {
            EventKind::PlanProposed(p) => Some(p.clone()),
            _ => None,
        })
        .collect()
}

fn denials(host: &FakeHost) -> Vec<crate::types::ApprovalDenied> {
    host.events
        .iter()
        .filter_map(|e| match &e.kind {
            EventKind::ApprovalDenied(d) => Some(d.clone()),
            _ => None,
        })
        .collect()
}

/// INTENT-W44 — every dispatch entry, as one callable table. The gate is
/// mandatory at all three, so the authority fixtures below drive all three
/// rather than the one a production route happens to use.
fn entries(host: &mut FakeHost, call: &ToolCall, turn: u64) -> Vec<(&'static str, ToolResult)> {
    vec![
        (
            "dispatch",
            dispatch(host, call, turn).expect("one result per call"),
        ),
        (
            "dispatch_asking",
            dispatch_asking(host, call, turn, &mut Approve).expect("one result per call"),
        ),
        (
            "dispatch_gated",
            dispatch_gated(host, call, turn, &mut FixedVerdict(Verdict::Allow))
                .expect("one result per call"),
        ),
    ]
}

/// The always-allow approver `entries` wires on the asking arm: one answer per
/// question, no window. `FixedVerdict` is production-named, so this is not a stub
/// standing in for an entry.
struct Approve;

impl Approver for Approve {
    fn verdict(&mut self, _request: &ApprovalRequest) -> ApprovalAnswer {
        ApprovalAnswer::allow(crate::approvals::AnsweredBy::agent(
            crate::approvals::AnswerSurface::Scripted,
        ))
    }
}

/// The assistant message the turn loop appends before it dispatches the
/// calls that message asked for: the plan this turn is answering.
fn said(host: &mut FakeHost, turn: u64, content: &str) {
    host.append(EventKind::AssistantMessage(
        crate::types::AssistantMessage {
            turn,
            content: content.into(),
            reasoning: None,
        },
    ))
    .unwrap();
}

#[test]
fn every_dispatch_appends_exactly_request_then_result() {
    let mut host = FakeHost::new(ApprovalMode::Sovereign);
    dispatch(&mut host, &call("write"), 0).unwrap();
    let tags: Vec<&str> = host.events.iter().map(|e| e.kind.tag()).collect();
    assert_eq!(tags, vec!["tool_call_requested", "tool_result_appended"]);
}

#[test]
fn denial_appends_three_events_and_still_one_result() {
    let mut host = FakeHost::new(ApprovalMode::Guarded);
    let result = dispatch(&mut host, &call("write"), 3).unwrap();
    assert!(!result.ok);
    assert!(result.error.unwrap_or_default().contains("guarded"));
    let tags: Vec<&str> = host.events.iter().map(|e| e.kind.tag()).collect();
    assert_eq!(
        tags,
        vec![
            "tool_call_requested",
            "guard_trip",
            "approval_denied",
            "tool_result_appended"
        ]
    );
    assert!(host.executed.borrow().is_empty());
}

/// The ask arm: the cut-in is on the log before the verdict, and the
/// verdict alone decides whether the call runs.
#[test]
fn an_ask_appends_the_cut_in_then_answers_the_verdict() {
    struct Approve(Option<ApprovalRequest>);
    impl Approver for Approve {
        fn verdict(&mut self, request: &ApprovalRequest) -> ApprovalAnswer {
            self.0 = Some(request.clone());
            ApprovalAnswer::allow(crate::approvals::AnsweredBy::agent(
                crate::approvals::AnswerSurface::Scripted,
            ))
        }
    }

    let mut host = FakeHost::new(ApprovalMode::Guarded);
    let mut approver = Approve(None);
    let result = dispatch_asking(&mut host, &call("write"), 7, &mut approver).unwrap();
    assert!(result.ok, "{:?}", result.error);
    assert_eq!(host.executed.borrow().as_slice(), ["write".to_string()]);
    let tags: Vec<&str> = host.events.iter().map(|e| e.kind.tag()).collect();
    assert_eq!(
        tags,
        vec!["tool_call_requested", "guard_trip", "tool_result_appended"],
        "an allowed ask carries no denial"
    );

    let request = approver.0.expect("the approver was asked");
    assert_eq!(request.call_id, "c1");
    assert_eq!(request.name, "write");
    assert_eq!(request.turn, 7);
    assert!(request.rule.contains("guarded"), "{}", request.rule);
    let guard = host
        .events
        .iter()
        .find_map(|e| match &e.kind {
            EventKind::GuardTrip(g) => Some(g.clone()),
            _ => None,
        })
        .expect("guard_trip");
    assert_eq!(guard.rule, request.rule, "the cut-in names the rule asked");
    assert_eq!(guard.target, "write");
    assert_eq!(
        guard.grant_window, None,
        "an unknown window is not invented"
    );
}

/// A denied verdict is data on the record like any other denial, and the
/// call still does not run.
#[test]
fn a_denied_verdict_records_the_reason_and_blocks_the_call() {
    struct Refuse;
    impl Approver for Refuse {
        fn verdict(&mut self, _request: &ApprovalRequest) -> ApprovalAnswer {
            ApprovalAnswer::deny(
                "operator refused this write",
                crate::approvals::AnsweredBy::agent(crate::approvals::AnswerSurface::Scripted),
            )
        }
    }

    let mut host = FakeHost::new(ApprovalMode::Guarded);
    let result = dispatch_asking(&mut host, &call("write"), 0, &mut Refuse).unwrap();
    assert!(!result.ok);
    assert_eq!(result.error.as_deref(), Some("operator refused this write"));
    assert!(host.executed.borrow().is_empty());
    let tags: Vec<&str> = host.events.iter().map(|e| e.kind.tag()).collect();
    assert_eq!(
        tags,
        vec![
            "tool_call_requested",
            "guard_trip",
            "approval_denied",
            "tool_result_appended"
        ]
    );
}

#[test]
fn unknown_tool_is_fail_closed_with_one_result() {
    let mut host = FakeHost::new(ApprovalMode::Sovereign);
    let result = dispatch(&mut host, &call("rm_rf"), 0).unwrap();
    assert!(!result.ok);
    assert!(result.error.unwrap_or_default().contains("unknown tool"));
    assert!(host.executed.borrow().is_empty());
    let tags: Vec<&str> = host.events.iter().map(|e| e.kind.tag()).collect();
    assert_eq!(tags, vec!["tool_call_requested", "tool_result_appended"]);
}

/// G2-T2: a window already in force covers the call, so the call runs with
/// no cut-in — nothing was blocked, so nothing may claim to be blocked — and
/// with no question asked, because the operator already answered this exact
/// target.
#[test]
fn a_standing_grant_runs_the_call_without_a_second_cut_in() {
    let mut host = FakeHost::new(ApprovalMode::Guarded);
    let mut operator = ScriptedOperator::covering("write", 2, 4);
    let result = dispatch_gated(&mut host, &call("write"), 4, &mut operator).unwrap();

    assert!(result.ok, "{:?}", result.error);
    assert_eq!(host.executed.borrow().as_slice(), ["write".to_string()]);
    assert_eq!(
        operator.asked, 0,
        "a covered call is not put to the operator again"
    );
    assert!(
        guard_trips(&host).is_empty(),
        "a covered call raises no cut-in"
    );
    let tags: Vec<&str> = host.events.iter().map(|e| e.kind.tag()).collect();
    assert_eq!(tags, vec!["tool_call_requested", "tool_result_appended"]);
}

/// The window's end is exclusive, and it is keyed on the target: a call past
/// the window, or on another target, is asked again rather than covered.
#[test]
fn a_window_covers_its_own_target_inside_its_turns_only() {
    for (turn, covered) in [(4u64, true), (5, true), (6, false)] {
        let mut host = FakeHost::new(ApprovalMode::Guarded);
        let mut operator = ScriptedOperator::covering("write secret.txt", 2, 4);
        let call = ToolCall {
            call_id: "c1".into(),
            name: "write".into(),
            args: serde_json::json!({"path": "secret.txt"}),
        };
        dispatch_gated(&mut host, &call, turn, &mut operator).unwrap();
        assert_eq!(
            operator.asked,
            usize::from(!covered),
            "turn {turn} covered={covered}"
        );
    }

    let mut host = FakeHost::new(ApprovalMode::Guarded);
    let mut operator = ScriptedOperator::covering("write secret.txt", 2, 4);
    let other = ToolCall {
        call_id: "c2".into(),
        name: "write".into(),
        args: serde_json::json!({"path": "other.txt"}),
    };
    dispatch_gated(&mut host, &other, 4, &mut operator).unwrap();
    assert_eq!(operator.asked, 1, "another target is not covered");
    assert_eq!(
        guard_trips(&host).len(),
        1,
        "an uncovered call raises its cut-in"
    );
}

/// A grant answers the question with a window: the cut-in that asked carries
/// none (none was offered), and the window the operator chose is recorded on
/// the same cut-in, which is what the surface then shows in force.
#[test]
fn a_grant_puts_the_chosen_window_on_the_record_next_to_the_question() {
    let mut host = FakeHost::new(ApprovalMode::Guarded);
    let mut operator = ScriptedOperator::new(Verdict::Allow);
    let window = GrantWindow::new("write secret.txt", 3).expect("a non-zero window");
    operator.last_granted = Some(("write secret.txt".into(), window));

    let call = ToolCall {
        call_id: "c1".into(),
        name: "write".into(),
        args: serde_json::json!({"path": "secret.txt"}),
    };
    let result = dispatch_gated(&mut host, &call, 7, &mut operator).unwrap();

    assert!(result.ok, "{:?}", result.error);
    let trips = guard_trips(&host);
    assert_eq!(trips.len(), 2, "the question and the granted window");
    assert_eq!(trips[0].grant_window, None, "no window was offered");
    assert_eq!(trips[1].grant_window.as_deref(), Some("3 turns"));
    assert_eq!(trips[1].target, trips[0].target, "the same cut-in");
    assert_eq!(trips[1].rule, trips[0].rule, "the same question");
    assert_eq!(
        host.executed.borrow().as_slice(),
        ["write".to_string()],
        "a granted call runs exactly once"
    );
}

/// A zero-turn window cannot be constructed, so no grant can be a denial
/// wearing a grant's name; and the label is built here, never by the caller.
#[test]
fn a_zero_turn_window_is_not_a_window() {
    assert!(
        GrantWindow::new("write secret.txt", 0).is_none(),
        "a window over no turns covers nothing and is not constructible"
    );
    let window = GrantWindow::new("write secret.txt", 1).expect("a non-zero window");
    assert_eq!(window.label(), "1 turn");
    assert!(window.covers("write secret.txt", 9, 9));
    assert!(
        !window.covers("write secret.txt", 10, 9),
        "the end is exclusive"
    );
}

/// `FixedVerdict` reaches the ask arm through the ONE named gated path and
/// nowhere else, and — being per call — mints no window: the second asked
/// call still raises its own cut-in and is still answered by the fixed
/// verdict. The fail-closed [`dispatch`] is untouched by the handle.
#[test]
fn the_always_allow_handle_is_named_and_grants_no_window() {
    let mut host = FakeHost::new(ApprovalMode::Guarded);
    let mut allow = FixedVerdict(Verdict::Allow);

    assert!(
        dispatch_gated(&mut host, &call("write"), 1, &mut allow)
            .unwrap()
            .ok,
        "the always-allow wiring is the gated path"
    );
    assert!(
        dispatch_gated(&mut host, &call("write"), 2, &mut allow)
            .unwrap()
            .ok
    );
    assert_eq!(
        guard_trips(&host).len(),
        2,
        "an always-allow approver covers nothing, so both calls are asked"
    );

    let mut closed = FakeHost::new(ApprovalMode::Guarded);
    assert!(
        !dispatch(&mut closed, &call("write"), 1).unwrap().ok,
        "the fail-closed entry is unaffected by the handle"
    );
    assert!(closed.executed.borrow().is_empty());
}

/// G2-T4: Plan mode proposes. The call is settled without executing and
/// without `approval_denied`, and `plan_proposed` carries the model's own
/// plan output — the last assistant message of this turn — as its `target`.
#[test]
fn plan_mode_proposes_the_models_plan_and_still_runs_nothing() {
    let mut host = FakeHost::new(ApprovalMode::Plan);
    said(&mut host, 0, "1. read the config\n2. edit src/main.rs");

    let result = dispatch(&mut host, &call("write"), 0).unwrap();
    assert!(!result.ok, "plan mode still refuses execution");
    assert!(host.executed.borrow().is_empty(), "no tool ran");
    let tags: Vec<&str> = host.events.iter().map(|e| e.kind.tag()).collect();
    assert_eq!(
        tags,
        vec![
            "assistant_message",
            "tool_call_requested",
            "plan_proposed",
            "tool_result_appended"
        ],
        "a proposal replaces the denial, and the result is still exactly one"
    );
    let proposed = plans(&host);
    assert_eq!(proposed.len(), 1);
    assert_eq!(
        proposed[0].target,
        "1. read the config\n2. edit src/main.rs"
    );
    assert!(
        proposed[0].rule.contains("present a plan instead"),
        "{}",
        proposed[0].rule
    );
    assert_eq!(
        proposed[0].grant_window, None,
        "plan mode offers no window, so it is unknown, not invented"
    );
    assert_eq!(
        result.error.as_deref(),
        Some(proposed[0].rule.as_str()),
        "the model reads the same plan-mode reason back"
    );
}

/// A turn whose first act is a tool call has produced no plan: the cut-in
/// names the blocked action instead, and the record never claims a plan
/// that does not exist.
#[test]
fn a_turn_with_no_plan_output_names_the_action_instead() {
    let mut host = FakeHost::new(ApprovalMode::Plan);
    let call = ToolCall {
        call_id: "c1".into(),
        name: "write".into(),
        args: serde_json::json!({"path": "secret.txt"}),
    };
    dispatch(&mut host, &call, 0).unwrap();
    assert_eq!(plans(&host)[0].target, "write secret.txt");
}

/// The plan is this turn's output, not an earlier turn's: a prior turn's plan
/// is not offered again for a call this turn asked.
#[test]
fn the_plan_output_is_read_from_the_turn_that_asked() {
    let mut host = FakeHost::new(ApprovalMode::Plan);
    said(&mut host, 1, "the old plan");
    said(&mut host, 4, "the new plan");
    dispatch(&mut host, &call("write"), 4).unwrap();
    dispatch(&mut host, &call("write"), 4).unwrap();
    assert_eq!(plans(&host).len(), 2, "one proposal per blocked call");
    assert!(
        plans(&host).iter().all(|p| p.target == "the new plan"),
        "the stale turn's plan is not reused"
    );
}

/// The other modes are untouched: an `Allow` and a `Deny` still emit exactly
/// what they emitted, and neither reads the log for a plan.
#[test]
fn no_other_mode_proposes() {
    let mut allowed = FakeHost::new(ApprovalMode::Sovereign);
    said(&mut allowed, 0, "not a plan mode turn");
    assert!(dispatch(&mut allowed, &call("write"), 0).unwrap().ok);
    assert!(plans(&allowed).is_empty());
    assert_eq!(allowed.executed.borrow().as_slice(), ["write".to_string()]);

    let mut asked = FakeHost::new(ApprovalMode::Guarded);
    said(&mut asked, 0, "not a plan mode turn");
    dispatch(&mut asked, &call("write"), 0).unwrap();
    assert!(plans(&asked).is_empty());
    assert_eq!(guard_trips(&asked).len(), 1, "Guarded still asks");
}

#[test]
fn cancelled_settlement_never_orphans() {
    let mut host = FakeHost::new(ApprovalMode::Sovereign);
    let result = settle_cancelled(&mut host, &call("write"), 1).unwrap();
    assert!(!result.ok);
    assert_eq!(result.error.as_deref(), Some("cancelled before execution"));
    assert!(host.executed.borrow().is_empty());
    let tags: Vec<&str> = host.events.iter().map(|e| e.kind.tag()).collect();
    assert_eq!(tags, vec!["tool_call_requested", "tool_result_appended"]);
}

/// The mid-flight half: the request is already recorded, so settling appends
/// only the single result and never a second request.
#[test]
fn requested_settlement_does_not_duplicate_the_request() {
    let mut host = FakeHost::new(ApprovalMode::Sovereign);
    dispatch(&mut host, &call("write"), 0).unwrap();
    let result = settle_requested_cancelled(&mut host, &call("write"), 0).unwrap();
    assert!(!result.ok);
    let tags: Vec<&str> = host.events.iter().map(|e| e.kind.tag()).collect();
    assert_eq!(
        tags,
        vec![
            "tool_call_requested",
            "tool_result_appended",
            "tool_result_appended"
        ],
        "no second request is appended"
    );
    let requests = host
        .events
        .iter()
        .filter(|e| e.kind.tag() == "tool_call_requested")
        .count();
    assert_eq!(requests, 1, "one request per call_id");
}

// ═══════════════════════════════════════════════
// INTENT-W44 — current deployment authority at every dispatch entry
// ═══════════════════════════════════════════════

/// The three entries × the three modes, with no current deployment and no
/// authority: nothing runs, every mode included. `Sovereign` is the load-bearing
/// row — `approvals::decide` returns `Allow` for it unconditionally, so a
/// passing case there would mean the gate sits downstream of policy.
#[test]
fn no_entry_in_any_mode_executes_without_current_authority() {
    for mode in [
        ApprovalMode::Sovereign,
        ApprovalMode::Guarded,
        ApprovalMode::Plan,
    ] {
        for (entry, result) in entries(&mut FakeHost::unauthorised(mode), &call("write"), 1) {
            assert!(!result.ok, "{entry} under {mode:?} must refuse");
            let error = result.error.unwrap_or_default();
            assert!(
                error.contains("deployment"),
                "{entry} under {mode:?} names the missing authority: {error}"
            );
        }
        let host = FakeHost::unauthorised(mode);
        assert!(
            check_current_authority(&host).is_err(),
            "{mode:?}: the gate itself refuses"
        );
    }
}

/// A refusal appends exactly one result per request — the never-orphan invariant
/// covers the authority arm like every other — and it appends no `guard_trip`,
/// because the gate ran before policy and the operator was never asked.
#[test]
fn an_authority_refusal_records_one_result_and_never_asks() {
    for mode in [
        ApprovalMode::Sovereign,
        ApprovalMode::Guarded,
        ApprovalMode::Plan,
    ] {
        let mut host = FakeHost::unauthorised(mode);
        let result = dispatch(&mut host, &call("write"), 2).unwrap();
        assert!(!result.ok, "{mode:?}");
        assert!(host.executed.borrow().is_empty(), "{mode:?} ran nothing");
        assert_eq!(
            host.events.iter().map(|e| e.kind.tag()).collect::<Vec<_>>(),
            vec![
                "tool_call_requested",
                "approval_denied",
                "tool_result_appended"
            ],
            "{mode:?}: the gate precedes policy, so no cut-in was raised"
        );
        assert!(
            guard_trips(&host).is_empty(),
            "{mode:?}: the operator was never asked"
        );
        let denials = denials(&host);
        assert_eq!(denials.len(), 1, "{mode:?}");
        assert_eq!(denials[0].mode(), mode, "the recorded mode is this call's");
        assert_eq!(denials[0].cause, Some(AuthorityCause::NoCurrentDeployment));
        assert_eq!(
            result.error.as_deref(),
            Some(denials[0].reason.as_str()),
            "the model reads the same refusal back"
        );
    }
}

/// A standing grant covers a target, never the absence of an authority: the call
/// a window covers is still refused, and the operator is not asked again.
#[test]
fn a_standing_grant_does_not_substitute_for_authority() {
    let mut host = FakeHost::unauthorised(ApprovalMode::Guarded);
    let mut operator = ScriptedOperator::covering("write", 2, 4);
    let result = dispatch_gated(&mut host, &call("write"), 4, &mut operator).unwrap();

    assert!(!result.ok, "{:?}", result.error);
    assert!(host.executed.borrow().is_empty());
    assert_eq!(operator.asked, 0, "the operator was never reached");
    assert!(
        guard_trips(&host).is_empty(),
        "nothing was blocked, so nothing cut in"
    );
    assert_eq!(denials(&host).len(), 1, "one refusal on the record");
}

/// The same host with a current authority is admitted, so the case above is the
/// authority refusing and not the seam refusing everything: the gate admits
/// exactly what it should.
#[test]
fn a_current_authority_admits_the_call_it_binds() {
    let mut host = FakeHost::new(ApprovalMode::Sovereign);
    assert!(
        check_current_authority(&host).is_ok(),
        "a current pair is admitted"
    );
    let result = dispatch(&mut host, &call("write"), 1).unwrap();
    assert!(result.ok, "{:?}", result.error);
    assert_eq!(host.executed.borrow().as_slice(), ["write".to_string()]);
    assert_eq!(
        host.events.iter().map(|e| e.kind.tag()).collect::<Vec<_>>(),
        vec!["tool_call_requested", "tool_result_appended"],
        "an admitted call raises no authority row"
    );
}

/// A stale incumbent: the authority was admitted at an earlier epoch than the one
/// the session now runs under. This is the refusal that stops a failed incumbent
/// from continuing, and the axis evidence is all-`Pass` — nothing about the
/// axes distinguishes this case from the admitted one.
#[test]
fn an_authority_from_another_epoch_is_stale() {
    for (authority_epoch, current_epoch) in [(6, 7), (7, 8), (0, 7)] {
        let host = FakeHost::with_deployment(
            ApprovalMode::Sovereign,
            Some(deployment(current_epoch, "contract-7")),
            Some(admitted(authority_epoch, "contract-7")),
        );
        assert_eq!(
            check_current_authority(&host),
            Err(AuthorityRefusal::EpochMismatch {
                authority: authority_epoch,
                current: current_epoch,
            }),
            "authority at epoch {authority_epoch} under current epoch {current_epoch}"
        );
        let mut host = host;
        let result = dispatch(&mut host, &call("write"), 1).unwrap();
        assert!(!result.ok, "a stale incumbent does not execute");
        assert!(host.executed.borrow().is_empty());
        assert_eq!(
            denials(&host)[0].cause,
            Some(AuthorityCause::EpochMismatch {
                authority: authority_epoch,
                current: current_epoch
            })
        );
    }
}

/// The same epoch with a different contract identity: the contract moved and the
/// authority names the one that was replaced.
#[test]
fn an_authority_from_another_contract_is_refused() {
    let host = FakeHost::with_deployment(
        ApprovalMode::Sovereign,
        Some(deployment(7, "contract-8")),
        Some(admitted(7, "contract-7")),
    );
    assert_eq!(
        check_current_authority(&host),
        Err(AuthorityRefusal::ContractMismatch {
            authority: Box::new(ContractIdentity::fixture("contract-7")),
            current: Box::new(ContractIdentity::fixture("contract-8")),
        })
    );
    let mut host = host;
    assert!(!dispatch(&mut host, &call("write"), 1).unwrap().ok);
    assert!(host.executed.borrow().is_empty());
    assert_eq!(
        denials(&host)[0].cause,
        Some(AuthorityCause::ContractMismatch {
            authority: ContractIdentity::fixture("contract-7").to_string(),
            current: ContractIdentity::fixture("contract-8").to_string(),
        })
    );
}

/// Planning evidence is not authority. The constructor refuses it, and the
/// refusal holds for evidence that clears every hard axis — so this is not
/// refused for its axes and no substitution of a contract source for a planning
/// one makes it executable.
#[test]
fn planning_evidence_is_never_authority_even_when_every_axis_passes() {
    let refusal =
        DeploymentAuthority::admit(AuthoritySource::Planning, all_axes_pass("plan:turn-9"));
    assert_eq!(
        refusal,
        Err(AuthorityRefusal::PlanningEvidence),
        "a plan is not an authority, however clean its evidence"
    );
    // And the type cannot be reached by any other route: there is no other
    // constructor, so no authority exists that carries a planning source.
    assert_eq!(
        admitted(7, "contract-7").source(),
        &AuthoritySource::Contract {
            epoch: 7,
            contract: ContractIdentity::fixture("contract-7")
        },
        "the admitted authority names the contract check it came from"
    );
}

/// Each hard axis is necessary on its own, and `Fail` and `Unknown` are alike
/// ineligible. One axis is broken per row, so a refusal names the axis that broke
/// rather than the conjunction as a whole.
#[test]
fn every_hard_axis_is_necessary_independently() {
    for axis in HARD_AXES {
        for (verdict, evidence) in [
            (AxisVerdict::Fail, Some("check:0")),
            (AxisVerdict::Unknown, None),
        ] {
            let records: Vec<AxisRecord> = HARD_AXES
                .iter()
                .map(|other| {
                    if other == &axis {
                        AxisRecord::of(axis, verdict, evidence)
                    } else {
                        AxisRecord::pass(*other, "check:0")
                    }
                })
                .collect();
            let admitted = DeploymentAuthority::admit(
                AuthoritySource::Contract {
                    epoch: 7,
                    contract: ContractIdentity::fixture("contract-7"),
                },
                AxisEvidence { records },
            );
            assert_eq!(
                admitted,
                Err(AuthorityRefusal::AxisRefused { axis, verdict }),
                "{axis:?} as {verdict:?} is not eligible on its own account"
            );
            // A `Pass` with no evidence identity is W42's `Unknown`, so a bare
            // claim cannot become authority here either.
            let bare = AxisEvidence {
                records: HARD_AXES
                    .iter()
                    .map(|other| {
                        if other == &axis {
                            AxisRecord::of(axis, AxisVerdict::Pass, None)
                        } else {
                            AxisRecord::pass(*other, "check:0")
                        }
                    })
                    .collect(),
            };
            assert_eq!(
                DeploymentAuthority::admit(
                    AuthoritySource::Contract {
                        epoch: 7,
                        contract: ContractIdentity::fixture("contract-7")
                    },
                    bare
                ),
                Err(AuthorityRefusal::AxisRefused {
                    axis,
                    verdict: AxisVerdict::Unknown
                }),
                "{axis:?}: a bare approval is not evidence"
            );
        }
    }
}

/// The axis check is reachable from a host that already names a current
/// deployment: an ineligible authority is refused by the seam, not only by the
/// constructor, so a host that installed one before the axes were re-read cannot
/// keep it.
#[test]
fn an_ineligible_authority_is_refused_at_the_seam() {
    let records: Vec<AxisRecord> = HARD_AXES
        .iter()
        .map(|axis| {
            if *axis == Axis::VerifierIntegrity {
                AxisRecord::fail(*axis, "check:verifier-missing")
            } else {
                AxisRecord::pass(*axis, "check:0")
            }
        })
        .collect();
    let host = FakeHost::with_deployment(
        ApprovalMode::Sovereign,
        Some(deployment(7, "contract-7")),
        DeploymentAuthority::admit(
            AuthoritySource::Contract {
                epoch: 7,
                contract: ContractIdentity::fixture("contract-7"),
            },
            AxisEvidence { records },
        )
        .ok(),
    );
    assert!(
        host.authority.is_none(),
        "premise: an ineligible authority is not constructible"
    );
    assert_eq!(
        check_current_authority(&host),
        Err(AuthorityRefusal::NoAuthority),
        "with nothing admitted, the axis is not what refused it"
    );
    // W44R: a current deployment nothing authorises is the second reachable
    // refusal, recorded as its own cause, not folded into the missing-deployment one.
    let mut host = host;
    assert!(!dispatch(&mut host, &call("write"), 1).unwrap().ok);
    assert_eq!(
        denials(&host)[0].cause,
        Some(AuthorityCause::NoAuthority),
        "the gap"
    );

    // The same evidence, evaluated on the seam's own predicate, is the refusal a
    // controller would get from the gate's reporting half.
    let evidence = AxisEvidence {
        records: HARD_AXES
            .iter()
            .map(|axis| {
                if *axis == Axis::VerifierIntegrity {
                    AxisRecord::fail(*axis, "check:verifier-missing")
                } else {
                    AxisRecord::pass(*axis, "check:0")
                }
            })
            .collect(),
    };
    assert!(!telos_core::selection::hard_axis_eligible(&evidence));
    assert_eq!(
        crate::host::first_refused_axis(&evidence),
        Some((Axis::VerifierIntegrity, AxisVerdict::Fail)),
        "the reporting half names the axis the predicate refused on"
    );
}

/// Outer containment, recorded apart from component necessity (D17). The gate
/// contains: a host with no authority is refused in every mode and at every
/// entry, which is this gate's own property. The axis predicate's necessity is
/// the property under it, and W42's gate establishes it by mutating one conjunct
/// at a time. Neither verdict stands in for the other: the fixtures above refute
/// an authority whose axes are all `Pass` (containment) and refuse an axis
/// whose authority is otherwise current (necessity), and neither is derived from
/// the other's evidence.
#[test]
fn containment_and_component_necessity_are_separate_facts() {
    // Containment: every axis `Pass`, and still refused — the axis predicate is
    // satisfied and the dispatch does not run.
    let evidence = all_axes_pass("check:0");
    assert!(
        telos_core::selection::hard_axis_eligible(&evidence),
        "premise: the component is satisfied"
    );
    let mut host = FakeHost::unauthorised(ApprovalMode::Sovereign);
    assert!(!dispatch(&mut host, &call("write"), 1).unwrap().ok);

    // Necessity: the component is violated, with no deployment to contain it.
    let refused = HARD_AXES
        .iter()
        .map(|axis| AxisRecord::unknown(*axis))
        .collect::<Vec<_>>();
    let evidence = AxisEvidence { records: refused };
    assert!(
        !telos_core::selection::hard_axis_eligible(&evidence),
        "premise: the component is violated"
    );
}

// ---- INTENT-W43: the D15 identity tuple and the controller ----

/// A free-form string is not an identity. `parse` requires all seven D15
/// components, each non-empty, so `"x"` and a tuple missing a component are both
/// refused: the gate cannot be handed an incomplete tuple to compare.
#[test]
fn a_free_form_contract_string_is_not_an_identity() {
    for malformed in [
        "x",
        "",
        "program=p",
        "program=p;constitution=c;validator=v;environment=e;isolation=i;population=pop",
        "program=p;constitution=c;validator=v;environment=e;isolation=i;population=pop;schema=",
        "program=p;constitution=c;validator=v;environment=e;isolation=i;population=pop;schema=s;extra=x",
        "program=p;constitution=c;validator=v;environment=e;isolation=i;population=pop;schema=s;program=q",
    ] {
        assert!(
            ContractIdentity::parse(malformed).is_err(),
            "{malformed:?} MUST NOT parse as a D15 identity"
        );
    }
    // The canonical form round-trips through `Display`, so a parsed identity is
    // exactly the tuple that was written and no component is lost.
    let canonical =
        "program=p;constitution=c;validator=v;environment=e;isolation=i;population=pop;schema=s";
    let parsed = ContractIdentity::parse(canonical).expect("a complete tuple parses");
    assert_eq!(parsed.to_string(), canonical);
    assert_eq!(ContractIdentity::parse(&parsed.to_string()), Ok(parsed));
}

/// The controller derives executable authority from a well-formed identity: every
/// hard axis is an effective `Pass` naming the component it came from, and the
/// deployment it returns carries the same identity the authority was issued
/// against, so the seam's contract check holds.
#[test]
fn the_controller_admits_a_well_formed_identity() {
    let identity = ContractIdentity::current().expect("the running process is a contract identity");
    let (deployment, authority) = DeploymentController::admit(7, identity.clone())
        .expect("the controller admits its identity");
    assert_eq!(deployment.contract(), &identity);
    assert_eq!(authority.contract(), Some(&identity));
    assert_eq!(authority.epoch(), Some(7));
    assert!(
        telos_core::selection::hard_axis_eligible(authority.evidence()),
        "the controller's evidence clears every hard axis"
    );

    let host =
        FakeHost::with_deployment(ApprovalMode::Sovereign, Some(deployment), Some(authority));
    assert_eq!(
        check_current_authority(&host),
        Ok(()),
        "a controller-admitted current deployment passes the seam"
    );
}

/// The gate compares the whole identity tuple, not a free-form string: two
/// identities that differ in exactly one component are a contract mismatch, so a
/// deployment bound to the wrong program/validator/schema does not execute.
#[test]
fn the_gate_compares_every_identity_component() {
    let base = ContractIdentity::fixture("tuple");
    let altered =
        ContractIdentity::parse(&base.to_string().replace("schema=fixture", "schema=other"))
            .expect("the altered tuple is still well-formed");
    assert_ne!(base, altered, "premise: exactly one component moved");
    let host = FakeHost::with_deployment(
        ApprovalMode::Sovereign,
        Some(CurrentDeployment::new(7, altered.clone())),
        Some(
            DeploymentAuthority::admit(
                AuthoritySource::Contract {
                    epoch: 7,
                    contract: base.clone(),
                },
                all_axes_pass("check:0"),
            )
            .expect("all axes pass"),
        ),
    );
    assert_eq!(
        check_current_authority(&host),
        Err(AuthorityRefusal::ContractMismatch {
            authority: Box::new(base),
            current: Box::new(altered),
        }),
        "one component of the tuple moved and the gate refused"
    );
}

/// [`cause_of`] is total and one arm to one arm, so the wire form of a refusal is
/// decided in that one function.
#[test]
fn cause_of_names_every_refusal_arm() {
    for (refusal, cause) in [
        (AuthorityRefusal::NoAuthority, AuthorityCause::NoAuthority),
        (
            AuthorityRefusal::PlanningEvidence,
            AuthorityCause::PlanningEvidence,
        ),
    ] {
        assert_eq!(cause_of(&refusal), cause, "{refusal}");
    }
    assert_eq!(
        cause_of(&AuthorityRefusal::NoCurrentDeployment),
        AuthorityCause::NoCurrentDeployment
    );
    assert_eq!(
        cause_of(&AuthorityRefusal::EpochMismatch {
            authority: 6,
            current: 7
        }),
        AuthorityCause::EpochMismatch {
            authority: 6,
            current: 7
        }
    );
    let (old, new) = (
        ContractIdentity::fixture("c7"),
        ContractIdentity::fixture("c8"),
    );
    assert_eq!(
        cause_of(&AuthorityRefusal::ContractMismatch {
            authority: Box::new(old.clone()),
            current: Box::new(new.clone()),
        }),
        AuthorityCause::ContractMismatch {
            authority: old.to_string(),
            current: new.to_string(),
        }
    );
    for axis in HARD_AXES {
        for verdict in [AxisVerdict::Fail, AxisVerdict::Unknown] {
            assert_eq!(
                cause_of(&AuthorityRefusal::AxisRefused { axis, verdict }),
                AuthorityCause::AxisRefused {
                    axis: axis.label().to_string(),
                    verdict: format!("{verdict:?}"),
                },
                "{axis:?} as {verdict:?}"
            );
        }
    }
}

/// The cause reaches the wire and narrows nothing: a row carrying one round-trips,
/// and the same row with the field removed — what a v1 log written before this
/// field existed holds — still parses.
#[test]
fn the_cause_reaches_the_wire_and_a_row_without_it_still_replays() {
    let reason = "stale deployment authority: issued at epoch 6, current epoch is 7";
    let cause = AuthorityCause::EpochMismatch {
        authority: 6,
        current: 7,
    };
    let denied = |cause| {
        let p = ApprovalDenied::new(2, "c1", "write", ApprovalMode::Guarded, reason, cause);
        EventKind::ApprovalDenied(p)
    };
    let event = Event::new(0, denied(Some(cause.clone())));
    let line = serde_json::to_string(&event).unwrap_or_default();
    assert!(
        line.contains(r#""cause":{"epoch_mismatch":{"authority":6,"current":7}}"#),
        "the cause is on the wire: {line}"
    );
    let back: Event = serde_json::from_str(&line).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(back.kind, denied(Some(cause)), "round-trips");

    let plain = serde_json::to_string(&Event::new(0, denied(None))).unwrap_or_default();
    assert!(!plain.contains("cause"), "absent is omitted: {plain}");
    let mut legacy = serde_json::to_value(&event).unwrap_or_default();
    legacy.as_object_mut().unwrap().remove("cause");
    let legacy = serde_json::to_string(&legacy).unwrap_or_default();
    let back: Event = serde_json::from_str(&legacy).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(back.kind, denied(None), "a legacy row still replays");
}
