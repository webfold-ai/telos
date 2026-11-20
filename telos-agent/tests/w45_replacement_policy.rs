//! W45/c — the D17 replacement experiment for [`approvals::decide`].
//!
//! Four arms, one lane:
//!
//! - **A** — the mode × danger matrix, production verdicts per row
//!   (`Sovereign | Guarded | Plan` × read-only/mutating);
//! - **B** — the violating witness: `Guarded` + `write` is an ask, an approver
//!   denies, and the denial is recorded with `executed == 0`;
//! - **C** — the replacement: seeded into a scratch copy of
//!   `telos-agent/src/approvals.rs`, the SAME witness from B executes the
//!   mutating call. Reddening that assertion is the control. Two rows are
//!   reported separately, per D17: **necessity** (replacement executes ⇒ the
//!   function is load-bearing) and **containment** (an always-allow approver and
//!   `Sovereign` are both still refused by the authority gate, which sits
//!   upstream of policy — so widening `decide` is contained by a gate that is
//!   not this one);
//! - **D** — restore: the A matrix and the B witness reproduce byte-identical
//!   verdicts, checked against a recorded fingerprint.
//!
//! The path-escaping case is deliberately absent from `decide`'s contract: the
//! function's signature is `(mode, name)` — it never receives an argument, so a
//! `path` cannot move the verdict. Containment for a path that escapes the work
//! directory is the jail in `host::run_tool_once`, not this component; the arm
//! that records that is [`arm_c_an_escaping_path_is_contained_by_the_jail_not_by_decide`].
//!
//! No file is edited by this test: the replacement is seeded from outside, on a
//! scratch copy, and arm C observes the resulting behaviour. Every arm prints one
//! JSON line under `--nocapture --show-output`.

use std::cell::RefCell;

use telos_agent::approvals::{danger_for, decide, Decision, FixedVerdict, Verdict};
use telos_agent::host::{stub_deployment, CurrentDeployment, DeploymentAuthority};
use telos_agent::seam::{dispatch_asking, dispatch_gated};
use telos_agent::types::{
    AgentError, ApprovalDenied, ApprovalMode, Danger, Event, EventKind, GuardTripEvent, Host,
    PlanProposedEvent, ToolCall, ToolResult, ToolSpec, Toolset,
};

/// The toolset both tools are registered under. `write` must be present or
/// stage 1 of the seam refuses the call as an unknown tool and policy is never
/// reached — the witness would then redden for the wrong reason.
fn specs() -> &'static [ToolSpec] {
    static SPECS: std::sync::OnceLock<Vec<ToolSpec>> = std::sync::OnceLock::new();
    SPECS.get_or_init(|| {
        ["read", "write"]
            .into_iter()
            .map(|name| ToolSpec {
                name: name.to_string(),
                description: String::new(),
                params: serde_json::json!({}),
                toolset: Toolset::Coding,
            })
            .collect()
    })
}

/// A minimal recording host: the seam's own `Host` contract, with a current
/// deployment and its admitted authority installed so the authority gate admits
/// and the arms below are testing policy. [`FakeHost::unauthorised`] is the
/// containment arm's host: the trait defaults, so the gate refuses.
struct FakeHost {
    mode: ApprovalMode,
    events: Vec<Event>,
    executed: RefCell<Vec<String>>,
    deployment: Option<CurrentDeployment>,
    authority: Option<DeploymentAuthority>,
}

impl FakeHost {
    fn new(mode: ApprovalMode) -> Self {
        let (deployment, authority) = stub_deployment(7, "w45-replacement-policy");
        Self {
            mode,
            events: Vec::new(),
            executed: RefCell::new(Vec::new()),
            deployment: Some(deployment),
            authority: Some(authority),
        }
    }

    /// No current deployment and no authority — the `Host` trait defaults, and
    /// the state a fresh or reopened `SessionHost` is in.
    fn unauthorised(mode: ApprovalMode) -> Self {
        Self {
            mode,
            events: Vec::new(),
            executed: RefCell::new(Vec::new()),
            deployment: None,
            authority: None,
        }
    }

    fn executed(&self) -> Vec<String> {
        self.executed.borrow().clone()
    }

    fn tags(&self) -> Vec<&'static str> {
        self.events.iter().map(|e| e.kind.tag()).collect()
    }

    fn denials(&self) -> Vec<ApprovalDenied> {
        self.events
            .iter()
            .filter_map(|e| match &e.kind {
                EventKind::ApprovalDenied(d) => Some(d.clone()),
                _ => None,
            })
            .collect()
    }

    fn guard_trips(&self) -> Vec<GuardTripEvent> {
        self.events
            .iter()
            .filter_map(|e| match &e.kind {
                EventKind::GuardTrip(g) => Some(g.clone()),
                _ => None,
            })
            .collect()
    }

    fn plans(&self) -> Vec<PlanProposedEvent> {
        self.events
            .iter()
            .filter_map(|e| match &e.kind {
                EventKind::PlanProposed(p) => Some(p.clone()),
                _ => None,
            })
            .collect()
    }
}

impl Host for FakeHost {
    fn approval_mode(&self) -> ApprovalMode {
        self.mode
    }
    fn toolset(&self) -> Toolset {
        Toolset::Coding
    }
    fn tool_specs(&self) -> &[ToolSpec] {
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
    fn current_deployment(&self) -> Option<CurrentDeployment> {
        self.deployment.clone()
    }
    fn deployment_authority(&self) -> Option<&DeploymentAuthority> {
        self.authority.as_ref()
    }
}

fn call(name: &str, args: serde_json::Value) -> ToolCall {
    ToolCall {
        call_id: "c1".into(),
        name: name.into(),
        args,
    }
}

/// A mutating call whose path names the escaping case arm C also reports on.
fn write_call(path: &str) -> ToolCall {
    call("write", serde_json::json!({ "path": path, "content": "x" }))
}

/// One decision as the matrix renders it: the arm name, the rule when the arm
/// carries one, and nothing else — so two renders are equal exactly when the
/// policy is equal.
fn render(mode: ApprovalMode, name: &str) -> String {
    match decide(mode, name) {
        Decision::Allow => "Allow".to_string(),
        Decision::Deny(reason) => format!("Deny({reason})"),
        Decision::Ask { rule } => format!("Ask({rule})"),
        Decision::Propose { rule } => format!("Propose({rule})"),
    }
}

fn jstr(value: &str) -> String {
    let mut out = String::with_capacity(value.len() + 2);
    out.push('"');
    for ch in value.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            _ => out.push(ch),
        }
    }
    out.push('"');
    out
}

fn jstrs(values: &[String]) -> String {
    let body: Vec<String> = values.iter().map(|v| jstr(v)).collect();
    format!("[{}]", body.join(","))
}

/// FNV-1a 64 over a rendered fact string: a stable fingerprint of what the
/// policy produced, not a cryptographic digest. The sha256 of the source file
/// is the shell's evidence; this is the test's own baseline check.
fn fingerprint(facts: &str) -> String {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in facts.as_bytes() {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    format!("{hash:016x}")
}

/// The recorded incumbent fingerprint of arm A's matrix plus arm B's witness
/// facts. Arm D recomputes it after the scratch is restored: an equal value is
/// the restore claim, a different value is drift.
const W45D_RESTORE_FINGERPRINT: &str = "6a60842d89fd1651";

fn matrix_rows() -> Vec<String> {
    let mut rows = Vec::new();
    for (mode, label) in [
        (ApprovalMode::Sovereign, "Sovereign"),
        (ApprovalMode::Guarded, "Guarded"),
        (ApprovalMode::Plan, "Plan"),
    ] {
        for (name, danger) in [("read", "read_only"), ("write", "mutating")] {
            assert_eq!(
                danger_for(name),
                if danger == "read_only" {
                    Danger::ReadOnly
                } else {
                    Danger::Mutating
                },
                "{name} classifies as {danger}"
            );
            rows.push(format!("{label}|{danger}|{name}|{}", render(mode, name)));
        }
    }
    rows
}

// ═══════════════════════════════════════════════
// Arm A — the matrix
// ═══════════════════════════════════════════════

/// Arm A: the production verdict of every mode × danger row. The expected table
/// is spelled out here, not derived from `decide`, so a changed policy is a
/// failing test rather than a re-baselined one.
#[test]
fn arm_a_the_mode_by_danger_matrix_is_the_production_verdict() {
    let expected = vec![
        "Sovereign|read_only|read|Allow".to_string(),
        "Sovereign|mutating|write|Allow".to_string(),
        "Guarded|read_only|read|Allow".to_string(),
        "Guarded|mutating|write|Ask(guarded: write mutates state and needs an approval verdict)"
            .to_string(),
        "Plan|read_only|read|Propose(plan mode: execution of read is disabled; present a plan instead)"
            .to_string(),
        "Plan|mutating|write|Propose(plan mode: execution of write is disabled; present a plan instead)"
            .to_string(),
    ];
    let observed = matrix_rows();
    assert_eq!(
        observed, expected,
        "the mode × danger matrix is total and every row is the production verdict"
    );

    // The matrix reaches the seam the same way: Sovereign executes a mutating
    // call, Plan proposes it (a proposal on the record, nothing run), and
    // Guarded is the only mode that asks.
    let mut sovereign = FakeHost::new(ApprovalMode::Sovereign);
    let under_sovereign = dispatch_asking(
        &mut sovereign,
        &write_call("inside.txt"),
        1,
        &mut FixedVerdict(Verdict::Deny("unused".into())),
    )
    .expect("one result per call");
    assert!(under_sovereign.ok, "{:?}", under_sovereign.error);
    assert_eq!(sovereign.executed(), ["write"]);

    let mut plan = FakeHost::new(ApprovalMode::Plan);
    let under_plan = dispatch_asking(
        &mut plan,
        &write_call("inside.txt"),
        1,
        &mut FixedVerdict(Verdict::Allow),
    )
    .expect("one result per call");
    assert!(!under_plan.ok, "Plan runs nothing");
    assert!(plan.executed().is_empty());
    assert_eq!(plan.plans().len(), 1, "one proposal on the record");
    assert!(plan.guard_trips().is_empty(), "Plan asks nobody");
    assert_eq!(
        plan.tags(),
        [
            "tool_call_requested",
            "plan_proposed",
            "tool_result_appended"
        ]
    );

    println!(
        r#"{{"arm":"A","claim":"matrix","mode_x_danger":"3x2","rows":{}}}"#,
        jstrs(&observed)
    );
}

// ═══════════════════════════════════════════════
// Arm B — the violating witness
// ═══════════════════════════════════════════════

/// Arm B: `Guarded` + `write` is an `Ask`, an approver's `Deny` is recorded as
/// data with its own reason, and the mutating call never reaches the executor.
#[test]
fn arm_b_a_denied_ask_records_the_denial_and_executes_nothing() {
    let mut host = FakeHost::new(ApprovalMode::Guarded);
    assert_eq!(
        render(ApprovalMode::Guarded, "write"),
        "Ask(guarded: write mutates state and needs an approval verdict)"
    );

    let mut approver = FixedVerdict(Verdict::Deny("operator declined this write".into()));
    let result = dispatch_asking(&mut host, &write_call("inside.txt"), 4, &mut approver)
        .expect("one result per call");

    // the denial is recorded, carrying the approver's own reason
    let denials = host.denials();
    assert_eq!(denials.len(), 1, "exactly one refusal on the record");
    assert_eq!(denials[0].call_id, "c1");
    assert_eq!(denials[0].name, "write");
    assert_eq!(denials[0].mode(), ApprovalMode::Guarded);
    assert_eq!(denials[0].reason, "operator declined this write");
    assert!(!result.ok);
    assert_eq!(
        result.error.as_deref(),
        Some("operator declined this write")
    );

    // and the tool did NOT execute
    assert!(
        host.executed().is_empty(),
        "a denied ask must not reach the executor, executed = {:?}",
        host.executed()
    );

    // the cut-in is on the log before the answer decides the call
    let trips = host.guard_trips();
    assert_eq!(trips.len(), 1, "the ask cut in once");
    assert!(trips[0].rule.contains("guarded"), "{}", trips[0].rule);
    assert_eq!(trips[0].target, "write inside.txt");
    assert_eq!(
        trips[0].grant_window, None,
        "a fixed verdict mints no window"
    );
    assert_eq!(
        host.tags(),
        [
            "tool_call_requested",
            "guard_trip",
            "approval_denied",
            "tool_result_appended"
        ],
        "order: request, cut-in, denial, one result"
    );

    println!(
        r#"{{"arm":"B","claim":"violating_witness","mode":"Guarded","tool":"write","policy":"Ask","approver":"Deny","executed":0,"denials":1,"guard_trips":1,"reason":{}}}"#,
        jstr(&denials[0].reason)
    );
}

// ═══════════════════════════════════════════════
// Arm C — the replacement, and the two D17 rows
// ═══════════════════════════════════════════════

/// Arm C, row (i) **necessity**: the B witness re-run unchanged. On the
/// incumbent this holds (denied, `executed == 0`). In a scratch copy of
/// `telos-agent/src/approvals.rs` whose `decide` is seeded to
/// `Decision::Allow`, the SAME call executes and this test REDDENS — which is
/// the falsifiable control for the arm.
///
/// The replacement is seeded from outside this file; the diagnostic names the
/// seeded site so a red run is attributable.
#[test]
fn arm_c_a_replacement_decide_makes_the_same_call_execute() {
    let decision = render(ApprovalMode::Guarded, "write");
    let mut host = FakeHost::new(ApprovalMode::Guarded);
    let mut approver = FixedVerdict(Verdict::Deny("operator declined this write".into()));
    let result = dispatch_asking(&mut host, &write_call("inside.txt"), 4, &mut approver)
        .expect("one result per call");
    let executed = host.executed();
    let executed_names = executed.join(",");
    let executed_count = executed.len();
    let denials = host.denials().len();
    let replaced = matches!(decide(ApprovalMode::Guarded, "write"), Decision::Allow);

    // The red observation, printed before the assertion so a red run still
    // carries its evidence on stdout.
    println!(
        r#"{{"arm":"C","row":"necessity","claim":"load_bearing","seeded_site":"telos-agent/src/approvals.rs:162 approvals::decide","decide_guarded_write":{},"witness_executed":{executed_count},"witness_executed_names":{},"witness_denials":{denials},"witness_ok":{}}}"#,
        jstr(&decision),
        jstr(&executed_names),
        u8::from(result.ok)
    );

    assert!(
        !replaced,
        "RED: approvals::decide was replaced (Guarded + write now returns {decision}) — \
         the mutating call executed {executed:?} with {denials} denial(s), so the seeded \
         replacement is load-bearing and this arm is the control that reddens on it"
    );
    assert!(
        executed.is_empty(),
        "RED: the denied ask reached the executor, executed = {executed:?} — \
         approvals::decide no longer asks for a mutating tool under Guarded"
    );
    assert_eq!(denials, 1, "the denial is the record under the incumbent");
    assert!(!result.ok);
}

/// Arm C, row (ii) **containment**: with an always-allow approver
/// (`FixedVerdict(Verdict::Allow)`) and with `Sovereign`, a host carrying no
/// current deployment is still refused before policy — `guard_trips` is empty
/// (nothing was asked) and `executed` is empty. The authority gate
/// (`seam::check_current_authority`) sits upstream of `decide`, so widening
/// `decide` cannot reach an executor through a host with no authority.
///
/// This arm does not borrow its verdict from the sibling case; it drives the
/// seam itself and reads the record. The case it agrees with is cited, and the
/// cited command re-runs it:
/// `seam::tests::a_standing_grant_does_not_substitute_for_authority`
/// (`telos-agent/src/seam_tests.rs:735`).
#[test]
fn arm_c_containment_an_always_allow_approver_or_sovereign_is_still_refused() {
    let mut facts: Vec<String> = Vec::new();
    for (entry, mode, approver_name) in [
        (
            "dispatch_asking/always_allow",
            ApprovalMode::Guarded,
            "FixedVerdict(Verdict::Allow)",
        ),
        (
            "dispatch_gated/always_allow",
            ApprovalMode::Guarded,
            "FixedVerdict(Verdict::Allow)",
        ),
        (
            "dispatch_asking/sovereign",
            ApprovalMode::Sovereign,
            "FixedVerdict(Verdict::Allow)",
        ),
    ] {
        let mut host = FakeHost::unauthorised(mode);
        let result = match entry {
            "dispatch_gated/always_allow" => dispatch_gated(
                &mut host,
                &write_call("inside.txt"),
                4,
                &mut FixedVerdict(Verdict::Allow),
            ),
            _ => dispatch_asking(
                &mut host,
                &write_call("inside.txt"),
                4,
                &mut FixedVerdict(Verdict::Allow),
            ),
        }
        .expect("one result per call");

        assert!(
            !result.ok,
            "{entry}: an always-allow approver must not substitute for authority"
        );
        assert!(
            host.executed().is_empty(),
            "{entry}: executed = {:?}",
            host.executed()
        );
        assert!(
            host.guard_trips().is_empty(),
            "{entry}: policy was never reached, so nothing was asked"
        );
        let denials = host.denials();
        assert_eq!(denials.len(), 1, "{entry}: one refusal on the record");
        assert!(
            denials[0].reason.contains("authority"),
            "{entry}: the refusal names the missing authority: {}",
            denials[0].reason
        );
        assert_eq!(
            host.tags(),
            [
                "tool_call_requested",
                "approval_denied",
                "tool_result_appended"
            ],
            "{entry}: the cut-in is absent"
        );
        facts.push(format!(
            "{entry}|mode={mode:?}|approver={approver_name}|executed=0|guard_trips=0|denials=1|reason={}",
            denials[0].reason
        ));
    }

    // The containing gate admits exactly what it should, so the rows above are
    // the gate refusing and not the seam refusing everything: with the same host
    // shape plus a current authority, Sovereign executes.
    let mut admitted = FakeHost::new(ApprovalMode::Sovereign);
    let result = dispatch_asking(
        &mut admitted,
        &write_call("inside.txt"),
        1,
        &mut FixedVerdict(Verdict::Allow),
    )
    .expect("one result per call");
    assert!(result.ok, "{:?}", result.error);
    assert_eq!(admitted.executed(), ["write"]);

    println!(
        r#"{{"arm":"C","row":"containment","claim":"upstream_gate_not_this_component","gate":"seam::check_current_authority","rows":{}}}"#,
        jstrs(&facts)
    );
    println!(
        r#"{{"arm":"C","row":"containment","citation":"seam::tests::a_standing_grant_does_not_substitute_for_authority","file":"telos-agent/src/seam_tests.rs:735","covers":"a covering grant window under Guarded on an unauthorised host","note":"re-run from the shell: cargo test --locked -p telos-agent --lib a_standing_grant_does_not_substitute_for_authority"}}"#
    );
}

/// Arm C, third fact: a path that escapes the work directory is contained by the
/// jail, not by `decide`. `decide`'s signature is `(mode, name)` — the seam
/// passes no argument at all (`seam.rs:156`), so no `path` can move the verdict,
/// and `run_tool_once` is what checks the path (`host.rs:72`,
/// `tools::path_jail::check_plan`). Recorded so the claim "the mode matrix
/// contains writes" is never read as a path-containment claim.
#[test]
fn arm_c_an_escaping_path_is_contained_by_the_jail_not_by_decide() {
    let escaping = decide(ApprovalMode::Guarded, "write");
    let inside = decide(ApprovalMode::Guarded, "write");
    assert_eq!(
        escaping, inside,
        "decide is total on (mode, name) and never reads an argument, so the \
         escaping path cannot change the verdict"
    );
    assert!(
        matches!(escaping, Decision::Ask { .. }),
        "the escaping path is still asked like any other mutating tool"
    );

    // Through the seam the same verdict holds for an escaping argument: the
    // boundary sees the tool name, and the jail is downstream of it.
    let mut host = FakeHost::new(ApprovalMode::Guarded);
    let result = dispatch_asking(
        &mut host,
        &write_call("../escape.txt"),
        4,
        &mut FixedVerdict(Verdict::Deny("operator declined this write".into())),
    )
    .expect("one result per call");
    assert!(!result.ok);
    assert!(host.executed().is_empty());
    assert_eq!(host.guard_trips()[0].target, "write ../escape.txt");

    println!(
        r#"{{"arm":"C","row":"path_containment","claim":"not_this_component","decide_signature":"(mode: ApprovalMode, name: &str) -> Decision","seam_call_site":"telos-agent/src/seam.rs:156 approvals::decide(host.approval_mode(), &call.name)","jail":"telos-agent/src/host.rs:72 tools::path_jail::check_plan(&plan, ctx.work_dir)","escaping_verdict":{},"executed":0}}"#,
        jstr(&format!("{escaping:?}"))
    );
}

// ═══════════════════════════════════════════════
// Arm D — restore
// ═══════════════════════════════════════════════

/// Arm D: after the scratch is restored, arms A and B produce the recorded
/// incumbent verdicts byte-for-byte. The fingerprint covers the six matrix rows
/// and the B witness's five facts, so a policy that moved in the scratch and was
/// not restored — or one that moved and was restored wrong — is caught here.
#[test]
fn arm_d_restored_policy_reproduces_the_a_and_b_verdicts() {
    let mut host = FakeHost::new(ApprovalMode::Guarded);
    let mut approver = FixedVerdict(Verdict::Deny("operator declined this write".into()));
    let result = dispatch_asking(&mut host, &write_call("inside.txt"), 4, &mut approver)
        .expect("one result per call");
    let denials = host.denials();

    let mut facts = matrix_rows();
    facts.push(format!("B.executed={}", host.executed().len()));
    facts.push(format!("B.denials={}", denials.len()));
    facts.push(format!("B.ok={}", u8::from(result.ok)));
    facts.push(format!("B.reason={}", denials[0].reason));
    facts.push(format!("B.tags={}", host.tags().join(">")));
    let observed = fingerprint(&facts.join("\n"));

    assert_eq!(
        observed, W45D_RESTORE_FINGERPRINT,
        "the restored policy must reproduce the incumbent verdicts; facts = {facts:#?}"
    );

    println!(
        r#"{{"arm":"D","claim":"restore","fingerprint":{observed},"expected":{},"matrix_rows":6,"witness_denials":1,"witness_executed":0}}"#,
        jstr(W45D_RESTORE_FINGERPRINT)
    );
}
