//! The W26 scheduling decision bodies, split off the serialised surface.
//!
//! `schedule.rs` keeps every type that crosses a wire — `StreamCaps`,
//! `Priority` — and re-exports the two bodies from here. What lives in this
//! file is what a `#[path]`-include has to see: no serde attribute, no `std`
//! trait, no string, no allocation. The only imports are the serialised product
//! enums (`crate::types::{StreamKind, StreamState}`) and the serialised caps
//! surface (`super::{Priority, StreamCaps}`), both by path.
//!
//! The rank loop indexes its fixed array rather than iterating it
//! (`for ri in 0..RANKS.len() { let rank = RANKS[ri]; … }`). The behaviour is
//! identical — rank-descending admission, caller-order tie-break inside a rank,
//! both copies of the same `RANKS` in the same index order — and the index loop
//! carries no iterator-descent obligation, which is the termination cost the
//! extraction owed.

use telos_pure_core::pure_core;

use super::{Priority, StreamCaps, MAX_DEPTH, MAX_QUEUED, MAX_RUNNING};
use crate::types::{StreamKind, StreamState};

/// One stream as the pure scheduler sees it: integers only.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StreamView {
    pub id: u64,
    pub priority: Priority,
    pub state: StreamState,
    /// The earliest monotonic instant the stream may start.
    pub ready_at_us: i64,
}

/// A typed overflow / depth refusal. Never a panic and never unbounded growth.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScheduleError {
    QueueFull {
        running: u32,
        queued: u32,
        max_running: u32,
        max_queued: u32,
    },
    DepthExceeded {
        depth: u32,
        max_depth: u32,
    },
}

/// The admitted set for one scheduling pass. Fixed arrays: no allocation, so
/// the function stays inside the Aeneas fragment.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SchedulePlan {
    pub admitted: [u64; MAX_RUNNING as usize],
    pub n_admitted: usize,
    pub queued: [u64; MAX_QUEUED as usize],
    pub n_queued: usize,
}

impl Default for SchedulePlan {
    fn default() -> Self {
        Self {
            admitted: [0; MAX_RUNNING as usize],
            n_admitted: 0,
            queued: [0; MAX_QUEUED as usize],
            n_queued: 0,
        }
    }
}

fn count_state(views: &[StreamView], state: StreamState) -> u32 {
    let mut n: u32 = 0;
    for v in views {
        if v.state == state {
            n += 1;
        }
    }
    n
}

/// Admit one new dispatch of `kind` at `depth`. `Running` when a slot is free,
/// `Queued` when the run slots are full but queue room remains, and a typed
/// [`ScheduleError::QueueFull`] when both are full. A depth beyond the v1 cap is
/// [`ScheduleError::DepthExceeded`] (`docs/ARCHITECTURE.md` §11).
#[pure_core]
pub fn admit_dispatch(
    views: &[StreamView],
    caps: &StreamCaps,
    _kind: StreamKind,
    depth: u32,
) -> Result<StreamState, ScheduleError> {
    if depth > MAX_DEPTH {
        return Err(ScheduleError::DepthExceeded {
            depth,
            max_depth: MAX_DEPTH,
        });
    }
    let caps = caps.bounded();
    let running = count_state(views, StreamState::Running);
    let queued = count_state(views, StreamState::Queued);
    if running >= caps.max_running {
        if queued >= caps.max_queued {
            return Err(ScheduleError::QueueFull {
                running,
                queued,
                max_running: caps.max_running,
                max_queued: caps.max_queued,
            });
        }
        return Ok(StreamState::Queued);
    }
    Ok(StreamState::Running)
}

/// Order ready queued streams by priority (`Main > steered > Subagent > Task >
/// EvalTrial`) and admit up to the free run slots. A queued backlog above
/// `max_queued` is a typed `QueueFull`, so a spawn burst is bounded.
///
/// `admitted` and `queued` are DISJOINT: `queued` names only the streams still
/// waiting after the pass, so a caller applying the plan cannot double-count or
/// double-promote an admitted id.
#[pure_core]
pub fn schedule_ready(
    views: &[StreamView],
    caps: &StreamCaps,
    now_us: i64,
) -> Result<SchedulePlan, ScheduleError> {
    let caps = caps.bounded();
    let running = count_state(views, StreamState::Running);
    let queued = count_state(views, StreamState::Queued);
    if queued > caps.max_queued {
        return Err(ScheduleError::QueueFull {
            running,
            queued,
            max_running: caps.max_running,
            max_queued: caps.max_queued,
        });
    }
    let free = caps.max_running.saturating_sub(running);
    let mut plan = SchedulePlan::default();
    // Highest priority first; within a rank, the caller's (id-ordered) view
    // order is the stable tie-break. Bounded loops only, and the rank array is
    // indexed rather than consumed by an iterator.
    //
    // `needless_range_loop` is allowed here on purpose: its fix
    // (`for rank in &RANKS`) restores the iterator descent whose termination
    // obligations the extraction owed. The index loop walks the same `RANKS` in
    // the same ascending order, so the admitted order is unchanged, and it has
    // no descent to discharge.
    const RANKS: [Priority; 5] = [
        Priority::Main,
        Priority::Steered,
        Priority::Subagent,
        Priority::Task,
        Priority::EvalTrial,
    ];
    #[allow(clippy::needless_range_loop)]
    for ri in 0..RANKS.len() {
        let rank = RANKS[ri];
        for v in views {
            if v.state == StreamState::Queued
                && v.ready_at_us <= now_us
                && v.priority == rank
                && (plan.n_admitted as u32) < free
                && plan.n_admitted < plan.admitted.len()
            {
                plan.admitted[plan.n_admitted] = v.id;
                plan.n_admitted += 1;
            }
        }
    }
    for v in views {
        // `queued` is the *remaining* backlog: an id already admitted this pass
        // MUST NOT appear in both lists.
        if v.state == StreamState::Queued
            && !plan.admitted[..plan.n_admitted].contains(&v.id)
            && plan.n_queued < plan.queued.len()
        {
            plan.queued[plan.n_queued] = v.id;
            plan.n_queued += 1;
        }
    }
    Ok(plan)
}
