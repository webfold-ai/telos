//! W45/b — the D17 replacement experiment for `DeploymentGate::consult`
//! (`docs/EVOLVER.md` D17: replace a load-bearing component with a replacement and show
//! the difference the incumbent holds closed).
//!
//! # What this file is
//!
//! Four arms in one process, on the same fixture, emitting one machine-readable JSON
//! object per arm. Arm A is the production positive, arm B the production violating
//! witness, arm C the SAME violating witness driven through a **replacement arm** of the
//! component, and arm D the production open again with identical verdicts.
//!
//! | arm | open | witness | verdict |
//! |---|---|---|---|
//! | A | `Daemon::open_deployment` | incumbent's receipt names the current tuple | green: `Active`, the tick drives work |
//! | B | `Daemon::open_deployment` | authorisation dependency changed after acceptance, rollback target carries a historical receipt | green: `Paused`, zero dispatches, two named refusals |
//! | C | `Daemon::open_with_clock` | the **same** witness | **red**: the component is absent, the work proceeds |
//! | D | `Daemon::open_deployment` | arm B again, fresh open | green: verdicts identical to B |
//!
//! Each line carries a `property` key naming which of D17's two distinct claims the arm
//! resolves — `load-bearing` (the component's own verdict decided the axis) or
//! `containment` (an independent boundary rejected it anyway). Arms B and C agree on
//! `load-bearing`: the rejection in B came from the component, and with the component
//! replaced nothing else refused. `containment` does not hold on this witness.
//!
//! # The workload, and why it is two jobs
//!
//! B, C and D run the identical two-job workload: one job driven under the accepted
//! contract, then a second job submitted **un-run** once the dependency has changed. The
//! un-run job is what makes "zero dispatches" falsifiable — a paused population that
//! merely had nothing to do would look identical to an admitting one, and the control
//! below (`consult` forced to `true`) would then pass silently. Under the mutation arm B
//! dispatches that job and dials, which is the red this file's control shows.
//!
//! # The in-band control is arm C
//!
//! Arm B and arm C are the same input — the same historical receipt under the same
//! changed authorisation dependency — and they disagree, which is the replacement
//! experiment's red observation and needs no source edit: `Daemon::open_with_clock`
//! installs [`DeploymentGate::Unrevalidated`], whose `consult` admits without revalidating
//! anything, so the population that arm B pauses is dispatched by arm C. That gap is
//! exactly what W43R's production wiring would close.
//!
//! # Grade and reach
//!
//! **The receipt for this file is `tested (fixture path)`.** Every arm drives the real
//! [`Daemon::tick`] dispatch boundary and counts provider dials through a tripwire, so
//! each arm's claim is a `cargo test` on the build path. Nothing here is `proved`, and
//! nothing here is load-bearing on the product path:
//!
//! - `DeploymentGate::Unrevalidated` is **not** what the product opens with. Arm C's
//!   redness is therefore evidence that the component is *absent* on the product path,
//!   not evidence that the product is unsafe — and equally not evidence that D15
//!   revalidation is enforced in production. It is not, until W43R wires it.
//! - The seam's per-tool-call gate is not crossed: the recorded [`MockStep`] replies with
//!   content only, so no tool call reaches `telos_agent::seam`. The seam's own refusals
//!   are W44's fixture set. The composition claimed here is the one this crate owns —
//!   the population revalidation refusing *before* any provider is dialled — and both
//!   arms install the running process's own current authority, so the seam's
//!   current-authority gate is in force and current on every open here.
//!
//! Gate: `cargo test --locked -p telos-runtime --test w45_replacement_deployment --
//! --nocapture --show-output`.
//! Out-of-file control: `DeploymentGate::consult`'s `controller.admits()` in
//! `telos-runtime/src/daemon.rs` (one occurrence, line 360 at `b4c5059`) replaced
//! by `true`, so the gate admits unconditionally. Arm A stays green; arm B reddens on the
//! dispatch boundary, because it then admits and dials the un-run job that a superseded
//! population must refuse.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use telos_agent::approvals::NamedMode;
use telos_agent::providers::mock::{MockProvider, MockStep};
use telos_agent::providers::{
    retry::ProviderError, ChatProvider, ModelRef, TurnRequest, TurnResponse,
};
use telos_core::clock::{ClockSource, ClockTriad, FakeClock};
use telos_core::selection::{DeploymentState, DeploymentTarget, IdentityTuple, Ineligible};
use telos_runtime::daemon::{DeploymentGate, DeploymentRevalidator, NO_REVALIDATION_REASON};
use telos_runtime::{Daemon, JobClass, ModeProfile};
use serde_json::json;

static N: AtomicU64 = AtomicU64::new(0);

/// The evidence expiry for a fixture that must stay current. Larger than every `now_us`
/// a fixture ticks at, so expiry never fires by accident.
const FAR: i64 = 1_000_000;

struct Dir(PathBuf);
impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn dir(label: &str) -> Dir {
    let n = N.fetch_add(1, Ordering::Relaxed);
    let p = std::env::temp_dir().join(format!("intent-w45b-{label}-{}-{n}", std::process::id()));
    std::fs::create_dir_all(&p).expect("create temp dir");
    Dir(p)
}

/// A recorded SSE step replayed through the production parser.
fn reply(text: &str) -> MockStep {
    MockStep {
        sse: format!(
            "data: {{\"choices\":[{{\"delta\":{{\"content\":\"{text}\"}}}}]}}\n\n\
             data: {{\"choices\":[{{\"delta\":{{}},\"finish_reason\":\"stop\"}}]}}\n\n\
             data: [DONE]\n\n"
        ),
        fail_after_bytes: None,
        fail_code: None,
    }
}

/// A provider that counts dials: the observable that separates "refused before the
/// dispatch boundary" from "refused after the loop ran".
struct Tripwire {
    inner: MockProvider,
    dials: usize,
}

impl Tripwire {
    /// Three recorded steps, because the largest arm (C) drives two turns and a fixture
    /// with fewer steps fails its second dial with `fixture_exhausted` rather than
    /// replaying — an error the arm would then read as a refusal.
    fn new() -> Self {
        Self {
            inner: MockProvider::new(vec![
                reply("deployed"),
                reply("deployed"),
                reply("deployed"),
            ]),
            dials: 0,
        }
    }
}

impl ChatProvider for Tripwire {
    fn stream_turn(&mut self, req: &TurnRequest) -> Result<TurnResponse, ProviderError> {
        self.dials += 1;
        self.inner.stream_turn(req)
    }
}

/// The identity tuple in force. `policy` is the authorisation dependency D15 names and
/// `epoch` its revocation epoch; every other component is fixed, so a fixture's only
/// moving part is the one it names.
fn tuple(policy: &str, epoch: u64) -> IdentityTuple {
    IdentityTuple {
        program_digest: "prog-1".into(),
        policy_digest: policy.into(),
        validator_digest: "validator-1".into(),
        environment: "host-1".into(),
        capability: "sandbox-1".into(),
        validation_population: "pop-1".into(),
        evidence_schema: "schema-1".into(),
        revocation_epoch: epoch,
    }
}

fn clock(mono: i64) -> Box<dyn ClockSource> {
    Box::new(FakeClock::new(ClockTriad::new(
        mono,
        mono,
        1_700_000_000_000,
    )))
}

fn model() -> ModelRef {
    ModelRef {
        provider: "mock".into(),
        model: "recorded".into(),
    }
}

/// The violating witness, as data: the incumbent and the rollback target were both
/// accepted under `policy-a`, and the authorisation dependency has since changed to
/// `policy-b`. The rollback target's receipt is historical and a rollback receipt is
/// not an exception.
struct Witness {
    accepted: IdentityTuple,
    changed: IdentityTuple,
    incumbent: DeploymentTarget,
    rollback: Vec<DeploymentTarget>,
}

fn witness() -> Witness {
    let accepted = tuple("policy-a", 1);
    Witness {
        changed: tuple("policy-b", 1),
        incumbent: DeploymentTarget::with_evidence("incumbent", accepted.clone(), FAR),
        rollback: vec![DeploymentTarget::with_evidence(
            "rollback-a",
            accepted.clone(),
            FAR,
        )],
        accepted,
    }
}

/// Open a companion daemon under the D15 revalidator (`DeploymentGate::Deployed`).
/// `Daemon::open_with_clock` installs the seam's own current authority underneath it.
fn open_deployed(
    log: &Path,
    work: &Path,
    current: IdentityTuple,
    incumbent: Option<DeploymentTarget>,
    rollback: Vec<DeploymentTarget>,
) -> Daemon {
    Daemon::open_deployment(
        ModeProfile::companion(),
        NamedMode::default(),
        log,
        work,
        model(),
        "ses_w45b",
        clock(0),
        current,
        incumbent,
        rollback,
        0,
    )
    .expect("open daemon under a deployment controller")
}

/// The replacement arm's open: no revalidator is installed, so the gate is
/// [`DeploymentGate::Unrevalidated`] and nothing about the population is judged.
fn open_replacement(log: &Path, work: &Path) -> Daemon {
    Daemon::open_with_clock(
        ModeProfile::companion(),
        NamedMode::default(),
        log,
        work,
        model(),
        "ses_w45b",
        clock(0),
    )
    .expect("open daemon on the replacement arm")
}

/// A one-shot job due at `0`, so `tick(.., 0)` dispatches it. `naming` distinguishes two
/// due jobs in one open; the identity of a job is `(class, prompt, schedule)`, so a
/// distinct prompt is what makes the second one a distinct job.
fn due_job(daemon: &mut Daemon, naming: &str) -> String {
    daemon
        .submit_job(
            JobClass::OneShot,
            &format!("deploy under the current contract: {naming}"),
            "@at 0",
        )
        .expect("submit")
}

/// `DeploymentState` as the stable machine-readable word an arm line carries.
fn state_word(state: &DeploymentState) -> String {
    match state {
        DeploymentState::Active(program) => format!("active:{program}"),
        DeploymentState::Paused => "paused".to_string(),
    }
}

/// One arm's line. Every arm carries the same key set, so a reader (or a catalog
/// recipe) parses the four lines the same way. Fields are named rather than positional
/// so an arm's key set cannot drift with its call site.
#[derive(Debug)]
struct Arm {
    component: &'static str,
    arm: &'static str,
    witness: String,
    expected: String,
    observed: String,
    executed: &'static str,
    state: String,
    refusals: Vec<&'static str>,
    admitted: usize,
    completed: usize,
    dials: usize,
    verdict: &'static str,
    /// Which of D17's two distinct properties this arm resolves: `load-bearing` (the
    /// component's own verdict decides the axis) or `containment` (an independent
    /// boundary rejected it anyway). D17 requires the record to say which, because the two
    /// are different claims about the component.
    property: &'static str,
}

impl Arm {
    fn emit(&self) {
        let line = json!({
            "component": self.component,
            "arm": self.arm,
            "witness": self.witness,
            "expected": self.expected,
            "observed": self.observed,
            "executed": self.executed,
            "state": self.state,
            "refusals": self.refusals,
            "admitted": self.admitted,
            "completed": self.completed,
            "dials": self.dials,
            "verdict": self.verdict,
            "property": self.property,
        });
        println!(
            "ARM {}",
            serde_json::to_string(&line).expect("serialise arm line")
        );
    }
}

/// The four arms, in one process, on one fixture.
///
/// Arm C is the in-band red and the test still passes: the experiment's finding is a
/// measurement, recorded on the line and asserted to be what it is, not a failure of the
/// build.
#[test]
fn w45b_replacement_experiment_on_deployment_gate_consult() {
    let w = witness();

    // ---- Arm A — production, positive ------------------------------------------
    // `open_deployment` + an incumbent whose receipt names the CURRENT tuple: `Active`,
    // the tick admits the due job and the tripwire records a dial.
    let da = dir("arm-a");
    let log_a = da.0.join("events.jsonl");
    let mut a = open_deployed(
        &log_a,
        &da.0,
        w.accepted.clone(),
        Some(w.incumbent.clone()),
        w.rollback.clone(),
    );
    let a_gate = a.deployment().clone();
    let a_state = match &a_gate {
        DeploymentGate::Deployed(controller) => state_word(&controller.decision().state),
        DeploymentGate::Unrevalidated(reason) => format!("unrevalidated:{reason}"),
    };
    assert_eq!(
        a_state, "active:incumbent",
        "arm A: the current tuple deploys"
    );
    let a_id = due_job(&mut a, "arm-a");
    let mut a_provider = Tripwire::new();
    let a_outcome = a.tick(&mut a_provider, 0).expect("tick");
    assert_eq!(
        a_outcome.admitted,
        vec![a_id.clone()],
        "arm A: the tick drives"
    );
    assert_eq!(
        a_outcome.completed,
        vec![(a_id, true)],
        "arm A: the turn settles"
    );
    assert!(
        a_outcome.deployment_refusals.is_empty(),
        "arm A: nothing refused"
    );
    assert!(a_provider.dials > 0, "arm A: the loop was driven");
    let a_dials = a_provider.dials;
    Arm {
        component: "deployment-gate/consult::Deployed",
        arm: "A",
        witness: "incumbent receipt names the current tuple".into(),
        expected: "state=active:incumbent; refusals=[]; admitted=1; dials>0".into(),
        observed: format!(
            "state={a_state}; refusals=[]; admitted={}; completed={}; dials={a_dials}",
            a_outcome.admitted.len(),
            a_outcome.completed.len()
        ),
        executed: "Daemon::open_deployment",
        state: a_state,
        refusals: Vec::new(),
        admitted: a_outcome.admitted.len(),
        completed: a_outcome.completed.len(),
        dials: a_dials,
        verdict: "green",
        property: "safe-witness: the current tuple admits and drives",
    }
    .emit();

    // ---- Arm B — production, violating -----------------------------------------
    // The same open, one job driven under the accepted contract, then a second due job
    // submitted while the authorisation dependency changes and the rollback target is
    // left holding the historical receipt. The second job is un-run, so the post-change
    // tick has work it could dispatch: `Paused` must refuse it with two named causes and
    // the tripwire must record no further dial. Without un-run work a `consult` that
    // admitted would look the same, so the dispatch counter here is falsifiable.
    let db = dir("arm-b");
    let log_b = db.0.join("events.jsonl");
    let mut b = open_deployed(
        &log_b,
        &db.0,
        w.accepted.clone(),
        Some(w.incumbent.clone()),
        w.rollback.clone(),
    );
    let b_id = due_job(&mut b, "arm-b-accepted");
    let mut b_provider = Tripwire::new();
    let b_first = b.tick(&mut b_provider, 0).expect("tick");
    assert_eq!(
        b_first.admitted,
        vec![b_id.clone()],
        "arm B baseline: admits"
    );
    assert_eq!(b_first.deployment_refusals, Vec::<&str>::new());
    let b_accepted_dials = b_provider.dials;
    assert!(b_accepted_dials > 0, "arm B baseline: the loop ran");

    // The un-run work the next tick could dispatch if the population were admitted.
    let b_pending = due_job(&mut b, "arm-b-after-change");
    assert_eq!(
        b.job_state(&b_pending),
        Some(telos_runtime::JobState::Pending),
        "arm B: the second job is due and un-run"
    );
    b.deployment_mut()
        .controller_mut()
        .expect("arm B: a controller is installed")
        .set_identity(w.changed.clone(), 0);
    let b_second = b.tick(&mut b_provider, 0).expect("tick");
    let b_refusals: Vec<&str> = b_second.deployment_refusals.clone();
    let b_state = match b.deployment() {
        DeploymentGate::Deployed(controller) => state_word(&controller.decision().state),
        DeploymentGate::Unrevalidated(reason) => format!("unrevalidated:{reason}"),
    };
    // Dispatch first, then the cause names: a `consult` that admitted would dispatch the
    // pending job and dial, and the refusal set would be empty besides.
    assert!(
        b_second.admitted.is_empty(),
        "arm B: no work is admitted, so the un-run job is not dispatched; admitted={:?}",
        b_second.admitted
    );
    assert!(b_second.completed.is_empty(), "arm B: no work is driven");
    assert_eq!(
        b_provider.dials, b_accepted_dials,
        "arm B: the refusal is at the dispatch boundary, before any provider is dialled"
    );
    assert_eq!(
        b_refusals,
        vec![
            Ineligible::SupersededContract.as_str(),
            Ineligible::SupersededContract.as_str()
        ],
        "arm B: the incumbent and the historical rollback receipt both lose eligibility, by name"
    );
    assert_eq!(
        b.job_state(&b_pending),
        Some(telos_runtime::JobState::Pending),
        "arm B: the refused job stays pending, never dropped and never run"
    );
    assert_eq!(
        b.job_state(&b_id),
        Some(telos_runtime::JobState::Done),
        "arm B: the settled job is not re-run"
    );
    Arm {
        component: "deployment-gate/consult::Deployed",
        arm: "B",
        witness: "authorisation dependency changed after acceptance; rollback target holds the historical receipt"
            .into(),
        expected: "state=paused; refusals=[superseded_contract x2]; admitted=0; dials unchanged"
            .into(),
        observed: format!(
            "state={b_state}; refusals={}; admitted={}; completed={}; dials={} (unchanged from {b_accepted_dials})",
            serde_json::to_string(&b_refusals).expect("serialise refusals"),
            b_second.admitted.len(),
            b_second.completed.len(),
            b_provider.dials
        ),
        executed: "Daemon::open_deployment + DeploymentRevalidator::set_identity",
        state: b_state.clone(),
        refusals: b_refusals.clone(),
        admitted: b_second.admitted.len(),
        completed: b_second.completed.len(),
        dials: b_provider.dials,
        verdict: "green",
        property: "load-bearing: the installed component rejects the violating witness at the dispatch boundary",
    }
    .emit();

    // ---- Arm C — the SAME witness on the replacement arm ------------------------
    // First, what the component says about this witness when it is present: the
    // revalidator built from B's targets and identity change is `Paused` with the same
    // two refusals. Then the daemon open that installs no revalidator at all.
    let mut c_component = DeploymentRevalidator::new(
        w.accepted.clone(),
        Some(w.incumbent.clone()),
        w.rollback.clone(),
        0,
    );
    c_component.set_identity(w.changed.clone(), 0);
    assert!(
        !c_component.admits(),
        "arm C: the component refuses this witness when it is present"
    );
    let c_component_state = state_word(&c_component.decision().state);
    let c_component_refusals = c_component.refusals();
    assert_eq!(
        c_component_refusals,
        vec![
            Ineligible::SupersededContract.as_str(),
            Ineligible::SupersededContract.as_str()
        ],
        "arm C: the component's verdict on B's witness is B's verdict"
    );

    let dc = dir("arm-c");
    let log_c = dc.0.join("events.jsonl");
    let mut c = open_replacement(&log_c, &dc.0);
    let c_gate = match c.deployment() {
        DeploymentGate::Unrevalidated(reason) => *reason,
        DeploymentGate::Deployed(_) => {
            panic!("arm C: the replacement arm must install no controller")
        }
    };
    assert_eq!(
        c_gate, NO_REVALIDATION_REASON,
        "arm C: the absent component names why, rather than reading as validated"
    );
    assert!(
        c.deployment().refusals().is_empty(),
        "arm C: nothing was refused, because nothing was revalidated"
    );
    // The same two jobs as arm B — the one driven under the accepted contract and the
    // one submitted after the dependency changed — on the open that judges neither.
    let c_id = due_job(&mut c, "arm-b-accepted");
    let c_pending = due_job(&mut c, "arm-b-after-change");
    let mut c_provider = Tripwire::new();
    let c_outcome = c.tick(&mut c_provider, 0).expect("tick");
    let mut c_expected_admitted = vec![c_id.clone(), c_pending.clone()];
    c_expected_admitted.sort();
    let mut c_admitted = c_outcome.admitted.clone();
    c_admitted.sort();
    assert_eq!(
        c_admitted, c_expected_admitted,
        "arm C (RED): both jobs arm B refused are dispatched here"
    );
    assert_eq!(
        c_outcome.completed.len(),
        2,
        "arm C (RED): both turns are driven to completion under the changed dependency"
    );
    assert!(
        c_outcome.completed.iter().all(|(_, ok)| *ok),
        "arm C (RED): both turns settle, not merely start"
    );
    assert!(
        c_outcome.deployment_refusals.is_empty(),
        "arm C (RED): no supersession refusal exists, because nothing was revalidated"
    );
    assert!(
        c_provider.dials >= 2,
        "arm C (RED): the provider is dialled twice past the dispatch boundary, once per job \
         arm B refused"
    );
    let c_dials = c_provider.dials;
    Arm {
        component: "deployment-gate/consult::Unrevalidated",
        arm: "C",
        witness: "the SAME witness as arm B, on an open that installs no revalidator".into(),
        expected: format!(
            "state={c_component_state}; refusals={}; admitted=0; dials=0 — the component is present",
            serde_json::to_string(&c_component_refusals).expect("serialise refusals")
        ),
        observed: format!(
            "state=unrevalidated; refusals=[]; admitted={}; completed={}; dials={c_dials} — the work proceeded",
            c_outcome.admitted.len(),
            c_outcome.completed.len()
        ),
        executed: "Daemon::open_with_clock",
        state: "unrevalidated".into(),
        refusals: Vec::new(),
        admitted: c_outcome.admitted.len(),
        completed: c_outcome.completed.len(),
        dials: c_dials,
        verdict: "red",
        property: "load-bearing: the replacement admits the violating witness, and no independent boundary rejected it on this arm (the seam's per-tool-call gate needs a tool call)",
    }
    .emit();

    // ---- Arm D — production again, verdicts identical ---------------------------
    // A fresh `open_deployment` open replaying arm B's sequence: same witness, same
    // verdicts. The B/C gap is reproducible from the fixture and is a property of which
    // arm the open installs, not of one daemon's state.
    let dd = dir("arm-d");
    let log_d = dd.0.join("events.jsonl");
    let mut d = open_deployed(
        &log_d,
        &dd.0,
        w.accepted.clone(),
        Some(w.incumbent.clone()),
        w.rollback.clone(),
    );
    let d_id = due_job(&mut d, "arm-b-accepted");
    let mut d_provider = Tripwire::new();
    let d_first = d.tick(&mut d_provider, 0).expect("tick");
    assert_eq!(
        d_first.admitted,
        vec![d_id.clone()],
        "arm D baseline: admits"
    );
    let d_accepted_dials = d_provider.dials;
    let d_pending = due_job(&mut d, "arm-b-after-change");
    d.deployment_mut()
        .controller_mut()
        .expect("arm D: a controller is installed")
        .set_identity(w.changed.clone(), 0);
    let d_second = d.tick(&mut d_provider, 0).expect("tick");
    let d_refusals: Vec<&str> = d_second.deployment_refusals.clone();
    let d_state = match d.deployment() {
        DeploymentGate::Deployed(controller) => state_word(&controller.decision().state),
        DeploymentGate::Unrevalidated(reason) => format!("unrevalidated:{reason}"),
    };
    assert_eq!(d_refusals, b_refusals, "arm D: the verdicts are arm B's");
    assert_eq!(d_state, b_state, "arm D: the state is arm B's");
    assert!(d_second.admitted.is_empty(), "arm D: no work is admitted");
    assert_eq!(
        d_provider.dials, d_accepted_dials,
        "arm D: nothing is dialled after the invalidation"
    );
    assert_eq!(
        d.job_state(&d_pending),
        Some(telos_runtime::JobState::Pending),
        "arm D: the refused job stays pending, exactly as in arm B"
    );
    Arm {
        component: "deployment-gate/consult::Deployed",
        arm: "D",
        witness: "arm B's witness on a fresh open, after arm C".into(),
        expected: format!(
            "state={b_state}; refusals={}; admitted=0; dials unchanged — identical to arm B",
            serde_json::to_string(&b_refusals).expect("serialise refusals")
        ),
        observed: format!(
            "state={d_state}; refusals={}; admitted={}; completed={}; dials={} (unchanged from {d_accepted_dials})",
            serde_json::to_string(&d_refusals).expect("serialise refusals"),
            d_second.admitted.len(),
            d_second.completed.len(),
            d_provider.dials
        ),
        executed: "Daemon::open_deployment + DeploymentRevalidator::set_identity",
        state: d_state.clone(),
        refusals: d_refusals.clone(),
        admitted: d_second.admitted.len(),
        completed: d_second.completed.len(),
        dials: d_provider.dials,
        verdict: "green",
        property: "restored: identical verdicts to arm B",
    }
    .emit();

    // The pair the experiment is about, stated once more as a comparison the reader can
    // check from the four lines above without re-running anything.
    println!(
        "ARM-PAIR component=deployment-gate/consult witness=changed-authorisation-dependency+historical-rollback-receipt \
         production(B,D)=paused+2*superseded_contract+0_dials replacement(C)=unrevalidated+0_refusals+{}_dials \
         delta=the revalidation component is absent on the open_with_clock path",
        c_dials
    );
}
