//! W2 T1 (`docs/SWARM.md` §8) — the reconcile tick, reserve-before-launch.
//!
//! The decision half of [`crate::fleet`]: the parent module holds the state
//! file's read/write half (the closed-schema parser, the atomic save, the
//! cross-task invariants), and this module holds the flock, the reservation,
//! the injected launch and the blockers a non-launch records. Split out of
//! `fleet.rs` for the line budget; every `pub` item here is re-exported by the
//! parent, so its path there is unchanged by the split.

use std::collections::BTreeMap;
use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use super::{check_absolute, file_name, FleetState, FleetTask, StateError, TaskState};
use crate::fleet_ledger::Ledger;
use crate::host::{admit, AdmissionPolicy, HostSampler, HostStatVfs, Refusal, Verdict};

// ---------------------------------------------------------------------------
// W2 T1 (`docs/SWARM.md` §8) — the reconcile tick, reserve-before-launch.
//
// The tick is the only thing in this module that writes, and it writes only
// through [`FleetState::save`]. Its decision half takes the launch as an
// injected closure, so the launch route — the OpenCode session, which
// `docs/FLEET-SUPERVISOR.md` records as unread behind a 401 — is a parameter of
// the test rather than a dependency of the policy.
//
// Four properties are encoded rather than assumed.
//
// - **Reserve before launch.** The lease is written under a `flock` on
//   `<state>.lock` and the file is renamed into place *before* the injected
//   launch is called. A launch without a durable lease has no writer to
//   attribute, so it is two writers on one path waiting to happen.
// - **A refused launch is a `Result`, and it keeps no lease.** The reservation
//   is released back to `pending` at the generation it was taken at, and the
//   refusal is a blocker with a named cause. Never a panic, never a silent
//   drop, never a held lease with no writer behind it.
// - **Expiry is never recovery.** Nothing here recovers a lease; the one that
//   reserves is the one that launched. `stale_after_secs` is a quarantine
//   threshold and this tick does not read it — see
//   [`TickOutcome::recovery_permitted`].
// - **Silence is a defect.** Eligible work with free capacity and no launch is
//   a blocker with a cause from the closed set, never nothing.
// - **Host capacity is decided before the first reservation.** A gated tick
//   ([`tick_gated`]) takes one host reading per tick and admits it under
//   [`launch_policy`]; a refusal launches nothing, reserves nothing, keeps no
//   lease, and gives every launchable task the same closed-set cause, because
//   one reading of this machine is one fact about every task the tick would have
//   started. The refusal is ledger-carrying: a gated [`tick_with_ledger`] writes
//   one `host_refused: <reason>` blocker row per refused task, and the fold reads
//   it back as the same cause, never as `malformed`. This is
//   `docs/DIAGNOSTICS.md` §7.5's *host capacity* row, which is what refuses a
//   launch, and it is why the two storage floors exist: they were the figures
//   that were missing when a filesystem with 463G "free" returned `ENOSPC`
//   (`docs/reviews/opencode-storage-postmortem.md` §2).

// `flock(2)` from the platform libc, declared here rather than taken as a
// dependency: this module takes no dependency edge for one syscall, matching
// the parser's decision above. `LOCK_EX` and `LOCK_UN` are Linux's 2 and 8.
extern "C" {
    fn flock(fd: i32, operation: i32) -> i32;
}
const LOCK_EX: i32 = 2;
const LOCK_UN: i32 = 8;

/// An exclusive advisory lock on `<state>.lock`, released on drop. Held across
/// the re-read, the mutation and the rename, and *not* across the launch: the
/// lock serialises the reserve step between supervisors, not their pipelines.
struct ReserveLock(std::fs::File);

impl ReserveLock {
    /// The lock path for a state file: the file name plus `.lock`, beside it.
    pub fn path_for(state_path: &Path) -> PathBuf {
        let name = file_name(state_path);
        match state_path.parent() {
            Some(directory) => directory.join(format!("{name}.lock")),
            None => PathBuf::from(format!("{name}.lock")),
        }
    }

    fn acquire(state_path: &Path) -> Result<Self, StateError> {
        let path = Self::path_for(state_path);
        let file = fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(false)
            .open(&path)
            .map_err(|source| StateError::Io {
                path: path.clone(),
                source,
            })?;
        // SAFETY: `file` owns the descriptor for the duration of the call and
        // outlives the syscall, which takes an int fd and nothing else.
        let rc = unsafe { flock(std::os::fd::AsRawFd::as_raw_fd(&file), LOCK_EX) };
        if rc != 0 {
            return Err(StateError::Io {
                path,
                source: std::io::Error::last_os_error(),
            });
        }
        Ok(Self(file))
    }
}

impl Drop for ReserveLock {
    fn drop(&mut self) {
        // SAFETY: the descriptor is owned here and is not used afterwards.
        unsafe {
            flock(std::os::fd::AsRawFd::as_raw_fd(&self.0), LOCK_UN);
        }
    }
}

/// The closed set of machine-readable causes the tick records. Every blocker is
/// one of these; "the lead ended its turn" is not a member and cannot be
/// recorded.
///
/// `previous_writer_alive` and `opencode_unavailable` name observations this
/// module does not have — a `/proc` liveness probe and a transport — so they
/// are in the set for the callers that own those observations. Constructing
/// either here without one would be a cause with no evidence behind it, which
/// is the claim W1's controls already refuse.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BlockerCause {
    /// Another task's live lease already names one of this task's owned paths.
    LeaseConflict,
    /// The previous writer was observed alive, so its lease is not recoverable.
    PreviousWriterAlive,
    /// A dependency names no task, or is integrated with no receipt to verify.
    DependencyUnverified,
    /// A dependency exists but carries no verified integration yet: the
    /// integrator has produced no row to unlock the dependent.
    IntegratorUnavailable,
    /// The launch refused; rendered `dispatch_error: <e>`.
    DispatchError(String),
    /// The host-capacity admission refused this tick before any reservation was
    /// taken; rendered `host_refused: <reason_name>`, where the name is the
    /// closed set [`crate::host::Refusal::reason_name`] fixes:
    /// `bytes_below_floor`, `inodes_below_floor`, `unknown_field` and the rest.
    ///
    /// A gated ledger-carrying tick — [`tick_with_ledger`] with a gate — writes
    /// one blocker row per refused task carrying this cause, and
    /// [`crate::fleet_ledger`]'s `parse_cause` reads `host_refused: <reason_name>`
    /// back as this variant: the closed set is enforced on the read as well as
    /// on the write, and a gated refusal round-trips rather than folding back as
    /// `malformed`.
    HostRefused(String),
    /// The budget account refused this launch; rendered `budget_refused:
    /// <message>`. Constructed by [`super::budget_lease`] — never from a figure a
    /// caller typed: it is the refusal of [`crate::budget::reserve`] (carrying
    /// the requested and the spendable figure), of an account record that is not
    /// the authority, or [`super::budget_lease::LeaseRefusal::NoReservation`],
    /// the refusal a launch reached with no reservation at all.
    ///
    /// The closed set names it so a launch that could not be afforded is a cause
    /// in the durable ledger rather than a `dispatch_error` carrying a message:
    /// [`crate::fleet_ledger::fold_ledger`] reads `budget_refused: ` back as
    /// this variant.
    BudgetRefused(String),
    /// The launch route could not be reached. Constructed by the caller that
    /// owns the transport.
    OpencodeUnavailable,
    /// `[fleet] refill = false` with launchable work and free capacity.
    DispatchDisabled,
}

impl BlockerCause {
    /// The code as printed. `dispatch_error` carries its message, so its string
    /// is `dispatch_error: <e>` and not a bare code.
    pub fn as_str(&self) -> String {
        match self {
            Self::LeaseConflict => "lease_conflict".to_string(),
            Self::PreviousWriterAlive => "previous_writer_alive".to_string(),
            Self::DependencyUnverified => "dependency_unverified".to_string(),
            Self::IntegratorUnavailable => "integrator_unavailable".to_string(),
            Self::DispatchError(error) => format!("dispatch_error: {error}"),
            Self::HostRefused(reason) => format!("host_refused: {reason}"),
            Self::BudgetRefused(reason) => format!("budget_refused: {reason}"),
            Self::OpencodeUnavailable => "opencode_unavailable".to_string(),
            Self::DispatchDisabled => "dispatch_disabled".to_string(),
        }
    }
}

impl fmt::Display for BlockerCause {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.as_str())
    }
}

/// One recorded non-launch: the cause, the task it is about, and the sentence
/// that makes it checkable.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Blocker {
    /// The task that did not launch.
    pub task: String,
    /// The closed-set cause.
    pub cause: BlockerCause,
    /// What was observed.
    pub detail: String,
}

impl Blocker {
    fn new(task: &str, cause: BlockerCause, detail: impl Into<String>) -> Self {
        Self {
            task: task.to_string(),
            cause,
            detail: detail.into(),
        }
    }

    /// `blocker: <cause> task `id`: <detail>` — the line every surface prints.
    pub fn line(&self) -> String {
        format!(
            "blocker: {} task `{}`: {}",
            self.cause, self.task, self.detail
        )
    }
}

/// Why an injected launch refused. Every launch is a `Result`, and the variants
/// carry the causes the closed set reserves for the transport and the budget.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LaunchError {
    /// The route could not be reached; recorded as `opencode_unavailable`.
    Unavailable(String),
    /// The route refused the launch; recorded as `dispatch_error: <e>`.
    Dispatch(String),
    /// The budget refused the launch before the route was reached; recorded as
    /// `budget_refused: <e>` ([`BlockerCause::BudgetRefused`]). Constructed by
    /// [`super::budget_lease`], so the message is a budget refusal and never a
    /// sentence a caller wrote about the money.
    Budget(super::budget_lease::LeaseRefusal),
}

impl LaunchError {
    fn cause(&self) -> BlockerCause {
        match self {
            Self::Unavailable(_) => BlockerCause::OpencodeUnavailable,
            Self::Dispatch(message) => BlockerCause::DispatchError(message.clone()),
            Self::Budget(refusal) => refusal.cause(),
        }
    }
}

impl fmt::Display for LaunchError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unavailable(message) => write!(f, "launch route unavailable: {message}"),
            Self::Dispatch(message) => write!(f, "launch refused: {message}"),
            Self::Budget(refusal) => write!(f, "budget refused the launch: {refusal}"),
        }
    }
}

// ---------------------------------------------------------------------------
// Host capacity (`docs/DIAGNOSTICS.md` §7.5)
// ---------------------------------------------------------------------------

/// The launch path's free-byte floor on the sampled scratch root: 64 GiB. The
/// policy owner's call (`docs/reviews/opencode-storage-postmortem.md` §2), and
/// the headroom a launch must find free before its copy or its `target/` may
/// start. A reading below it refuses as `bytes_below_floor`.
///
/// Nothing is purged to make room: below the floor the tick refuses, and a purge
/// is an owner-authorised decision about which of the owner's trees is
/// disposable, not this path's.
pub const LAUNCH_MIN_FREE_DISK_BYTES: u64 = 64 * 1024 * 1024 * 1024;

/// The launch path's free-inode floor: 100_000 inodes. Independent of the byte
/// floor, so a filesystem can pass one and fail the other.
///
/// `statvfs(2)` reports `f_files = f_favail = 0` on btrfs, and the scratch root
/// on the measured host is btrfs, so this arm is **inert there**: [`admit`]
/// skips it and names `fs.disk.stat.available_inodes` among `unreported`, which
/// is why the byte floor is the one that refuses on btrfs and this is the one
/// that refuses on a tmpfs. It is a real reading either way, not a hole.
pub const LAUNCH_MIN_FREE_INODES: u64 = 100_000;

/// The policy the launch path admits under: [`AdmissionPolicy`]'s own defaults
/// for memory, CPU and pressure, with the two storage floors above set. One
/// reading of the whole policy, so a floor is changed in one place.
///
/// The memory, CPU and pressure figures are the module's defaults and not this
/// file's choice; they are named here because the launch path is where they
/// first take effect.
pub fn launch_policy() -> AdmissionPolicy {
    AdmissionPolicy {
        min_free_disk_bytes: LAUNCH_MIN_FREE_DISK_BYTES,
        min_free_inodes: LAUNCH_MIN_FREE_INODES,
        ..AdmissionPolicy::default()
    }
}

/// The host-capacity admission the launch path consults before it reserves:
/// `docs/DIAGNOSTICS.md` §7.5's *host capacity* row over one snapshot, under
/// [`launch_policy`] by default.
///
/// It reads and decides. It launches nothing, reserves nothing and stops
/// nothing, and it is a parameter of [`tick_gated`] for the same reason
/// `launch` is: the reading is the tick's to take, and a test drives this
/// decision with a [`HostSampler`] over a fixture root rather than with the
/// capacity of the machine running the test.
///
/// Cost: one sample per tick — 4 cgroup files, 3 PSI files, `proc/meminfo`,
/// `proc/cpuinfo`, `proc/self/cgroup`, `proc/self/status` and one `statvfs(2)`
/// per filesystem target — plus one [`admit`], which is O(F) in the F sampled
/// filesystems.
pub struct LaunchGate {
    sampler: HostSampler,
    policy: AdmissionPolicy,
}

impl LaunchGate {
    /// The gate over a live host: `procfs` and `statvfs(2)` under `root`, under
    /// [`launch_policy`].
    pub fn host(root: impl Into<PathBuf>) -> Self {
        Self::new(
            HostSampler::new(root, Box::new(HostStatVfs)),
            launch_policy(),
        )
    }

    /// The gate over a given sampler and policy. A sampler over a fixture root is
    /// how a test reaches this decision without this machine's capacity.
    pub fn new(sampler: HostSampler, policy: AdmissionPolicy) -> Self {
        Self { sampler, policy }
    }

    /// The policy this gate admits under.
    pub fn policy(&self) -> &AdmissionPolicy {
        &self.policy
    }

    /// Sample now and decide. `now` stamps the sample and is the decision's
    /// instant, so this reading's age is zero by construction: the `stale_sample`
    /// arm is reached by calling [`admit`] over a snapshot the caller already
    /// holds, not from here.
    pub fn check(&self, now: SystemTime) -> Verdict {
        admit(&self.sampler.sample_at(now), &self.policy, now)
    }
}

/// What a launch is asked to do. Handed to the injected closure *after* the
/// lease is durable on disk, so the closure can re-read the state file and find
/// its own reservation already there.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LaunchRequest {
    /// The task to run.
    pub task: String,
    /// The lease generation reserved for this attempt.
    pub generation: u64,
    /// The paths this writer owns exclusively under that generation.
    pub paths: Vec<PathBuf>,
    /// The revision the task was approved against.
    pub base_revision: String,
}

/// One launched task: the task, the generation reserved for it, the paths the
/// writer holds, and the OpenCode session it was deployed through when the route
/// names one (`docs/SWARM.md` §8: the task↔session correlation).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Launched {
    /// The task id.
    pub task: String,
    /// The lease generation reserved before the launch.
    pub generation: u64,
    /// The paths reserved.
    pub paths: Vec<PathBuf>,
    /// The session the route dispatched through, when it names one.
    pub session: Option<String>,
}

/// What one tick decided and did.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TickOutcome {
    /// Tasks launched this tick, in file order.
    pub launched: Vec<Launched>,
    /// Tasks this tick landed: a lease-holding task whose return carried a
    /// witness, released to `integrated` with that receipt recorded. Empty on a
    /// tick that observed no return. The state file and the ledger's
    /// `fleet_receipt` rows are the durable form of the same fact.
    pub integrated: Vec<String>,
    /// Lease-holding tasks *after* the tick.
    pub active: u32,
    /// `target_active − active` before the tick, saturating at 0: the number of
    /// slots this tick was allowed to fill.
    pub capacity: u32,
    /// `active < floor_active`. An urgent tick re-ticks at once; there is no
    /// sleep in this function under any outcome.
    pub urgent: bool,
    /// Milliseconds until the next ordinary tick: `0` when urgent, else
    /// `[fleet] tick_ms`. `0` means re-tick immediately, never "never again".
    pub next_tick_ms: u64,
    /// Named causes for everything that did not launch and had reason not to.
    /// Never empty while `launched` is empty and eligible work had capacity.
    pub blockers: Vec<Blocker>,
}

impl TickOutcome {
    /// Always `false`: this tick recovers no lease. A lease is recoverable only
    /// after the previous writer is observed stopped, and no observation lives
    /// in the state file or in this function.
    pub const fn recovery_permitted(&self) -> bool {
        false
    }
}

/// What a reservation attempt produced.
enum Reserved {
    /// The lease is durable at `generation`; the launch may now run.
    Held {
        generation: u64,
        request: LaunchRequest,
    },
    /// The reservation was refused, with the cause and what was observed.
    Refused(Blocker),
}

/// One task's launchability, and why not when it is not.
struct Candidate {
    id: String,
    /// `None` when the task may launch; the cause and observation otherwise.
    block: Option<(BlockerCause, String)>,
}

/// Reduce the population to the tasks that may launch now: approved ∧ pending ∧
/// unowned ∧ every dependency verified, in file order.
///
/// Cost: O(tasks · (depends_on + owned_paths)) path and id comparisons against a
/// BTreeMap of the live leases' holders. One pass, no recursion, plus
/// O(lease-holding owned_paths) records beyond the output.
fn candidates(state: &FleetState) -> Vec<Candidate> {
    let by_id: BTreeMap<&str, &FleetTask> = state
        .tasks
        .iter()
        .map(|task| (task.id.as_str(), task))
        .collect();
    // Path → the ids of the tasks whose live lease names it.
    let mut holders: BTreeMap<&Path, Vec<&str>> = BTreeMap::new();
    for task in &state.tasks {
        if !task.state.holds_lease() {
            continue;
        }
        for path in &task.owned_paths {
            let held = holders.entry(path.as_path()).or_default();
            if !held.contains(&task.id.as_str()) {
                held.push(task.id.as_str());
            }
        }
    }
    let mut out = Vec::with_capacity(state.tasks.len());
    for task in &state.tasks {
        if !task.approved {
            out.push(Candidate {
                id: task.id.clone(),
                block: Some((
                    BlockerCause::DispatchDisabled,
                    "the lead has not approved this task; it is never dispatched".to_string(),
                )),
            });
            continue;
        }
        if task.state != TaskState::Pending {
            out.push(Candidate {
                id: task.id.clone(),
                block: Some((
                    BlockerCause::PreviousWriterAlive,
                    format!(
                        "state = {}: a writer holds this task's lease and this tick does not \
                         recover it",
                        task.state
                    ),
                )),
            });
            continue;
        }
        let mut unmet: Option<(BlockerCause, String)> = None;
        for dependency in &task.depends_on {
            let hit = match by_id.get(dependency.as_str()) {
                None => Some((
                    BlockerCause::DependencyUnverified,
                    format!("`{dependency}` names no task in the file"),
                )),
                Some(other) if other.state != TaskState::Integrated => Some((
                    BlockerCause::IntegratorUnavailable,
                    format!(
                        "`{dependency}` is {} with no verified integration",
                        other.state
                    ),
                )),
                Some(other) if other.receipt.is_none() => Some((
                    BlockerCause::DependencyUnverified,
                    format!(
                        "`{dependency}` is integrated with no `receipt`, so its integration is \
                         unverified"
                    ),
                )),
                Some(_) => None,
            };
            if let Some(hit) = hit {
                unmet = Some(hit);
                break;
            }
        }
        if let Some(hit) = unmet {
            out.push(Candidate {
                id: task.id.clone(),
                block: Some(hit),
            });
            continue;
        }
        let taken: Vec<String> = task
            .owned_paths
            .iter()
            .filter(|path| {
                holders
                    .get(path.as_path())
                    .is_some_and(|held| held.iter().any(|id| *id != task.id.as_str()))
            })
            .map(|path| path.display().to_string())
            .collect();
        if !taken.is_empty() {
            out.push(Candidate {
                id: task.id.clone(),
                block: Some((
                    BlockerCause::LeaseConflict,
                    format!(
                        "another live lease names {} owned path(s): {}",
                        taken.len(),
                        taken.join(", ")
                    ),
                )),
            });
            continue;
        }
        out.push(Candidate {
            id: task.id.clone(),
            block: None,
        });
    }
    out
}

/// Reserve `id`'s lease under the flock: re-read the file, refuse if another
/// supervisor took the task in the interval, otherwise bump the generation,
/// mark the task `leased` and rename the file into place. Returns with the
/// reservation durable on disk.
fn reserve(working: &mut FleetState, id: &str) -> Result<Reserved, StateError> {
    let lock = ReserveLock::acquire(&working.path)?;
    // Re-read under the lock: the caller's copy may be older than the file, and
    // a second supervisor may have reserved this task since it was read.
    let mut fresh = FleetState::load(&working.path)?;
    let observed = fresh.tasks.iter().find(|task| task.id == id).map(|task| {
        (
            task.state,
            task.approved,
            task.owned_paths.clone(),
            task.base_revision.clone(),
        )
    });
    let Some((state, approved, paths, base_revision)) = observed else {
        drop(lock);
        return Ok(Reserved::Refused(Blocker::new(
            id,
            BlockerCause::DependencyUnverified,
            "the task is absent from the state file under the reserve lock",
        )));
    };
    if state != TaskState::Pending || !approved {
        drop(lock);
        return Ok(Reserved::Refused(Blocker::new(
            id,
            BlockerCause::LeaseConflict,
            format!(
                "under the reserve lock the task is `{state}` (approved = {approved}): another \
                 writer reserved it first"
            ),
        )));
    }
    // The generation is the maximum over the whole file plus one, so a released
    // reservation is still distinguishable from the attempt before it.
    let generation = fresh.tasks.iter().map(|task| task.lease).max().unwrap_or(0) + 1;
    if let Some(task) = fresh.tasks.iter_mut().find(|task| task.id == id) {
        task.lease = generation;
        task.state = TaskState::Leased;
    }
    fresh.save()?;
    *working = fresh;
    // The lock is released here, before the launch runs: it serialises the
    // reserve step, and holding it across a pipeline would serialise the fleet
    // behind one launch.
    drop(lock);
    Ok(Reserved::Held {
        generation,
        request: LaunchRequest {
            task: id.to_string(),
            generation,
            paths,
            base_revision,
        },
    })
}

/// One reconcile tick. Pure in its decision half: `launch` is injected, so the
/// launch route is a parameter of the test rather than a dependency of the tick.
///
/// The state file is re-read under the reserve lock, so `state` must name a
/// file that exists; a state that was never saved is a [`StateError`], not a
/// launch against a lease nobody can read. `state` is updated to the tick's
/// final durable content before returning, and every refusal is a `Result`.
///
/// Cost: O(tasks · (depends_on + owned_paths)) to reduce the population, plus
/// per launched candidate one `flock`, one re-read and one atomic rename, and
/// one more of each per refused launch because the release writes too. Launches
/// are bounded by `capacity`; each file operation is O(bytes of the state file).
pub fn tick(
    state: &mut FleetState,
    launch: &mut dyn FnMut(&LaunchRequest) -> Result<Option<String>, LaunchError>,
) -> Result<TickOutcome, StateError> {
    tick_with_ledger(state, launch, None, None)
}

/// [`tick`] with the host-capacity admission consulted before the first
/// reservation, over one reading of the machine for the whole tick.
///
/// A tick with free capacity that the gate refuses launches nothing and reserves
/// nothing: every launchable task carries [`BlockerCause::HostRefused`] with the
/// [`crate::host::Refusal`] that named it, and the state file is left as it was
/// read. A tick with no free slot consults nothing, because there is no launch
/// to admit and a reservation-free tick reads no more of the machine than it
/// already does.
///
/// Without a gate — [`tick`] and a `gate: None` [`tick_with_ledger`] — the tick
/// reads no host capacity at all. That is the honest state of an injected
/// decision surface: a caller that launches work is the caller that decides what
/// gates it.
///
/// This is [`tick_with_ledger`] with this gate and no ledger. A gated refusal
/// that must survive a crash takes the gate to [`tick_with_ledger`] instead,
/// which writes the same [`BlockerCause::HostRefused`] blocker rows into the
/// durable log, and `crate::fleet_ledger`'s fold reads them back as that cause.
pub fn tick_gated(
    state: &mut FleetState,
    launch: &mut dyn FnMut(&LaunchRequest) -> Result<Option<String>, LaunchError>,
    gate: &LaunchGate,
) -> Result<TickOutcome, StateError> {
    tick_with_ledger(state, launch, Some(gate), None)
}

/// The one tick: [`tick`] with the optional host-capacity admission and the
/// optional durable ledger, either or both. `gate: Some` consults one host
/// reading for the whole tick under [`launch_policy`], before the first
/// reservation, exactly as [`tick_gated`] documents.
///
/// When `ledger` is `Some`, every decision point also appends its row: the
/// launch request (after the reservation is durable, before the launch is
/// called), the outcome (`taken` or `refused` with the closed-set cause), and
/// one blocker row per recorded blocker — a gated refusal among them, as one
/// `host_refused: <reason_name>` row per refused task. A ledger that refuses an
/// append is a `StateError::Ledger` — a refused tick, never a tick that
/// proceeds without the record.
///
/// The receipt row is not written here for a task this tick launched: a receipt
/// is produced when the task *returns*, which this tick does not wait for (the
/// daemon runs its admitted work to completion,
/// `telos-runtime/src/daemon.rs:283-302`). It is written for a task
/// this tick *landed* — one whose return was already observed and whose witness
/// verified, released by [`super::scratch::integrate_returns`] before capacity is
/// read — and for a task already `integrated` with a receipt path in the state
/// file. That is what makes the crash-between-writes case reconstructible: a
/// `fleet_task` row with no outcome and no receipt is an open task, reported by
/// [`fold_ledger`](crate::fleet::fold_ledger).
pub fn tick_with_ledger(
    state: &mut FleetState,
    launch: &mut dyn FnMut(&LaunchRequest) -> Result<Option<String>, LaunchError>,
    gate: Option<&LaunchGate>,
    mut ledger: Option<&mut Ledger<'_>>,
) -> Result<TickOutcome, StateError> {
    check_absolute(&state.path)?;
    let mut working = FleetState::load(&state.path)?;
    // A return that has been observed, and whose witness verifies, is released
    // here — BEFORE `capacity` and the candidate set are read, so the slot it
    // frees and the paths it owned are available to this same tick. That is the
    // half the fleet was missing: without it `active()` never fell, the refill
    // never refilled, and every landing was a hand-edit of this file.
    //
    // One write, and it is the write that discharges the scratch: `save`
    // settles every returned task before the first byte reaches the disk
    // (`fleet.rs:335`), so a scratch that survives refuses the integration
    // rather than landing beside it. A return with no witness is a refusal from
    // [`super::scratch::integrate_returns`] and writes nothing.
    let landed = super::scratch::integrate_returns(&mut working)?;
    if !landed.is_empty() {
        working.save()?;
    }
    let capacity = working
        .config
        .target_active
        .saturating_sub(working.active());
    let urgent = working.active() < working.config.floor_active;
    let dispatchable = working.config.refill;
    let reduced = candidates(&working);
    let launchable: Vec<&Candidate> = reduced.iter().filter(|c| c.block.is_none()).collect();

    // Host capacity, once for the tick and before the first reservation: one
    // reading of this machine is one fact about every task this tick would start,
    // so it is taken once and reported against every launchable task rather than
    // re-sampled per candidate. A tick with no free slot skips it — there is no
    // launch to admit.
    let host_refusal: Option<Refusal> = match gate {
        Some(gate) if capacity > 0 => match gate.check(SystemTime::now()) {
            Verdict::Admitted { .. } => None,
            Verdict::Refused(refusal) => Some(refusal),
        },
        _ => None,
    };

    let mut launched: Vec<Launched> = Vec::new();
    let mut blockers: Vec<Blocker> = Vec::new();

    if !dispatchable {
        for candidate in &launchable {
            blockers.push(Blocker::new(
                &candidate.id,
                BlockerCause::DispatchDisabled,
                format!(
                    "[fleet] refill = false with capacity {capacity}: the tick does not launch it"
                ),
            ));
        }
    } else if let Some(refusal) = &host_refusal {
        // Refused before any lease: no reservation was taken, so there is none to
        // release, and the task is launchable again on the next tick exactly as it
        // was before this one.
        for candidate in &launchable {
            blockers.push(Blocker::new(
                &candidate.id,
                BlockerCause::HostRefused(refusal.reason_name().to_string()),
                refusal.to_string(),
            ));
        }
    } else {
        for candidate in launchable.iter().take(capacity as usize) {
            match reserve(&mut working, &candidate.id)? {
                Reserved::Refused(blocker) => blockers.push(blocker),
                Reserved::Held {
                    generation,
                    request,
                } => {
                    // The request row is written after the reservation is
                    // durable and before the launch is called, so a log whose
                    // last `fleet_task` row has no outcome names a launch that
                    // was cut.
                    if let Some(ledger) = ledger.as_mut() {
                        ledger.request(&request)?;
                    }
                    match launch(&request) {
                        Ok(session) => {
                            if let Some(task) = working
                                .tasks
                                .iter_mut()
                                .find(|task| task.id == candidate.id)
                            {
                                task.state = TaskState::Running;
                            }
                            working.save()?;
                            if let Some(ledger) = ledger.as_mut() {
                                ledger.taken(&candidate.id, generation, session.as_deref())?;
                            }
                            launched.push(Launched {
                                task: candidate.id.clone(),
                                generation,
                                paths: request.paths,
                                session,
                            });
                        }
                        Err(error) => {
                            // A refused launch keeps no lease: there is no writer
                            // behind it, and a held lease with no writer pins its
                            // path against every later attempt.
                            if let Some(task) = working
                                .tasks
                                .iter_mut()
                                .find(|task| task.id == candidate.id)
                            {
                                task.state = TaskState::Pending;
                            }
                            working.save()?;
                            let cause = error.cause();
                            let blocker = Blocker::new(&candidate.id, cause, error.to_string());
                            // The outcome row only. The blocker row for this
                            // refusal is written in the single pass at the end, so
                            // one refusal is one blocker row and not two.
                            if let Some(ledger) = ledger.as_mut() {
                                ledger.refused(
                                    &candidate.id,
                                    generation,
                                    &blocker.cause,
                                    &blocker.detail,
                                )?;
                            }
                            blockers.push(blocker);
                        }
                    }
                }
            }
        }
    }

    // The unmet population is reported as well: free capacity and an approved
    // task that cannot run because its integrator has produced nothing is a
    // named blocker, not silence. A task already holding a lease is not a
    // blocker — that is the fleet working — and an unapproved task is waiting on
    // no one, so neither is reported here.
    if capacity > 0 {
        for candidate in reduced.iter().filter(|c| c.block.is_some()) {
            let Some((cause, detail)) = candidate.block.clone() else {
                continue;
            };
            match cause {
                // A live lease is the fleet working, not a blocker.
                BlockerCause::PreviousWriterAlive => continue,
                // Unapproved work is never dispatched; `fleet check` reports it.
                BlockerCause::DispatchDisabled => continue,
                _ => blockers.push(Blocker::new(&candidate.id, cause, detail)),
            }
        }
    }

    // Invariant 4: eligible work, free capacity, and nothing launched is never
    // silence. If nothing above attributed the non-launch, say so with a
    // closed-set code rather than returning an empty blocker list.
    if launched.is_empty() && !launchable.is_empty() && capacity > 0 && blockers.is_empty() {
        for candidate in &launchable {
            blockers.push(Blocker::new(
                &candidate.id,
                BlockerCause::DispatchError("no launch was attempted".to_string()),
                format!("eligible with capacity {capacity}, no launch and no attributed cause"),
            ));
        }
    }

    // One blocker row per recorded blocker, so `fold_ledger` reconstructs the
    // same list this tick reports. Written last, after the whole decision, so a
    // ledger that refuses aborts before the caller sees a partial record.
    if let Some(ledger) = ledger.as_mut() {
        for blocker in &blockers {
            ledger.blocker(blocker)?;
        }
        // A task already `integrated` with a named receipt has returned. Its
        // receipt row is what makes the returned task reconstructible from the
        // log alone; a task `integrated` with no receipt path stays the W1
        // refusal `accepted_without_receipt` and gets no row here.
        for task in &working.tasks {
            if task.state != TaskState::Integrated {
                continue;
            }
            let Some(receipt) = &task.receipt else {
                continue;
            };
            ledger.receipt(&task.id, task.lease, &receipt.display().to_string())?;
        }
    }

    let outcome = TickOutcome {
        active: working.active(),
        launched,
        integrated: landed,
        capacity,
        urgent,
        next_tick_ms: if urgent { 0 } else { working.config.tick_ms },
        blockers,
    };
    *state = working;
    Ok(outcome)
}
