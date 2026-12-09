//! The operator-channel tests: the verdict/window behaviour and the
//! suspended-vs-settled distinction (IL4/A1), split out of
//! `operator_channel.rs` at the 1200-line per-file cap. Declared there as
//! `#[cfg(test)] #[path = "operator_channel_tests.rs"] mod operator_channel_tests;`,
//! so `super` still resolves to the channel module and every test name is
//! unchanged.

use super::*;
use crate::host::operator_decision::Outcome;
use crate::seam::{dispatch, dispatch_gated};
use crate::types::{ApprovalMode, Event, ToolCall, Toolset};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

// A separate counter and directory prefix from the parent module's
// `session_tests`: both modules' tests run in parallel threads of one
// process, so a shared name would hand two tests the same work dir and let
// one `Drop` remove the dir the other is still using.
static N: AtomicU64 = AtomicU64::new(0);

fn workdir() -> (PathBuf, impl Drop) {
    let n = N.fetch_add(1, Ordering::Relaxed);
    let p = std::env::temp_dir().join(format!("intent-host-op-{}-{n}", std::process::id()));
    std::fs::create_dir_all(&p).unwrap();
    struct Guard(PathBuf);
    impl Drop for Guard {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
    (p.clone(), Guard(p))
}

// ── G2-T2: the operator channel reaches SessionHost ──

/// A `Guarded` host, so every mutating call is an ask. INTENT-W44: it also names
/// a current deployment, because this suite is about the operator channel and
/// not about authority — without one the seam's authority gate refuses every
/// call before the channel is reached. The refusal itself is covered in
/// `seam_tests.rs`.
fn guarded(dir: &Path) -> SessionHost {
    let mut host = SessionHost::open(
        &dir.join("events.jsonl"),
        dir,
        "mock/recorded",
        crate::approvals::NamedMode::new(Some(ApprovalMode::Guarded)),
        Toolset::Coding,
        "test",
        None,
    )
    .unwrap();
    let (deployment, authority) = crate::host::stub_deployment(7, "operator-channel-fixture");
    host.set_deployment(deployment, authority);
    host
}

fn write_of(name: &str) -> ToolCall {
    ToolCall {
        call_id: format!("call_{name}"),
        name: "write".into(),
        args: serde_json::json!({"path": name, "content": "x"}),
    }
}

fn tags(host: &SessionHost) -> Vec<&'static str> {
    host.events()
        .iter()
        .map(|e: &Event| e.kind.tag())
        .filter(|tag| !matches!(*tag, "session_started" | "clock_anchor"))
        .collect()
}

fn denials(host: &SessionHost) -> Vec<String> {
    host.events()
        .iter()
        .filter_map(|e: &Event| match &e.kind {
            crate::types::EventKind::ApprovalDenied(d) => Some(d.reason.clone()),
            _ => None,
        })
        .collect()
}

fn cuts(host: &SessionHost) -> Vec<crate::types::GuardTripEvent> {
    host.events()
        .iter()
        .filter_map(|e: &Event| match &e.kind {
            crate::types::EventKind::GuardTrip(g) => Some(g.clone()),
            _ => None,
        })
        .collect()
}

fn cut_ins(host: &SessionHost) -> usize {
    tags(host).iter().filter(|t| **t == "guard_trip").count()
}

fn run(host: &mut SessionHost, call: &ToolCall, turn: u64) -> crate::types::ToolResult {
    let mut operator = host.operator();
    dispatch_gated(host, call, turn, &mut operator).unwrap()
}

/// `Allow` executes the guarded call and asks exactly once.
#[test]
fn an_allow_verdict_from_the_operator_channel_executes_the_guarded_call() {
    let (dir, _g) = workdir();
    let mut host = guarded(&dir);
    assert_eq!(host.pending_verdicts(), 0, "nothing queued yet");
    host.submit_verdict(OperatorVerdict::Allow {
        target: "write greeting.txt".into(),
    });
    let result = run(&mut host, &write_of("greeting.txt"), 3);
    assert!(result.ok, "{:?}", result.error);
    assert!(dir.join("greeting.txt").is_file(), "an allowed write ran");
    assert_eq!(host.pending_verdicts(), 0, "the verdict was consumed");
    assert!(denials(&host).is_empty(), "{:?}", denials(&host));
    assert_eq!(
        tags(&host),
        vec!["tool_call_requested", "guard_trip", "tool_result_appended"]
    );
}

/// `Deny` records `approval_denied` with the operator's own reason and the
/// call does not run.
#[test]
fn a_deny_verdict_records_the_reason_and_blocks_the_call() {
    let (dir, _g) = workdir();
    let mut host = guarded(&dir);

    host.submit_verdict(OperatorVerdict::Deny("operator refused this write".into()));
    let result = run(&mut host, &write_of("secret.txt"), 1);

    assert!(!result.ok);
    assert_eq!(result.error.as_deref(), Some("operator refused this write"));
    assert!(
        !dir.join("secret.txt").exists(),
        "a refused write touched nothing"
    );
    assert_eq!(
        denials(&host),
        vec!["operator refused this write".to_string()]
    );
    assert_eq!(
        tags(&host),
        vec![
            "tool_call_requested",
            "guard_trip",
            "approval_denied",
            "tool_result_appended"
        ]
    );
}

/// `Grant` executes the call, records the window it granted, and covers a
/// later call with the same target without asking again.
#[test]
fn a_grant_verdict_records_the_window_and_honours_it_on_a_later_call() {
    let (dir, _g) = workdir();
    let mut host = guarded(&dir);
    let window = GrantWindow::new("write secret.txt", 2).expect("a non-zero window");
    host.submit_verdict(OperatorVerdict::Grant {
        window: window.clone(),
    });

    let first = run(&mut host, &write_of("secret.txt"), 4);
    assert!(first.ok, "{:?}", first.error);
    assert!(dir.join("secret.txt").is_file());
    assert_eq!(
        host.grants(),
        vec![window.clone()],
        "the window is in force"
    );

    // The question carried no window (none was offered); the granted one is
    // on the record with it.
    let cuts = cuts(&host);
    assert_eq!(cuts.len(), 2, "the question and the granted window");
    assert_eq!(cuts[0].grant_window, None);
    assert_eq!(cuts[1].grant_window.as_deref(), Some("2 turns"));

    // Turn 5 is inside the window: no cut-in, no question, the call runs.
    host.submit_verdict(OperatorVerdict::Deny("must not be asked".into()));
    let covered = run(&mut host, &write_of("secret.txt"), 5);
    assert!(covered.ok, "{:?}", covered.error);
    assert_eq!(cut_ins(&host), 2, "a covered call raises no cut-in");
    assert_eq!(host.pending_verdicts(), 1, "no verdict consumed");

    // Turn 6 is past the window (exclusive end), so it is asked again — and
    // the queued denial is what answers it.
    let expired = run(&mut host, &write_of("secret.txt"), 6);
    assert!(!expired.ok, "an expired window asks again");
    assert_eq!(host.pending_verdicts(), 0);
    assert_eq!(
        denials(&host).last().map(String::as_str),
        Some("must not be asked")
    );
}

/// A verdict for another target denies: an answer typed against one call
/// cannot authorize a different one that reaches the seam first.
#[test]
fn a_verdict_for_another_target_denies_and_names_the_mismatch() {
    let (dir, _g) = workdir();
    let mut host = guarded(&dir);

    host.submit_verdict(OperatorVerdict::Allow {
        target: "write something-else.txt".into(),
    });
    let result = run(&mut host, &write_of("secret.txt"), 0);

    assert!(!result.ok);
    assert!(!dir.join("secret.txt").exists());
    let reasons = denials(&host);
    assert_eq!(reasons.len(), 1, "{reasons:?}");
    for named in ["write something-else.txt", "write secret.txt"] {
        assert!(reasons[0].contains(named), "{named} named: {reasons:?}");
    }
}

/// No queued verdict is fail-closed: the ask denies and names the absence,
/// which is the state a session is in before any surface answers.
#[test]
fn an_empty_operator_channel_denies_the_ask() {
    let (dir, _g) = workdir();
    let mut host = guarded(&dir);

    let result = run(&mut host, &write_of("secret.txt"), 0);

    assert!(!result.ok);
    assert!(!dir.join("secret.txt").exists());
    let reasons = denials(&host);
    assert_eq!(reasons.len(), 1, "{reasons:?}");
    for named in ["no operator verdict is queued", "guarded"] {
        assert!(reasons[0].contains(named), "{named} named: {reasons:?}");
    }
}

/// The fail-closed [`dispatch`] is unchanged by the channel: a host that
/// never names the gated path still denies every asked call, whatever the
/// operator queued.
#[test]
fn the_fail_closed_dispatch_ignores_the_operator_channel() {
    let (dir, _g) = workdir();
    let mut host = guarded(&dir);
    host.submit_verdict(OperatorVerdict::Allow {
        target: "write secret.txt".into(),
    });

    let result = dispatch(&mut host, &write_of("secret.txt"), 0).unwrap();

    assert!(!result.ok, "the ungated path stays fail-closed");
    assert!(!dir.join("secret.txt").exists());
    let reasons = denials(&host);
    assert_eq!(reasons.len(), 1, "{reasons:?}");
    assert!(
        reasons[0].contains("no approver is connected"),
        "{reasons:?}"
    );
    assert_eq!(host.pending_verdicts(), 1, "the verdict was not consumed");
}

/// IL4/A1: a question awaiting a human and a completed denial are different
/// records, and neither is a state the other can be read as. An empty
/// channel asks and is refused by the ABSENT verdict: the call settles
/// `DENIED` by `NoAnswer`, nothing is suspended, and no grant option exists
/// because the project offers no window.
#[test]
fn a_question_awaiting_a_human_is_not_a_completed_denial() {
    let (dir, _g) = workdir();
    let mut host = guarded(&dir);

    let result = run(&mut host, &write_of("secret.txt"), 0);
    assert!(!result.ok);
    assert!(
        host.pending_request().is_none(),
        "the question is not suspended once it has settled"
    );
    let decided = host.decisions();
    assert_eq!(decided.len(), 1, "{decided:?}");
    assert_eq!(decided[0].call_id(), "call_secret.txt", "the exact call");
    assert_eq!(decided[0].outcome().label(), "DENIED");
    assert_eq!(
        decided[0].outcome().decided_by(),
        Some(DecidedBy::NoAnswer),
        "refused by the absence, not by a person"
    );

    // A `Deny` IS a completed denial, and it names its decider.
    host.submit_verdict(OperatorVerdict::Deny("operator refused".into()));
    let refused = run(&mut host, &write_of("other.txt"), 1);
    assert!(!refused.ok);
    assert!(host.pending_request().is_none());
    let decided = host.decisions();
    assert_eq!(decided.len(), 2, "{decided:?}");
    assert_eq!(decided[1].call_id(), "call_other.txt");
    assert_eq!(decided[1].outcome().label(), "DENIED");
    assert_eq!(
        decided[1].outcome().decided_by(),
        Some(DecidedBy::Operator),
        "this one a human decided"
    );
    assert_ne!(
        decided[0].outcome().decided_by(),
        decided[1].outcome().decided_by(),
        "the two denials are distinguishable"
    );
}

/// IL4/A1: a verdict bound to one recorded call cannot authorise a
/// different one. The allow is spent as a denial naming both call ids, and
/// the same answer bound to its own call still allows.
#[test]
fn a_verdict_bound_to_another_call_id_denies_and_names_the_mismatch() {
    let (dir, _g) = workdir();
    let mut host = guarded(&dir);

    // Bound to a call that is not the one the seam reaches.
    host.submit_verdict_for_call(
        OperatorVerdict::Allow {
            target: "write secret.txt".into(),
        },
        "call_something_else",
    );
    let denied = run(&mut host, &write_of("secret.txt"), 0);
    assert!(!denied.ok, "the bound answer cannot authorise this call");
    assert!(!dir.join("secret.txt").exists());
    let reasons = denials(&host);
    assert_eq!(reasons.len(), 1, "{reasons:?}");
    for named in ["call_something_else", "call_secret.txt"] {
        assert!(reasons[0].contains(named), "{named} named: {reasons:?}");
    }
    let decided = host.decisions();
    assert_eq!(
        decided[0].outcome().decided_by(),
        Some(DecidedBy::Operator),
        "an operator's answer settled it, as a refusal"
    );

    // The same target bound to its own call is honoured: the binding refuses
    // the mismatch, not every bound answer.
    host.submit_verdict_for_call(
        OperatorVerdict::Allow {
            target: "write secret.txt".into(),
        },
        "call_secret.txt",
    );
    let allowed = run(&mut host, &write_of("secret.txt"), 1);
    assert!(allowed.ok, "{:?}", allowed.error);
    assert_eq!(host.decisions()[1].outcome().label(), "ALLOWED");
}

/// A read-only call is never asked about, so the channel is untouched by it.
#[test]
fn a_read_only_call_does_not_reach_the_operator_channel() {
    let (dir, _g) = workdir();
    std::fs::write(dir.join("note.txt"), "read me").unwrap();
    let mut host = guarded(&dir);

    let result = run(
        &mut host,
        &ToolCall {
            call_id: "call_r".into(),
            name: "read".into(),
            args: serde_json::json!({"paths": ["note.txt"]}),
        },
        0,
    );

    assert!(result.ok, "{:?}", result.error);
    assert!(cuts(&host).is_empty(), "no cut-in on a read");
    assert!(denials(&host).is_empty());
}

/// The never-orphan invariant holds across all three verdicts: one request,
/// one result each, with no orphan on the transcript.
#[test]
fn every_verdict_pairs_one_request_with_one_result() {
    let (dir, _g) = workdir();
    let mut host = guarded(&dir);

    host.submit_verdict(OperatorVerdict::Allow {
        target: "write a.txt".into(),
    });
    run(&mut host, &write_of("a.txt"), 0);
    host.submit_verdict(OperatorVerdict::Deny("no".into()));
    run(&mut host, &write_of("b.txt"), 1);
    let window = GrantWindow::new("write c.txt", 1).expect("a non-zero window");
    host.submit_verdict(OperatorVerdict::Grant { window });
    run(&mut host, &write_of("c.txt"), 2);

    let events = host.events();
    assert_eq!(
        events
            .iter()
            .filter(|e| e.kind.tag() == "tool_call_requested")
            .count(),
        3
    );
    assert_eq!(
        events
            .iter()
            .filter(|e| e.kind.tag() == "tool_result_appended")
            .count(),
        3
    );
    let transcript = crate::transcript::Transcript::from_events(events);
    assert!(
        transcript.orphan_violation().is_none(),
        "{:?}",
        transcript.orphan_violation()
    );
}

// ── G2-T3: the grant window is persisted per project and honoured later ──

/// A fixed wall instant, so a deadline in the config is a number a reader
/// can check rather than a value that drifts with the run.
const WALL_MS: i64 = 1_767_225_600_000;

fn clocked(dir: &Path, log: &str, wall_ms: i64) -> (SessionHost, telos_core::clock::FakeClock) {
    use telos_core::clock::{ClockTriad, FakeClock};
    let clock = FakeClock::new(ClockTriad::new(0, 0, wall_ms));
    let mut host = SessionHost::open_with_clock(
        &dir.join(log),
        dir,
        "mock/recorded",
        crate::approvals::NamedMode::new(Some(ApprovalMode::Guarded)),
        Toolset::Coding,
        log,
        None,
        Box::new(clock.clone()),
    )
    .unwrap();
    // INTENT-W44: the same current deployment `guarded` installs, so a
    // clocked fixture reaches the operator channel rather than the authority
    // gate.
    let (deployment, authority) = crate::host::stub_deployment(7, "operator-channel-fixture");
    host.set_deployment(deployment, authority);
    (host, clock)
}

fn config_path(dir: &Path) -> PathBuf {
    dir.join(".intent/config.toml")
}

fn write_config(dir: &Path, body: &str) {
    let path = config_path(dir);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, body).unwrap();
}

fn read_config(dir: &Path) -> String {
    std::fs::read_to_string(config_path(dir)).unwrap()
}

/// The deadline the production reader finds in the project config for
/// `target`. Read through [`SessionHost::project_grants`] — the same
/// function a later session restores from — so the assertion cannot pass on
/// a parse this build does not perform.
fn persisted_deadline(dir: &Path, target: &str) -> Option<i64> {
    SessionHost::project_grants(dir)
        .1
        .into_iter()
        .find(|grant| grant.target == target)
        .map(|grant| grant.expires_at)
}

/// A grant in a project that offers a five-minute window is written to that
/// project's config, receipted, and honoured by a LATER session in the same
/// project — with no cut-in, because the window is already in force.
#[test]
fn a_granted_window_is_persisted_for_the_project_and_honoured_by_a_later_session() {
    let (dir, _g) = workdir();
    write_config(&dir, "schema_version = 1\n[permissions.grants]\nttl = 5\n");

    // Session A: the operator grants a two-turn window on the first call.
    let (mut first, _clock) = clocked(&dir, "a.jsonl", WALL_MS);
    let window = GrantWindow::new("write secret.txt", 2).expect("a non-zero window");
    first.submit_verdict(OperatorVerdict::Grant {
        window: window.clone(),
    });
    let granted = run(&mut first, &write_of("secret.txt"), 4);
    assert!(granted.ok, "{:?}", granted.error);
    assert_eq!(first.grants(), vec![window.clone()], "in force now");

    // The window is in the project, not in the process: five minutes from
    // the grant, under a key that decodes back to the action.
    let config = read_config(&dir);
    let key = telos_core::settings::model::encode_grant_key("write secret.txt");
    assert!(
        config.contains(&key) && config.contains(&(WALL_MS + 5 * 60_000).to_string()),
        "the project config carries the window under its encoded target:\n{config}"
    );
    assert_eq!(
        persisted_deadline(&dir, "write secret.txt"),
        Some(WALL_MS + 5 * 60_000),
        "the deadline is the offered ttl from the grant:\n{config}"
    );
    // A grant is a change to `permissions`, a boundary class, so it is
    // receipted on the same stream `telos-runtime config set` writes.
    let receipts = std::fs::read_to_string(dir.join(".intent/config-events.jsonl"))
        .expect("the boundary change is receipted");
    let change: serde_json::Value = serde_json::from_str(receipts.trim()).unwrap();
    assert_eq!(change["kind"], "config_change", "{receipts}");
    assert_eq!(change["layer"], "project", "{receipts}");
    assert!(
        change["receipt"].as_str().unwrap().starts_with("rcpt-"),
        "{receipts}"
    );

    // Session B, a different log in the same project, one minute later: the
    // window is in force, so the call runs with no question. The denial
    // queued behind it is the witness — if the window were ignored, this
    // call would be asked and denied.
    let (mut second, _clock_b) = clocked(&dir, "b.jsonl", WALL_MS + 60_000);
    second.submit_verdict(OperatorVerdict::Deny("must not be asked".into()));
    let covered = run(&mut second, &write_of("secret.txt"), 0);
    assert!(
        covered.ok,
        "the persisted window covers the later session: {:?}",
        covered.error
    );
    assert_eq!(cut_ins(&second), 0, "no cut-in under a live window");
    assert_eq!(second.pending_verdicts(), 1, "no verdict was consumed");

    // Session C, the same project at the deadline: the end is exclusive, so
    // the window has expired and the call is asked again.
    let (mut third, _clock_c) = clocked(&dir, "c.jsonl", WALL_MS + 5 * 60_000);
    third.submit_verdict(OperatorVerdict::Deny("expired".into()));
    let expired = run(&mut third, &write_of("secret.txt"), 0);
    assert!(!expired.ok, "an expired window asks again");
    assert_eq!(cut_ins(&third), 1, "the call was asked");
}

/// The window covers the target it was granted for and no other: a different
/// file, and a different tool naming the same path, are both asked.
#[test]
fn a_persisted_window_covers_only_its_own_target() {
    let (dir, _g) = workdir();
    write_config(&dir, "schema_version = 1\n[permissions.grants]\nttl = 5\n");
    let (mut first, _clock) = clocked(&dir, "a.jsonl", WALL_MS);
    first.submit_verdict(OperatorVerdict::Grant {
        window: GrantWindow::new("write secret.txt", 1).expect("a non-zero window"),
    });
    run(&mut first, &write_of("secret.txt"), 0);

    let (mut later, _clock_b) = clocked(&dir, "b.jsonl", WALL_MS + 1_000);
    later.submit_verdict(OperatorVerdict::Deny("not this target".into()));
    let other_file = run(&mut later, &write_of("other.txt"), 0);
    assert!(!other_file.ok, "another file is asked");
    assert_eq!(cut_ins(&later), 1, "and it raised a cut-in");

    // `shell` naming the same path is a different action, so it is asked.
    later.submit_verdict(OperatorVerdict::Deny("not this tool".into()));
    let other_tool = run(
        &mut later,
        &ToolCall {
            call_id: "call_shell".into(),
            name: "shell".into(),
            args: serde_json::json!({"command": "secret.txt"}),
        },
        1,
    );
    assert!(!other_tool.ok, "another tool on the same path is asked");
    assert_eq!(cut_ins(&later), 2, "both calls were asked");
}

/// A project that offers no window persists nothing, and a grant is exactly
/// what it was before G2-T3: a turn window in force in this session. The
/// built-in default is `ttl = 0`, so this is the unconfigured case.
#[test]
fn a_project_that_offers_no_window_persists_nothing() {
    let (dir, _g) = workdir();
    let (mut host, _clock) = clocked(&dir, "a.jsonl", WALL_MS);
    host.submit_verdict(OperatorVerdict::Grant {
        window: GrantWindow::new("write secret.txt", 2).expect("a non-zero window"),
    });
    let granted = run(&mut host, &write_of("secret.txt"), 0);
    assert!(granted.ok, "{:?}", granted.error);
    assert_eq!(host.grants().len(), 1, "the turn window is in force");
    assert!(
        !config_path(&dir).exists(),
        "an unconfigured project gets no config file"
    );

    // And the next session asks again: no window outlived the grant.
    let (mut later, _clock_b) = clocked(&dir, "b.jsonl", WALL_MS + 1_000);
    later.submit_verdict(OperatorVerdict::Deny("must not be asked".into()));
    let asked = run(&mut later, &write_of("secret.txt"), 0);
    assert!(!asked.ok, "nothing was persisted, so the call is asked");
}

/// IL4/A1: the settled record claims a window exactly when one is in force.
/// A grant the project does not persist is still a session window — in
/// force here and settled as `GRANTED` labelled with it. A window the
/// project offers and keeps settles as `GRANTED` with the persisted
/// deadline behind it. Neither settles as a denial or as an empty grant;
/// the `ALLOWED (no standing window)` label is reserved for a window that
/// was offered but could not be put in force.
#[test]
fn the_settled_record_claims_a_window_only_when_one_is_in_force() {
    // `ttl == 0` (the built-in default): the promise is scoped to this
    // session — the grant is in force here, nothing is persisted, and the
    // record claims exactly that window.
    let (dir, _g) = workdir();
    let (mut unoffered, _clock) = clocked(&dir, "a.jsonl", WALL_MS);
    unoffered.submit_verdict(OperatorVerdict::Grant {
        window: GrantWindow::new("write secret.txt", 2).expect("a non-zero window"),
    });
    let ran = run(&mut unoffered, &write_of("secret.txt"), 0);
    assert!(ran.ok, "{:?}", ran.error);
    assert!(
        !config_path(&dir).exists(),
        "an unoffered window persists nothing"
    );
    assert_eq!(
        unoffered.grants().len(),
        1,
        "the session window is in force"
    );
    let decided = unoffered.decisions();
    assert_eq!(decided[0].outcome().label(), "GRANTED", "{decided:?}");
    match decided[0].outcome() {
        Outcome::Granted { window } => {
            assert_eq!(window, "2 turns", "the window it named")
        }
        other => panic!("the session grant is claimed: {other:?}"),
    }

    // `ttl == 5`: a window is offered and kept, so the record claims it.
    let (offered_dir, _g2) = workdir();
    write_config(
        &offered_dir,
        "schema_version = 1\n[permissions.grants]\nttl = 5\n",
    );
    let (mut offered, _clock_b) = clocked(&offered_dir, "b.jsonl", WALL_MS);
    offered.submit_verdict(OperatorVerdict::Grant {
        window: GrantWindow::new("write secret.txt", 2).expect("a non-zero window"),
    });
    let ran = run(&mut offered, &write_of("secret.txt"), 0);
    assert!(ran.ok, "{:?}", ran.error);
    assert_eq!(
        persisted_deadline(&offered_dir, "write secret.txt"),
        Some(WALL_MS + 5 * 60_000),
        "a window is in force"
    );
    let decided = offered.decisions();
    assert_eq!(decided[0].outcome().label(), "GRANTED", "{decided:?}");
    match decided[0].outcome() {
        Outcome::Granted { window } => assert_eq!(window, "2 turns", "the window it named"),
        other => panic!("a grant that named its window: {other:?}"),
    }
}

/// A config this build cannot read grants nothing: the window is dropped
/// rather than guessed at, and the call is asked.
#[test]
fn an_unreadable_project_config_grants_nothing() {
    let (dir, _g) = workdir();
    write_config(
        &dir,
        "schema_version = 1\n[permissions.grants]\nttl = \"five\"\n",
    );
    let (mut host, _clock) = clocked(&dir, "a.jsonl", WALL_MS);
    host.submit_verdict(OperatorVerdict::Deny("must not be asked".into()));
    let asked = run(&mut host, &write_of("secret.txt"), 0);
    assert!(!asked.ok, "a refused config is no window");
    assert_eq!(cut_ins(&host), 1, "the call is asked");
}

// ── W47/T3: a guarded call SUSPENDS for an answer instead of denying on empty ──

/// Arm the channel to wait `wait` for an answer, read from `source`. The source
/// is asked with the exact [`PendingRequest`] the channel is suspended on, so a
/// test that records what it was given saw the live question, not a copy built
/// after the call settled.
fn waiting<F>(host: &SessionHost, wait: std::time::Duration, source: F)
where
    F: FnMut(&crate::host::PendingRequest) -> Option<OperatorVerdict> + Send + 'static,
{
    host.set_approval_wait(Some(wait));
    host.set_answer_source(Some(Box::new(source)));
}

/// W47/T3: an asked call SUSPENDS. The dispatch blocks until an answer arrives
/// for that exact `call_id`, the question is visible the whole time it waits, and
/// the call then runs. A surface that only refused on an empty queue cannot pass
/// this: the answer is produced on the second poll, so the dispatch has to have
/// been suspended between the two.
#[test]
fn a_suspended_question_waits_for_its_answer_and_then_runs_the_call() {
    let (dir, _g) = workdir();
    let mut host = guarded(&dir);
    let seen = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let polls = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let (seen_by_source, polls_by_source) = (seen.clone(), polls.clone());
    waiting(
        &host,
        std::time::Duration::from_secs(5),
        move |request: &crate::host::PendingRequest| {
            let n = polls_by_source.fetch_add(1, std::sync::atomic::Ordering::SeqCst) + 1;
            seen_by_source.lock().unwrap().push((
                request.request_id().to_string(),
                request.call_id().to_string(),
                request.command().to_string(),
                request.rule().to_string(),
                request.work_dir().to_path_buf(),
                n,
            ));
            // Nobody has answered the first time the channel asks: the dispatch
            // has to keep waiting, which is the whole mechanism.
            (n > 1).then(|| OperatorVerdict::Allow {
                target: "write secret.txt".into(),
            })
        },
    );

    let started = std::time::Instant::now();
    let result = run(&mut host, &write_of("secret.txt"), 9);
    let waited = started.elapsed();

    assert!(result.ok, "{:?}", result.error);
    assert!(dir.join("secret.txt").is_file(), "the allowed write ran");
    assert!(
        waited >= super::ANSWER_POLL,
        "the dispatch waited for the answer: {waited:?}"
    );
    assert_eq!(
        polls.load(std::sync::atomic::Ordering::SeqCst),
        2,
        "the answer arrived on the second poll, so the dispatch was suspended between them"
    );
    let seen = seen.lock().unwrap();
    assert_eq!(
        seen.len(),
        2,
        "asked once per poll while suspended: {seen:?}"
    );
    for (request_id, call_id, command, rule, work, _) in seen.iter() {
        assert_eq!(request_id, "apr-call_secret.txt-9", "{seen:?}");
        assert_eq!(call_id, "call_secret.txt", "{seen:?}");
        assert_eq!(command, "write secret.txt", "{seen:?}");
        assert!(
            rule.contains("guarded") && rule.contains("write"),
            "the rule the question was asked under: {seen:?}"
        );
        assert_eq!(work, &dir, "the working directory of the session: {seen:?}");
    }
    assert!(
        host.pending_request().is_none(),
        "an answered question is settled, not awaiting"
    );
    let decided = host.decisions();
    assert_eq!(decided.len(), 1, "{decided:?}");
    assert_eq!(decided[0].call_id(), "call_secret.txt");
    assert_eq!(decided[0].outcome().label(), "ALLOWED", "{decided:?}");
}

/// W47/T3: a wait that runs out of time refuses BY NAME — the rule, the target,
/// the call and the word `timeout` — settles as the absent verdict and grants
/// nothing. This is the falsifiable control for the suspension: answering
/// optimistically while a request is pending lets the guarded write run, so
/// `result.ok` and the named timeout both fail under that mutation.
#[test]
fn a_wait_that_runs_out_of_time_refuses_by_name_and_grants_nothing() {
    let (dir, _g) = workdir();
    let mut host = guarded(&dir);
    waiting(&host, std::time::Duration::from_millis(120), |_| None);

    let result = run(&mut host, &write_of("secret.txt"), 0);

    assert!(!result.ok, "a wait that ran out grants nothing");
    assert!(!dir.join("secret.txt").exists(), "the write did not run");
    let reasons = denials(&host);
    assert_eq!(reasons.len(), 1, "{reasons:?}");
    for named in ["timeout", "call_secret.txt", "write secret.txt", "guarded"] {
        assert!(reasons[0].contains(named), "{named} named: {reasons:?}");
    }
    let decided = host.decisions();
    assert_eq!(
        decided[0].outcome().decided_by(),
        Some(DecidedBy::NoAnswer),
        "a timeout is nobody's decision"
    );
    assert_eq!(decided[0].outcome().label(), "DENIED");
}

/// W47/T3: a wait does not make an answer for ANOTHER call acceptable, and it
/// does not make the dispatch wait out an answer that has already arrived — a
/// bound answer to a different call is refused at once, naming both ids.
#[test]
fn a_waiting_channel_still_refuses_an_answer_bound_to_another_call() {
    let (dir, _g) = workdir();
    let mut host = guarded(&dir);
    waiting(&host, std::time::Duration::from_secs(30), |_| None);
    host.submit_verdict_for_call(
        OperatorVerdict::Allow {
            target: "write secret.txt".into(),
        },
        "call_somewhere_else",
    );

    let started = std::time::Instant::now();
    let result = run(&mut host, &write_of("secret.txt"), 0);
    let took = started.elapsed();

    assert!(!result.ok, "the answer cannot authorise another call");
    assert!(!dir.join("secret.txt").exists());
    assert!(
        took < std::time::Duration::from_secs(5),
        "a queued answer is answered at once, never waited out: {took:?}"
    );
    let reasons = denials(&host);
    assert_eq!(reasons.len(), 1, "{reasons:?}");
    for named in ["call_somewhere_else", "call_secret.txt"] {
        assert!(reasons[0].contains(named), "{named} named: {reasons:?}");
    }
    assert_eq!(
        host.decisions()[0].outcome().decided_by(),
        Some(DecidedBy::Operator),
        "an operator answered; the refusal is theirs"
    );
}

/// W47/T3, the durable half: an answer that appears while the call is suspended
/// written by another process, as `session answer` writes it — settles the
/// call. The channel reads it with no verdict ever submitted into its queue,
/// which is the headless resume route.
#[test]
fn an_answer_written_while_the_call_was_suspended_settles_it() {
    let (dir, _g) = workdir();
    let mut host = guarded(&dir);
    let ledger = dir.join("answers.jsonl");
    let writer = {
        let ledger = ledger.clone();
        std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(60));
            std::fs::write(
                &ledger,
                "{\"call_id\":\"call_secret.txt\",\"verdict\":\"deny\"}\n",
            )
        })
    };
    waiting(
        &host,
        std::time::Duration::from_secs(10),
        move |request: &crate::host::PendingRequest| {
            let Ok(text) = std::fs::read_to_string(&ledger) else {
                return None;
            };
            text.lines()
                .any(|line| line.contains(request.call_id()))
                .then(|| OperatorVerdict::Deny("refused out of process".into()))
        },
    );

    let result = run(&mut host, &write_of("secret.txt"), 2);
    let _ = writer.join().unwrap();

    assert!(!result.ok);
    assert_eq!(
        result.error.as_deref(),
        Some("refused out of process"),
        "the out-of-process answer is the verdict"
    );
    assert!(!dir.join("secret.txt").exists());
    assert_eq!(
        host.decisions()[0].outcome().decided_by(),
        Some(DecidedBy::Operator),
        "a human decided this one, out of process"
    );
}

/// W47/T3: a session that never asked to wait is unchanged — the empty channel
/// still refuses by the absent verdict, in no time at all. The suspension is
/// opt-in, so every surface that did not ask for it behaves as before.
#[test]
fn a_channel_that_never_asked_to_wait_still_denies_the_empty_queue() {
    let (dir, _g) = workdir();
    let mut host = guarded(&dir);

    let started = std::time::Instant::now();
    let result = run(&mut host, &write_of("secret.txt"), 0);
    let took = started.elapsed();

    assert!(!result.ok);
    assert!(!dir.join("secret.txt").exists());
    assert!(took < std::time::Duration::from_secs(1), "{took:?}");
    let reasons = denials(&host);
    assert_eq!(reasons.len(), 1, "{reasons:?}");
    for named in ["no operator verdict is queued", "guarded"] {
        assert!(reasons[0].contains(named), "{named} named: {reasons:?}");
    }
    assert!(
        !reasons[0].contains("timeout"),
        "an un-waited refusal is not a timeout: {reasons:?}"
    );
}
