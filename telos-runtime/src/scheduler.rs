//! The scheduler caps (`docs/ARCHITECTURE.md` §11).
//!
//! The pure priority/partition function is W26's registered Aeneas candidate
//! (`telos_agent::orchestrate::schedule::{schedule_ready, admit_dispatch}`);
//! this module carries the W09 caps and the fetch/partition boundary. It is
//! deliberately integer-only and allocation-light.
//!
//! [`JobClass`] (the persisted job shape) lives with the log fold in
//! `telos_agent::jobs`; it is re-exported here so the runtime has one spelling.

pub use telos_agent::jobs::JobClass;

/// The compiled-in ceiling on jobs admitted in one scheduling pass. A cap may
/// lower it but never raise it, so a spawn burst is bounded by construction.
pub const MAX_DUE: u32 = 16;

/// One daemon's scheduler caps.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SchedulerCaps {
    pub max_due: u32,
}

impl Default for SchedulerCaps {
    fn default() -> Self {
        Self { max_due: MAX_DUE }
    }
}

impl SchedulerCaps {
    pub const fn new(max_due: u32) -> Self {
        Self { max_due }
    }

    /// Clamp to the compiled-in ceiling; a caller cannot raise it.
    pub const fn bounded(self) -> Self {
        Self {
            max_due: if self.max_due > MAX_DUE {
                MAX_DUE
            } else {
                self.max_due
            },
        }
    }
}

/// A typed overflow / scheduling refusal. Never a panic and never unbounded
/// growth.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScheduleError {
    /// More work is due than the pass may admit.
    QueueFull { due: u32, max_due: u32 },
}

impl std::fmt::Display for ScheduleError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::QueueFull { due, max_due } => {
                write!(f, "queue full: {due} due (cap {max_due})")
            }
        }
    }
}

impl std::error::Error for ScheduleError {}

/// One job as the pure scheduler sees it: integers only, no allocation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SchedulerView {
    /// The caller's stable id (an index into its own job table).
    pub id: u64,
    /// The job's fixed scheduling priority.
    pub priority: telos_agent::orchestrate::schedule::Priority,
    /// The earliest instant the job may run (µs, integer clock).
    pub due_at_us: i64,
    /// Whether the job is still active (not removed/settled).
    pub pending: bool,
}

/// The admitted set for one scheduling pass. Fixed arrays: no allocation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SchedulePlan {
    pub admitted: [u64; MAX_DUE as usize],
    pub n_admitted: usize,
    pub deferred: [u64; MAX_DUE as usize],
    pub n_deferred: usize,
}

impl Default for SchedulePlan {
    fn default() -> Self {
        Self {
            admitted: [0; MAX_DUE as usize],
            n_admitted: 0,
            deferred: [0; MAX_DUE as usize],
            n_deferred: 0,
        }
    }
}

/// The fixed priority of a job class
/// (`Main > steered > Subagent > Task > EvalTrial`, `docs/ARCHITECTURE.md` §11).
/// Scheduled work yields to direct input and child completion: a one-shot is
/// queued `Task` work, while recurring background ticks are `EvalTrial` class.
pub const fn job_priority(class: JobClass) -> telos_agent::orchestrate::schedule::Priority {
    use telos_agent::orchestrate::schedule::Priority;
    match class {
        JobClass::OneShot => Priority::Task,
        JobClass::Cron | JobClass::Heartbeat => Priority::EvalTrial,
    }
}

/// Admit the due jobs, highest priority first (the fixed W26 order), up to the
/// cap. A due backlog above `max_due` is a typed [`ScheduleError::QueueFull`],
/// so a burst is bounded; `admitted` and `deferred` are disjoint.
pub fn schedule_due(
    views: &[SchedulerView],
    caps: &SchedulerCaps,
    now_us: i64,
) -> Result<SchedulePlan, ScheduleError> {
    let caps = caps.bounded();
    let due = views
        .iter()
        .filter(|v| v.pending && v.due_at_us <= now_us)
        .count() as u32;
    if due > caps.max_due {
        return Err(ScheduleError::QueueFull {
            due,
            max_due: caps.max_due,
        });
    }
    let mut plan = SchedulePlan::default();
    const RANKS: [telos_agent::orchestrate::schedule::Priority; 5] = [
        telos_agent::orchestrate::schedule::Priority::Main,
        telos_agent::orchestrate::schedule::Priority::Steered,
        telos_agent::orchestrate::schedule::Priority::Subagent,
        telos_agent::orchestrate::schedule::Priority::Task,
        telos_agent::orchestrate::schedule::Priority::EvalTrial,
    ];
    for rank in RANKS {
        for v in views {
            if v.pending
                && v.due_at_us <= now_us
                && v.priority == rank
                && plan.n_admitted < plan.admitted.len()
            {
                plan.admitted[plan.n_admitted] = v.id;
                plan.n_admitted += 1;
            }
        }
    }
    for v in views {
        if v.pending
            && v.due_at_us <= now_us
            && !plan.admitted[..plan.n_admitted].contains(&v.id)
            && plan.n_deferred < plan.deferred.len()
        {
            plan.deferred[plan.n_deferred] = v.id;
            plan.n_deferred += 1;
        }
    }
    Ok(plan)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn caps_clamp_to_the_compiled_ceiling() {
        assert_eq!(SchedulerCaps::new(999).bounded().max_due, MAX_DUE);
        assert_eq!(SchedulerCaps::new(3).bounded().max_due, 3);
    }

    #[test]
    fn job_class_round_trips_its_wire_spelling() {
        for class in [JobClass::Cron, JobClass::Heartbeat, JobClass::OneShot] {
            assert_eq!(JobClass::parse(class.as_str()), Ok(class));
        }
        assert!(JobClass::parse("purge").is_err());
    }

    /// The fixed order `Main > steered > Subagent > Task > EvalTrial`: a
    /// one-shot (`Task`) is admitted before a cron tick (`EvalTrial`), and a
    /// `Main` view before both. `scripts/w09-controls.py` seeds an inversion
    /// here (swap the two `job_priority` arms) and requires this test red.
    #[test]
    fn priority_order_is_fixed() {
        use telos_agent::orchestrate::schedule::Priority;
        assert!(Priority::Main.rank() > Priority::Steered.rank());
        assert!(Priority::Steered.rank() > Priority::Subagent.rank());
        assert!(Priority::Subagent.rank() > Priority::Task.rank());
        assert!(Priority::Task.rank() > Priority::EvalTrial.rank());
        assert!(job_priority(JobClass::OneShot).rank() > job_priority(JobClass::Cron).rank());

        let views = [
            SchedulerView {
                id: 1,
                priority: job_priority(JobClass::Cron),
                due_at_us: 0,
                pending: true,
            },
            SchedulerView {
                id: 2,
                priority: job_priority(JobClass::OneShot),
                due_at_us: 0,
                pending: true,
            },
        ];
        let plan = schedule_due(&views, &SchedulerCaps::default(), 10).expect("plan");
        assert_eq!(plan.n_admitted, 2);
        assert_eq!(plan.admitted[0], 2, "the higher-priority one-shot is first");
        assert_eq!(plan.admitted[1], 1);
    }

    #[test]
    fn future_jobs_are_not_admitted() {
        let views = [SchedulerView {
            id: 7,
            priority: job_priority(JobClass::OneShot),
            due_at_us: 100,
            pending: true,
        }];
        assert_eq!(
            schedule_due(&views, &SchedulerCaps::default(), 99)
                .unwrap()
                .n_admitted,
            0
        );
        assert_eq!(
            schedule_due(&views, &SchedulerCaps::default(), 100)
                .unwrap()
                .n_admitted,
            1
        );
    }

    /// Overflow is TYPED. `scripts/w09-controls.py` replaces the refusal with an
    /// empty success; this test then fails (untyped overflow).
    #[test]
    fn overflow_is_typed_queue_full() {
        let views: Vec<SchedulerView> = (0..(MAX_DUE + 1))
            .map(|id| SchedulerView {
                id: id as u64,
                priority: job_priority(JobClass::Heartbeat),
                due_at_us: 0,
                pending: true,
            })
            .collect();
        match schedule_due(&views, &SchedulerCaps::default(), 0) {
            Err(ScheduleError::QueueFull { due, max_due }) => {
                assert_eq!(due, MAX_DUE + 1);
                assert_eq!(max_due, MAX_DUE);
            }
            other => panic!("overflow MUST be a typed QueueFull, got {other:?}"),
        }
    }
}
