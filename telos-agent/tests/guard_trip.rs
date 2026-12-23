//! G2-T1 — the `Ask` arm at the dispatch seam: `Decision::Ask` appends the
//! `guard_trip` cut-in and blocks on the approver's verdict; nothing executes
//! before that answer.
//!
//! The wire order is asserted, not assumed: `tool_call_requested → guard_trip →
//! approval_denied → tool_result_appended`. The cut-in is on the log BEFORE the
//! verdict is consulted, so an operator reading the record sees the question
//! before the answer decides the call.
//!
//! Containment (`fixed_verdict_cannot_reach_any_arm_but_the_ask`): the
//! approver is consulted on the ask arm only. An always-allow approver
//! therefore cannot authorize a Plan-mode call, an unknown tool, or a
//! read-only call — its entire authority is the `Guarded` + mutating
//! population, which is what G2-T2's `ctrl-w27-guard-allows` gates. This is
//! why `dispatch_asking` is a parameterisation of the one pipeline rather than
//! a second dispatch path.

use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

use telos_agent::approvals::{
    AnswerSurface, AnsweredBy, ApprovalAnswer, ApprovalRequest, Approver, FixedVerdict, Verdict,
};
use telos_agent::seam::{dispatch, dispatch_asking};
use telos_agent::types::{ApprovalMode, Event, EventKind, Host, ToolCall, Toolset};

static N: AtomicU64 = AtomicU64::new(0);

struct Dir(PathBuf);
impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn workdir(label: &str) -> Dir {
    let n = N.fetch_add(1, Ordering::Relaxed);
    let p = std::env::temp_dir().join(format!("intent-g2t1-{label}-{}-{n}", std::process::id()));
    std::fs::create_dir_all(&p).unwrap();
    Dir(p)
}

/// The real `SessionHost`: the durable log is what the wire order is read off,
/// so the assertions below are on the same record the operator sees.
fn host(dir: &Dir, mode: ApprovalMode) -> telos_agent::SessionHost {
    let mut host = telos_agent::SessionHost::open(
        &dir.0.join("events.jsonl"),
        &dir.0,
        "mock/recorded",
        telos_agent::approvals::NamedMode::new(Some(mode)),
        Toolset::Coding,
        "g2t1",
        None,
    )
    .unwrap();
    // INTENT-W44: this suite is about the guard trip, not about deployment authority, so
    // the fixture names a current deployment; without one the seam's authority gate
    // refuses every call before reaching what is under test. The gate's own
    // refusals are covered in `src/seam_tests.rs`.
    let (deployment, authority) = telos_agent::host::stub_deployment(7, "guard-trip-fixture");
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

/// The tags of the dispatched call only. `SessionHost::open` writes
/// `session_started` and `clock_anchor` before the seam runs; both are
/// session-open artifacts, not seam output, so they are filtered by name.
fn seam_tags(events: &[Event]) -> Vec<&str> {
    events
        .iter()
        .map(|e| e.kind.tag())
        .filter(|tag| !matches!(*tag, "session_started" | "clock_anchor"))
        .collect()
}

fn guard_trips(events: &[Event]) -> Vec<&telos_agent::types::GuardTripEvent> {
    events
        .iter()
        .filter_map(|e| match &e.kind {
            EventKind::GuardTrip(g) => Some(g),
            _ => None,
        })
        .collect()
}

/// An approver that records every question it is asked and answers from a
/// fixed verdict. `asked` is the log, so "was the approver consulted at all"
/// is observable — which is what the containment test needs.
struct Recorder {
    asked: Vec<ApprovalRequest>,
    answer: Verdict,
}

impl Recorder {
    fn new(answer: Verdict) -> Self {
        Self {
            asked: Vec::new(),
            answer,
        }
    }
}

impl Approver for Recorder {
    fn verdict(&mut self, request: &ApprovalRequest) -> ApprovalAnswer {
        self.asked.push(request.clone());
        ApprovalAnswer::new(
            self.answer.clone(),
            AnsweredBy::agent(AnswerSurface::Scripted),
        )
    }
}

/// The denied ask: the cut-in is on the log, then the refusal, then the one
/// result — and the filesystem is untouched.
#[test]
fn a_denied_ask_appends_the_cut_in_then_blocks_the_call() {
    let dir = workdir("deny");
    let mut host = host(&dir, ApprovalMode::Guarded);
    let mut approver = Recorder::new(Verdict::Deny("operator refused this write".into()));

    let result = dispatch_asking(&mut host, &write_call(), 7, &mut approver).unwrap();

    assert!(!result.ok, "a denied ask cannot report success");
    assert_eq!(result.call_id, "call_w");
    assert_eq!(result.error.as_deref(), Some("operator refused this write"));
    assert_eq!(
        seam_tags(host.events()),
        vec![
            "tool_call_requested",
            "guard_trip",
            "approval_denied",
            "tool_result_appended"
        ],
        "the cut-in precedes the denial, and exactly one result follows"
    );
    assert!(
        !dir.0.join("secret.txt").exists(),
        "a denied write must not touch the filesystem"
    );

    // the approver was asked exactly once, with the rule the policy fired and
    // the model's own argument value verbatim
    assert_eq!(approver.asked.len(), 1, "one question per asked call");
    let request = &approver.asked[0];
    assert_eq!(request.turn, 7);
    assert_eq!(request.call_id, "call_w");
    assert_eq!(request.name, "write");
    assert_eq!(
        request.args,
        serde_json::json!({"path": "secret.txt", "content": "x"})
    );
    assert!(request.rule.contains("guarded"), "{}", request.rule);
    assert!(request.rule.contains("write"), "{}", request.rule);

    // the cut-in names the rule that fired and the action it blocked
    let trips = guard_trips(host.events());
    assert_eq!(trips.len(), 1, "one cut-in per asked call");
    assert_eq!(
        trips[0].rule, request.rule,
        "the cut-in names the rule asked"
    );
    assert_eq!(trips[0].target, "write secret.txt");
    assert_eq!(
        trips[0].grant_window, None,
        "an unknown grant window is not invented"
    );
    assert!(
        host.events()
            .iter()
            .any(|e| matches!(&e.kind, EventKind::ApprovalDenied(d) if d.call_id == "call_w")),
        "the denial is data on the record"
    );
}

/// The allowed ask: still the cut-in first, still no denial, and the call runs.
#[test]
fn an_allowed_ask_runs_the_call_after_the_cut_in() {
    let dir = workdir("allow");
    let mut host = host(&dir, ApprovalMode::Guarded);
    let mut approver = Recorder::new(Verdict::Allow);

    let result = dispatch_asking(&mut host, &write_call(), 2, &mut approver).unwrap();

    assert!(result.ok, "{:?}", result.error);
    assert_eq!(
        seam_tags(host.events()),
        vec!["tool_call_requested", "guard_trip", "tool_result_appended"],
        "an allowed ask carries the cut-in and no denial"
    );
    assert!(
        dir.0.join("secret.txt").exists(),
        "an allowed write executes"
    );
    assert_eq!(approver.asked.len(), 1);
    assert_eq!(
        guard_trips(host.events()).len(),
        1,
        "the cut-in is unconditional"
    );
}

/// No approver attached is fail-closed: the gated [`dispatch`] denies the ask
/// with the absent approver named, and the cut-in is still on the log. This is
/// the default wiring — the one production path — so it is the arm that holds
/// when no host supplies an approver.
#[test]
fn the_gated_dispatch_denies_an_ask_when_no_approver_is_connected() {
    let dir = workdir("noapprover");
    let mut host = host(&dir, ApprovalMode::Guarded);

    let result = dispatch(&mut host, &write_call(), 1).unwrap();

    assert!(!result.ok);
    let reason = result.error.clone().unwrap_or_default();
    assert!(reason.contains("guarded"), "{reason}");
    assert!(reason.contains("no approver is connected"), "{reason}");
    assert!(reason.contains("--mode sovereign"), "{reason}");
    assert_eq!(
        seam_tags(host.events()),
        vec![
            "tool_call_requested",
            "guard_trip",
            "approval_denied",
            "tool_result_appended"
        ]
    );
    assert!(!dir.0.join("secret.txt").exists());
}

/// Containment of the always-allow handle. `FixedVerdict(Verdict::Allow)` is
/// the strongest approver that can be built, and it still reaches nothing but
/// the ask arm:
///
/// - `Plan` proposes before the approver is consulted (the approver is never
///   asked at all): it appends `plan_proposed` and withholds execution, which
///   no approver verdict can lift;
/// - an unknown tool is rejected by validation before policy, so the approver
///   is never asked;
/// - a read-only call is `Decision::Allow` and never asked about.
///
/// Its authority is exactly `Guarded` + mutating — the population
/// `ctrl-w27-guard-allows` gates in G2-T2 — so an always-allow approver is a
/// wiring decision, not a policy bypass, and it cannot be reached from the
/// gated `dispatch` at all.
#[test]
fn fixed_verdict_cannot_reach_any_arm_but_the_ask() {
    let dir = workdir("contain");
    let mut host = host(&dir, ApprovalMode::Plan);
    let mut allow = FixedVerdict(Verdict::Allow);

    // 1. Plan mode: execution withheld and a plan proposed, approver never asked.
    let planned = ToolCall {
        call_id: "call_p".into(),
        name: "write".into(),
        args: serde_json::json!({"path": "plan.txt", "content": "x"}),
    };
    let result = dispatch_asking(&mut host, &planned, 0, &mut allow).unwrap();
    assert!(
        !result.ok,
        "an always-allow approver cannot authorize Plan mode"
    );
    assert!(
        result
            .error
            .as_deref()
            .unwrap_or_default()
            .contains("plan mode"),
        "{:?}",
        result.error
    );
    assert!(
        !dir.0.join("plan.txt").exists(),
        "Plan mode writes nothing even under an always-allow approver"
    );
    assert_eq!(
        seam_tags(host.events()),
        vec![
            "tool_call_requested",
            "plan_proposed",
            "tool_result_appended"
        ],
        "no guard cut-in and no approver question: Plan proposes, the approver \
         is not on this arm, and nothing was denied"
    );

    // 2. Unknown tool: rejected by validation before policy, approver unasked.
    let unknown = ToolCall {
        call_id: "call_u".into(),
        name: "rm_rf".into(),
        args: serde_json::json!({"path": "/"}),
    };
    let result = dispatch_asking(&mut host, &unknown, 1, &mut allow).unwrap();
    assert!(!result.ok, "an unknown tool is not the approver's to allow");
    assert!(
        result
            .error
            .as_deref()
            .unwrap_or_default()
            .contains("unknown tool"),
        "{:?}",
        result.error
    );
    assert_eq!(
        seam_tags(host.events())
            .into_iter()
            .filter(|tag| *tag == "guard_trip")
            .count(),
        0,
        "no cut-in for an unknown tool"
    );

    // 3. Never-orphan holds across every arm above: one result per request.
    let transcript = telos_agent::transcript::Transcript::from_events(host.events());
    assert!(
        transcript.orphan_violation().is_none(),
        "{:?}",
        transcript.orphan_violation()
    );
}

/// The ask arm keeps the one funnel: every arm appends exactly one
/// `tool_call_requested` and exactly one `tool_result_appended`, whichever
/// pipeline supplied the approver. `dispatch` and `dispatch_asking` differ
/// only in who answers the question.
#[test]
fn both_entry_points_pair_one_request_with_one_result() {
    for (label, asked) in [("gated", false), ("asking", true)] {
        let dir = workdir(label);
        let mut host = host(&dir, ApprovalMode::Guarded);
        let mut approver = Recorder::new(Verdict::Allow);
        let result = if asked {
            let r = dispatch_asking(&mut host, &write_call(), 5, &mut approver).unwrap();
            assert!(r.ok, "{label}: an allowed ask executes, {:?}", r.error);
            r
        } else {
            let r = dispatch(&mut host, &write_call(), 5).unwrap();
            assert!(!r.ok, "{label}: the gated path is fail-closed");
            r
        };
        assert_eq!(result.call_id, "call_w", "{label}");
        let events = host.events();
        let requests = events
            .iter()
            .filter(|e| e.kind.tag() == "tool_call_requested")
            .count();
        let results = events
            .iter()
            .filter(|e| e.kind.tag() == "tool_result_appended")
            .count();
        assert_eq!(requests, 1, "{label}");
        assert_eq!(results, 1, "{label}");
        assert!(
            telos_agent::transcript::Transcript::from_events(events)
                .orphan_violation()
                .is_none(),
            "{label}"
        );
    }
}

/// The grant window is never a constant: with no policy fixing a window the
/// cut-in carries `None` and the surface renders the unknown marker. Driven
/// over the whole registered coding toolset, so the assertion covers every
/// mutating tool the session actually offers rather than one fixture path.
#[test]
fn no_asked_call_invents_a_grant_window() {
    let dir = workdir("window");
    let mut host = host(&dir, ApprovalMode::Guarded);
    let mut approver = Recorder::new(Verdict::Deny("no".into()));

    // `Guarded` + mutating is the only arm that asks, so the asked population
    // is exactly the mutating specs — read-only specs are `Decision::Allow`.
    let asked: Vec<String> = host
        .tool_specs()
        .iter()
        .map(|spec| spec.name.clone())
        .filter(|name| {
            telos_agent::approvals::danger_for(name) == telos_agent::types::Danger::Mutating
        })
        .collect();
    assert!(
        asked.contains(&"write".to_string()),
        "the coding toolset must offer a mutating tool, got {asked:?}"
    );

    for (i, name) in asked.iter().enumerate() {
        let call = ToolCall {
            call_id: format!("call_{i}"),
            name: name.clone(),
            args: serde_json::json!({"path": "a.txt", "command": "true"}),
        };
        let result = dispatch_asking(&mut host, &call, i as u64, &mut approver).unwrap();
        assert!(!result.ok, "{name}: a denied ask cannot report success");
    }

    let trips = guard_trips(host.events());
    assert_eq!(trips.len(), asked.len(), "one cut-in per mutating tool");
    for trip in trips {
        assert_eq!(trip.grant_window, None, "{}", trip.target);
        assert!(trip.rule.contains("guarded"), "{}", trip.rule);
    }
    assert_eq!(
        approver.asked.len(),
        asked.len(),
        "one question per asked call"
    );
}

/// The fixture-free arm: a read-only call under `Guarded` is `Decision::Allow`
/// and is never put to an approver, so an always-allow approver is not even
/// reached on the path it has no business touching.
#[test]
fn a_read_only_call_is_never_put_to_the_approver() {
    let dir = workdir("readonly");
    std::fs::write(dir.0.join("note.txt"), "read me").unwrap();
    let mut host = host(&dir, ApprovalMode::Guarded);
    let mut approver = Recorder::new(Verdict::Deny("no".into()));
    let read = ToolCall {
        call_id: "call_r".into(),
        name: "read".into(),
        args: serde_json::json!({"paths": ["note.txt"]}),
    };

    let result = dispatch_asking(&mut host, &read, 0, &mut approver).unwrap();

    assert!(result.ok, "{:?}", result.error);
    assert!(approver.asked.is_empty(), "a read is never asked about");
    assert!(
        guard_trips(host.events()).is_empty(),
        "no cut-in on a read-only call"
    );
    assert_eq!(
        seam_tags(host.events()),
        vec!["tool_call_requested", "tool_result_appended"]
    );
}

/// Path guard for the containment argument above: this suite drives the real
/// seam, so it needs the coding toolset's asked tools to be registered. If that
/// ever changes the assertions above would fail for the wrong reason; assert
/// the precondition directly.
#[test]
fn the_coding_toolset_carries_the_asked_tools() {
    let dir = workdir("precondition");
    let host = host(&dir, ApprovalMode::Guarded);
    let names: Vec<&str> = host
        .tool_specs()
        .iter()
        .map(|spec| spec.name.as_str())
        .collect();
    for tool in ["read", "write"] {
        assert!(names.contains(&tool), "{tool} missing from {names:?}");
    }
    assert!(
        dir.0.join("events.jsonl").exists(),
        "the durable log the wire order is read off must exist"
    );
}
