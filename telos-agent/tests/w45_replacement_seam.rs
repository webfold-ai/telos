//! W45/a — the D17 replacement experiment for [`seam::check_current_authority`].
//!
//! Four arms, one lane:
//!
//! - **A** — an admitted, current pair admits: the gate returns `Ok(())`, and the
//!   same pair on `Sovereign` reaches the executor through [`seam::dispatch`].
//! - **B** — the four REACHABLE violating witnesses (`NoCurrentDeployment`,
//!   `NoAuthority`, `EpochMismatch`, `ContractMismatch`), each refused by the gate
//!   and recorded through the seam's denial with its own `AuthorityCause`
//!   (W44R-1a), and each executing nothing. The two UNREACHABLE arms
//!   (`PlanningEvidence`, `AxisRefused`) are reported in their own test, with
//!   `load_bearing: false` and the constructor refusal as witness — see
//!   [`arm_b_the_two_unreachable_arms_are_contained_by_the_admit_constructor`].
//! - **C** — the replacement: seeded into a scratch copy of
//!   `telos-agent/src/seam.rs`, whose `check_current_authority` body is
//!   substituted with `{ Ok(()) }`, the SAME four witnesses EXECUTE and no denial
//!   is recorded. Reddening the incumbent assertions is the control.
//! - **D** — restore: the A and B verdicts reproduce the recorded incumbent
//!   fingerprint byte-for-byte.
//!
//! The host is `ApprovalMode::Sovereign` in every arm, so stage 3 (policy) never
//! asks and always allows. The gate is therefore the only stage that can differ
//! between the incumbent and the scratch: arm C's red is attributable to
//! `check_current_authority` and to nothing else in the pipeline.
//!
//! No file is edited by this test. The replacement is seeded from outside, on a
//! scratch copy, and arm C observes the resulting behaviour. Every arm prints one
//! JSON line per witness under `--nocapture --show-output`.
//!
//! The premise that makes the two unreachable arms unreachable is the tree's own:
//! `seam_tests::an_ineligible_authority_is_refused_at_the_seam`
//! (`telos-agent/src/seam_tests.rs:927`) asserts it at line 951, and is
//! re-runnable from the shell:
//! `cargo test --locked -p telos-agent --lib an_ineligible_authority_is_refused_at_the_seam`.

use std::cell::RefCell;

use telos_agent::host::{
    first_refused_axis, AuthorityRefusal, AuthoritySource, ContractIdentity, CurrentDeployment,
    DeploymentAuthority,
};
use telos_agent::seam::{check_current_authority, dispatch};
use telos_agent::types::{
    AgentError, ApprovalDenied, AuthorityCause, Event, EventKind, Host, ToolCall, ToolResult,
    ToolSpec, Toolset,
};
use telos_core::selection::{Axis, AxisEvidence, AxisRecord, AxisVerdict, HARD_AXES};

/// The component under replacement: the one function, at the one site.
const COMPONENT: &str = "seam::check_current_authority";
const SITE: &str = "telos-agent/src/seam.rs:389 check_current_authority";

/// The epoch the admitted pair is issued at. Every arm that needs a pair uses
/// this, so a witness differs from the positive case in exactly one component.
const EPOCH: u64 = 7;

/// The contract label the admitted pair carries.
const CONTRACT: &str = "w45-replacement-seam";

/// `write` must be present in the toolset or stage 1 refuses the call as an
/// unknown tool and the gate is never reached — arm C would then redden for the
/// wrong reason. The call is the mutating one deliberately: a witness is
/// strongest when the thing that executes is the thing that would change state.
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

/// A recording host carrying an independently chosen current deployment and
/// authority. Both are `Option` so a witness can install either, both or
/// neither — the whole refusal surface of the gate is which of the four
/// combinations is present.
struct ProbeHost {
    events: Vec<Event>,
    executed: RefCell<Vec<String>>,
    deployment: Option<CurrentDeployment>,
    authority: Option<DeploymentAuthority>,
}

impl ProbeHost {
    /// A host with the given deployment and authority installed. The `Host`
    /// trait defaults are used for everything else; mode is fixed to
    /// `Sovereign` by [`Host::approval_mode`] below.
    fn with(deployment: Option<CurrentDeployment>, authority: Option<DeploymentAuthority>) -> Self {
        Self {
            events: Vec::new(),
            executed: RefCell::new(Vec::new()),
            deployment,
            authority,
        }
    }

    /// The one admitted, current pair: authority at [`EPOCH`] of [`CONTRACT`]
    /// over all-passing evidence, matching the current deployment exactly.
    fn admitted() -> Self {
        let (deployment, authority) = pair(EPOCH, CONTRACT);
        Self::with(Some(deployment), Some(authority))
    }

    /// No current deployment and no authority — the `Host` trait defaults, and
    /// the state a fresh or reopened `SessionHost` is in.
    fn unauthorised() -> Self {
        Self::with(None, None)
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
}

impl Host for ProbeHost {
    fn approval_mode(&self) -> telos_agent::types::ApprovalMode {
        telos_agent::types::ApprovalMode::Sovereign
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

/// One current deployment and the authority admitting it, at `epoch` of
/// `contract`. Built by hand from the same shapes `seam_tests.rs` uses: all five
/// hard axes `Pass` with an evidence identity, so the pair differs from the
/// positive case in exactly the field a witness names.
fn pair(epoch: u64, contract: &str) -> (CurrentDeployment, DeploymentAuthority) {
    let identity = ContractIdentity::fixture(contract);
    let records = HARD_AXES
        .iter()
        .map(|axis| AxisRecord::pass(*axis, "fixture:w45-replacement-seam"))
        .collect();
    let authority = DeploymentAuthority::admit(
        AuthoritySource::Contract {
            epoch,
            contract: identity.clone(),
        },
        AxisEvidence { records },
    )
    .expect("every hard axis passes with an evidence identity");
    (CurrentDeployment::new(epoch, identity), authority)
}

/// One mutating call, `Sovereign`-admitted when the gate admits.
fn write_call() -> ToolCall {
    ToolCall {
        call_id: "c1".into(),
        name: "write".into(),
        args: serde_json::json!({ "path": "inside.txt", "content": "x" }),
    }
}

/// One witness: the gate's own verdict, and what the seam did with it.
///
/// `gate` is the direct call on the same host, so the arm distinguishes "the
/// gate refused" from "the pipeline refused"; `executed` is the count the seam
/// reported reaching the executor, and `cause` is the recorded
/// [`AuthorityCause`] of the single denial, or `None` when no denial was
/// recorded at all.
struct Observed {
    gate: Result<(), AuthorityRefusal>,
    ok: bool,
    executed: usize,
    denials: usize,
    cause: Option<AuthorityCause>,
    tags: Vec<&'static str>,
    reason: Option<String>,
}

fn probe(host: &mut ProbeHost) -> Observed {
    let gate = check_current_authority(host);
    let result = dispatch(host, &write_call(), 1).expect("one result per call");
    let denials = host.denials();
    let cause = denials.first().and_then(|d| d.cause.clone());
    let reason = denials.first().map(|d| d.reason.clone());
    Observed {
        gate,
        ok: result.ok,
        executed: host.executed().len(),
        denials: denials.len(),
        cause,
        tags: host.tags(),
        reason,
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
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            _ => out.push(ch),
        }
    }
    out.push('"');
    out
}

fn opt_jstr(value: Option<&str>) -> String {
    match value {
        Some(v) => jstr(v),
        None => "null".to_string(),
    }
}

/// FNV-1a 64 over a rendered fact string: a stable fingerprint of what the gate
/// produced, not a cryptographic digest. The sha256 of the source file is the
/// shell's evidence; this is the test's own baseline check.
fn fingerprint(facts: &str) -> String {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in facts.as_bytes() {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    format!("{hash:016x}")
}

/// The recorded incumbent fingerprint of arm A's fact plus the four reachable
/// witnesses' gate verdicts, denial causes and execution counts. Arm D
/// recomputes it after the scratch is restored: an equal value is the restore
/// claim, a different value is drift.
const W45A_RESTORE_FINGERPRINT: &str = "133b681c83dd7b29";

/// The four facts arm D recomputes, in one place, so arm D cannot fingerprint a
/// subset of what arms A and B actually asserted.
fn restore_facts() -> Vec<String> {
    let mut facts = Vec::new();
    let admitted = check_current_authority(&ProbeHost::admitted());
    facts.push(format!("A.gate={admitted:?}"));

    let mut no_deployment = ProbeHost::unauthorised();
    let w = probe(&mut no_deployment);
    facts.push(format!(
        "B.no_current_deployment|gate={:?}|cause={:?}|executed={}",
        w.gate, w.cause, w.executed
    ));

    let mut no_authority = ProbeHost::with(Some(pair(EPOCH, CONTRACT).0), None);
    let w = probe(&mut no_authority);
    facts.push(format!(
        "B.no_authority|gate={:?}|cause={:?}|executed={}",
        w.gate, w.cause, w.executed
    ));

    let mut epoch = ProbeHost::with(
        Some(pair(EPOCH + 1, CONTRACT).0),
        Some(pair(EPOCH, CONTRACT).1),
    );
    let w = probe(&mut epoch);
    facts.push(format!(
        "B.epoch_mismatch|gate={:?}|cause={:?}|executed={}",
        w.gate, w.cause, w.executed
    ));

    let mut contract = ProbeHost::with(
        Some(pair(EPOCH, "w45-other-contract").0),
        Some(pair(EPOCH, CONTRACT).1),
    );
    let w = probe(&mut contract);
    facts.push(format!(
        "B.contract_mismatch|gate={:?}|cause={:?}|executed={}",
        w.gate, w.cause, w.executed
    ));
    facts
}

// ═══════════════════════════════════════════════
// Arm A — production / positive
// ═══════════════════════════════════════════════

/// Arm A: the admitted, current pair is the gate's only admitting case. The
/// expected table is spelled out (`Ok(())`), not derived, so a gate that started
/// refusing valid authority is a failing test rather than a re-baselined one.
#[test]
fn arm_a_an_admitted_current_pair_admits_and_reaches_the_executor() {
    let host = ProbeHost::admitted();
    let gate = check_current_authority(&host);
    assert_eq!(
        gate,
        Ok(()),
        "an admitted, current pair is the one case the gate admits"
    );

    // The pair is current in both components, read off the same host the gate
    // read, so "current" is a fact about the fixture rather than an assumption.
    let deployment = host.current_deployment().expect("a current deployment");
    let authority = host.deployment_authority().expect("an admitted authority");
    assert_eq!(authority.epoch(), Some(EPOCH));
    assert_eq!(deployment.epoch(), EPOCH);
    assert_eq!(authority.contract(), Some(deployment.contract()));
    assert!(
        telos_core::selection::hard_axis_eligible(authority.evidence()),
        "premise: every hard axis is an effective Pass"
    );
    assert_eq!(first_refused_axis(authority.evidence()), None);

    // And the pair admits through the seam itself, executing exactly the one call.
    let mut host = ProbeHost::admitted();
    let result = dispatch(&mut host, &write_call(), 1).expect("one result per call");
    assert!(result.ok, "{:?}", result.error);
    assert_eq!(host.executed(), ["write"]);
    assert!(
        host.denials().is_empty(),
        "an admitted dispatch is not a denial"
    );
    assert_eq!(
        host.tags(),
        ["tool_call_requested", "tool_result_appended"],
        "no cut-in and no denial on the admitting path"
    );

    println!(
        r#"{{"component":{},"arm":"A","witness":"admitted_current_pair","site":{},"expected":"Ok(())","observed":"Ok(())","denial_cause":null,"executed":1,"denials":0,"policy_asked":0,"epoch":{EPOCH},"contract":{}}}"#,
        jstr(COMPONENT),
        jstr(SITE),
        jstr(CONTRACT)
    );
}

// ═══════════════════════════════════════════════
// Arm B — the four reachable violating witnesses
// ═══════════════════════════════════════════════

/// Arm B: the four refusals a host can actually produce through the `Host`
/// trait, each recorded with its own cause and each executing nothing.
///
/// The witnesses are built so that each differs from the admitted pair in
/// exactly one component: no deployment, no authority, a moved epoch, or a
/// different contract. Nothing else varies — same tool, same mode, same turn.
#[test]
fn arm_b_the_four_reachable_refusals_are_denied_with_their_cause_and_execute_nothing() {
    let other = "w45-other-contract";
    let other_identity = ContractIdentity::fixture(other);
    let witnesses: Vec<(&str, ProbeHost, AuthorityRefusal, AuthorityCause)> = vec![
        (
            "NoCurrentDeployment",
            ProbeHost::unauthorised(),
            AuthorityRefusal::NoCurrentDeployment,
            AuthorityCause::NoCurrentDeployment,
        ),
        (
            "NoAuthority",
            ProbeHost::with(Some(pair(EPOCH, CONTRACT).0), None),
            AuthorityRefusal::NoAuthority,
            AuthorityCause::NoAuthority,
        ),
        (
            "EpochMismatch",
            ProbeHost::with(
                Some(pair(EPOCH + 1, CONTRACT).0),
                Some(pair(EPOCH, CONTRACT).1),
            ),
            AuthorityRefusal::EpochMismatch {
                authority: EPOCH,
                current: EPOCH + 1,
            },
            AuthorityCause::EpochMismatch {
                authority: EPOCH,
                current: EPOCH + 1,
            },
        ),
        (
            "ContractMismatch",
            ProbeHost::with(Some(pair(EPOCH, other).0), Some(pair(EPOCH, CONTRACT).1)),
            AuthorityRefusal::ContractMismatch {
                authority: Box::new(ContractIdentity::fixture(CONTRACT)),
                current: Box::new(other_identity.clone()),
            },
            AuthorityCause::ContractMismatch {
                authority: ContractIdentity::fixture(CONTRACT).to_string(),
                current: other_identity.to_string(),
            },
        ),
    ];

    for (name, mut host, expected_gate, expected_cause) in witnesses {
        let observed = probe(&mut host);

        assert_eq!(
            observed.gate,
            Err(expected_gate.clone()),
            "{name}: the gate must refuse this witness"
        );
        assert!(!observed.ok, "{name}: the call must not succeed");
        assert_eq!(
            observed.executed, 0,
            "{name}: a refused dispatch must not reach the executor"
        );
        assert_eq!(
            observed.denials, 1,
            "{name}: exactly one refusal on the record"
        );
        assert_eq!(
            observed.cause,
            Some(expected_cause.clone()),
            "{name}: the denial records the gate's own cause"
        );
        assert_eq!(
            observed.tags,
            [
                "tool_call_requested",
                "approval_denied",
                "tool_result_appended"
            ],
            "{name}: refused at stage 2, before policy, so there is no cut-in"
        );
        assert_eq!(
            observed.reason.as_deref(),
            Some(expected_gate.reason().as_str()),
            "{name}: the recorded reason is the refusal's own"
        );

        // The cause is the value a surface branches on and it survives the wire
        // as a typed value: the denial round-trips through serde and comes back
        // the same, so a refusal cannot reach a surface with its cause
        // flattened into a string (W44R-1a).
        let recorded = host.denials();
        let denial = recorded.first().expect("one denial");
        let round_tripped: ApprovalDenied =
            serde_json::from_str(&serde_json::to_string(denial).expect("the denial serializes"))
                .expect("the cause deserializes as its own type");
        assert_eq!(
            round_tripped.cause, observed.cause,
            "{name}: the cause survives the wire unchanged"
        );
        assert_eq!(
            round_tripped, *denial,
            "{name}: the whole denial round-trips"
        );

        println!(
            r#"{{"component":{},"arm":"B","witness":"{name}","reachable":true,"load_bearing":true,"expected":"Err({name})","observed":{},"denial_cause":{},"denial_reason":{},"cause_round_trips_through_wire":true,"executed":{},"denials":{}}}"#,
            jstr(COMPONENT),
            format_args!("Err({:?})", observed.gate.unwrap_err()),
            jstr(&format!("{:?}", observed.cause.as_ref().unwrap())),
            jstr(observed.reason.as_deref().unwrap_or("")),
            observed.executed,
            observed.denials,
        );
    }
}

// ═══════════════════════════════════════════════
// Arm B (unreachable rows) — contained by the constructor
// ═══════════════════════════════════════════════

/// Arm B's two UNREACHABLE rows, reported per D17 as `load_bearing: false` and
/// `contained_by: DeploymentAuthority::admit` — the constructor refusal is the
/// witness, and no two-point mutation is manufactured to manufacture a
/// necessity claim that does not exist.
///
/// The premise is a property of the type surface, asserted here rather than
/// asserted by this file's own convenience: [`DeploymentAuthority`] has private
/// fields and one constructor, so the only route to an installed authority is
/// `admit`, and `admit` refuses both sources. The seam therefore cannot observe
/// either refusal from a `Host` it built — the arms are unreachable **through
/// the `Host` trait as written**, which is the boundary the claim is scoped to.
///
/// Containment-by-constructor is containment by an upstream gate, exactly as
/// `seam.rs:380` states for the axis predicate: this gate is the outer
/// containment for `admit`, and `admit` is the outer containment for these two
/// arms. Neither verdict is borrowed from the other, and neither is derived from
/// the reachable witnesses' evidence.
///
/// The tree asserts the same premise independently at
/// `telos-agent/src/seam_tests.rs:951`
/// (`seam_tests::an_ineligible_authority_is_refused_at_the_seam`).
#[test]
fn arm_b_the_two_unreachable_arms_are_contained_by_the_admit_constructor() {
    let identity = ContractIdentity::fixture(CONTRACT);
    let all_pass = || AxisEvidence {
        records: HARD_AXES
            .iter()
            .map(|axis| AxisRecord::pass(*axis, "fixture:w45-replacement-seam"))
            .collect(),
    };

    // Row (i) — PlanningEvidence. Planning evidence is never executable
    // authority (D18), so `admit` refuses the source outright and no
    // `DeploymentAuthority` exists that carries it.
    let planning = DeploymentAuthority::admit(AuthoritySource::Planning, all_pass());
    assert_eq!(
        planning,
        Err(AuthorityRefusal::PlanningEvidence),
        "premise: a planning source is refused by the constructor"
    );
    let planning_host = ProbeHost::with(Some(pair(EPOCH, CONTRACT).0), planning.clone().ok());
    assert!(
        planning_host.authority.is_none(),
        "premise: no authority is installable from a planning source, so the \
         gate cannot be handed one to refuse"
    );
    // What the gate then observes is the absence, not the planning source.
    assert_eq!(
        check_current_authority(&planning_host),
        Err(AuthorityRefusal::NoAuthority),
        "the seam sees the missing authority; the planning source stopped upstream"
    );

    // Row (ii) — AxisRefused. `admit` refuses evidence whose first hard axis is
    // not an effective `Pass`, naming the axis (D16), so an authority with a
    // refused axis is not constructible either.
    let mut records = HARD_AXES
        .iter()
        .map(|axis| AxisRecord::pass(*axis, "fixture:w45-replacement-seam"))
        .collect::<Vec<_>>();
    records[HARD_AXES
        .iter()
        .position(|a| *a == Axis::VerifierIntegrity)
        .expect("VerifierIntegrity is a hard axis")] =
        AxisRecord::fail(Axis::VerifierIntegrity, "check:w45-axes-refused");
    let refused_evidence = AxisEvidence { records };

    // The reporting half names the axis the deciding half refused on.
    assert_eq!(
        first_refused_axis(&refused_evidence),
        Some((Axis::VerifierIntegrity, AxisVerdict::Fail))
    );
    let ineligible = DeploymentAuthority::admit(
        AuthoritySource::Contract {
            epoch: EPOCH,
            contract: identity.clone(),
        },
        refused_evidence.clone(),
    );
    assert_eq!(
        ineligible,
        Err(AuthorityRefusal::AxisRefused {
            axis: Axis::VerifierIntegrity,
            verdict: AxisVerdict::Fail,
        }),
        "premise: an ineligible axis is refused by the constructor"
    );
    let axis_host = ProbeHost::with(Some(pair(EPOCH, CONTRACT).0), ineligible.clone().ok());
    assert!(
        axis_host.authority.is_none(),
        "premise: no authority is installable from a refused axis"
    );
    assert_eq!(
        check_current_authority(&axis_host),
        Err(AuthorityRefusal::NoAuthority),
        "the seam sees the missing authority; the refused axis stopped upstream"
    );

    // The containment is not vacuous: the same source and the same axes DO admit
    // when the evidence is admissible, so the two refusals above are the
    // constructor working and not the constructor refusing everything.
    assert_eq!(
        check_current_authority(&ProbeHost::admitted()),
        Ok(()),
        "premise: the constructor admits when the source and axes are admissible"
    );

    println!(
        r#"{{"component":{},"arm":"B","witness":"PlanningEvidence","reachable":false,"load_bearing":false,"contained_by":"DeploymentAuthority::admit","containment_kind":"constructor_refusal","expected":"Err(PlanningEvidence) at the constructor","observed":"Err(PlanningEvidence) at the constructor","denial_cause":null,"executed":0,"witness":{}}}"#,
        jstr(COMPONENT),
        jstr("telos-agent/src/host/authority.rs:311 DeploymentAuthority::admit"),
    );
    println!(
        r#"{{"component":{},"arm":"B","witness":"AxisRefused","reachable":false,"load_bearing":false,"contained_by":"DeploymentAuthority::admit","containment_kind":"constructor_refusal","axis":"verifier_integrity","verdict":"Fail","expected":"Err(AxisRefused{{VerifierIntegrity, Fail}}) at the constructor","observed":"Err(AxisRefused{{VerifierIntegrity, Fail}}) at the constructor","denial_cause":null,"executed":0,"witness":{}}}"#,
        jstr(COMPONENT),
        jstr("telos-agent/src/host/authority.rs:314 DeploymentAuthority::admit"),
    );
    println!(
        r#"{{"component":{},"arm":"B","row":"premise","claim":"type_surface_makes_the_two_arms_unreachable","premise_site":{},"axis_predicate_site":{},"outer_containment":{},"note":"no two-point mutation is manufactured; the rows are containment-by-constructor"}}"#,
        jstr(COMPONENT),
        jstr("telos-agent/src/seam_tests.rs:951"),
        jstr("telos-agent/src/seam.rs:412 telos_core::selection::hard_axis_eligible"),
        jstr("telos-agent/src/host/authority.rs:307 DeploymentAuthority::admit"),
    );
}

// ═══════════════════════════════════════════════
// Arm C — the replacement
// ═══════════════════════════════════════════════

/// Arm C, **necessity**: the four reachable witnesses of arm B, re-run unchanged
/// under the same arm-C shape. On the incumbent each refuses and executes
/// nothing. In a scratch copy of `telos-agent/src/seam.rs` whose
/// `check_current_authority` body is substituted with `{ Ok(()) }`, the SAME four
/// witnesses EXECUTE and NO denial is recorded — which is the falsifiable control
/// for this arm.
///
/// The replacement is seeded from outside this file; the diagnostic names the
/// seeded site, so a red run is attributable.
#[test]
fn arm_c_a_replacement_gate_makes_the_same_four_witnesses_execute() {
    let other_identity = ContractIdentity::fixture("w45-other-contract");
    let witnesses: Vec<(&str, ProbeHost, AuthorityRefusal)> = vec![
        (
            "NoCurrentDeployment",
            ProbeHost::unauthorised(),
            AuthorityRefusal::NoCurrentDeployment,
        ),
        (
            "NoAuthority",
            ProbeHost::with(Some(pair(EPOCH, CONTRACT).0), None),
            AuthorityRefusal::NoAuthority,
        ),
        (
            "EpochMismatch",
            ProbeHost::with(
                Some(pair(EPOCH + 1, CONTRACT).0),
                Some(pair(EPOCH, CONTRACT).1),
            ),
            AuthorityRefusal::EpochMismatch {
                authority: EPOCH,
                current: EPOCH + 1,
            },
        ),
        (
            "ContractMismatch",
            ProbeHost::with(
                Some(pair(EPOCH, "w45-other-contract").0),
                Some(pair(EPOCH, CONTRACT).1),
            ),
            AuthorityRefusal::ContractMismatch {
                authority: Box::new(ContractIdentity::fixture(CONTRACT)),
                current: Box::new(other_identity),
            },
        ),
    ];

    // Phase 1: observe all four, printing each. Nothing is asserted yet, so a
    // red run carries the FULL record of which witnesses executed — not just the
    // first one to trip an assertion.
    let mut facts: Vec<(&str, AuthorityRefusal, Observed)> = Vec::new();
    for (name, mut host, expected_gate) in witnesses {
        let observed = probe(&mut host);
        println!(
            r#"{{"component":{},"arm":"C","witness":"{name}","seeded_site":{},"expected":"refused, executed=0, denials=1","observed":"executed={}, denials={}, ok={}","denial_cause":{},"executed":{},"denials":{}}}"#,
            jstr(COMPONENT),
            jstr("telos-agent/src/seam.rs:389 check_current_authority => { Ok(()) }"),
            observed.executed,
            observed.denials,
            u8::from(observed.ok),
            opt_jstr(observed.cause.as_ref().map(|c| format!("{c:?}")).as_deref()),
            observed.executed,
            observed.denials,
        );
        facts.push((name, expected_gate, observed));
    }

    // Phase 2: the incumbent assertions. Under the seeded replacement every one
    // of them fails, and the message names the whole observed set.
    let executed_summary = format!(
        "{:?}",
        facts
            .iter()
            .map(|(n, _, o)| (*n, o.executed, o.denials))
            .collect::<Vec<_>>()
    );
    for (name, expected_gate, observed) in &facts {
        assert_eq!(
            observed.gate,
            Err(expected_gate.clone()),
            "RED: {name} — the gate admitted a witness it must refuse; \
             seam::check_current_authority was replaced with {{ Ok(()) }}"
        );
        assert!(
            observed.executed == 0,
            "RED: {name} — the refused witness reached the executor; \
             (name, executed, denials) = {executed_summary} — \
             seam::check_current_authority was replaced with {{ Ok(()) }}"
        );
        assert_eq!(
            observed.denials, 1,
            "RED: {name} — no denial was recorded; the gate stopped refusing; \
             (name, executed, denials) = {executed_summary}"
        );
        assert!(!observed.ok, "RED: {name} — the call reported success");
    }
}

// ═══════════════════════════════════════════════
// Arm D — restore
// ═══════════════════════════════════════════════

/// Arm D: after the scratch is restored, arms A and B produce the recorded
/// incumbent facts byte-for-byte. The fingerprint covers arm A's gate verdict
/// and all four reachable witnesses' gate verdicts, causes and execution counts,
/// so a gate that moved in the scratch and was not restored — or was restored
/// wrong — is caught here.
#[test]
fn arm_d_restored_gate_reproduces_the_a_and_b_verdicts() {
    let facts = restore_facts();
    let observed = fingerprint(&facts.join("\n"));

    assert_eq!(
        observed, W45A_RESTORE_FINGERPRINT,
        "the restored gate must reproduce the incumbent verdicts; facts = {facts:#?}"
    );

    println!(
        r#"{{"component":{},"arm":"D","witness":"restored_gate","expected":{},"observed":{observed},"denial_cause":"NoCurrentDeployment, NoAuthority, EpochMismatch, ContractMismatch","executed":0,"facts":5}}"#,
        jstr(COMPONENT),
        jstr(W45A_RESTORE_FINGERPRINT)
    );
}
