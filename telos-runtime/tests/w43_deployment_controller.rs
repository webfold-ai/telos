//! W43 (`docs/EVOLVER.md` D15) — the current-contract deployment controller.
//!
//! Deployment evidence is bound to an identity tuple, and the controller revalidates the
//! incumbent and every replacement/rollback target against the **current** tuple at
//! initialisation, before an activation, on an identity change and on evidence expiry.
//! Eligibility comes from the current tuple alone, so a historical passing receipt is
//! not authority for the present contract, and with no currently valid target the state
//! is `Paused`: the daemon admits nothing, drives nothing, and names the closed-set
//! cause.
//!
//! The dispatch boundary is the daemon's single drain ([`Daemon::tick`]), so every
//! fixture here drives the real one-loop path and counts provider dials: a refusal must
//! produce zero of them.
//!
//! # Relation to the installed W44 seam
//!
//! Every open here installs the running process's own current deployment and authority
//! ([`telos_agent::host::DeploymentController::current`], installed by
//! `Daemon::open_with_clock`), so the seam's own current-authority gate is in force
//! throughout — [`ctrl_d15_expired_evidence_pauses_before_further_work`] and
//! [`ctrl_d15_a_changed_authorisation_dependency_pauses_with_zero_dispatches`] refuse
//! with the seam's authority *current*, which is the non-contradiction this half has to
//! hold: the D15 population gate is a refusal **above** the seam's fail-closed gate, and
//! it can only refuse more.
//!
//! What these fixtures do **not** cross: the seam's per-tool-call gate. A recorded
//! [`MockStep`] replies with content only, so no tool call reaches
//! [`telos_agent::seam`]; the seam's own refusals are W44's fixture set
//! (`telos-agent/src/seam_tests.rs`). The composition claimed here is the one
//! this crate owns — the population revalidation refuses before any provider is dialled —
//! and the other direction (the seam refusing a call the population gate admitted) is
//! covered there.
//!
//! W44R sub-goal 2a adds one characterisation fixture,
//! [`characterisation_a_paused_population_leaves_the_w44_pair_installed_and_current`],
//! which reads the wiring residual as two facts at one instant: on a `Deployed` open
//! whose revalidation is `Paused`, the tick refuses while the host's W44 pair is still
//! installed and current ([`check_current_authority`] is `Ok`). It proves no mechanism
//! and ships no mutation; `clear_deployment` is what would join the two gates, and
//! wiring it into the tick is E9/W43R's owed half.
//!
//! Gate: `cargo test --locked -p telos-runtime --test w43_deployment_controller`.
//! Control: `ctrl_d15_a_changed_authorisation_dependency_pauses_with_zero_dispatches`
//! changes an authorisation dependency after the incumbent was accepted and gives the
//! rollback target a historical passing receipt; both MUST lose eligibility and the
//! tick MUST dispatch nothing. Its mutation is `deployment_ineligibility` comparing the
//! evidence to itself instead of to `current` — historical validation reused — which
//! reddens four of the eight fixtures by name.
//!
//! Equivalence (W46/L1b): `ctrl_d15_decide_deployment_agrees_with_the_recorded_production_rule`
//! re-derives the decision from the recorded pre-refactor body, transcribed below, over an
//! exhaustive grid of evidence presence × tuple match × expiry instant × population order.
//! The eight D15 fixtures are the production oracle; this one is the guard that the reshape
//! into [`ineligible`] and [`first_eligible`] changed no answer on any input in that grid.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use telos_agent::approvals::NamedMode;
use telos_agent::host::{AuthorityRefusal, DeploymentController, SessionHost};
use telos_agent::providers::mock::{MockProvider, MockStep};
use telos_agent::providers::{
    retry::ProviderError, ChatProvider, ModelRef, TurnRequest, TurnResponse,
};
use telos_agent::seam::check_current_authority;
use telos_core::clock::{ClockSource, ClockTriad, FakeClock};
use telos_core::selection::{
    decide_deployment, DeploymentDecision, DeploymentState, DeploymentTarget, IdentityTuple,
    Ineligible, TargetVerdict,
};
use telos_runtime::daemon::{DeploymentGate, DeploymentRevalidator, NO_REVALIDATION_REASON};
use telos_runtime::{Daemon, JobClass, ModeProfile};

static N: AtomicU64 = AtomicU64::new(0);

/// The evidence expiry used by a fixture that must stay current. Larger than every
/// `now_us` a fixture ticks at, so expiry never fires by accident.
const FAR: i64 = 1_000_000;

struct Dir(PathBuf);
impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn dir(label: &str) -> Dir {
    let n = N.fetch_add(1, Ordering::Relaxed);
    let p = std::env::temp_dir().join(format!("intent-w43-{label}-{}-{n}", std::process::id()));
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
    fn new() -> Self {
        Self {
            inner: MockProvider::new(vec![reply("deployed")]),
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

/// The identity tuple in force. `policy` is the authorisation dependency D15 names, and
/// `epoch` its revocation epoch; the remaining components are fixed so a fixture's only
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

/// Open a companion daemon under a D15 deployment controller. The seam's own
/// current-authority gate is installed by `open_with_clock` underneath it.
fn open_under(
    log: &Path,
    work: &Path,
    current: IdentityTuple,
    incumbent: Option<DeploymentTarget>,
    rollback: Vec<DeploymentTarget>,
    now_us: i64,
) -> Daemon {
    Daemon::open_deployment(
        ModeProfile::companion(),
        NamedMode::default(),
        log,
        work,
        model(),
        "ses_w43",
        clock(0),
        current,
        incumbent,
        rollback,
        now_us,
    )
    .expect("open daemon under a deployment controller")
}

/// A bare [`SessionHost`] carrying the W44 pair [`Daemon::open_with_clock`] installs:
/// the same three lines that constructor runs on its own host, on a host of ours
/// because `Daemon` keeps its `SessionHost` private and exposes no accessor. The pair
/// comes from the running process's own bytes ([`DeploymentController::current`], via
/// `ContractIdentity::current`), not from the log or the work dir, so this host holds
/// the pair an open of this shape holds.
fn host_with_the_current_pair(log: &Path, work: &Path) -> SessionHost {
    std::fs::create_dir_all(work).expect("create host work dir");
    let profile = ModeProfile::companion();
    let m = model();
    let mut host = SessionHost::open_with_clock(
        log,
        work,
        &format!("{}/{}", m.provider, m.model),
        NamedMode::default(),
        profile.toolset,
        "ses_w43_pair",
        None,
        clock(0),
    )
    .expect("open a host under the current pair");
    host.set_sandbox(profile.sandbox);
    let (deployment, authority) =
        DeploymentController::current().expect("derive the current deployment pair");
    host.set_deployment(deployment, authority);
    host
}

/// A one-shot job due at `0`, so `tick(.., 0)` dispatches it.
fn due_job(daemon: &mut Daemon) -> String {
    daemon
        .submit_job(
            JobClass::OneShot,
            "deploy under the current contract",
            "@at 0",
        )
        .expect("submit")
}

/// D15's control. The incumbent was accepted under `policy-a`; the authorisation
/// dependency then changes and the rollback target carries the historical receipt it was
/// validated under. Both MUST lose eligibility, and the tick MUST admit nothing and
/// dial nothing.
#[test]
fn ctrl_d15_a_changed_authorisation_dependency_pauses_with_zero_dispatches() {
    let d = dir("changed-authorisation");
    let log = d.0.join("events.jsonl");
    let accepted = tuple("policy-a", 1);
    let incumbent = DeploymentTarget::with_evidence("incumbent", accepted.clone(), FAR);
    let rollback = vec![DeploymentTarget::with_evidence(
        "rollback-a",
        accepted.clone(),
        FAR,
    )];
    let mut daemon = open_under(&log, &d.0, accepted.clone(), Some(incumbent), rollback, 0);

    // Baseline: under the tuple the incumbent was accepted against, the job runs.
    let id = due_job(&mut daemon);
    let mut provider = Tripwire::new();
    let first = daemon.tick(&mut provider, 0).expect("tick");
    assert_eq!(
        first.admitted,
        vec![id.clone()],
        "the accepted contract admits"
    );
    assert_eq!(first.deployment_refusals, Vec::<&str>::new());
    let dials_after_acceptance = provider.dials;
    assert!(
        dials_after_acceptance > 0,
        "the accepted contract drove the loop"
    );

    // The authorisation dependency changes. The rollback target's receipt is historical,
    // and a rollback receipt is not an exception.
    let changed = tuple("policy-b", 1);
    daemon
        .deployment_mut()
        .controller_mut()
        .expect("a controller is installed")
        .set_identity(changed, 0);

    let second = daemon.tick(&mut provider, 0).expect("tick");
    assert_eq!(
        second.deployment_refusals,
        vec![
            Ineligible::SupersededContract.as_str(),
            Ineligible::SupersededContract.as_str()
        ],
        "both the incumbent and the historical rollback receipt lose eligibility, by name"
    );
    assert!(second.admitted.is_empty(), "no work is admitted");
    assert!(second.completed.is_empty(), "no work is driven");
    assert_eq!(
        provider.dials, dials_after_acceptance,
        "the refusal is at the dispatch boundary, before any provider is dialled"
    );
    assert_eq!(
        daemon.job_state(&id),
        Some(telos_runtime::JobState::Done),
        "the job already settled before the contract changed; it is not re-run"
    );
}

/// D15's other half: with no currently valid target there is nothing to roll back to
/// *and* nothing to roll back *with*. A historical receipt is ineligible, so the
/// controller stays `Paused` rather than falling back to the incumbent.
#[test]
fn ctrl_d15_a_historical_rollback_receipt_is_not_an_exception() {
    let historical = tuple("policy-a", 1);
    let current = tuple("policy-b", 1);
    let mut controller = DeploymentRevalidator::new(
        current.clone(),
        Some(DeploymentTarget::with_evidence(
            "incumbent",
            historical.clone(),
            FAR,
        )),
        vec![DeploymentTarget::with_evidence(
            "rollback-a",
            historical,
            FAR,
        )],
        0,
    );
    assert_eq!(controller.current(), &current);
    assert!(!controller.admits());
    assert_eq!(controller.decision().state, DeploymentState::Paused);
    assert_eq!(
        controller.refusals(),
        vec![
            Ineligible::SupersededContract.as_str(),
            Ineligible::SupersededContract.as_str()
        ]
    );
    assert_eq!(
        controller.decision().verdicts.len(),
        2,
        "one verdict per target: a refusal is visible, not just an absence"
    );
    assert_eq!(controller.activate(0), None, "there is nothing to activate");
}

/// The positive arm: an incumbent whose evidence names the current tuple is deployed
/// and the tick dispatches it.
#[test]
fn ctrl_d15_an_incumbent_validated_against_the_current_tuple_admits_and_drives() {
    let d = dir("current-incumbent");
    let log = d.0.join("events.jsonl");
    let current = tuple("policy-a", 1);
    let mut daemon = open_under(
        &log,
        &d.0,
        current.clone(),
        Some(DeploymentTarget::with_evidence(
            "incumbent",
            current.clone(),
            FAR,
        )),
        Vec::new(),
        0,
    );
    let id = due_job(&mut daemon);
    let mut provider = Tripwire::new();
    let outcome = daemon.tick(&mut provider, 0).expect("tick");
    assert_eq!(outcome.admitted, vec![id.clone()]);
    assert_eq!(outcome.completed, vec![(id, true)]);
    assert_eq!(outcome.deployment_refusals, Vec::<&str>::new());
    assert!(provider.dials > 0);
}

/// D15 steps (1)-(3): the incumbent is stale, so it is refused; the eligible rollback
/// target is activated through the same deployment boundary at the same revalidation,
/// and the record names the same program the decision does.
#[test]
fn ctrl_d15_activation_replaces_a_superseded_incumbent_through_the_same_boundary() {
    let stale = tuple("policy-a", 1);
    let current = tuple("policy-b", 1);
    let mut controller = DeploymentRevalidator::new(
        current.clone(),
        Some(DeploymentTarget::with_evidence("incumbent", stale, FAR)),
        vec![DeploymentTarget::with_evidence("rollback-b", current, FAR)],
        0,
    );
    assert_eq!(
        controller.refusals(),
        vec![Ineligible::SupersededContract.as_str()],
        "the stale incumbent is refused by name even though a replacement carries the work"
    );
    assert_eq!(
        controller.decision().state,
        DeploymentState::Active("rollback-b".into()),
        "the eligible target is deployed through the same boundary"
    );
    assert_eq!(
        controller.incumbent(),
        Some("rollback-b"),
        "the record and the decision name the same program"
    );
    assert!(controller.admits());
    assert_eq!(
        controller.activate(0).as_deref(),
        Some("rollback-b"),
        "activation is idempotent and never reaches a historical receipt"
    );
}

/// Evidence expiry: the receipt named the current tuple and has still gone stale. The
/// seam's own current authority is installed and current on this open, so the refusal
/// here is the population gate's alone — an additional refusal above the fail-closed
/// per-dispatch gate, never a substitute for it.
#[test]
fn ctrl_d15_expired_evidence_pauses_before_further_work() {
    let d = dir("expired");
    let log = d.0.join("events.jsonl");
    let current = tuple("policy-a", 1);
    let mut daemon = open_under(
        &log,
        &d.0,
        current.clone(),
        Some(DeploymentTarget::with_evidence("incumbent", current, 0)),
        Vec::new(),
        0,
    );
    let _ = due_job(&mut daemon);
    let mut provider = Tripwire::new();
    let outcome = daemon.tick(&mut provider, 0).expect("tick");
    assert_eq!(
        outcome.deployment_refusals,
        vec![Ineligible::EvidenceExpired.as_str()],
        "an expiry at the revalidation instant refuses, by name"
    );
    assert!(outcome.admitted.is_empty());
    assert_eq!(
        provider.dials, 0,
        "nothing is dialled after an invalidation"
    );
}

/// A target with no receipt is `no_evidence`, never an omission that admits: absence is
/// not authority, as in D16.
#[test]
fn ctrl_d15_an_unevidenced_target_is_ineligible_and_names_no_evidence() {
    let current = tuple("policy-a", 1);
    let controller = DeploymentRevalidator::new(
        current,
        Some(DeploymentTarget::unevidenced("incumbent")),
        Vec::new(),
        0,
    );
    assert!(!controller.admits());
    assert_eq!(controller.refusals(), vec![Ineligible::NoEvidence.as_str()]);
}

/// The revocation epoch is part of the tuple, so bumping it supersedes an otherwise
/// identical receipt.
#[test]
fn ctrl_d15_a_revocation_epoch_bump_supersedes_the_incumbent() {
    let old = tuple("policy-a", 1);
    let current = tuple("policy-a", 2);
    let controller = DeploymentRevalidator::new(
        current,
        Some(DeploymentTarget::with_evidence("incumbent", old, FAR)),
        Vec::new(),
        0,
    );
    assert!(!controller.admits());
    assert_eq!(
        controller.refusals(),
        vec![Ineligible::SupersededContract.as_str()]
    );
}

/// An open with no D15 revalidator is `Unrevalidated`, not a revalidator that decided to
/// admit: the two are different receipts, and this one is named. It refuses nothing — the
/// population was never judged — and dispatch is left to the seam's own fail-closed
/// current-authority gate, which `open_with_clock` installs. The reason string therefore
/// says what is absent (the population revalidation) and does not claim no deployment
/// record exists, because one does.
#[test]
fn an_open_without_a_revalidator_names_its_reason_and_defers_to_the_seam_gate() {
    let d = dir("unrecorded");
    let log = d.0.join("events.jsonl");
    let mut daemon = Daemon::open_with_clock(
        ModeProfile::companion(),
        NamedMode::default(),
        &log,
        &d.0,
        model(),
        "ses_w43",
        clock(0),
    )
    .expect("open daemon");
    assert_eq!(
        daemon.deployment(),
        &DeploymentGate::Unrevalidated(NO_REVALIDATION_REASON)
    );
    assert!(
        daemon.deployment().refusals().is_empty(),
        "nothing was refused: nothing was revalidated"
    );
    let id = due_job(&mut daemon);
    let mut provider = Tripwire::new();
    let outcome = daemon.tick(&mut provider, 0).expect("tick");
    assert_eq!(outcome.admitted, vec![id]);
    assert!(outcome.deployment_refusals.is_empty());
}

/// W44R sub-goal 2a — the characterisation that NAMES the wiring residual.
///
/// A `Deployed` open whose population revalidation is `Paused` refuses at the daemon's
/// tick step 0, while the W44 pair its host carries is still installed and still
/// current: [`check_current_authority`] returns `Ok(())`. Today those are two
/// separate facts with nothing joining them, and this fixture reads both at one
/// instant so a change to either gate moves one half of the assertion and only one.
///
/// **It characterises the boundary and proves no mechanism.** There is no production
/// code behind it whose removal breaks a contract, and no mutation is claimed or
/// shipped: the real controls are the `ctrl_d15_*` fixtures above (module header), and
/// this file leaves them untouched. What keeps the first assertion from being vacuous
/// is its third arm, not a mutation — [`SessionHost::clear_deployment`] on this very
/// host.
///
/// **What would join the two is `clear_deployment`.** Withdrawing the pair is the one
/// call that turns the seam's gate from admitting to refusing, so a `Paused` population
/// would then refuse at BOTH gates rather than only above the seam's. The production
/// wiring of that call — the tick withdrawing the pair on a paused revalidation and
/// reinstalling it when the population is eligible again — is E9/W43R's owed half and
/// is **not** here: this test reads what the seam says today, not what it will say once
/// that wiring lands, and the arm below is the shape that wiring would take.
#[test]
fn characterisation_a_paused_population_leaves_the_w44_pair_installed_and_current() {
    // 1. A `Deployed` open whose revalidation is `Paused`: the incumbent's receipt
    //    names the current tuple and has still expired at this instant.
    let d = dir("paused-pair");
    let log = d.0.join("events.jsonl");
    let current = tuple("policy-a", 1);
    let mut daemon = open_under(
        &log,
        &d.0,
        current.clone(),
        Some(DeploymentTarget::with_evidence("incumbent", current, 0)),
        Vec::new(),
        0,
    );
    assert!(
        matches!(daemon.deployment(), DeploymentGate::Deployed(_)),
        "this open revalidates a population, so it is `Deployed`, not `Unrevalidated`"
    );
    let _ = due_job(&mut daemon);
    let mut provider = Tripwire::new();
    let outcome = daemon.tick(&mut provider, 0).expect("tick");
    assert_eq!(
        outcome.deployment_refusals,
        vec![Ineligible::EvidenceExpired.as_str()],
        "the tick-level gate refuses, by name"
    );
    assert!(outcome.admitted.is_empty());
    assert!(outcome.completed.is_empty());
    assert_eq!(
        provider.dials, 0,
        "and it refused at the dispatch boundary, before any provider is dialled"
    );
    assert_eq!(
        daemon
            .deployment_mut()
            .controller_mut()
            .expect("a controller is installed")
            .decision()
            .state,
        DeploymentState::Paused,
        "the revalidation itself is `Paused`: no target is currently valid"
    );

    // 2. The other half. The pair `open_with_clock` installs is still installed and
    //    still current, so the seam's fail-closed per-dispatch gate admits this host
    //    while the population gate above it refuses.
    let probe_dir = dir("paused-pair-probe");
    let mut probe = host_with_the_current_pair(&probe_dir.0.join("events.jsonl"), &probe_dir.0);
    assert_eq!(
        check_current_authority(&probe),
        Ok(()),
        "the installed W44 pair is current while the population revalidation is \
         `Paused`: the two gates are separate facts and neither retracts the other"
    );

    // 3. The call that would join them, read on the same host: `clear_deployment`
    //    withdraws the pair, and the gate that admitted above refuses by name. The
    //    daemon makes no such call today; that production wiring is owed (E9/W43R).
    probe.clear_deployment();
    assert_eq!(
        check_current_authority(&probe),
        Err(AuthorityRefusal::NoCurrentDeployment),
        "`clear_deployment` is what joins the two gates: withdrawing the pair is the \
         one move that turns a paused population into a refusal at the seam too"
    );
}

/// The decision `decide_deployment` made before W46/L1b split it into the `ineligible` and
/// `first_eligible` cores: transcribed from the recorded production body, so the oracle is
/// the shipped rule rather than a second reading of the new one.
///
/// Deliberately not routed through the cores — a fixture that called them would agree with
/// them by construction and would prove nothing about the refactor.
fn recorded_decision(
    current: &IdentityTuple,
    targets: &[DeploymentTarget],
    now_us: i64,
) -> DeploymentDecision {
    let mut verdicts = Vec::with_capacity(targets.len());
    let mut active: Option<String> = None;
    for target in targets {
        // The recorded order: no receipt, then a receipt naming another tuple, then an
        // expiry at the revalidation instant. The first arm to hold names the cause.
        let ineligible = match target.evidence.as_ref() {
            None => Some(Ineligible::NoEvidence),
            Some(evidence) if evidence != current => Some(Ineligible::SupersededContract),
            Some(_) if target.expires_at_us <= now_us => Some(Ineligible::EvidenceExpired),
            Some(_) => None,
        };
        if ineligible.is_none() && active.is_none() {
            active = Some(target.program.clone());
        }
        verdicts.push(TargetVerdict {
            program: target.program.clone(),
            ineligible,
        });
    }
    DeploymentDecision {
        state: match active {
            Some(program) => DeploymentState::Active(program),
            None => DeploymentState::Paused,
        },
        verdicts,
    }
}

/// The eight target shapes D15's revalidation can see, relative to `current`: one with no
/// receipt, three carrying the current tuple, and three carrying a receipt that names a
/// different contract (a changed authorisation dependency, a higher revocation epoch, a
/// lower one — a receipt minted above the current epoch is no match either), each crossed
/// with the expiries `FAR`, `0` and `-1`, so both sides of `<=` and the boundary itself are
/// in the grid.
fn kinds(current: &IdentityTuple) -> Vec<DeploymentTarget> {
    let policy = current.policy_digest.as_str();
    let other = tuple(
        if policy == "policy-a" {
            "policy-z"
        } else {
            "policy-a"
        },
        1,
    );
    let higher = tuple(policy, current.revocation_epoch + 1);
    let lower = tuple(policy, current.revocation_epoch - 1);
    vec![
        DeploymentTarget::unevidenced("unevidenced"),
        DeploymentTarget::with_evidence("current-far", current.clone(), FAR),
        DeploymentTarget::with_evidence("current-boundary", current.clone(), 0),
        DeploymentTarget::with_evidence("current-pre-epoch", current.clone(), -1),
        DeploymentTarget::with_evidence("other-dependency", other.clone(), FAR),
        DeploymentTarget::with_evidence("other-dependency-expired", other.clone(), 0),
        DeploymentTarget::with_evidence("higher-epoch", higher, FAR),
        DeploymentTarget::with_evidence("lower-epoch", lower, 0),
    ]
}

/// One grid case. The two decisions must be equal object-for-object — state, program name and
/// every named refusal in order — and the case reports whether it was an `Active` one, so a
/// grid that only ever paused cannot pass.
fn assert_case(
    case: usize,
    recorded: &DeploymentDecision,
    refactored: &DeploymentDecision,
) -> bool {
    assert_eq!(
        refactored,
        recorded,
        "grid case {case}: the refactored decision differs from the recorded production \
         rule on {:?}",
        refactored
            .verdicts
            .iter()
            .map(|verdict| (verdict.program.as_str(), verdict.ineligible))
            .collect::<Vec<_>>()
    );
    matches!(refactored.state, DeploymentState::Active(_))
}

/// W46/L1b's equivalence fixture. `decide_deployment` now builds an eligibility vector and
/// reads it through the `ineligible` and `first_eligible` cores; this checks it against the
/// recorded pre-refactor body over the whole grid, so the reshape is `tested` rather than
/// asserted. The grid is exhaustive over populations of length ≤ 3 drawn from the eight
/// shapes, at two instants, under two current tuples: every input that distinguishes the
/// three causes, both outcomes and the empty population are in it.
#[test]
fn ctrl_d15_decide_deployment_agrees_with_the_recorded_production_rule() {
    const SHAPES: usize = 8;
    let mut cases = 0usize;
    let mut active = 0usize;
    for current in [tuple("policy-a", 1), tuple("policy-z", 7)] {
        let shapes = kinds(&current);
        for now_us in [0, FAR] {
            // The empty population: nothing eligible, so `Paused`, and no index into a
            // vector that has no element.
            let recorded = recorded_decision(&current, &[], now_us);
            let refactored = decide_deployment(&current, &[], now_us);
            assert!(!assert_case(cases, &recorded, &refactored));
            assert_eq!(refactored.state, DeploymentState::Paused);
            cases += 1;
            for len in 1..=3 {
                for code in 0..SHAPES.pow(len as u32) {
                    let mut targets = Vec::with_capacity(len);
                    let mut rest = code;
                    for _ in 0..len {
                        targets.push(shapes[rest % SHAPES].clone());
                        rest /= SHAPES;
                    }
                    let recorded = recorded_decision(&current, &targets, now_us);
                    let refactored = decide_deployment(&current, &targets, now_us);
                    if assert_case(cases, &recorded, &refactored) {
                        active += 1;
                    }
                    cases += 1;
                }
            }
        }
    }
    assert_eq!(
        cases,
        2 * 2 * (1 + SHAPES + SHAPES * SHAPES + SHAPES * SHAPES * SHAPES),
        "the grid ran every case it claims: 2 tuples × 2 instants × (empty + lengths 1..=3)"
    );
    assert!(active > 0, "at least one population deployed a target");
    assert!(
        active < cases,
        "and at least one paused, or the grid never exercised the refusal path"
    );
}
