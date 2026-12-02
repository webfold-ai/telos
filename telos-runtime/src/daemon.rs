//! W09 T2/T5 — the one-loop companion daemon.
//!
//! The daemon is NOT a second runtime: it opens the same [`SessionHost`], drives
//! the same [`telos_agent::model_loop`], and feeds every scheduled tick or
//! external event through the same `TurnInput` union as a user message. There is
//! no thread, no async executor and no second loop here.
//!
//! Restart safety is decided by the LOG, not by memory: a job whose last folded
//! state is `Running` (a crash mid-job) is re-queued exactly once with a
//! recorded reason on the next open; a redelivered recovery over the same record
//! sees the durable `requeue` row and does nothing.
//!
//! Recovery is split in two halves. [`Daemon::recover`] folds, verifies and
//! classifies, and may not dial a provider; [`Daemon::authorize_resume`] names
//! an author and [`Daemon::tick`] is the one drain. An unacked claim inherited
//! from a dead process is a proposal awaiting an author, never an instruction to
//! redo the turn: `open` re-queues a crashed job and drives nothing, so a
//! daemon a supervisor restarted is distinguishable here from one the user asked
//! to continue — the second is the one that names an author.
//!
//! Admission is bounded: one open admits at most [`RESUME_ADMISSION_BUDGET`]
//! inherited claims for authorization and refuses the excess with
//! [`RESUME_ADMISSION_EXCEEDED_REASON`]. A refused claim stays in the record, is
//! named in [`DaemonStatus::refused_resumes`] and in [`TickOutcome::refused`],
//! and a later open re-classifies it — never a silent drop.
//!
//! The author is DURABLE (INT-LC-T3): `authorize_resume` appends a
//! `resume_authorized` row, so a fresh open reads it back and the claim drains
//! without the operator being asked twice. The row and the delivery path obey
//! two further rules, both stated as code:
//!
//! - **Positional ack, so authors are keyed positionally.** `eventlog` pairs a
//!   `TurnStarted` with a claim by input, first-unacked-wins, never by claim
//!   id. An authorization therefore names the claim's `seq` as well as its id
//!   and is honoured only while that claim is still the earliest unacked claim
//!   carrying the same input. An authorization can never attach to a claim the
//!   turn did not consume ([`recorded_author`]).
//! - **A delivery is not consent (the supervisor rule).** [`Daemon::deliver`]
//!   REFUSES an input that an unacked claim already carries. A process that
//!   replays its queue after a restart is not a consenting actor, and because
//!   the ack is positional the new claim it would write could never be the one
//!   a turn consumes. The only route for that work is `authorize_resume`.
//!
//! The two bounds compose and neither weakens the other: the admission budget
//! decides whether a claim MAY be driven this open, the recorded author decides
//! whether anyone CONSENTED. A row recorded while a claim was within budget is
//! honoured by the first open that admits it.
//!
//! Deployment is a third bound, consulted at tick step 0 ([`DeploymentGate`],
//! D15/W43): the incumbent and every rollback target are revalidated against the
//! **current** identity tuple, and with no currently valid target the tick admits
//! nothing. It is an *additional* refusal above
//! [`telos_agent::seam::check_current_authority`] (W44), the fail-closed
//! per-dispatch gate [`Daemon::open_with_clock`] installs; the two compose by
//! conjunction — this one refuses *more*, never admits what the seam refuses.

use std::path::Path;

use anyhow::Context;

use telos_agent::jobs::{self as agent_jobs, JobClass, JobRecord, JobState};
use telos_agent::model_loop::{self, LoopLimits, RunConfig};
use telos_agent::providers::{ChatProvider, ModelRef};
use telos_agent::types::{
    Event, EventKind, Host as _, JobEvent, ResumeAuthorized, SessionOutcome, TurnInput,
};
use telos_agent::{EventLog, SessionHost};
use telos_core::clock::ClockSource;
use telos_core::selection::{
    decide_deployment, DeploymentDecision, DeploymentState, DeploymentTarget, IdentityTuple,
};

use crate::profile::{Mode, ModeProfile};
use crate::scheduler::{job_priority, schedule_due, SchedulerView};
use crate::{inbox, jobs as schedules};

/// The companion system prompt (data; a caller may override it on the daemon).
pub const COMPANION_SYSTEM_PROMPT: &str = concat!(
    "You are intent in companion mode: a long-lived per-host assistant. A scheduled ",
    "tick or an external event arrives as a turn; use the provided tools, prefer the ",
    "smallest set of calls that finishes the work, then reply with a short summary."
);

/// The reason a recovered claim carries while it awaits an author.
pub const RECOVERED_CLAIM_REASON: &str = "unacked claim inherited from a previous process";

/// The open's resume-admission budget: the most pending resumes ONE open admits
/// for authorization.
///
/// A record whose unacked claims exceed this classifies the excess with
/// [`RESUME_ADMISSION_EXCEEDED_REASON`]: the excess cannot be authorized in
/// this open, is named in [`DaemonStatus::refused_resumes`] and in
/// [`TickOutcome::refused`], and a later open re-classifies it. This bounds what
/// one restart admits; the boot sweep that turned a reboot into many unattended
/// turns admitted every inherited claim at once.
pub const RESUME_ADMISSION_BUDGET: usize = 3;

/// The reason a recovered claim beyond [`RESUME_ADMISSION_BUDGET`] carries: it
/// was refused admission, not dropped.
pub const RESUME_ADMISSION_EXCEEDED_REASON: &str =
    "resume admission budget spent: withheld until a later open admits it";

/// The reason recorded on an authorization written without a caller-supplied
/// one. A named policy supplying its own reason is an open obligation.
pub const RESUME_AUTHORIZED_REASON: &str = "operator named the author of this claim";

/// A claim recovered from a dead process, awaiting an author.
///
/// Recovery is not continuation. An unacked claim is evidence that a process
/// died mid-turn, so it is classified here and withheld: no provider is dialled
/// and no turn is driven until a `resume_authorized` row names an author for
/// its `claim_id` and `seq`. Idempotent redelivery is a delivery guarantee, not
/// consent — it never sets `author`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PendingResume {
    /// The write-ahead claim id — the identity a caller authorizes.
    pub claim_id: String,
    /// The unacked input the claim carries.
    pub input: TurnInput,
    /// Who authorized driving this claim. `None` until the record carries a
    /// `resume_authorized` row for it — which is what
    /// [`Daemon::authorize_resume`] appends, so a fresh open reads the same
    /// author back.
    pub author: Option<String>,
    /// Why this claim was classified as a proposal, for the operator.
    pub reason: String,
}

/// A snapshot for `telos-runtime daemon status`.
#[derive(Clone, Debug)]
pub struct DaemonStatus {
    pub session: String,
    pub mode: Mode,
    pub jobs: Vec<JobRecord>,
    pub pending_inbox: usize,
    /// Jobs this open re-queued after a crash.
    pub requeued: Vec<String>,
    /// Unacked claims this open admitted for authorization (at most
    /// [`RESUME_ADMISSION_BUDGET`]), visible before any work starts. Each
    /// carries the author the RECORD gives it, which is `None` until a
    /// `resume_authorized` row exists for it.
    pub pending_resumes: Vec<PendingResume>,
    /// Unacked claims beyond the open's [`RESUME_ADMISSION_BUDGET`], in claim
    /// order. They carry [`RESUME_ADMISSION_EXCEEDED_REASON`] and stay visible
    /// here: refused admission, never dropped. `author` is `None` here even when
    /// the record holds a row for the claim: consent recorded by an earlier open
    /// does not lift THIS open's admission bound, and reporting it would read as
    /// driveable. A read-only status reports the same split a live open holds.
    pub refused_resumes: Vec<PendingResume>,
}

/// What one scheduling tick did.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TickOutcome {
    /// Job ids admitted this pass, highest priority first.
    pub admitted: Vec<String>,
    /// `(job id, ok)` for every job that ran and settled this pass.
    pub completed: Vec<(String, bool)>,
    /// Recovered claim ids this tick did NOT drive because no author had been
    /// named for them. A withheld claim is still pending, never dropped.
    pub withheld: Vec<String>,
    /// Recovered claim ids this tick refused admission to (beyond the open's
    /// [`RESUME_ADMISSION_BUDGET`]). A refused claim is still pending in the
    /// record, never dropped; a later open re-classifies it.
    pub refused: Vec<String>,
    /// D15: the closed-set causes the deployment revalidation refused this tick's
    /// admissions with, in target order. Non-empty means `admitted` and `completed` are
    /// empty: the population was `Paused`, so nothing was dispatched or driven. Empty
    /// whenever the tick proceeded, including on an open with no revalidation
    /// controller ([`DeploymentGate::Unrevalidated`]), which names
    /// [`NO_REVALIDATION_REASON`] instead: nothing refused, nothing revalidated.
    pub deployment_refusals: Vec<&'static str>,
}

/// The reason a [`DeploymentGate`] is [`DeploymentGate::Unrevalidated`]: this open
/// carries no D15 revalidation controller, so its deployment population is not
/// revalidated. It is **not** authority to dispatch — the seam's own fail-closed gate is
/// installed on every open by [`Daemon::open_with_clock`], and this arm defers to it.
pub const NO_REVALIDATION_REASON: &str =
    "no D15 revalidation controller on this open: the deployment population is not revalidated \
     against the current identity tuple (the dispatch seam's own current-authority gate still \
     governs every dispatch)";

/// The current-contract deployment revalidator (`docs/EVOLVER.md` D15, ROADMAP W43):
/// the deployment population — the incumbent and the replacement / rollback targets —
/// revalidated against the current identity tuple.
///
/// Distinct from [`telos_agent::host::DeploymentController`] (W44), which derives the
/// running process's current deployment and its authority and which this one never
/// replaces: it adds a refusal above the seam, it cannot lift one. Eligibility comes
/// from the *current* tuple alone, so a stale incumbent and a historical rollback
/// receipt alike lose it, and none valid means [`DeploymentState::Paused`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DeploymentRevalidator {
    /// The identity tuple in force now; every target is judged against this alone.
    current: IdentityTuple,
    /// The identity tuple in force before the most recent [`Self::set_identity`].
    previous: Option<IdentityTuple>,
    /// The incumbent first, then the replacements and rollback targets in preference
    /// order — one slice, so a revalidation allocates nothing and judges the whole
    /// population. No target is filtered out before it is judged.
    targets: Vec<DeploymentTarget>,
    /// The program the last activation installed, when there is one.
    incumbent: Option<String>,
    /// The last revalidation's result.
    decision: DeploymentDecision,
}

impl DeploymentRevalidator {
    /// Initialise and revalidate at once. Cost: O(t) in targets, one tuple comparison each.
    pub fn new(
        current: IdentityTuple,
        incumbent: Option<DeploymentTarget>,
        rollback_targets: Vec<DeploymentTarget>,
        now_us: i64,
    ) -> Self {
        let mut targets =
            Vec::with_capacity(rollback_targets.len() + usize::from(incumbent.is_some()));
        let incumbent_name = incumbent.as_ref().map(|target| target.program.clone());
        targets.extend(incumbent);
        targets.extend(rollback_targets);
        let decision = decide_deployment(&current, &targets, now_us);
        let mut controller = Self {
            current,
            previous: None,
            targets,
            incumbent: incumbent_name,
            decision,
        };
        controller.adopt_decision();
        controller
    }

    /// The program the last activation installed, when there is one.
    pub fn incumbent(&self) -> Option<&str> {
        self.incumbent.as_deref()
    }

    /// The identity tuple in force now.
    pub fn current(&self) -> &IdentityTuple {
        &self.current
    }

    /// The tuple in force before the last identity change, when there was one.
    pub fn previous(&self) -> Option<&IdentityTuple> {
        self.previous.as_ref()
    }

    /// The last revalidation's decision: the state and one verdict per target.
    pub fn decision(&self) -> &DeploymentDecision {
        &self.decision
    }

    /// `true` while a currently valid program is deployed, so work may be admitted.
    pub fn admits(&self) -> bool {
        self.decision.admits()
    }

    /// The closed-set causes of every refusal, in target order. Empty while admitting.
    pub fn refusals(&self) -> Vec<&'static str> {
        self.decision.refusals()
    }

    /// Revalidate every target against the current tuple: at initialisation, before an
    /// activation or a rollback, on an identity change and on evidence expiry. The
    /// controller never serves a decision it has not recomputed for the dispatch
    /// instant. Cost: O(t) in targets, no allocation.
    pub fn revalidate(&mut self, now_us: i64) -> &DeploymentDecision {
        self.decision = decide_deployment(&self.current, &self.targets, now_us);
        self.adopt_decision();
        &self.decision
    }

    /// Install what the last revalidation decided, so the record and the decision name
    /// the same program: an `Active` program's target leads the preference order and is
    /// the incumbent, which is how an activation goes through the same deployment
    /// boundary the incumbent did. `Paused` installs nothing. Cost: O(t) in the search,
    /// plus one O(t) rotation.
    fn adopt_decision(&mut self) {
        let DeploymentState::Active(program) = &self.decision.state else {
            return;
        };
        if let Some(at) = self
            .targets
            .iter()
            .position(|target| &target.program == program)
        {
            self.targets.rotate_left(at);
        }
        self.incumbent = Some(program.clone());
    }

    /// An identity change: the replaced tuple is recorded and every target is
    /// revalidated against the new one. Nothing is exempt — a receipt validated under
    /// the old tuple is about a different contract. Cost: O(t) in targets.
    pub fn set_identity(&mut self, current: IdentityTuple, now_us: i64) -> &DeploymentDecision {
        if current != self.current {
            self.previous = Some(std::mem::replace(&mut self.current, current));
        }
        self.revalidate(now_us)
    }

    /// Activate an eligible target through the same deployment boundary the incumbent
    /// went through: revalidate first, then take the first currently valid target and
    /// install it as the incumbent, ahead of the targets it replaced. `None` when nothing
    /// is currently valid — the controller stays `Paused`. A historical receipt never
    /// reaches this branch. Cost: O(t) in targets, plus one O(t) rotation.
    pub fn activate(&mut self, now_us: i64) -> Option<String> {
        self.revalidate(now_us);
        match &self.decision.state {
            DeploymentState::Active(program) => Some(program.clone()),
            DeploymentState::Paused => None,
        }
    }
}

/// Which D15 deployment authority a [`Daemon`] revalidates its population under. Both
/// arms can only *refuse*; neither grants, and the fail-closed default stays
/// [`telos_agent::seam::check_current_authority`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DeploymentGate {
    /// No D15 revalidation controller on this open: its population is not revalidated,
    /// so the tick proceeds to the seam's own gate carrying [`NO_REVALIDATION_REASON`] —
    /// visible rather than read as validated. This is what [`Daemon::open_with_clock`]
    /// makes; the reason is not "no deployment record", since that open installs the
    /// running process's own current deployment and authority.
    Unrevalidated(&'static str),
    /// A revalidator judges every target against the current tuple before each tick's
    /// admissions. Boxed because it is several hundred bytes and the unrevalidated arm is
    /// a pointer; an open that never revalidates a population pays nothing.
    Deployed(Box<DeploymentRevalidator>),
}

impl DeploymentGate {
    /// The closed-set causes refusing the current dispatch, in target order. Empty on an
    /// unrevalidated open: nothing was refused there because nothing was revalidated.
    pub fn refusals(&self) -> Vec<&'static str> {
        match self {
            Self::Unrevalidated(_) => Vec::new(),
            Self::Deployed(controller) => controller.refusals(),
        }
    }

    /// The revalidator, mutably: an identity change or a new rollback target
    /// revalidates through [`Self::consult`] before the next dispatch.
    pub fn controller_mut(&mut self) -> Option<&mut DeploymentRevalidator> {
        match self {
            Self::Unrevalidated(_) => None,
            Self::Deployed(controller) => Some(controller.as_mut()),
        }
    }

    /// Revalidate an installed controller against the current clock and report whether
    /// the tick may admit anything. An unrevalidated open defers to the seam's gate.
    pub fn consult(&mut self, now_us: i64) -> bool {
        match self {
            Self::Unrevalidated(_) => true,
            Self::Deployed(controller) => {
                controller.revalidate(now_us);
                controller.admits()
            }
        }
    }
}

/// The companion daemon: one session, one loop, a scheduler table folded from
/// the log.
pub struct Daemon {
    profile: ModeProfile,
    host: SessionHost,
    session: String,
    model: ModelRef,
    system_prompt: String,
    limits: LoopLimits,
    requeued: Vec<String>,
    /// Recovered claims this open admitted for authorization (≤ budget).
    pending_resumes: Vec<PendingResume>,
    /// Recovered claims this open refused admission (the excess).
    refused_resumes: Vec<PendingResume>,
    /// Which D15 deployment authority this open revalidates its population under. An
    /// open with no revalidation controller is [`DeploymentGate::Unrevalidated`]
    /// carrying [`NO_REVALIDATION_REASON`], not a revalidator that decided to admit: the
    /// two are different receipts. The seam's own gate is separate and installed by
    /// [`Daemon::open_with_clock`] either way.
    deployment: DeploymentGate,
}

impl Daemon {
    /// Open (or resume) the daemon session. A missing log is created; an
    /// existing one is reopened for append, never truncated.
    /// `named` is this daemon invocation's own choice of approval mode. It
    /// reaches both branches — a fresh [`SessionHost::open`] and a
    /// [`SessionHost::reopen`] — so a restarted daemon re-enters under the same
    /// rule as a fresh one: nothing named resolves `Guarded`, and the profile
    /// carries no mode to inherit.
    pub fn open(
        profile: ModeProfile,
        named: telos_agent::approvals::NamedMode,
        log_path: &Path,
        work_dir: &Path,
        model: ModelRef,
        session_id: &str,
    ) -> anyhow::Result<Self> {
        Self::open_with_clock(
            profile,
            named,
            log_path,
            work_dir,
            model,
            session_id,
            Box::new(telos_core::clock::OsClock::new()),
        )
    }

    /// [`Daemon::open`] with a caller-supplied clock (tests install a
    /// deterministic [`telos_core::clock::FakeClock`]).
    pub fn open_with_clock(
        profile: ModeProfile,
        named: telos_agent::approvals::NamedMode,
        log_path: &Path,
        work_dir: &Path,
        model: ModelRef,
        session_id: &str,
        clock: Box<dyn ClockSource>,
    ) -> anyhow::Result<Self> {
        std::fs::create_dir_all(work_dir).context("create daemon work dir")?;
        let mut host = if log_path.exists() {
            SessionHost::reopen(log_path, work_dir, named, profile.toolset, clock)
                .context("reopen daemon session")?
        } else {
            SessionHost::open_with_clock(
                log_path,
                work_dir,
                &format!("{}/{}", model.provider, model.model),
                named,
                profile.toolset,
                session_id,
                None,
                clock,
            )
            .context("open daemon session")?
        };
        host.set_sandbox(profile.sandbox);
        // INTENT-W43: one install for both branches of the open above, because
        // the pair belongs to the daemon's own deployment and not to how the log
        // was reached — a restarted daemon is under the same contract as a fresh
        // one. `DeploymentController::current` is the production route
        // `run_scripted_with_sandbox` uses. Cost: one read of the running
        // executable's bytes plus one SHA-256 over them, per open (O(|exe|)
        // bytes read, one hash); `ContractIdentity::current` resolves the program
        // component, so this is not O(1) in the program size.
        let (deployment, authority) = telos_agent::host::DeploymentController::current()
            .context("derive the daemon session's deployment authority")?;
        host.set_deployment(deployment, authority);
        let mut daemon = Self {
            profile,
            host,
            session: session_id.to_string(),
            model,
            system_prompt: COMPANION_SYSTEM_PROMPT.to_string(),
            limits: LoopLimits::default(),
            requeued: Vec::new(),
            pending_resumes: Vec::new(),
            refused_resumes: Vec::new(),
            deployment: DeploymentGate::Unrevalidated(NO_REVALIDATION_REASON),
        };
        // The classify half only. `open` has no provider to dial with and MUST
        // NOT acquire one: driving a recovered claim is HALF 2, and it needs a
        // named author first.
        daemon.recover()?;
        Ok(daemon)
    }

    /// Open under a D15 deployment revalidator ([`DeploymentGate::Deployed`]):
    /// [`Daemon::open_with_clock`] plus the tuple in force, the incumbent and the
    /// replacement/rollback targets, revalidated at this initialisation. The seam's gate
    /// is installed by [`Self::open_with_clock`] and untouched: this constructor *adds* a
    /// population revalidation above it, so a dispatch still needs both. Without it an
    /// open is [`DeploymentGate::Unrevalidated`]. The freshness window is the caller's
    /// (`now_us` plus each target's own `expires_at_us`): this crate registers none, so
    /// there is no standing grant to mint here and no default that would invent one.
    #[allow(clippy::too_many_arguments)]
    pub fn open_deployment(
        profile: ModeProfile,
        named: telos_agent::approvals::NamedMode,
        log_path: &Path,
        work_dir: &Path,
        model: ModelRef,
        session_id: &str,
        clock: Box<dyn ClockSource>,
        current: IdentityTuple,
        incumbent: Option<DeploymentTarget>,
        rollback_targets: Vec<DeploymentTarget>,
        now_us: i64,
    ) -> anyhow::Result<Self> {
        let mut daemon =
            Self::open_with_clock(profile, named, log_path, work_dir, model, session_id, clock)?;
        daemon.deployment = DeploymentGate::Deployed(Box::new(DeploymentRevalidator::new(
            current,
            incumbent,
            rollback_targets,
            now_us,
        )));
        Ok(daemon)
    }

    /// Which D15 deployment authority this open revalidates under.
    pub fn deployment(&self) -> &DeploymentGate {
        &self.deployment
    }

    /// The D15 deployment authority, mutably: an identity change or a new rollback
    /// target is a runtime event, and the caller revalidates through
    /// [`DeploymentGate::consult`] — or immediately through
    /// [`DeploymentRevalidator::set_identity`] — before the next dispatch.
    pub fn deployment_mut(&mut self) -> &mut DeploymentGate {
        &mut self.deployment
    }

    /// HALF 1 of 2 — fold, verify and classify. It re-queues the jobs a crash
    /// left `Running`, re-checks the claim structure of the record it is about
    /// to classify from, and turns every unacked inbox claim into a
    /// [`PendingResume`] with `author: None`.
    ///
    /// It may not dial a provider and may not drive a turn. HALF 2 is
    /// [`Daemon::authorize_resume`] (names an author for a claim id) followed by
    /// [`Daemon::tick`] (the one drain, unchanged for an authorized claim).
    ///
    /// Replay and the digest-chain verdict are the open path's, not this half's:
    /// `SessionHost::reopen` calls `EventLog::open`, which replays the log and
    /// enforces both `chain.require_verified` and `verify_claims` before this
    /// host exists. Re-reading the file here to reach the same verdict would be a
    /// second parse and no new information.
    fn recover(&mut self) -> anyhow::Result<()> {
        // 1. Fold. Exactly once: the log is the authority, so a second pass over
        //    the same record finds `Pending` and appends nothing.
        let events = self.host.events().to_vec();
        for id in agent_jobs::recover_running(&events) {
            self.append_job(JobEvent::requeue(&id, "restart", Some(&self.session)))?;
            self.requeued.push(id);
        }
        // 2. Verify the claim structure of the record the classification is
        //    made from, including the rows just appended. A record whose
        //    write-ahead claims do not verify is refused with a reason, not
        //    re-driven.
        telos_agent::eventlog::verify_claims(self.host.events())
            .map_err(|e| anyhow::anyhow!("recovery refused: {e}"))?;
        // 3. Classify. Every claim in this record was written by a process that
        //    is not this one, so each is a proposal. The open's admission
        //    budget decides how many are admitted for authorization; the excess
        //    is refused with a named reason, visible and never dropped. An
        //    admitted proposal takes its author from the record, so an
        //    authorization a previous process wrote is honoured here.
        let classified = classify_pending_resumes(self.host.events());
        self.pending_resumes = classified.admitted;
        self.refused_resumes = classified.refused;
        Ok(())
    }

    fn append_job(&mut self, event: JobEvent) -> anyhow::Result<()> {
        self.host
            .append(EventKind::Job(Box::new(event)))
            .map_err(|e| anyhow::anyhow!("{e}"))?;
        Ok(())
    }

    pub fn session(&self) -> &str {
        &self.session
    }

    pub fn events(&self) -> &[Event] {
        self.host.events()
    }

    /// Jobs this open re-queued after a crash.
    pub fn requeued(&self) -> &[String] {
        &self.requeued
    }

    /// Recovered claims this open admitted, awaiting an author, in claim order.
    /// Each carries the author the RECORD gives it, which is `None` until a
    /// `resume_authorized` row exists for it — so a fresh open after an
    /// authorization sees the author the authorizing process held. At most
    /// [`RESUME_ADMISSION_BUDGET`] claims are admitted by one open.
    pub fn pending_resumes(&self) -> &[PendingResume] {
        &self.pending_resumes
    }

    /// Recovered claims beyond the open's admission budget, in claim order.
    /// Each carries `author: None` and [`RESUME_ADMISSION_EXCEEDED_REASON`]:
    /// no author can be named for it in this open, and a later open
    /// re-classifies it. A recorded row for such a claim is consent for a LATER
    /// open, never a lift of this open's bound. The refusal is visible here and
    /// in [`DaemonStatus::refused_resumes`], never a silent drop.
    pub fn refused_resumes(&self) -> &[PendingResume] {
        &self.refused_resumes
    }

    /// HALF 2 of 2, first step: name the author of a recovered claim, DURABLY.
    ///
    /// This is the only thing that lets [`Daemon::tick`] drive an admitted
    /// claim, and it appends one `resume_authorized` row (claim id, claim `seq`,
    /// author, reason) BEFORE it changes anything in memory: the in-memory
    /// `author` is a cache of that row, never the authority. A fresh open reads
    /// the row back through [`recorded_author`], so the operator is asked once
    /// rather than once per restart, and `telos-runtime resume --authorize` writes the
    /// same row through [`record_resume_authorization`] when no daemon is open.
    ///
    /// Refused, with a reason and no row: a blank author, a claim this open
    /// refused admission to, a claim id this open did not recover, a claim that
    /// is no longer on the record, and a claim that is not the one a turn would
    /// consume (see [`authorization_row`]).
    pub fn authorize_resume(&mut self, claim_id: &str, author: &str) -> anyhow::Result<()> {
        let author = author.trim();
        if author.is_empty() {
            anyhow::bail!("a resume authorization MUST name an author (claim {claim_id})");
        }
        // A claim beyond this open's admission budget is refused BEFORE any rule
        // is consulted: no author makes it driveable here, so recording one
        // would write a row that this open still refuses.
        if self.is_refused(claim_id) {
            anyhow::bail!(
                "claim {claim_id} was refused admission: {RESUME_ADMISSION_EXCEEDED_REASON} \
                 (one open admits at most {RESUME_ADMISSION_BUDGET} pending resumes)"
            );
        }
        if !self.pending_resumes.iter().any(|p| p.claim_id == claim_id) {
            anyhow::bail!(
                "no pending resume for claim {claim_id}: only a claim recovered at open may be authorized"
            );
        }
        let row = authorization_row(self.host.events(), claim_id, author)
            .map_err(|reason| anyhow::anyhow!("{reason}"))?;
        self.host
            .append(EventKind::ResumeAuthorized(Box::new(row.clone())))
            .map_err(|e| anyhow::anyhow!("resume authorization not recorded: {e}"))?;
        if let Some(proposal) = self
            .pending_resumes
            .iter_mut()
            .find(|p| p.claim_id == claim_id)
        {
            proposal.author = Some(row.author);
        }
        Ok(())
    }

    /// `true` when this claim was refused admission by the open's
    /// [`RESUME_ADMISSION_BUDGET`]. Refused claims are never driven by this
    /// open.
    fn is_refused(&self, claim_id: &str) -> bool {
        self.refused_resumes.iter().any(|p| p.claim_id == claim_id)
    }

    /// `true` when this pending claim must not be driven by this open: it was
    /// recovered at open and no caller has authorized it, or it is beyond the
    /// open's admission budget (which no author can lift). O(1): the cached
    /// `author` IS the value [`recorded_author`] computes for this claim (both
    /// routes take their value from [`authorization_row`]), and no unacked claim
    /// can appear *ahead* of an existing one, so the cached reading cannot go
    /// stale. A claim this process delivered is the delivering action's own
    /// record and drains as before — but only because [`Daemon::deliver`]
    /// refuses an input an unacked claim already carries; a recovered claim an
    /// operator authorized carries a recorded author.
    fn is_withheld(&self, claim_id: &str) -> bool {
        self.is_refused(claim_id)
            || self
                .pending_resumes
                .iter()
                .any(|p| p.claim_id == claim_id && p.author.is_none())
    }

    /// The folded job table (derived state from the log).
    pub fn jobs(&self) -> Vec<JobRecord> {
        agent_jobs::project(self.host.events())
    }

    pub fn status(&self) -> DaemonStatus {
        DaemonStatus {
            session: self.session.clone(),
            mode: self.profile.mode(),
            jobs: self.jobs(),
            pending_inbox: inbox::pending(self.host.events()).len(),
            requeued: self.requeued.clone(),
            pending_resumes: self.pending_resumes.clone(),
            refused_resumes: self.refused_resumes.clone(),
        }
    }

    /// Submit a job definition. The `schedule` tool reaches the same write via
    /// the single dispatch seam; this is the programmatic path (CLI/tests).
    pub fn submit_job(
        &mut self,
        class: JobClass,
        prompt: &str,
        schedule: &str,
    ) -> anyhow::Result<String> {
        let id = agent_jobs::identity(class, prompt, schedule);
        self.append_job(JobEvent::submit(
            &id,
            class.as_str(),
            prompt,
            schedule,
            Some(&self.session),
        ))?;
        Ok(id)
    }

    /// Claim one job for a run. A second claim without a finish leaves the job
    /// `Running`; recovery re-queues it (the crash-mid-job state).
    pub fn claim_job(&mut self, id: &str) -> anyhow::Result<()> {
        self.append_job(JobEvent::start(id, Some(&self.session)))
    }

    /// Deliver one external event (a channel message, a file-change
    /// notification, a child result) into the durable inbox. It is consumed at
    /// the next tick's step boundary through the one loop. `true` when this call
    /// wrote the claim; `false` on an idempotent redelivery.
    ///
    /// **REFUSED when an unacked claim already carries this input.** A delivery
    /// is not consent: the actor replaying a queue after a restart is not the
    /// actor that owns the interrupted work, and because `eventlog` pairs a
    /// `TurnStarted` with the earliest unacked claim carrying the same input,
    /// the claim written here could never be the one a turn consumes. It would
    /// either wait behind recovered work forever or be settled by an ack that
    /// belongs to another claim. Name the author of the recovered claim with
    /// [`Daemon::authorize_resume`] instead; that is the whole route.
    pub fn deliver(&mut self, input: &TurnInput) -> anyhow::Result<bool> {
        if let Some(claim) = inbox::pending(self.host.events())
            .into_iter()
            .find(|c| &c.input == input)
        {
            anyhow::bail!(
                "delivery refused: claim {} already carries this input unacked, so this claim \
                 could not be the one a turn consumes; a queue replay after a restart is not an \
                 authorization — record one for claim {} instead",
                claim.claim_id,
                claim.claim_id
            );
        }
        let ordinal = self.host.events().len() as u64;
        inbox::enqueue(&mut self.host, ordinal, input)
    }

    /// The SINGLE invocation site of the one loop. Both the inbox drain and the
    /// scheduler path call this; `run_session` appears exactly once in the crate
    /// and `runtime_has_no_second_loop_or_thread` pins that.
    fn run_input(
        &mut self,
        provider: &mut impl ChatProvider,
        input: TurnInput,
    ) -> anyhow::Result<SessionOutcome> {
        let config = RunConfig {
            model: self.model.clone(),
            system_prompt: Some(self.system_prompt.clone()),
        };
        let result =
            model_loop::run_session(&mut self.host, provider, input, &config, &self.limits)
                .context("run daemon turn")?;
        Ok(result.outcome)
    }

    /// Run one scheduling tick: fold the log, select due jobs with the pure
    /// scheduler, and drive each admitted job through the ONE loop as a
    /// [`TurnInput::Scheduled`] turn consumed at a step boundary.
    pub fn tick(
        &mut self,
        provider: &mut impl ChatProvider,
        now_us: i64,
    ) -> anyhow::Result<TickOutcome> {
        let caps = self.profile.scheduler.unwrap_or_default();
        let mut outcome = TickOutcome::default();

        // 0. D15: revalidate the deployment population before ANY admission — before the
        //    inbox drain and before the scheduler — so a superseded contract stops work at
        //    the dispatch boundary rather than after a provider is dialled. A `Paused`
        //    population admits nothing, drives nothing, and names the closed-set cause.
        //    A refusal *above* the seam's gate (W44), never a substitute for it.
        if !self.deployment.consult(now_us) {
            outcome.deployment_refusals = self.deployment.refusals();
            return Ok(outcome);
        }

        // 1. Drain the durable inbox FIRST: a claim written before a crash was
        //    never acked, so it is driven exactly once here and the loop's
        //    `TurnStarted` pairs (acks) it. A recovered scheduled job is not
        //    re-scheduled in this pass (its claim was the work).
        //
        //    HALF 2: a recovered claim is driven only after a caller named an
        //    author for it. An unauthorized one is withheld — it stays pending
        //    and is named in the outcome, so the refusal is visible at the tick
        //    that declined it rather than only in a later transcript. A claim
        //    the open refused admission to is named in `refused` and can never
        //    be driven by this open.
        let pending = inbox::pending(self.host.events());
        let mut recovered_jobs: Vec<String> = Vec::new();
        for claim in pending {
            if self.is_refused(&claim.claim_id) {
                outcome.refused.push(claim.claim_id);
                continue;
            }
            if self.is_withheld(&claim.claim_id) {
                outcome.withheld.push(claim.claim_id);
                continue;
            }
            let input = claim.input;
            let scheduled_job = match &input {
                TurnInput::Scheduled { job } => Some(job.clone()),
                _ => None,
            };
            let turn = self
                .run_input(provider, input)
                .context("resume inbox claim")?;
            let (ok, reason) = outcome_of(turn);
            // A proposal is settled when the record no longer shows its claim
            // unacked. The loop's ack is paired positionally over inputs, not by
            // claim id, so prune against the record rather than against the id
            // that was driven. Refused proposals prune the same way: while the
            // record still shows the claim unacked, the refusal stays visible.
            let unacked: Vec<String> = inbox::pending(self.host.events())
                .into_iter()
                .map(|c| c.claim_id)
                .collect();
            self.pending_resumes
                .retain(|p| unacked.contains(&p.claim_id));
            self.refused_resumes
                .retain(|p| unacked.contains(&p.claim_id));
            if let Some(id) = scheduled_job {
                self.append_job(JobEvent::finish(&id, ok, reason, Some(&self.session)))?;
                recovered_jobs.push(id.clone());
                outcome.admitted.push(id.clone());
                outcome.completed.push((id, ok));
            }
        }

        // 2. Schedule the due jobs, skipping any already run from the inbox.
        let events = self.host.events().to_vec();
        let jobs = agent_jobs::project(&events);
        let mut views = Vec::new();
        for (index, job) in jobs.iter().enumerate() {
            if !schedules::is_schedulable(job.class, job.state) || recovered_jobs.contains(&job.id)
            {
                continue;
            }
            let schedule = schedules::Schedule::parse(&job.schedule)
                .map_err(|e| anyhow::anyhow!("job {} schedule: {e}", job.id))?;
            let base = schedules::submitted_at_us(&events, &job.id).unwrap_or(now_us);
            views.push(SchedulerView {
                id: index as u64,
                priority: job_priority(job.class),
                due_at_us: schedule.due_at_us(base, job.runs, now_us),
                pending: true,
            });
        }
        let plan = schedule_due(&views, &caps, now_us).map_err(|e| anyhow::anyhow!("{e}"))?;

        for i in 0..plan.n_admitted {
            let index = plan.admitted[i] as usize;
            let Some(job) = jobs.get(index) else {
                continue;
            };
            let id = job.id.clone();
            outcome.admitted.push(id.clone());
            self.claim_job(&id)?;
            let input = TurnInput::Scheduled { job: id.clone() };
            // Write-ahead claim before the ack the loop appends, so a crash
            // between the two is recoverable (never a lost tick).
            let ordinal = self.host.events().len() as u64;
            inbox::enqueue(&mut self.host, ordinal, &input)?;
            let turn = self
                .run_input(provider, input)
                .context("run scheduled job")?;
            let (ok, reason) = outcome_of(turn);
            self.append_job(JobEvent::finish(&id, ok, reason, Some(&self.session)))?;
            outcome.completed.push((id, ok));
        }
        Ok(outcome)
    }

    /// Run a bounded number of ticks, advancing the integer clock by `step_us`
    /// each pass. A bounded loop, never an unbounded daemon spin.
    pub fn run_bounded(
        &mut self,
        provider: &mut impl ChatProvider,
        max_ticks: u32,
        now_us: i64,
        step_us: i64,
    ) -> anyhow::Result<Vec<TickOutcome>> {
        let mut out = Vec::new();
        let mut now = now_us;
        for _ in 0..max_ticks {
            out.push(self.tick(provider, now)?);
            now = now.saturating_add(step_us);
            if out.last().is_some_and(|t| t.admitted.is_empty()) {
                break;
            }
        }
        Ok(out)
    }

    /// The folded state of one job, if present.
    pub fn job_state(&self, id: &str) -> Option<JobState> {
        self.jobs()
            .into_iter()
            .find(|j| j.id == id)
            .map(|j| j.state)
    }
}

/// The `(ok, reason)` pair recorded for a finished turn.
fn outcome_of(outcome: SessionOutcome) -> (bool, &'static str) {
    match outcome {
        SessionOutcome::Complete => (true, "complete"),
        SessionOutcome::Cancelled => (false, "cancelled"),
        SessionOutcome::Error => (false, "error"),
    }
}

/// One record's recovered resumes, split by the open's admission decision:
/// [`RESUME_ADMISSION_BUDGET`] admits the first claims for authorization and
/// refuses the excess with a named reason. Both halves are returned so a
/// refusal is visible rather than dropped.
struct RecoveredResumes {
    /// The first [`RESUME_ADMISSION_BUDGET`] unacked claims, in claim order.
    admitted: Vec<PendingResume>,
    /// Every unacked claim after the budget, in claim order, each carrying
    /// [`RESUME_ADMISSION_EXCEEDED_REASON`].
    refused: Vec<PendingResume>,
}

/// The classify step of recovery as a pure fold over a record: every unacked
/// claim becomes a proposal. The first [`RESUME_ADMISSION_BUDGET`] are admitted
/// for authorization; the excess is refused with
/// [`RESUME_ADMISSION_EXCEEDED_REASON`] — still a proposal, still visible,
/// never dropped.
///
/// An admitted proposal carries the author the RECORD gives it
/// ([`recorded_author`]), so a fresh open sees the authorization an earlier
/// process recorded. A refused proposal stays `author: None` whatever the
/// record holds: consent recorded by an earlier open does not lift this open's
/// admission bound, and an author shown beside
/// [`RESUME_ADMISSION_EXCEEDED_REASON`] would read as driveable.
///
/// A pure function so a read-only status reports the same pending state a live
/// open holds, without mutating the log — pending state, author included, is
/// visible BEFORE any work starts, and a surface holding the record's events
/// already (the CLI's `resume --last`, its continuation receipt) resolves the
/// author column through [`pending_resumes_of`] rather than a second read or a
/// second copy of the rule.
fn classify_pending_resumes(events: &[Event]) -> RecoveredResumes {
    let mut admitted = Vec::new();
    let mut refused = Vec::new();
    for (index, claim) in inbox::pending(events).into_iter().enumerate() {
        let budget_spent = index >= RESUME_ADMISSION_BUDGET;
        let proposal = PendingResume {
            author: if budget_spent {
                None
            } else {
                recorded_author(events, &claim.claim_id)
            },
            claim_id: claim.claim_id,
            input: claim.input,
            reason: if budget_spent {
                RESUME_ADMISSION_EXCEEDED_REASON.to_string()
            } else {
                RECOVERED_CLAIM_REASON.to_string()
            },
        };
        if budget_spent {
            refused.push(proposal);
        } else {
            admitted.push(proposal);
        }
    }
    RecoveredResumes { admitted, refused }
}

/// Every unacked claim the record holds, in claim order, each carrying the
/// author the record gives it: the first [`RESUME_ADMISSION_BUDGET`] as
/// admitted proposals with their author, the excess with
/// `author: None` and [`RESUME_ADMISSION_EXCEEDED_REASON`]. This is
/// [`classify_pending_resumes`] flattened for a surface that reports pending
/// state rather than gating on it — the CLI's `resume --last` and its
/// continuation receipt. One fold over `events`, no mutation, no I/O.
pub fn pending_resumes_of(events: &[Event]) -> Vec<PendingResume> {
    let classified = classify_pending_resumes(events);
    let mut all = classified.admitted;
    all.extend(classified.refused);
    all
}

/// The `seq` of the `inbox_claimed` row for `claim_id`. `None` when the claim is
/// not on this record. O(E) events: one linear scan, once per authorization.
fn claim_seq_of(events: &[Event], claim_id: &str) -> Option<u64> {
    events.iter().find_map(|e| match &e.kind {
        EventKind::InboxClaimed(c) if c.claim_id == claim_id => Some(e.seq),
        _ => None,
    })
}

/// Whether `claim_id` is the claim a `TurnStarted` carrying `input` would
/// consume next: it is unacked, and no EARLIER unacked claim carries the same
/// input. This is the positional half of the author keying —
/// `eventlog::pair_claims` pairs over inputs, never by claim id. O(P) claims
/// after one O(E) `pending_claims` fold.
fn is_first_unacked_with_input(events: &[Event], claim_id: &str, input: &TurnInput) -> bool {
    let unacked = inbox::pending(events);
    match unacked.iter().position(|c| c.claim_id == claim_id) {
        Some(pos) => !unacked[..pos].iter().any(|c| &c.input == input),
        None => false,
    }
}

/// The author the record gives claim `claim_id`, or `None` when it carries no
/// authorization that still applies. An authorization applies only while
///
/// 1. its claim is still unacked — an acked claim needs no consent to be
///    driven again, and a settled one must never re-release it, and
/// 2. that claim is the earliest unacked claim carrying the same input — the
///    claim the next matching `TurnStarted` will consume.
///
/// Clause 2 is what makes an authorization unable to attach to a claim the turn
/// did not consume: with two unacked claims carrying identical text, the
/// earlier one is what the ack settles, so only it can be authorized, and a
/// later duplicate inherits nothing. O(E·P) in the worst case (one fold per
/// pending claim); called once per admitted proposal at open, not per tick.
fn recorded_author(events: &[Event], claim_id: &str) -> Option<String> {
    let unacked = inbox::pending(events);
    let pos = unacked.iter().position(|c| c.claim_id == claim_id)?;
    let input = unacked[pos].input.clone();
    if unacked[..pos].iter().any(|c| c.input == input) {
        return None;
    }
    let claim_seq = claim_seq_of(events, claim_id)?;
    events.iter().rev().find_map(|e| match &e.kind {
        EventKind::ResumeAuthorized(r)
            if r.claim_id == claim_id
                && r.claim_seq == claim_seq
                && !r.author.trim().is_empty() =>
        {
            Some(r.author.clone())
        }
        _ => None,
    })
}

/// The one authorization rule, shared by every route that can name an author:
/// [`Daemon::authorize_resume`] and [`record_resume_authorization`] both call
/// it, so the CLI and a live open cannot disagree about what may be released.
///
/// Returns the row to append, or the refusal reason (no row, no mutation).
fn authorization_row(
    events: &[Event],
    claim_id: &str,
    author: &str,
) -> Result<ResumeAuthorized, String> {
    let author = author.trim();
    if author.is_empty() {
        return Err(format!(
            "a resume authorization MUST name an author (claim {claim_id})"
        ));
    }
    let Some(seq) = claim_seq_of(events, claim_id) else {
        return Err(format!(
            "no pending resume for claim {claim_id}: it is not a claim on this record"
        ));
    };
    let input = match inbox::pending(events)
        .into_iter()
        .find(|c| c.claim_id == claim_id)
    {
        Some(claim) => claim.input,
        None => {
            return Err(format!(
                "no pending resume for claim {claim_id}: the record already acked it, so there is \
                 nothing left to authorize"
            ))
        }
    };
    if !is_first_unacked_with_input(events, claim_id, &input) {
        return Err(format!(
            "claim {claim_id} is not the claim a turn would consume: an earlier unacked claim \
             carries the same input and the ack pairs positionally, so an authorization here would \
             attach to a claim the turn never consumes"
        ));
    }
    Ok(ResumeAuthorized {
        claim_id: claim_id.to_string(),
        claim_seq: seq,
        author: author.to_string(),
        reason: RESUME_AUTHORIZED_REASON.to_string(),
    })
}

/// Record the author of one recovered claim in the record at `log_path`,
/// WITHOUT opening a daemon and without touching a provider: the CLI route
/// behind `telos-runtime resume --authorize <claim-id> --author <who>`.
///
/// [`EventLog::open`] replays the record and requires a verified digest chain
/// and a verifying claim set first, so a lost, diverged or double-claimed
/// record refuses here and costs no row. The validation is
/// [`authorization_row`]'s, the one every route shares. The record is opened
/// for append and never truncated; the row is flushed before this returns.
///
/// The open's admission budget is NOT consulted here and needs not be: this
/// function records consent, and a claim beyond [`RESUME_ADMISSION_BUDGET`]
/// stays refused by the open that reads it back. The row is honoured by the
/// first open that admits the claim.
pub fn record_resume_authorization(
    log_path: &Path,
    claim_id: &str,
    author: &str,
) -> anyhow::Result<ResumeAuthorized> {
    let mut log =
        EventLog::open(log_path).map_err(|e| anyhow::anyhow!("{}: {e}", log_path.display()))?;
    let row = authorization_row(log.events(), claim_id, author)
        .map_err(|reason| anyhow::anyhow!("resume authorization refused: {reason}"))?;
    log.append(EventKind::ResumeAuthorized(Box::new(row.clone())))
        .map_err(|e| anyhow::anyhow!("resume authorization not recorded: {e}"))?;
    Ok(row)
}

/// Read-only status over a session log, WITHOUT opening it for append: `telos-runtime
/// daemon status|jobs` MUST NOT mutate the record (and so MUST NOT trigger
/// restart recovery). Replays the log and folds the job table.
pub fn read_status(log_path: &Path) -> anyhow::Result<DaemonStatus> {
    let replayed = telos_agent::eventlog::replay(log_path).map_err(|e| anyhow::anyhow!("{e}"))?;
    let events = replayed.events;
    let session = events
        .iter()
        .find_map(|e| match &e.kind {
            EventKind::SessionStarted(s) => Some(s.session_id.clone()),
            _ => None,
        })
        .unwrap_or_default();
    let mode = events
        .iter()
        .find_map(|e| match &e.kind {
            EventKind::SessionStarted(s) => Some(match s.toolset {
                telos_agent::types::Toolset::Companion => Mode::Companion,
                telos_agent::types::Toolset::Coding => Mode::Workspace,
            }),
            _ => None,
        })
        .unwrap_or(Mode::Workspace);
    let classified = classify_pending_resumes(&events);
    Ok(DaemonStatus {
        session,
        mode,
        jobs: agent_jobs::project(&events),
        pending_inbox: inbox::pending(&events).len(),
        requeued: Vec::new(),
        pending_resumes: classified.admitted,
        refused_resumes: classified.refused,
    })
}

/// The folded job table from a log, read-only (for `telos-runtime daemon jobs`).
pub fn read_jobs(log_path: &Path) -> anyhow::Result<Vec<JobRecord>> {
    Ok(read_status(log_path)?.jobs)
}

#[cfg(test)]
mod tests {
    use super::*;
    use telos_agent::jobs::identity;

    #[test]
    fn read_status_is_read_only_and_folds_the_job_table() {
        // A hand-written v1 log: a session, a submitted heartbeat and a crash.
        let n = std::process::id();
        let dir = std::env::temp_dir().join(format!("intent-w09-readstatus-{n}"));
        std::fs::create_dir_all(&dir).expect("dir");
        let log = dir.join("events.jsonl");
        let id = identity(telos_agent::jobs::JobClass::Heartbeat, "ping", "@every 60");
        let lines = [
            r#"{"v":1,"seq":0,"type":"session_started","session_id":"ses_r","model":"mock/recorded","approval":"sovereign","toolset":"companion"}"#,
            &format!(
                r#"{{"v":1,"seq":1,"type":"job","job":"{id}","op":"submit","class":"heartbeat","prompt":"ping","schedule":"@every 60"}}"#
            ),
            &format!(r#"{{"v":1,"seq":2,"type":"job","job":"{id}","op":"start"}}"#),
        ];
        std::fs::write(&log, lines.join("\n") + "\n").expect("write");
        let before = std::fs::read_to_string(&log).expect("read");
        let status = read_status(&log).expect("read status");
        assert_eq!(status.mode, Mode::Companion);
        assert_eq!(status.jobs.len(), 1);
        assert_eq!(status.jobs[0].state, JobState::Running);
        let after = std::fs::read_to_string(&log).expect("read");
        assert_eq!(before, after, "status MUST NOT mutate the log");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
