//! `telos-runtime` — modes, the companion daemon and the scheduler
//! (`docs/ARCHITECTURE.md` §2/§3/§11).
//!
//! This crate is the *mode* layer above the one loop: a [`ModeProfile`] is data
//! that selects the toolset, approval mode, sandbox, context policy and surface,
//! and the daemon feeds scheduled ticks and external events through the SAME
//! `TurnInput` seam as any other input. It MUST NOT introduce a second loop,
//! thread or runtime (`docs/ARCHITECTURE.md` principle 1): the daemon is a
//! synchronous pump over the one [`telos_agent::model_loop`], and the
//! scheduler is a pure function over integer views.
//!
//! Files:
//! - [`profile`] — `ModeProfile` as data (`workspace | companion`).
//! - [`scheduler`] — the pure priority/overflow core and the caps.
//! - [`jobs`] — cron/heartbeat/one-shot schedule parsing and due arithmetic.
//! - [`inbox`] — the durable inbox view and claim driver.
//! - [`wake`] — bounded, deterministic wake-on-event.
//! - [`daemon`] — the one-loop companion daemon and restart recovery: a
//!   recovered claim is a [`PendingResume`] awaiting an author, never a turn
//!   driven at open.
//! - [`decision_endpoint`] — the daemon's decision endpoint: a guard decision
//!   delivered without a terminal, idempotent by decision id and authorised by
//!   the daemon's own posture (`docs/TRUST.md` #21). It binds no socket and adds
//!   no route to the seam: the verdict goes on the one operator channel.
//! - [`fleet`] — the fleet supervisor's state file: read, atomic write, closed
//!   schema (`docs/SWARM.md` §8). It holds no authority: leases, quarantine and
//!   integration are `EventLog` rows.
//! - [`opencode`] — the fleet supervisor's OpenCode dispatch: the §8 routes over
//!   HTTP Basic (`docs/SWARM.md` §8).
//! - [`session_endpoint`] — the managed-session contract core: the canonical
//!   session id the server issues, the status and event cursor a client reads,
//!   the idempotent mutations it makes and the generation that fences a writer
//!   whose session was re-opened under it. It binds no socket: a transport is a
//!   caller.

pub mod budget;
pub mod budget_view;
pub mod daemon;
pub mod decision_endpoint;
pub mod fleet;
pub mod fleet_ledger;
pub mod host;
pub mod inbox;
pub mod jobs;
pub mod opencode;
pub mod orca;
pub mod profile;
pub mod scheduler;
pub mod session_endpoint;
pub mod session_writer;
pub mod wake;

pub use daemon::{
    read_jobs, read_status, Daemon, DaemonStatus, PendingResume, TickOutcome,
    COMPANION_SYSTEM_PROMPT, RECOVERED_CLAIM_REASON,
};
pub use profile::{ContextPolicy, Mode, ModeProfile, Surface};
pub use scheduler::{
    job_priority, schedule_due, ScheduleError, SchedulePlan, SchedulerCaps, SchedulerView, MAX_DUE,
};
pub use telos_agent::jobs::{JobClass, JobRecord, JobState};
pub use wake::{
    FileChange, RealSleeper, Sleeper, WakeReason, WAKE_POLL_INTERVAL_MS, WAKE_TIMEOUT_MS,
};
