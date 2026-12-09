//! Scheduling caps and priority (W26): the serialised surface over the pure
//! `schedule_ready`/`admit_dispatch` cores.
//!
//! The caps, the priority enum and the compiled-in ceilings are wire types, so
//! they stay here; the two decision bodies live in [`schedule_core`] and are
//! re-exported below. [`crate::types::StreamKind`]/[`crate::types::StreamState`]
//! are wire enums there too, and the core names them by path.
//!
//! Both bodies are total integer functions over stream *views* and caps
//! (`docs/ARCHITECTURE.md` §11). They never touch a clock, an allocation or a
//! string: priority is an integer rank, ids are `u64`, caps are `u32`, and the
//! only output buffers are fixed-size arrays. The Aeneas refinement is **owed**
//! (W15b): the `#[pure_core]` markers and the `proof/register.toml` rows are
//! filed, the universal theorems are not run, and
//! `scripts/w26-controls.py` is the falsifier until then.

use serde::{Deserialize, Serialize};

use crate::types::StreamKind;

/// The compiled-in ceilings. `StreamCaps` may lower them but never raise them:
/// a spawn is bounded by construction (`docs/ARCHITECTURE.md` §11).
pub const MAX_RUNNING: u32 = 4;
pub const MAX_QUEUED: u32 = 16;
/// Depth cap v1: children MUST NOT dispatch children.
pub const MAX_DEPTH: u32 = 1;

/// `StreamCaps { max_running = 4, max_queued = 16 }`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StreamCaps {
    pub max_running: u32,
    pub max_queued: u32,
}

impl Default for StreamCaps {
    fn default() -> Self {
        Self {
            max_running: MAX_RUNNING,
            max_queued: MAX_QUEUED,
        }
    }
}

impl StreamCaps {
    pub const fn new(max_running: u32, max_queued: u32) -> Self {
        Self {
            max_running,
            max_queued,
        }
    }

    /// Clamp to the compiled-in ceilings; a caller cannot raise them.
    pub const fn bounded(self) -> Self {
        Self {
            max_running: if self.max_running > MAX_RUNNING {
                MAX_RUNNING
            } else {
                self.max_running
            },
            max_queued: if self.max_queued > MAX_QUEUED {
                MAX_QUEUED
            } else {
                self.max_queued
            },
        }
    }
}

/// Scheduling priority (`Main > steered > Subagent > Task > EvalTrial`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Priority {
    Main,
    Steered,
    Subagent,
    Task,
    EvalTrial,
}

impl Priority {
    /// Integer rank; higher wins. The only ordering the scheduler uses.
    pub const fn rank(self) -> u8 {
        match self {
            Self::Main => 4,
            Self::Steered => 3,
            Self::Subagent => 2,
            Self::Task => 1,
            Self::EvalTrial => 0,
        }
    }
}

/// The priority of a stream of `kind`; a steered subagent is promoted above an
/// unsteered one.
pub const fn priority_of(kind: StreamKind, steered: bool) -> Priority {
    match kind {
        StreamKind::Subagent if steered => Priority::Steered,
        StreamKind::Subagent => Priority::Subagent,
        StreamKind::Task => Priority::Task,
        StreamKind::EvalTrial => Priority::EvalTrial,
    }
}

pub use super::schedule_core::{
    admit_dispatch, schedule_ready, ScheduleError, SchedulePlan, StreamView,
};

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::StreamState;

    fn view(id: u64, p: Priority, s: StreamState, ready: i64) -> StreamView {
        StreamView {
            id,
            priority: p,
            state: s,
            ready_at_us: ready,
        }
    }

    #[test]
    fn priority_ranks_are_the_contract_order() {
        assert!(Priority::Main.rank() > Priority::Steered.rank());
        assert!(Priority::Steered.rank() > Priority::Subagent.rank());
        assert!(Priority::Subagent.rank() > Priority::Task.rank());
        assert!(Priority::Task.rank() > Priority::EvalTrial.rank());
        assert_eq!(priority_of(StreamKind::Subagent, true), Priority::Steered);
        assert_eq!(priority_of(StreamKind::Subagent, false), Priority::Subagent);
    }

    #[test]
    fn schedule_admits_highest_priority_first() {
        let views = [
            view(1, Priority::Task, StreamState::Queued, 0),
            view(2, Priority::Steered, StreamState::Queued, 0),
            view(3, Priority::EvalTrial, StreamState::Queued, 0),
        ];
        let plan = schedule_ready(&views, &StreamCaps::default(), 10).unwrap();
        assert_eq!(plan.n_admitted, 3);
        assert_eq!(plan.admitted[0], 2, "steered first");
        assert_eq!(plan.admitted[1], 1, "then task");
        assert_eq!(plan.admitted[2], 3, "then eval trial");
        assert_eq!(plan.n_queued, 0, "every queued stream was admitted");
    }

    /// The plan's two lists are disjoint: `queued` is the remaining backlog,
    /// never the ids just admitted.
    #[test]
    fn schedule_plan_admits_and_queues_disjointly() {
        let views = [
            view(1, Priority::Task, StreamState::Queued, 0),
            view(2, Priority::Task, StreamState::Queued, 0),
        ];
        // One free slot: id 1 is admitted, id 2 stays queued.
        let plan = schedule_ready(&views, &StreamCaps::new(1, 4), 0).unwrap();
        assert_eq!(plan.n_admitted, 1);
        assert_eq!(plan.admitted[0], 1);
        assert_eq!(plan.n_queued, 1);
        assert_eq!(plan.queued[0], 2);
        for i in 0..plan.n_admitted {
            assert!(
                !plan.queued[..plan.n_queued].contains(&plan.admitted[i]),
                "admitted id {} is also queued",
                plan.admitted[i]
            );
        }
    }

    #[test]
    fn a_future_stream_is_not_ready() {
        let views = [view(7, Priority::Main, StreamState::Queued, 100)];
        let plan = schedule_ready(&views, &StreamCaps::default(), 99).unwrap();
        assert_eq!(plan.n_admitted, 0);
        let plan = schedule_ready(&views, &StreamCaps::default(), 100).unwrap();
        assert_eq!(plan.n_admitted, 1);
    }

    #[test]
    fn admit_reports_queue_full_at_both_caps() {
        let mut views = Vec::new();
        for i in 0..4 {
            views.push(view(i, Priority::Task, StreamState::Running, 0));
        }
        for i in 0..16 {
            views.push(view(100 + i, Priority::Task, StreamState::Queued, 0));
        }
        assert!(matches!(
            admit_dispatch(&views, &StreamCaps::default(), StreamKind::Task, 1),
            Err(ScheduleError::QueueFull { .. })
        ));
    }

    #[test]
    fn depth_two_is_refused() {
        assert!(matches!(
            admit_dispatch(&[], &StreamCaps::default(), StreamKind::Task, 2),
            Err(ScheduleError::DepthExceeded { depth: 2, .. })
        ));
    }
}
