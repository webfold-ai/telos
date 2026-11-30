//! Additive event payloads (W04 recovery/claim/lineage, W24 task boundary, W27
//! loop visibility). Split out of `types.rs` to respect the file-line budget;
//! re-exported there so the frozen `telos_agent::types::*` paths are unchanged.

use serde::{Deserialize, Serialize};

use crate::turn::TurnInput;

/// First-class reasoning metadata (W27 T4), attached to the assistant payload.
/// Counts are always known; the body is optional and collapsed by default. The
/// W03′ raw `reasoning:{lines,tokens,body}` stopgap is superseded by this field
/// and remains readable only as a legacy replay fallback.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Reasoning {
    pub lines: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tokens: Option<u64>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub body: Vec<String>,
}

// ═══════════════════════════════════════════════
// Event schema v1 — additive recovery/claim/lineage payloads
// ═══════════════════════════════════════════════

/// Idle classification for a cross-run gap (`docs/DIAGNOSTICS.md` §1 `resume`
/// row). The pure `classify_gap` function that decides this is W24's; v1 fixes
/// the *field's* value set now so the log is stable when W24 lands.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum IdleClass {
    /// The gap was within the same run (no resume needed).
    Active,
    /// The host was up but Intent was not running (`docs/ARCHITECTURE.md` §10:
    /// idle = wall − active).
    Idle,
    /// The host was suspended/offline; `suspend_ms` may be present.
    Suspended,
    /// The host was not running at all; only wall time separates the runs.
    NotRunning,
    /// The monotonic mapping is untrusted or the gap cannot be classified.
    Unknown,
}

/// W24: the pure [`crate::clock::classify_gap`] verdict maps onto the
/// wire spelling without changing semantics.
impl From<crate::clock::GapClass> for IdleClass {
    fn from(g: crate::clock::GapClass) -> Self {
        use crate::clock::GapClass;
        match g {
            GapClass::Active => IdleClass::Active,
            GapClass::Idle => IdleClass::Idle,
            GapClass::Suspended => IdleClass::Suspended,
            GapClass::NotRunning => IdleClass::NotRunning,
            GapClass::Unknown => IdleClass::Unknown,
        }
    }
}

/// How a cross-run gap was measured (`docs/DIAGNOSTICS.md` §1 `resume` row).
/// Recorded, never inferred: a wall-only gap is `wall_uncertain` and MUST NOT
/// be scored for calibration (`docs/ARCHITECTURE.md` §10).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GapDetector {
    /// Same `boot_id`: the boot-relative monotonic difference is trustworthy.
    BootRelative,
    /// Different `boot_id`: only wall time separates the runs; the interval is
    /// `wall_uncertain` and the deterministic detectors must refuse it.
    WallOnly,
}

/// First event of a resumed run: reconstructs the gap since `prev_run_id`
/// (`docs/DIAGNOSTICS.md` §1). `wall_gap_ms` is REQUIRED — a resume without a
/// measured gap is malformed and MUST be rejected on replay, never defaulted
/// to zero (unknown ≠ zero). The `*_ms` fields are optional because a detector
/// may not have fired; absence is unknown, not zero.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ResumeEvent {
    /// The run this run resumes (previous `session_finished`'s run identity).
    pub prev_run_id: String,
    /// Wall milliseconds between the runs; display/offline only.
    pub wall_gap_ms: u64,
    /// Monotonic-sourced active gap when a trusted source exists.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub active_gap_ms: Option<u64>,
    /// Suspend interval, present only when the detector fired.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub suspend_ms: Option<u64>,
    /// Offline interval (host down); the cross-run reconstruction input.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub offline_ms: Option<u64>,
    /// The idle class assigned by the (W24) classifier.
    pub idle: IdleClass,
    /// How the gap was measured.
    pub detector: GapDetector,
}

/// One write-ahead inbox claim (`docs/ARCHITECTURE.md` §6). The claim MUST be
/// appended and flushed BEFORE the input is acked by a `TurnStarted`, so a
/// crash between the two leaves a claim with no ack: the input is recovered as
/// pending, never lost and never double-applied. `claim_id` is the claim
/// identity (assign once in the inbox, reuse on redelivery); the fold keys
/// exactly-once on it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct InboxClaimed {
    pub claim_id: String,
    pub input: TurnInput,
}

/// Lineage record for a fork: the new session was reconstructed from
/// `parent_session` at message `at_message` (event `at_seq`). Fork reads the
/// same record as resume; this event is the attribution edge.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ForkedEvent {
    pub parent_session: String,
    /// The parent **run** identity, sourced from the `clock_anchor` event
    /// governing the fork boundary (`docs/DIAGNOSTICS.md` §1; W24 owns the run
    /// identity). `None` when the record carries no clock anchor (legacy or a
    /// run whose anchor never landed): absence is unknown, and a session id
    /// MUST NOT be aliased into this field — a session is not a run.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent_run_id: Option<String>,
    /// The parent event seq the fork copied up to (inclusive).
    pub at_seq: u64,
    /// The 1-based assistant-message ordinal the fork boundary is named for.
    pub at_message: u64,
}

/// Per-session task identity (`docs/study/comparison-protocol.md` §5.3).
pub type TaskId = u64;

/// W24: a task opened — the first `TurnInput::User` admitted while the main
/// stream was quiescent (`docs/study/comparison-protocol.md` §1.1).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TaskOpenEvent {
    pub turn: u64,
}

/// W24: a task closed — the opening turn and every transitively dispatched
/// stream are terminal. The close instant is `mono_us` of the last terminal
/// event. The identity is the event's common `task_id` field; the open/close
/// instants are the events' sampled triads.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TaskCloseEvent {
    pub reason: crate::clock::task::TaskCloseReason,
    pub active_us: i64,
    pub wall_us: i64,
    pub wall_uncertain: bool,
}

// ═══════════════════════════════════════════════
// Event schema v1 — additive W27 loop-visibility payloads
// ═══════════════════════════════════════════════
//
// W27 adds these *kinds* on top of v1, additive on the wire: a v1 log without
// them replays unchanged, and no existing payload is reinterpreted.

/// The phase of a generic `outcome` pair (W27 T1). A component without a
/// specific row emits `Started` when it begins and `Finished` when it ends;
/// `telos-runtime trace coverage` pairs the two by `subject`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OutcomePhase {
    Started,
    Finished,
}

/// The terminal class of a `Finished` outcome. Absent on `Started`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OutcomeClass {
    Ok,
    Error,
    Cancelled,
}

/// A generic `outcome` row (`docs/DIAGNOSTICS.md` §1): the `Started`/`Finished`
/// pair for components that have no specific event row. `duration_us` is
/// monotonic and present only on `Finished`; absence is unknown, never zero.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OutcomeEvent {
    pub subject: String,
    pub phase: OutcomePhase,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub class: Option<OutcomeClass>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duration_us: Option<i64>,
}

/// Where a `feedback` signal came from (`docs/DIAGNOSTICS.md` §1 `feedback`).
/// `HeldOut` marks a signal derived from the held-out split.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FeedbackSource {
    HeldOut,
    Evolve,
    Operator,
    Counterfactual,
    Unknown,
}

/// The split a `feedback` signal is charged to. `Evolve` is the training split;
/// `HeldOut`, `Ood` and `None` are not.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SplitTag {
    Evolve,
    HeldOut,
    Ood,
    None,
}

/// The `feedback` row (`docs/DIAGNOSTICS.md` §1). `signal` is the measured
/// quantity, `attribution` its provenance (component/round), `split` the
/// disjoint split the signal belongs to.
///
/// The invariant is enforced on **every** path, not just [`FeedbackEvent::new`]:
/// the fields are private (a struct literal cannot name them) and `Deserialize`
/// goes through the validating `TryFrom` below, so a hand-written log line with
/// `{"source":"held_out","split":"evolve"}` is a typed decode error and replay
/// fails closed. A held-out-derived signal MUST NOT be tagged `Evolve`
/// ([`FeedbackEvent::split_admissible`], W17's dependency).
///
/// ```compile_fail
/// use telos_agent::types::{FeedbackEvent, FeedbackSource, SplitTag};
/// // Private fields: a struct literal MUST NOT compile.
/// let _ = FeedbackEvent {
///     source: FeedbackSource::HeldOut,
///     subject: "heldout/trial".into(),
///     signal: "s=0.9".into(),
///     attribution: "evolver/r7".into(),
///     split: SplitTag::Evolve,
/// };
/// ```
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "FeedbackEventWire")]
pub struct FeedbackEvent {
    source: FeedbackSource,
    subject: String,
    signal: String,
    attribution: String,
    split: SplitTag,
}

/// The wire shape [`FeedbackEvent`] decodes through. Kept separate so the
/// validating `TryFrom` is the only path from bytes to a `FeedbackEvent`; the
/// field set (and `deny_unknown_fields`) is preserved on the wire.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct FeedbackEventWire {
    source: FeedbackSource,
    subject: String,
    signal: String,
    attribution: String,
    split: SplitTag,
}

/// The decode-time guard: `serde` calls this for every `feedback` line, so the
/// inadmissible pair cannot be admitted by deserialization (only by `new`'s
/// checked path).
impl TryFrom<FeedbackEventWire> for FeedbackEvent {
    type Error = SplitViolation;

    fn try_from(wire: FeedbackEventWire) -> Result<Self, Self::Error> {
        Self::new(
            wire.source,
            &wire.subject,
            &wire.signal,
            &wire.attribution,
            wire.split,
        )
    }
}

/// The refusal when a feedback pair would tag a held-out-derived signal with
/// the training split.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SplitViolation {
    pub source: FeedbackSource,
    pub split: SplitTag,
}

impl std::fmt::Display for SplitViolation {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "inadmissible split: source={:?} tagged split={:?} (held-out-derived feedback MUST NOT train)",
            self.source, self.split
        )
    }
}

impl std::error::Error for SplitViolation {}

impl FeedbackEvent {
    /// The pure split predicate (W27 data invariant). `Evolve` is the training
    /// split; a signal whose source is `HeldOut` may never be tagged `Evolve`.
    /// Every other combination is admissible.
    pub const fn split_admissible(source: FeedbackSource, split: SplitTag) -> bool {
        !matches!((source, split), (FeedbackSource::HeldOut, SplitTag::Evolve))
    }

    /// Construct a feedback row, refusing the inadmissible (held-out, `Evolve`)
    /// pair. The only public constructor; `Deserialize` routes through the same
    /// check (`TryFrom<FeedbackEventWire>`), so no path admits the pair.
    pub fn new(
        source: FeedbackSource,
        subject: &str,
        signal: &str,
        attribution: &str,
        split: SplitTag,
    ) -> Result<Self, SplitViolation> {
        if !Self::split_admissible(source, split) {
            return Err(SplitViolation { source, split });
        }
        Ok(Self {
            source,
            subject: subject.to_string(),
            signal: signal.to_string(),
            attribution: attribution.to_string(),
            split,
        })
    }

    /// The signal's source (held-out vs training side).
    pub fn source(&self) -> FeedbackSource {
        self.source
    }

    /// The subject the signal is about.
    pub fn subject(&self) -> &str {
        &self.subject
    }

    /// The measured quantity (already formatted by the emitter).
    pub fn signal(&self) -> &str {
        &self.signal
    }

    /// The provenance (component/round) the signal is attributed to.
    pub fn attribution(&self) -> &str {
        &self.attribution
    }

    /// The disjoint split the signal is charged to.
    pub fn split(&self) -> SplitTag {
        self.split
    }
}

/// A guard-trip cut-in (`guard_trip`, W27 T5). `rule` is the exact policy text
/// that fired, `target` the action it blocked, and `grant_window` the window
/// `grant` would grant (`None` is unknown, rendered `—`). Emitted by the
/// approvals boundary; the TUI's `Queue` is no longer the only source.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GuardTripEvent {
    pub rule: String,
    pub target: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub grant_window: Option<String>,
}

/// A plan cut-in (`plan_proposed`, W27 T5). `rule` is the plan-mode policy text
/// (why approval is requested), `target` the numbered plan, and `grant_window`
/// the window an approval would grant (`None` is unknown, rendered `—`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PlanProposedEvent {
    pub rule: String,
    pub target: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub grant_window: Option<String>,
}

/// One `notes` tool operation (`note`, W31 T7). Additive on schema v1: a v1 log
/// without it replays unchanged. The row records what the tool did to the
/// append-only store; the store record itself is the evidence.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NoteEvent {
    /// `list` | `add` | `reply` | `relocate`.
    pub op: String,
    /// The record id the op created; absent for `list`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note_id: Option<String>,
    /// The repo-relative document path.
    pub doc: String,
    /// The author's wire spelling (`operator` | `agent:<session>`).
    pub author: String,
    pub session: String,
    /// The record kind the op wrote; absent for `list`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<String>,
    /// Required when the author is an agent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub receipt_id: Option<String>,
}

/// One editor save (`edit`, W31 T6). Additive on schema v1: the before/after
/// whole-file hashes are the same content-hash vocabulary as the W02 edit
/// anchor and the W31 note anchor (control D10).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EditEvent {
    /// The repo-relative path saved.
    pub path: String,
    /// The content hash at open (the stale-write reference).
    pub before_hash: String,
    /// The content hash written.
    pub after_hash: String,
    pub session: String,
}

/// One scheduler job operation (`job`, W09). Additive on schema v1: a v1 log
/// without it replays unchanged. The log is the authority for job identity and
/// state — the daemon reconstructs its scheduler table by folding these rows,
/// and a crash mid-job is recovered from the last row's state, never from
/// in-memory counters.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct JobEvent {
    /// The job identity. Stable across restarts (content-addressed on submit).
    pub job: String,
    pub op: JobOp,
    /// `cron` | `heartbeat` | `one_shot` on `submit`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub class: Option<String>,
    /// The prompt the job runs; required on `submit`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prompt: Option<String>,
    /// The schedule spelling: a cron expression, `@every <secs>`, or `@at <epoch_secs>`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub schedule: Option<String>,
    /// Why the job was removed, finished or re-queued (`restart`, `operator`, …).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    /// The `finish` verdict; absent while a job has not finished.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ok: Option<bool>,
    /// The daemon session that emitted the row.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session: Option<String>,
}

/// The job lifecycle operations. `submit`/`remove` are the `schedule` tool's
/// calls (through the single dispatch seam); `start`/`finish`/`requeue` are the
/// daemon's.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum JobOp {
    Submit,
    Remove,
    Start,
    Finish,
    Requeue,
}

/// INTENT-SUP-W2-T1: a fleet supervisor launch request, appended BEFORE the
/// launch is called. The reservation is already durable in the state file when
/// this row is written, so a log whose last `fleet_task` row has no matching
/// `fleet_lease` names a launch that was cut between the two — a crash, visible
/// rather than silent.
///
/// `generation` is the lease generation reserved for the attempt; `paths` are
/// the owned paths that generation reserves. Both are the durable facts, not an
/// in-memory counter (`JobEvent`'s precedent, `payloads.rs:425-426`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FleetTaskEvent {
    /// The fleet task id (`[[task]] id`).
    pub task: String,
    /// The lease generation reserved for this attempt; never `0`.
    pub generation: u64,
    /// The absolute owned paths the generation reserves.
    pub paths: Vec<String>,
    /// The revision the task was approved against.
    pub base_revision: String,
}

/// INTENT-SUP-W2-T1: the outcome of a launch request. `taken` is a running
/// writer under that generation; `refused` carries the closed-set `cause` and
/// released nothing. A refused row with no `cause` is refused by
/// [`FleetReceiptEvent::is_well_formed`]'s sibling check in the fold
/// (`telos-runtime::fleet::fold_ledger`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FleetLeaseEvent {
    /// The task this is about.
    pub task: String,
    /// The generation the launch was called under.
    pub generation: u64,
    /// `taken` or `refused`.
    pub outcome: FleetLeaseOutcome,
    /// The closed-set cause, required on `refused` and absent on `taken`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cause: Option<String>,
    /// What was observed, in the checker's own words.
    pub detail: String,
    /// The task↔session correlation: the OpenCode session (`^ses…`) the dispatch
    /// resolved or created for this task, recorded on the `taken` outcome so a
    /// later fold — and an operator reading the log — names the exact session
    /// behind a lease instead of re-querying the server by title. Absent on
    /// `refused` (nothing ran) and on a route that dispatched without naming a
    /// session (the injected test and CLI-tick routes).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session: Option<String>,
    /// The task↔reservation correlation: the `r-<digits>` budget row the launch
    /// was taken under, recorded on the `taken` outcome so the settlement of
    /// that row is reachable from the log alone. `telos_runtime::fleet::
    /// ReservationGrant` exists only inside the tick that took the row, so
    /// without this column neither a restarted process nor the integrator can
    /// name the reservation an integration settles. Absent on `refused` (nothing
    /// ran, so nothing was held) and on a launch that took no reservation.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reservation: Option<String>,
}

/// `taken` or `refused`. Two members: a launch either got a writer or it did
/// not, and an unknown spelling is a parse refusal rather than a third state.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FleetLeaseOutcome {
    /// The launch ran; a writer holds this generation.
    Taken,
    /// The launch was refused; `cause` names why and the lease was released.
    Refused,
}

/// INTENT-SUP-W2-T1: a launch's receipt or its blocker. `receipt` names the
/// returned artifact's path; `blocker` records the closed-set cause for work
/// that did not launch. The two are separate rows because a receipt is a
/// completion artifact and a blocker is a non-launch — folding them together
/// would let a returned task read as blocked or the reverse.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FleetReceiptEvent {
    /// The task this is about.
    pub task: String,
    /// The generation it ran under.
    pub generation: u64,
    /// `receipt` or `blocker`.
    pub kind: FleetRecordKind,
    /// The closed-set cause; required on `blocker`, absent on `receipt`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cause: Option<String>,
    /// The receipt path; required on `receipt`, absent on `blocker`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub receipt: Option<String>,
    /// The artifact integrity column: the content address of the receipt BODY
    /// (telos's SHA3-256 address, [`crate::receipt::receipt_integrity`]). The
    /// path above is provenance — where the bytes came from; this is the thing
    /// a verifier can check and an index can key on. Absent on a blocker (there
    /// is no receipt) and absent on a receipt whose body could not be read
    /// (the address of unreadable bytes is not a claim anyone can check).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub integrity: Option<String>,
    /// What was observed.
    pub detail: String,
}

/// `receipt` or `blocker`. Same two-member discipline as
/// [`FleetLeaseOutcome`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FleetRecordKind {
    /// The task returned and this row names its artifact.
    Receipt,
    /// The task did not launch and this row names the cause.
    Blocker,
}

impl JobEvent {
    pub fn submit(
        job: &str,
        class: &str,
        prompt: &str,
        schedule: &str,
        session: Option<&str>,
    ) -> Self {
        Self {
            job: job.to_string(),
            op: JobOp::Submit,
            class: Some(class.to_string()),
            prompt: Some(prompt.to_string()),
            schedule: Some(schedule.to_string()),
            reason: None,
            ok: None,
            session: session.map(str::to_string),
        }
    }

    pub fn remove(job: &str, reason: &str, session: Option<&str>) -> Self {
        Self {
            job: job.to_string(),
            op: JobOp::Remove,
            class: None,
            prompt: None,
            schedule: None,
            reason: Some(reason.to_string()),
            ok: None,
            session: session.map(str::to_string),
        }
    }

    pub fn start(job: &str, session: Option<&str>) -> Self {
        Self {
            job: job.to_string(),
            op: JobOp::Start,
            class: None,
            prompt: None,
            schedule: None,
            reason: None,
            ok: None,
            session: session.map(str::to_string),
        }
    }

    pub fn finish(job: &str, ok: bool, reason: &str, session: Option<&str>) -> Self {
        Self {
            job: job.to_string(),
            op: JobOp::Finish,
            class: None,
            prompt: None,
            schedule: None,
            reason: Some(reason.to_string()),
            ok: Some(ok),
            session: session.map(str::to_string),
        }
    }

    /// A crash-recovery re-queue with a recorded reason (never a silent drop).
    pub fn requeue(job: &str, reason: &str, session: Option<&str>) -> Self {
        Self {
            job: job.to_string(),
            op: JobOp::Requeue,
            class: None,
            prompt: None,
            schedule: None,
            reason: Some(reason.to_string()),
            ok: None,
            session: session.map(str::to_string),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// W27/T1 data invariant (W17 depends on it): a held-out-derived feedback
    /// signal tagged `Evolve` is impossible, both through the predicate and the
    /// only constructor. This is the anchor `scripts/w27-controls.py` mutates.
    #[test]
    fn split_tag_refuses_held_out_evolve() {
        assert!(
            !FeedbackEvent::split_admissible(FeedbackSource::HeldOut, SplitTag::Evolve),
            "held-out-derived feedback MUST NOT be tagged Evolve"
        );
        for source in [
            FeedbackSource::Evolve,
            FeedbackSource::Operator,
            FeedbackSource::Counterfactual,
            FeedbackSource::Unknown,
        ] {
            assert!(
                FeedbackEvent::split_admissible(source, SplitTag::Evolve),
                "{source:?} may train"
            );
        }
        assert!(FeedbackEvent::split_admissible(
            FeedbackSource::HeldOut,
            SplitTag::HeldOut
        ));

        let err = FeedbackEvent::new(
            FeedbackSource::HeldOut,
            "heldout/trial",
            "s=0.9",
            "evolver/r7",
            SplitTag::Evolve,
        )
        .expect_err("constructor MUST refuse held-out/Evolve");
        assert_eq!(err.source, FeedbackSource::HeldOut);
        assert_eq!(err.split, SplitTag::Evolve);

        let ok = FeedbackEvent::new(
            FeedbackSource::HeldOut,
            "heldout/trial",
            "s=0.9",
            "evolver/r7",
            SplitTag::HeldOut,
        )
        .expect("held-out/HeldOut is admissible");
        assert_eq!(ok.split, SplitTag::HeldOut);
    }

    /// W27: the payloads round-trip on the wire; the outcome pair carries its
    /// subject and phase, feedback the whole split tuple, and the guard/plan
    /// cut-ins carry `rule`/`target`/`grant_window`. (The `EventKind` tag
    /// mapping and replay live in `telos-agent`.)
    #[test]
    fn w27_visibility_payloads_round_trip() {
        let outcome = OutcomeEvent {
            subject: "turn:s:0".into(),
            phase: OutcomePhase::Started,
            class: None,
            duration_us: None,
        };
        let line = serde_json::to_string(&outcome).unwrap_or_default();
        assert!(!line.contains("class"), "unknown class omitted: {line}");
        let back: OutcomeEvent = serde_json::from_str(&line).expect("outcome round-trips");
        assert_eq!(back.subject, "turn:s:0");
        assert_eq!(back.phase, OutcomePhase::Started);

        let feedback = FeedbackEvent::new(
            FeedbackSource::HeldOut,
            "subject",
            "s=0.81",
            "round 7",
            SplitTag::HeldOut,
        )
        .expect("admissible");
        let line = serde_json::to_string(&feedback).unwrap_or_default();
        let back: FeedbackEvent = serde_json::from_str(&line).expect("feedback round-trips");
        assert_eq!(back.source, FeedbackSource::HeldOut);
        assert_eq!(back.split, SplitTag::HeldOut);

        let guard = GuardTripEvent {
            rule: "outside the work dir".into(),
            target: "write /etc/hosts".into(),
            grant_window: Some("5m".into()),
        };
        let json = serde_json::to_string(&guard).unwrap_or_default();
        assert!(json.contains("\"grant_window\":\"5m\""), "{json}");
        let back: GuardTripEvent = serde_json::from_str(&json).expect("guard round-trips");
        assert_eq!(back.rule, "outside the work dir");

        let plan = PlanProposedEvent {
            rule: "plan mode".into(),
            target: "1. read 2. write".into(),
            grant_window: None,
        };
        let json = serde_json::to_string(&plan).unwrap_or_default();
        let back: PlanProposedEvent = serde_json::from_str(&json).expect("plan round-trips");
        assert!(back.grant_window.is_none());
    }

    /// W27/T6: the estimate/actual payloads round-trip; an unknown bound stays
    /// omitted, never serialized as zero.
    #[test]
    fn estimate_and_actual_payloads_round_trip() {
        let estimate = crate::calibration::Estimate {
            scope: "tool".into(),
            subject: "call_1".into(),
            declared_us: Some(120_000),
            lo_us: None,
            hi_us: None,
            source: crate::calibration::EstimateSource::Heuristic,
        };
        let json = serde_json::to_string(&estimate).unwrap_or_default();
        assert!(json.contains("\"declared_us\":120000"), "{json}");
        let back: crate::calibration::Estimate =
            serde_json::from_str(&json).expect("estimate round-trips");
        assert_eq!(back.declared_us, Some(120_000));

        let actual = crate::calibration::Actual {
            subject: "call_1".into(),
            elapsed_us: Some(150_000),
            wall_uncertain: false,
        };
        let json = serde_json::to_string(&actual).unwrap_or_default();
        let back: crate::calibration::Actual =
            serde_json::from_str(&json).expect("actual round-trips");
        assert_eq!(back.subject, "call_1");
    }

    /// W27/T4: `Reasoning` round-trips with its counts and body; the assistant
    /// wiring (absence omitted, legacy replay) is covered by the W27 fold tests.
    #[test]
    fn reasoning_payload_round_trips() {
        let with = Reasoning {
            lines: 3,
            tokens: Some(40),
            body: vec!["a".into(), "b".into(), "c".into()],
        };
        let json = serde_json::to_string(&with).unwrap_or_default();
        assert!(json.contains("\"lines\":3"), "{json}");
        let back: Reasoning = serde_json::from_str(&json).expect("reasoning round-trips");
        assert_eq!(back.lines, 3);
        assert_eq!(back.tokens, Some(40));
        assert_eq!(back.body.len(), 3);
    }
}
