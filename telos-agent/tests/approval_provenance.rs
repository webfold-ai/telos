//! The approval answer carries WHO answered, and a policy can demand a human.
//!
//! DeskDive's safety rule (item 843, slice one): a risky action pauses until a
//! human confirms, and a caller that cannot prove the input was human fails
//! closed. This suite is the proof of the telos half:
//!
//! - an agent-provenanced answer is refused where a human is required;
//! - the human path passes;
//! - no approver attached still denies every question;
//! - the settled decision (and its receipt) carries the approver, the surface
//!   and the rule that fired;
//! - the mode matrix stays what it was (`approval_mode.rs`,
//!   `approvals_boundary.rs`, `guard_trip.rs` run beside this file);
//! - `ctrl_843_human_requirement` names the mutation that reddens it: downgrade
//!   [`RequireHuman`]'s requirement to `Any` and the first test below fails.

use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

use telos_agent::approvals::{
    admit, AnswerSurface, AnsweredBy, ApprovalAnswer, ApprovalRequest, Approver, FixedAnswer,
    HumanRequirement, NoApprover, RequireHuman, Verdict,
};
use telos_agent::host::OperatorVerdict;
use telos_agent::seam::{dispatch_asking, dispatch_gated, GrantWindow};
use telos_agent::types::{ApprovalMode, EventKind, ToolCall, Toolset};

static N: AtomicU64 = AtomicU64::new(0);

struct Dir(PathBuf);
impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn workdir(label: &str) -> Dir {
    let n = N.fetch_add(1, Ordering::Relaxed);
    let p = std::env::temp_dir().join(format!(
        "deskdive-approval-{label}-{}-{n}",
        std::process::id()
    ));
    std::fs::create_dir_all(&p).unwrap();
    Dir(p)
}

fn open_host(dir: &Dir, mode: ApprovalMode) -> telos_agent::SessionHost {
    let mut host = telos_agent::SessionHost::open(
        &dir.0.join("events.jsonl"),
        &dir.0,
        "mock/recorded",
        telos_agent::approvals::NamedMode::new(Some(mode)),
        Toolset::Coding,
        "deskdive-approval",
        None,
    )
    .unwrap();
    let (deployment, authority) = telos_agent::host::stub_deployment(7, "approval-provenance");
    host.set_deployment(deployment, authority);
    host
}

fn write_call() -> ToolCall {
    ToolCall {
        call_id: "call_w".into(),
        name: "write".into(),
        args: serde_json::json!({"path": "secret.txt", "content": "x"}),
    }
}

fn request() -> ApprovalRequest {
    ApprovalRequest {
        turn: 3,
        call_id: "call_w".into(),
        name: "write".into(),
        args: serde_json::json!({"path": "secret.txt"}),
        rule: "guarded: write mutates state and needs an approval verdict".into(),
        requirement: HumanRequirement::Any,
    }
}

fn agent_allow() -> ApprovalAnswer {
    ApprovalAnswer::allow(AnsweredBy::agent(AnswerSurface::AgentTool))
}

fn human_allow() -> ApprovalAnswer {
    ApprovalAnswer::allow(AnsweredBy::human(AnswerSurface::OperatorChannel))
}

/// The slice's central refusal: an answer the agent itself could have produced
/// does not authorize a call a policy requires a human for. Nothing executes.
#[test]
fn an_agent_answer_is_refused_where_a_human_is_required() {
    let dir = workdir("agent-refused");
    let mut host = open_host(&dir, ApprovalMode::Guarded);
    let mut policy = RequireHuman::new(FixedAnswer(agent_allow()));

    let result = dispatch_asking(&mut host, &write_call(), 7, &mut policy).unwrap();

    assert!(
        !result.ok,
        "an agent answer must not authorize a human-required call"
    );
    let reason = result.error.clone().unwrap_or_default();
    assert!(
        reason.contains("requires a human approval"),
        "the refusal names the requirement: {reason}"
    );
    assert!(
        reason.contains("agent on agent_tool"),
        "the refusal names the principal and surface: {reason}"
    );
    assert!(
        !dir.0.join("secret.txt").exists(),
        "a refused call must not touch the filesystem"
    );
    assert!(
        host.events()
            .iter()
            .any(|e| matches!(&e.kind, EventKind::ApprovalDenied(_))),
        "the refusal is data on the record"
    );
}

/// The same policy, answered by a human: the call runs. The two tests differ
/// only in the answer's principal, so the refusal above is the principal's and
/// not the policy's.
#[test]
fn the_human_path_passes() {
    let dir = workdir("human-allowed");
    let mut host = open_host(&dir, ApprovalMode::Guarded);
    let mut policy = RequireHuman::new(FixedAnswer(human_allow()));

    let result = dispatch_asking(&mut host, &write_call(), 7, &mut policy).unwrap();

    assert!(result.ok, "{:?}", result.error);
    assert!(
        dir.0.join("secret.txt").exists(),
        "a human-approved write runs"
    );
}

/// No approver attached is still every question denied, with or without the
/// human requirement: the requirement can only narrow, never widen.
#[test]
fn no_approver_attached_still_denies_every_question() {
    // The bare absent approver names itself in the refusal.
    let dir = workdir("no-approver");
    let mut host = open_host(&dir, ApprovalMode::Guarded);
    let mut bare = NoApprover;
    let result = dispatch_asking(&mut host, &write_call(), 1, &mut bare).unwrap();
    assert!(!result.ok);
    let reason = result.error.unwrap_or_default();
    assert!(reason.contains("no approver is connected"), "{reason}");
    assert!(!dir.0.join("secret.txt").exists());

    // Under the human requirement the same absent approver is refused by the
    // requirement first; either way it is a refusal, never a silent allow.
    let dir = workdir("no-approver-human");
    let mut host2 = open_host(&dir, ApprovalMode::Guarded);
    let mut policy = RequireHuman::new(NoApprover);
    let result = dispatch_asking(&mut host2, &write_call(), 1, &mut policy).unwrap();
    assert!(!result.ok);
    let reason = result.error.unwrap_or_default();
    assert!(reason.contains("requires a human approval"), "{reason}");
    assert!(!dir.0.join("secret.txt").exists());
}

/// A plain approver that says nothing about provenance answers as an agent:
/// absence is never read as a human.
#[test]
fn an_approver_that_cannot_prove_a_human_answers_as_an_agent() {
    let mut fixed = telos_agent::approvals::FixedVerdict(Verdict::Allow);
    let answer = fixed.verdict(&request());
    assert!(
        !answer.is_human(),
        "a scripted allow proves nothing about a human"
    );
    assert_eq!(
        answer.answered_by.principal(),
        telos_policy::StaffPrincipalKind::Agent
    );
    assert_eq!(answer.answered_by.surface(), AnswerSurface::Scripted);
    assert_eq!(
        AnsweredBy::default(),
        AnsweredBy::agent(AnswerSurface::Absent),
        "the absent default is an agent, never a human"
    );
}

/// The settled decision carries the approver, the surface and the rule, and
/// the receipt built from it says who allowed or refused the call.
#[test]
fn the_settled_receipt_carries_the_approver_the_surface_and_the_rule() {
    let dir = workdir("receipt");
    let mut host = open_host(&dir, ApprovalMode::Guarded);
    // The policy demands a human; the surface submitting is the agent's own.
    host.set_require_human(true);
    host.submit_verdict_for_call_as(
        OperatorVerdict::Allow {
            target: "write secret.txt".into(),
        },
        "call_w",
        AnsweredBy::agent(AnswerSurface::AgentTool),
    );

    let mut operator = host.operator();
    let refused = dispatch_gated(&mut host, &write_call(), 9, &mut operator).unwrap();
    assert!(
        !refused.ok,
        "the agent's own surface cannot approve its own call"
    );

    let settled = host
        .decisions()
        .pop()
        .expect("the refused ask is a settled decision");
    assert_eq!(settled.call_id(), "call_w");
    assert_eq!(settled.turn(), 9);
    assert_eq!(
        settled.outcome().label(),
        "DENIED",
        "the settled decision records the verdict the seam returned, not the answer it received"
    );
    assert_eq!(
        settled.answered_by(),
        &AnsweredBy::agent(AnswerSurface::AgentTool),
        "the record names who answered"
    );
    assert!(
        settled.rule().unwrap_or_default().contains("guarded"),
        "the rule that fired is on the record: {:?}",
        settled.rule()
    );
    let receipt = settled.receipt();
    assert_eq!(receipt.approver.kind, telos_receipt::ApproverKind::Agent);
    assert_eq!(
        receipt.approver.surface,
        telos_receipt::ApprovalSurface::AgentTool
    );
    assert!(!receipt.approver.is_human());
    assert_eq!(
        receipt.decision,
        telos_receipt::ApprovalDecision::Deny,
        "the receipt agrees with the refusal, not with the agent's allow"
    );
    assert!(!receipt.canonical_hash.is_empty());

    // A human answer on the operator channel is the path that runs.
    host.submit_verdict_for_call_as(
        OperatorVerdict::Allow {
            target: "write secret.txt".into(),
        },
        "call_w",
        AnsweredBy::human(AnswerSurface::OperatorChannel),
    );
    let mut operator = host.operator();
    let allowed = dispatch_gated(&mut host, &write_call(), 10, &mut operator).unwrap();
    assert!(allowed.ok, "{:?}", allowed.error);
    let settled = host.decisions().pop().expect("the allowed ask settled");
    assert_eq!(
        settled.answered_by(),
        &AnsweredBy::human(AnswerSurface::OperatorChannel)
    );
    assert_eq!(settled.outcome().label(), "ALLOWED");
    let receipt = settled.receipt();
    assert_eq!(receipt.decision, telos_receipt::ApprovalDecision::Allow);
    assert_eq!(receipt.approver.kind, telos_receipt::ApproverKind::Human);
    assert_eq!(
        receipt.approver.surface,
        telos_receipt::ApprovalSurface::OperatorChannel
    );
    assert!(dir.0.join("secret.txt").exists());
}

/// Control `ctrl-843-human-requirement`.
///
/// Mutation that must redden it: make `RequireHuman`'s `requirement` return
/// `HumanRequirement::Any` (or drop the override). Then the requirement read
/// below is `Any`, the agent answer is admitted, and
/// `an_agent_answer_is_refused_where_a_human_is_required` fails.
#[test]
fn ctrl_843_human_requirement() {
    let request = request();
    let policy = RequireHuman::new(FixedAnswer(agent_allow()));
    assert_eq!(
        policy.requirement(&request),
        HumanRequirement::Human,
        "downgrading this to Any is the mutation the refusal test catches"
    );
    assert_eq!(
        admit(&request, agent_allow(), policy.requirement(&request)),
        Verdict::Deny(
            "guarded: write mutates state and needs an approval verdict and the answer came \
             from agent on agent_tool; this call requires a human approval"
                .into()
        )
    );
    // The mutation's effect, asserted so the control is not vacuous: under Any
    // the same agent answer is admitted.
    assert_eq!(
        admit(&request, agent_allow(), HumanRequirement::Any),
        Verdict::Allow,
        "the requirement, not the answer, is what refuses"
    );
    assert_eq!(
        admit(&request, human_allow(), HumanRequirement::Human),
        Verdict::Allow,
        "a human answer passes the same requirement"
    );
}

/// A refused agent GRANT leaves no standing window in force: not in memory, and
/// not in the project's persisted window. Under a human-required policy the
/// immediate call is refused AND the next call to the same target is refused
/// too, across a fresh session that would honour a persisted window.
#[test]
fn a_refused_agent_grant_is_not_put_in_force() {
    let dir = workdir("refused-grant");
    std::fs::create_dir_all(dir.0.join(".intent")).unwrap();
    // The project offers a window, so the persisted path is exercised: a grant
    // that is wrongly put in force lands in this file and covers the next session.
    std::fs::write(
        dir.0.join(".intent/config.toml"),
        "[permissions.grants]\nttl = 30\n",
    )
    .unwrap();
    let config = || std::fs::read_to_string(dir.0.join(".intent/config.toml")).unwrap_or_default();

    let mut host = open_host(&dir, ApprovalMode::Guarded);
    host.set_require_human(true);
    host.submit_verdict_for_call_as(
        OperatorVerdict::Grant {
            window: GrantWindow::new("write secret.txt", 5).expect("a non-zero window"),
        },
        "call_w",
        AnsweredBy::agent(AnswerSurface::AgentTool),
    );
    {
        let mut operator = host.operator();
        let refused = dispatch_gated(&mut host, &write_call(), 1, &mut operator).unwrap();
        assert!(
            !refused.ok,
            "an agent grant is refused where a human is required"
        );
        let reason = refused.error.unwrap_or_default();
        assert!(reason.contains("requires a human approval"), "{reason}");
    }
    assert!(
        host.grants().is_empty(),
        "a refused grant is not a standing window: {:?}",
        host.grants()
    );
    assert!(
        !config().contains("windows"),
        "a refused grant writes no window: {}",
        config()
    );

    // The same target, next call: no window covers it, so it asks again and
    // nothing is queued - refused.
    {
        let mut operator = host.operator();
        let later = dispatch_gated(&mut host, &write_call(), 2, &mut operator).unwrap();
        assert!(
            !later.ok,
            "a refused agent grant must not authorize a later call: {:?}",
            later.error
        );
    }

    // A human grant IS put in force and persisted; a fresh session honours the
    // window from the file without asking. This is the positive half: the check
    // above refuses the agent, not every grant.
    host.submit_verdict_for_call_as(
        OperatorVerdict::Grant {
            window: GrantWindow::new("write secret.txt", 5).expect("a non-zero window"),
        },
        "call_w",
        AnsweredBy::human(AnswerSurface::OperatorChannel),
    );
    {
        let mut operator = host.operator();
        let granted = dispatch_gated(&mut host, &write_call(), 3, &mut operator).unwrap();
        assert!(granted.ok, "{:?}", granted.error);
    }
    assert!(
        config().contains("windows") && config().contains("expires_at"),
        "the human grant is persisted: {}",
        config()
    );
    drop(host);

    // A fresh session reads the persisted window from the project config.
    let mut reopened = telos_agent::SessionHost::reopen(
        &dir.0.join("events.jsonl"),
        &dir.0,
        telos_agent::approvals::NamedMode::new(Some(ApprovalMode::Guarded)),
        Toolset::Coding,
        Box::new(telos_core::clock::OsClock::new()),
    )
    .unwrap();
    let (deployment, authority) = telos_agent::host::stub_deployment(7, "approval-provenance");
    reopened.set_deployment(deployment, authority);
    let mut operator = reopened.operator();
    let from_file = dispatch_gated(&mut reopened, &write_call(), 4, &mut operator).unwrap();
    assert!(
        from_file.ok,
        "a persisted human window covers a later session: {:?}",
        from_file.error
    );
    assert!(
        reopened.pending_request().is_none(),
        "the persisted window answered without a question"
    );
}
