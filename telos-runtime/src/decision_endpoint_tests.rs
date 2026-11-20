use super::*;
use telos_agent::approvals::NamedMode;
use telos_agent::seam::dispatch_gated;
use telos_agent::types::{ToolCall, Toolset};
use std::sync::atomic::{AtomicU64, Ordering};

static N: AtomicU64 = AtomicU64::new(0);

const TOKEN: &str = "daemon-credential";

struct Dir(PathBuf);

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn workdir(label: &str) -> Dir {
    let n = N.fetch_add(1, Ordering::Relaxed);
    let path =
        std::env::temp_dir().join(format!("intent-w03b-t4-{label}-{}-{n}", std::process::id()));
    std::fs::create_dir_all(&path).unwrap();
    Dir(path)
}

/// The real `SessionHost` on a real log: the fold and the channel are read
/// off the record a human would read.
fn host(dir: &Dir, mode: ApprovalMode) -> SessionHost {
    let mut host = SessionHost::open(
        &dir.0.join("events.jsonl"),
        &dir.0,
        "mock/recorded",
        NamedMode::new(Some(mode)),
        Toolset::Coding,
        "w03b-t4",
        None,
    )
    .unwrap();
    // The seam's authority gate (W44) refuses every call before it reaches
    // what is under test, so the fixture names a current deployment. That
    // gate is `telos-agent`'s own coverage.
    let (deployment, authority) = telos_agent::host::stub_deployment(7, "decision-endpoint");
    host.set_deployment(deployment, authority);
    host
}

fn write_call(call_id: &str) -> ToolCall {
    ToolCall {
        call_id: call_id.to_string(),
        name: "write".to_string(),
        args: json!({"path": "secret.txt", "content": "x"}),
    }
}

fn endpoint(dir: &Dir, mode: ApprovalMode) -> DecisionEndpoint {
    DecisionEndpoint::new(Some(TOKEN.to_string()), mode, &dir.0)
}

fn request(decision_id: &str, call_id: &str, choice: Choice) -> DecisionRequest {
    DecisionRequest {
        decision_id: decision_id.to_string(),
        call_id: call_id.to_string(),
        target: None,
        token: TOKEN.to_string(),
        choice,
    }
}

/// Dispatch the asked call once with no answer queued: the seam refuses it
/// by the absent verdict and the record is left owing the decision.
fn ask_without_an_answer(host: &mut SessionHost, call: &ToolCall) {
    let mut operator = host.operator();
    let result = dispatch_gated(host, call, 7, &mut operator).unwrap();
    assert!(!result.ok, "a call with no verdict queued must not run");
}

fn ledger_rows(dir: &Dir) -> Vec<String> {
    std::fs::read_to_string(dir.0.join("decisions.jsonl"))
        .unwrap_or_default()
        .lines()
        .map(str::to_string)
        .collect()
}

/// The control. A decision presented without the daemon's credential is
/// refused by name, and the refusal leaves nothing behind: no ledger row, no
/// queued verdict, and a channel that still owes the question.
#[test]
fn an_unauthorised_decision_is_refused_by_name() {
    let dir = workdir("unauthorised");
    let mut host = host(&dir, ApprovalMode::Guarded);
    ask_without_an_answer(&mut host, &write_call("call_a"));

    let mut unauthorised = request("d-1", "call_a", Choice::AllowOnce);
    unauthorised.token = "not-the-daemons-credential".to_string();
    let refusal = endpoint(&dir, ApprovalMode::Guarded)
        .submit(&host, unauthorised)
        .expect_err("a decision without the daemon's credential must be refused");
    assert_eq!(refusal, Refusal::Unauthorized);
    assert_eq!(refusal.as_str(), "unauthorized");
    assert_eq!(refusal.status(), 401);
    assert!(
        ledger_rows(&dir).is_empty(),
        "a refusal writes no ledger row"
    );
    assert_eq!(host.pending_verdicts(), 0, "a refusal queues no verdict");
    assert!(
        asked(host.events()).is_some(),
        "the record still owes the decision after a refusal"
    );
}

/// The credential check is over the whole string: a prefix of it is not it.
#[test]
fn a_prefix_of_the_credential_is_not_the_credential() {
    let dir = workdir("prefix");
    let mut host = host(&dir, ApprovalMode::Guarded);
    ask_without_an_answer(&mut host, &write_call("call_a"));

    let mut prefix = request("d-1", "call_a", Choice::AllowOnce);
    prefix.token = "daemon-credent".to_string();
    assert_eq!(
        endpoint(&dir, ApprovalMode::Guarded)
            .submit(&host, prefix)
            .expect_err("a prefix of the credential must be refused"),
        Refusal::Unauthorized
    );
    // The credential itself is admitted, so the check is the credential's
    // and not a blanket refusal.
    assert!(endpoint(&dir, ApprovalMode::Guarded)
        .submit(&host, request("d-2", "call_a", Choice::AllowOnce))
        .is_ok());
}

/// An endpoint configured with no credential decides nothing, in every
/// posture and for every choice.
#[test]
fn an_endpoint_with_no_credential_decides_nothing() {
    let dir = workdir("no-credential");
    let mut host = host(&dir, ApprovalMode::Guarded);
    ask_without_an_answer(&mut host, &write_call("call_a"));

    let unconfigured = DecisionEndpoint::new(None, ApprovalMode::Guarded, &dir.0);
    for choice in [
        Choice::AllowOnce,
        Choice::AllowWindow { turns: 3 },
        Choice::Deny {
            reason: "no".to_string(),
        },
    ] {
        assert_eq!(
            unconfigured
                .submit(&host, request("d-1", "call_a", choice))
                .expect_err("no credential decides nothing"),
            Refusal::NoCredential
        );
    }
    assert!(ledger_rows(&dir).is_empty());
    assert_eq!(host.pending_verdicts(), 0);
}

/// The end-to-end leg: the decision the endpoint accepted is the answer the
/// seam consumes, and the call it named runs. One dispatch, one decision,
/// one execution — read off the record and the filesystem.
#[test]
fn an_accepted_decision_runs_the_call_it_names() {
    let dir = workdir("accepted");
    let mut host = host(&dir, ApprovalMode::Guarded);
    let call = write_call("call_a");
    ask_without_an_answer(&mut host, &call);

    let outcome = endpoint(&dir, ApprovalMode::Guarded)
        .submit(&host, request("d-1", "call_a", Choice::AllowOnce))
        .expect("the credential and the record admit this decision");
    assert_eq!(
        outcome,
        Outcome::Accepted {
            decision_id: "d-1".to_string(),
            call_id: "call_a".to_string(),
            choice: Choice::AllowOnce,
        }
    );
    assert_eq!(host.pending_verdicts(), 1, "one verdict is on the channel");

    let mut operator = host.operator();
    let result = dispatch_gated(&mut host, &call, 7, &mut operator).unwrap();
    assert!(result.ok, "the accepted decision must run the call");
    assert!(
        dir.0.join("secret.txt").exists(),
        "the call the decision named must have run"
    );
    assert!(host.pending_request().is_none(), "the question is settled");
}

/// A decision for another call is refused naming both, and nothing is
/// queued: a decision cannot be spent on a call it was not given for.
#[test]
fn a_decision_for_another_call_is_refused_naming_both() {
    let dir = workdir("call-mismatch");
    let mut host = host(&dir, ApprovalMode::Guarded);
    ask_without_an_answer(&mut host, &write_call("call_a"));

    assert_eq!(
        endpoint(&dir, ApprovalMode::Guarded)
            .submit(&host, request("d-1", "call_other", Choice::AllowOnce))
            .expect_err("a decision for another call must be refused"),
        Refusal::CallMismatch {
            named: "call_other".to_string(),
            pending: "call_a".to_string(),
        }
    );
    assert_eq!(host.pending_verdicts(), 0);
    assert!(ledger_rows(&dir).is_empty());
}

/// The target a decision names must be the cut-in's own, and both texts
/// travel with the refusal so a client can see which is which.
#[test]
fn an_allow_for_another_target_is_refused_naming_both() {
    let dir = workdir("target-mismatch");
    let mut host = host(&dir, ApprovalMode::Guarded);
    ask_without_an_answer(&mut host, &write_call("call_a"));

    let mut wrong = request("d-1", "call_a", Choice::AllowOnce);
    wrong.target = Some("write other.txt".to_string());
    assert_eq!(
        endpoint(&dir, ApprovalMode::Guarded)
            .submit(&host, wrong)
            .expect_err("an allow for another target must be refused"),
        Refusal::TargetMismatch {
            named: "write other.txt".to_string(),
            pending: "write secret.txt".to_string(),
        }
    );
    // The cut-in's own target is admitted.
    let mut named = request("d-2", "call_a", Choice::AllowOnce);
    named.target = Some("write secret.txt".to_string());
    assert!(endpoint(&dir, ApprovalMode::Guarded)
        .submit(&host, named)
        .is_ok());
}

/// A zero-turn window grants nothing, so it is refused by name rather than
/// downgraded to an `allow once` the operator did not choose.
#[test]
fn a_zero_turn_window_is_refused() {
    let dir = workdir("window-empty");
    let mut host = host(&dir, ApprovalMode::Guarded);
    ask_without_an_answer(&mut host, &write_call("call_a"));

    assert_eq!(
        endpoint(&dir, ApprovalMode::Guarded)
            .submit(
                &host,
                request("d-1", "call_a", Choice::AllowWindow { turns: 0 })
            )
            .expect_err("a zero-turn window must be refused"),
        Refusal::WindowEmpty
    );
    assert_eq!(host.pending_verdicts(), 0);
}

/// `Sovereign` asks nothing, so the endpoint decides nothing: a decision
/// here would answer a question that was never put.
#[test]
fn sovereign_decides_nothing() {
    let dir = workdir("sovereign");
    let mut host = host(&dir, ApprovalMode::Sovereign);
    let call = write_call("call_a");
    let mut operator = host.operator();
    let result = dispatch_gated(&mut host, &call, 7, &mut operator).unwrap();
    assert!(result.ok, "sovereign runs the call without asking");
    // The posture answers before the record is read, so this is the posture's
    // refusal and not the record's: the record owes nothing at all here.
    assert!(asked(host.events()).is_none());
    assert_eq!(
        endpoint(&dir, ApprovalMode::Sovereign)
            .submit(&host, request("d-1", "call_a", Choice::AllowOnce))
            .expect_err("sovereign has no question to answer"),
        Refusal::NothingToDecide
    );
    assert!(ledger_rows(&dir).is_empty());
}

/// `Plan` executes nothing: an allow is refused by name and a deny is
/// answered, because a refusal is safe in either direction.
#[test]
fn plan_refuses_an_allow_and_answers_a_deny() {
    let dir = workdir("plan");
    let mut host = host(&dir, ApprovalMode::Plan);
    let call = write_call("call_a");
    let mut operator = host.operator();
    let result = dispatch_gated(&mut host, &call, 7, &mut operator).unwrap();
    assert!(!result.ok, "plan mode runs nothing");

    for choice in [Choice::AllowOnce, Choice::AllowWindow { turns: 2 }] {
        assert_eq!(
            endpoint(&dir, ApprovalMode::Plan)
                .submit(&host, request("d-1", "call_a", choice))
                .expect_err("plan executes nothing, so an allow is refused"),
            Refusal::PlanMode
        );
    }
    assert_eq!(host.pending_verdicts(), 0);
    assert!(endpoint(&dir, ApprovalMode::Plan)
        .submit(
            &host,
            request(
                "d-2",
                "call_a",
                Choice::Deny {
                    reason: "plan mode".to_string(),
                },
            ),
        )
        .is_ok());
    assert_eq!(host.pending_verdicts(), 1, "the deny is answered");
}

/// A record that asks nothing owes nothing: a decision with no question to
/// answer is refused by name.
#[test]
fn a_record_with_no_open_question_owes_no_decision() {
    let dir = workdir("no-question");
    let host = host(&dir, ApprovalMode::Guarded);
    assert!(asked(host.events()).is_none());
    assert_eq!(
        endpoint(&dir, ApprovalMode::Guarded)
            .submit(&host, request("d-1", "call_a", Choice::AllowOnce))
            .expect_err("nothing is asked, so nothing is decided"),
        Refusal::NoPendingQuestion
    );
    assert!(ledger_rows(&dir).is_empty());
}

/// The idempotence the brief names: the same id, delivered again, answers
/// with the recorded outcome and puts no second verdict on the channel.
#[test]
fn a_decision_is_idempotent_by_its_id() {
    let dir = workdir("idempotent");
    let mut host = host(&dir, ApprovalMode::Guarded);
    ask_without_an_answer(&mut host, &write_call("call_a"));
    let endpoint = endpoint(&dir, ApprovalMode::Guarded);

    let first = endpoint
        .submit(&host, request("d-1", "call_a", Choice::AllowOnce))
        .unwrap();
    assert!(first.is_accepted());
    let second = endpoint
        .submit(&host, request("d-1", "call_a", Choice::AllowOnce))
        .expect("a redelivery is answered, not refused");
    assert_eq!(
        second,
        Outcome::Duplicate {
            decision_id: "d-1".to_string(),
            call_id: "call_a".to_string(),
            choice: Choice::AllowOnce,
        }
    );
    assert_eq!(
        host.pending_verdicts(),
        1,
        "a redelivery must not queue a second verdict"
    );
    assert_eq!(ledger_rows(&dir).len(), 1, "one id is one ledger row");
}

/// A redelivery is still answered after the question has settled: the id is
/// what makes it idempotent, and the record's state is not consulted again.
#[test]
fn a_redelivery_after_the_question_settled_is_still_a_duplicate() {
    let dir = workdir("idempotent-settled");
    let mut host = host(&dir, ApprovalMode::Guarded);
    let call = write_call("call_a");
    ask_without_an_answer(&mut host, &call);
    let endpoint = endpoint(&dir, ApprovalMode::Guarded);
    endpoint
        .submit(&host, request("d-1", "call_a", Choice::AllowOnce))
        .unwrap();
    let mut operator = host.operator();
    assert!(
        dispatch_gated(&mut host, &call, 7, &mut operator)
            .unwrap()
            .ok
    );
    assert!(asked(host.events()).is_none(), "the question is settled");

    assert!(matches!(
        endpoint.submit(&host, request("d-1", "call_a", Choice::AllowOnce)),
        Ok(Outcome::Duplicate { .. })
    ));
    assert_eq!(host.pending_verdicts(), 0);
}

/// One id is one decision: a second body under it is refused, in either
/// direction, and nothing is queued.
#[test]
fn the_same_id_with_a_different_decision_is_refused() {
    let dir = workdir("conflict");
    let mut host = host(&dir, ApprovalMode::Guarded);
    ask_without_an_answer(&mut host, &write_call("call_a"));
    let endpoint = endpoint(&dir, ApprovalMode::Guarded);
    endpoint
        .submit(&host, request("d-1", "call_a", Choice::AllowOnce))
        .unwrap();

    assert_eq!(
        endpoint
            .submit(
                &host,
                request(
                    "d-1",
                    "call_a",
                    Choice::Deny {
                        reason: "changed my mind".to_string(),
                    },
                ),
            )
            .expect_err("one id is one decision"),
        Refusal::DecisionIdConflict {
            decision_id: "d-1".to_string(),
        }
    );
    assert_eq!(
        endpoint
            .submit(&host, request("d-1", "call_b", Choice::AllowOnce))
            .expect_err("one id is one call"),
        Refusal::DecisionIdConflict {
            decision_id: "d-1".to_string(),
        }
    );
    assert_eq!(host.pending_verdicts(), 1);
    assert_eq!(ledger_rows(&dir).len(), 1);
}

/// The wire shape: the route, the method, the body bound, and a body this
/// build does not read are each refused by their own name, and none of them
/// writes a row.
#[test]
fn the_wire_route_refuses_what_it_must() {
    let dir = workdir("wire");
    let mut host = host(&dir, ApprovalMode::Guarded);
    ask_without_an_answer(&mut host, &write_call("call_a"));
    let endpoint = endpoint(&dir, ApprovalMode::Guarded);
    let body = json!({
        "decision_id": "d-1",
        "call_id": "call_a",
        "token": TOKEN,
        "choice": {"kind": "allow_once"},
    })
    .to_string();

    assert_eq!(
        endpoint
            .respond(&host, "POST", "/decisions", body.as_bytes())
            .0,
        Refusal::NotFound.status()
    );
    assert_eq!(
        endpoint
            .respond(&host, "GET", DECISION_PATH, body.as_bytes())
            .0,
        Refusal::MethodNotAllowed.status()
    );
    let oversized = vec![b'x'; MAX_BODY_BYTES + 1];
    assert_eq!(
        endpoint.respond(&host, "POST", DECISION_PATH, &oversized).0,
        Refusal::BodyTooLarge.status()
    );
    assert!(ledger_rows(&dir).is_empty(), "no wire refusal writes a row");
    assert_eq!(host.pending_verdicts(), 0);

    // A well-formed body over the real route is accepted, and the outcome
    // names the decision so a client can key its record on it.
    let (status, outcome) = endpoint.respond(&host, "POST", DECISION_PATH, body.as_bytes());
    assert_eq!(status, 200);
    assert_eq!(outcome["outcome"], "accepted");
    assert_eq!(outcome["decision_id"], "d-1");
    assert_eq!(outcome["choice"]["kind"], "allow_once");
}

/// A body this build does not read is refused by name: not JSON, an unknown
/// field, a missing field, an empty id, a fourth choice, an id over its
/// bound.
#[test]
fn a_body_this_build_does_not_read_is_refused_by_name() {
    let bodies = [
        "not json",
        r#"{"decision_id":"d-1","call_id":"call_a","token":"t","choice":{"kind":"allow_once"},"extra":1}"#,
        r#"{"call_id":"call_a","token":"t","choice":{"kind":"allow_once"}}"#,
        r#"{"decision_id":"  ","call_id":"call_a","token":"t","choice":{"kind":"allow_once"}}"#,
        r#"{"decision_id":"d-1","call_id":"call_a","token":"t","choice":{"kind":"maybe"}}"#,
        r#"{"decision_id":"d-1","call_id":"call_a","token":"t","choice":{"kind":"allow_window"}}"#,
        r#"{"decision_id":"d-1","call_id":"call_a","token":"t","choice":{"kind":"allow_once","turns":3}}"#,
        r#"{"decision_id":"d-1","call_id":"call_a","token":"t","choice":{"kind":"allow_window","turns":-1}}"#,
        r#"{"decision_id":"d-1","call_id":"call_a","choice":{"kind":"allow_once"}}"#,
    ];
    for body in bodies {
        assert_eq!(
            parse_request(body.as_bytes())
                .err()
                .map(|refusal| refusal.as_str().to_string())
                .as_deref(),
            Some("malformed"),
            "body must be refused as malformed: {body}"
        );
    }
    let long_id = "d".repeat(MAX_ID_BYTES + 1);
    assert_eq!(
        parse_request(
            json!({
                "decision_id": long_id,
                "call_id": "call_a",
                "token": "t",
                "choice": {"kind": "allow_once"},
            })
            .to_string()
            .as_bytes()
        )
        .expect_err("an id over its bound must be refused")
        .as_str(),
        "malformed"
    );
}

/// The trust row this endpoint owes. A boundary crossed in code and absent
/// from `docs/TRUST.md` is a bug (`docs/TRUST.md` §Normative rules), so the
/// row's presence and its two load-bearing words are asserted here.
#[test]
fn the_trust_table_names_this_endpoint() {
    let trust = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../docs/TRUST.md")
        .canonicalize()
        .expect("docs/TRUST.md resolves from the crate");
    let text = std::fs::read_to_string(&trust).unwrap();
    let row = text
        .lines()
        .find(|line| line.contains("decision_endpoint"))
        .unwrap_or_else(|| {
            panic!(
                "docs/TRUST.md carries no row for telos_runtime::decision_endpoint: {}",
                trust.display()
            )
        });
    assert!(
        row.contains("| 21 |"),
        "the decision endpoint is row 21: {row}"
    );
    assert!(
        row.contains("Named trust"),
        "the row states the limit it is graded at: {row}"
    );
}
