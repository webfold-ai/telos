//! INTENT-SUP-W2-T5 (`docs/SWARM.md` §8) — the supervised refill.
//!
//! The reconcile tick ([`super::tick`]) is one step: read the state, compute
//! `capacity = target_active − active` and the launchable set, reserve and
//! launch. The **supervisor** is the mechanism the owner asked for — "so the
//! fleet refills and deploys new agents as old ones complete, without depending
//! on a lead turn" — and it is nothing more than that tick, repeated on a
//! bounded wait, with every decision written to the durable `EventLog` ledger.
//!
//! It is deliberately the smallest such thing, and it re-derives nothing:
//!
//! - **One decision core.** Every iteration calls
//!   [`tick_with_ledger`](super::tick_with_ledger). `capacity`, the eligible
//!   set, the blockers and the reserve-before-launch ordering are the committed
//!   ones, so this module owns no arithmetic the tick does not already own.
//! - **A completed lease is seen on the next read.** A worker that returns is
//!   recorded by its integrator (state `integrated` with a receipt); the next
//!   tick re-reads the file, finds one fewer active lease, and fills the freed
//!   slot from the eligible set. Nothing here inspects a session or a process:
//!   the state file is the durable fact (`docs/SWARM.md` §8: the event stream is
//!   a wake-up, not a journal).
//! - **The wait is bounded and injected.** Between ticks it waits with
//!   [`wait_bounded`](crate::wake::wait_bounded) over an injected
//!   [`Sleeper`](crate::wake::Sleeper): an urgent tick (`next_tick_ms == 0`)
//!   re-ticks after the named minimum slice (`WAKE_POLL_INTERVAL_MS`), never a
//!   zero-length wait; an ordinary tick waits up to `tick_ms`; and an injected
//!   [`Control`] ends the wait early on a `Wake` or a `Stop`. The loop never
//!   spins and never sleeps unboundedly in a way a test cannot drive.
//! - **Silence is still a defect.** A tick with free capacity and eligible work
//!   and no launch records a closed-set blocker; this loop adds no path that
//!   can swallow one (`docs/SWARM.md` §8: "A refusal is a result (named cause),
//!   never silence").
//!
//! The transport is the tick's injected `launch`, not this module's. Whether
//! the launch is the OpenCode dispatch or a refusing route is the caller's
//! decision, and the supervisor records whichever it is.

use super::tick::{tick_with_ledger, LaunchError, LaunchGate, LaunchRequest, TickOutcome};
use super::{FleetState, StateError};
use crate::fleet_ledger::Ledger;
use crate::wake::{wait_bounded, Sleeper};

/// Why a supervision run ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Supervised {
    /// The requested tick budget was reached: `ticks` completed.
    TickBudget(u64),
    /// The control said `Stop` (a signal, a shutdown, a test's end), before the
    /// budget if one was set.
    Stopped,
}

/// What the injected control says at a poll point.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Control {
    /// Nothing external happened; keep going.
    Continue,
    /// An external event arrived (a state-file change, an OpenCode event):
    /// re-tick now instead of waiting out the period.
    Wake,
    /// End the run at the next control point.
    Stop,
}

impl Supervised {
    /// The number of ticks the run completed.
    pub const fn completed(self) -> u64 {
        match self {
            Self::TickBudget(ticks) => ticks,
            Self::Stopped => 0,
        }
    }

    /// The code a surface prints.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::TickBudget(_) => "tick_budget_reached",
            Self::Stopped => "stopped",
        }
    }
}

/// What one supervised run did: every tick it completed, in order, and why it
/// ended.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Supervision {
    /// One [`TickOutcome`] per completed tick, in tick order. Empty only when
    /// the run stopped before its first tick.
    pub ticks: Vec<TickOutcome>,
    /// The terminating condition.
    pub ended: Supervised,
}

impl Supervision {
    /// Every blocker recorded across the run, in tick/task order.
    pub fn blockers(&self) -> impl Iterator<Item = &super::Blocker> {
        self.ticks.iter().flat_map(|tick| tick.blockers.iter())
    }

    /// The last tick's active count, or `None` when no tick ran.
    pub fn active(&self) -> Option<u32> {
        self.ticks.last().map(|tick| tick.active)
    }
}

/// Run the supervised refill.
///
/// `ticks` is `Some(n)` for a bounded run (the tests and `--ticks`) and `None`
/// for the recurring supervisor, which runs until the control says `Stop`.
/// `control` is polled before each tick and while waiting; a `Wake` re-ticks
/// before the period elapses, a `Stop` ends the run. It is injected, so the
/// loop is driven by a test's logical clock and a production signal flag
/// through the same code.
///
/// Every iteration is one [`tick_with_ledger`], so the durable ledger carries
/// the same rows `telos-runtime fleet tick` would write. A tick that refuses is a
/// `Result`; a ledger that refuses an append is a refused tick, never a run
/// that continues without the record.
///
/// Cost: `O(ticks · tasks · (depends_on + owned_paths))` — one tick per
/// iteration, each linear in the population as [`tick_with_ledger`] documents —
/// plus one `wait_bounded` per non-urgent iteration, which sleeps in
/// `WAKE_POLL_INTERVAL_MS` slices.
pub fn supervise(
    state: &mut FleetState,
    launch: &mut dyn FnMut(&LaunchRequest) -> Result<Option<String>, LaunchError>,
    gate: Option<&LaunchGate>,
    mut ledger: Option<&mut Ledger<'_>>,
    sleeper: &mut impl Sleeper,
    control: &mut dyn FnMut() -> Control,
    ticks: Option<u64>,
) -> Result<Supervision, StateError> {
    let mut done: Vec<TickOutcome> = Vec::new();
    loop {
        if control() == Control::Stop {
            return Ok(Supervision {
                ticks: done,
                ended: Supervised::Stopped,
            });
        }
        let outcome = tick_with_ledger(state, launch, gate, ledger.as_deref_mut())?;
        let next_tick_ms = outcome.next_tick_ms;
        done.push(outcome);
        if let Some(budget) = ticks {
            if done.len() as u64 >= budget {
                let reached = done.len() as u64;
                return Ok(Supervision {
                    ticks: done,
                    ended: Supervised::TickBudget(reached),
                });
            }
        }
        // `next_tick_ms == 0` is urgent: re-tick as soon as the named minimum
        // slice allows, never in a busy loop. The under-floor condition can
        // persist (a host gate refuses, the eligible set is exhausted), so a
        // zero-length wait would spin a core (W09: a zero slice is a busy loop).
        let wait_ms = next_tick_ms.max(crate::wake::WAKE_POLL_INTERVAL_MS);
        wait_bounded(sleeper, wait_ms, || control() != Control::Continue);
    }
}
