//! The **task boundary** — a first-class measured subject
//! (`docs/study/comparison-protocol.md` §1.1/§2, `docs/ROADMAP.md` W24).
//!
//! A task is one thing the operator asked for: the interval on one session's
//! main stream opened by a `TurnInput::User` admitted while that stream is
//! quiescent, and closed when the resulting turn is terminal AND every stream
//! it dispatched (transitively, depth cap 1) is terminal. The close instant is
//! the `mono_us` of the last terminal event. Continuations (steer, child,
//! model-switch, cancel, scheduled) extend the open task and never open a new
//! one. An explicit settled cancel closes it as
//! [`TaskCloseReason::Cancelled`]; abandonment (session end, crash, or a cancel
//! with no close evidence) leaves a truncated task that MUST NOT enter the
//! completed-task wall report.
//!
//! This is a pure fold over an abstract event union so it stays independent of
//! W26's stream engine and W27's `Started`/`Finished` pairing; the harness maps
//! its concrete events (which carry the same `task_id`, `docs/DIAGNOSTICS.md`
//! §1 common fields) into [`TaskEvent`].

use serde::{Deserialize, Serialize};

use super::{duration_us, wall_span_ms, ClockTriad};

/// Why a task closed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TaskCloseReason {
    /// The turn and all transitively dispatched streams reached terminal state.
    Completed,
    /// An explicit cancel with no resumption closed the task.
    Cancelled,
}

/// One abstract event the tracker folds. Durations are monotonic (`mono_us`);
/// `wall_unix_ms` is carried only so the report can show a wall span alongside
/// the active one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TaskEvent {
    /// A `TurnInput` admission. `user == true` is `TurnInput::User`.
    Input {
        user: bool,
        turn: u64,
        mono_us: i64,
        wall_unix_ms: i64,
    },
    /// The opening/continuation turn reached its terminal `outcome`.
    TurnTerminal {
        turn: u64,
        mono_us: i64,
        wall_unix_ms: i64,
    },
    /// A stream was dispatched as a descendant of a task turn.
    StreamDispatched { turn: u64, mono_us: i64 },
    /// A stream reached `stream_result`/`stream_cancel`.
    StreamTerminal { mono_us: i64, wall_unix_ms: i64 },
    /// A resume reopened the session; the task continues but its wall span is
    /// no longer monotonic (`wall_uncertain`).
    Resume { mono_us: i64 },
    /// Session end, crash or cancel with no resumption.
    Abandoned { mono_us: i64 },
    /// An explicit cancel with no resumption that settled: a terminal close as
    /// [`TaskCloseReason::Cancelled`] (distinct from the truncated
    /// [`TaskEvent::Abandoned`], which has no close evidence).
    Cancelled { mono_us: i64, wall_unix_ms: i64 },
}

/// A boundary decision the tracker emits as it folds.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "kind")]
pub enum TaskBoundary {
    Opened {
        task_id: u64,
        turn: u64,
        mono_us: i64,
        wall_unix_ms: i64,
    },
    Extended {
        task_id: u64,
    },
    Closed {
        task_id: u64,
        reason: TaskCloseReason,
        active_us: i64,
        wall_us: i64,
        wall_uncertain: bool,
    },
    Truncated {
        task_id: u64,
        wall_uncertain: bool,
    },
}

/// A completed task's per-task wall row.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClosedTask {
    pub task_id: u64,
    pub turns: u64,
    /// `close.mono_us − open.mono_us` — the ONLY headline duration.
    pub active_us: i64,
    /// `close.wall_unix_ms − open.wall_unix_ms`, display/reconstruction only.
    pub wall_us: i64,
    pub wall_uncertain: bool,
}

/// A task with no close (abandoned).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TruncatedTask {
    pub task_id: u64,
    pub turns: u64,
    pub wall_uncertain: bool,
}

/// The fold's output: completed tasks and the truncated stratum kept apart.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TaskReport {
    pub completed: Vec<ClosedTask>,
    pub truncated: Vec<TruncatedTask>,
}

impl TaskReport {
    /// p50/p90 over completed, monotonic-only tasks (nearest-rank). The
    /// `wall_uncertain` stratum and truncated tasks are excluded by contract.
    pub fn completed_wall(&self) -> CompletedWall {
        let mut active: Vec<i64> = self
            .completed
            .iter()
            .filter(|t| !t.wall_uncertain)
            .map(|t| t.active_us)
            .collect();
        active.sort_unstable();
        let n = active.len() as u64;
        CompletedWall {
            n,
            p50_us: percentile(&active, 50),
            p90_us: percentile(&active, 90),
            total_us: active.iter().sum(),
            wall_uncertain_n: self.completed.iter().filter(|t| t.wall_uncertain).count() as u64,
            truncated_n: self.truncated.len() as u64,
        }
    }
}

/// One stratum's per-task statistics (`docs/study/comparison-protocol.md` §3.1).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct StratumStats {
    pub n: u64,
    pub p50_us: Option<i64>,
    pub p90_us: Option<i64>,
    pub p99_us: Option<i64>,
    pub mean_us: Option<i64>,
    pub total_us: i64,
}

/// The two disjoint strata: monotonic-only tasks summarised on `wall_us`,
/// resumed tasks on `active_us` (§2.3). They MUST NOT mix.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct WallStrata {
    pub monotonic: StratumStats,
    pub resumed: StratumStats,
    pub truncated_n: u64,
}

fn stats(sorted: &[i64]) -> StratumStats {
    let n = sorted.len() as u64;
    let total: i64 = sorted.iter().copied().fold(0i64, i64::saturating_add);
    StratumStats {
        n,
        p50_us: percentile(sorted, 50),
        p90_us: percentile(sorted, 90),
        p99_us: percentile(sorted, 99),
        mean_us: if n > 0 { Some(total / n as i64) } else { None },
        total_us: total,
    }
}

impl TaskReport {
    /// p50/p90/p99/mean per stratum: monotonic tasks on `wall_us`, resumed
    /// tasks on `active_us`. Truncated tasks are excluded from both.
    pub fn wall_strata(&self) -> WallStrata {
        let mut monotonic: Vec<i64> = self
            .completed
            .iter()
            .filter(|t| !t.wall_uncertain)
            .map(|t| t.wall_us)
            .collect();
        let mut resumed: Vec<i64> = self
            .completed
            .iter()
            .filter(|t| t.wall_uncertain)
            .map(|t| t.active_us)
            .collect();
        monotonic.sort_unstable();
        resumed.sort_unstable();
        WallStrata {
            monotonic: stats(&monotonic),
            resumed: stats(&resumed),
            truncated_n: self.truncated.len() as u64,
        }
    }
}

/// The per-task wall headline (`docs/study/comparison-protocol.md` §3.1);
/// superseded by [`TaskReport::wall_strata`] for the two-stratum breakdown.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CompletedWall {
    pub n: u64,
    pub p50_us: Option<i64>,
    pub p90_us: Option<i64>,
    pub total_us: i64,
    pub wall_uncertain_n: u64,
    pub truncated_n: u64,
}

fn percentile(sorted: &[i64], p: u32) -> Option<i64> {
    if sorted.is_empty() {
        return None;
    }
    // Nearest-rank: ceil(p/100 * n) is 1-based.
    let n = sorted.len() as u64;
    let rank = ((p as u64) * n).div_ceil(100).max(1);
    sorted.get((rank - 1) as usize).copied()
}

#[derive(Clone, Debug, Default)]
struct OpenTask {
    id: u64,
    open_mono_us: i64,
    open_wall_ms: i64,
    turns: u64,
    /// Turn ids admitted for this task that have not yet reached their terminal
    /// `outcome`. The task closes only when this set is empty, so an earlier
    /// turn's terminal cannot close a live continuation turn.
    live_turns: Vec<u64>,
    pending_streams: u32,
    wall_uncertain: bool,
    /// The latest terminal instant seen (mono, wall). The close instant is the
    /// last terminal event, i.e. the maximum by monotonic order — not the
    /// last-arriving one, so out-of-order terminals cannot shorten or negate it.
    last_terminal: Option<(i64, i64)>,
}

impl OpenTask {
    /// Record a terminal instant, keeping the maximum.
    fn bump_terminal(&mut self, mono_us: i64, wall_unix_ms: i64) {
        self.last_terminal = Some(match self.last_terminal {
            Some((m, w)) if m > mono_us => (m, w),
            _ => (mono_us, wall_unix_ms),
        });
    }
}

/// The folding tracker. It owns the open/close decisions; it never infers task
/// identity from a raw stream or turn count.
///
/// A close is decided one step late: when the task looks quiescent the tracker
/// records the candidate close instant but keeps the task open, so a descendant
/// `StreamDispatched`/`StreamTerminal` that arrives at the turn tail still
/// extends it (`docs/study/comparison-protocol.md` §2.1: close is the last
/// terminal "of the turn **or its descendants**"). [`TaskTracker::finish`]
/// flushes a pending candidate at end of stream; any non-stream event flushes it
/// first, so a following input opens the next task.
#[derive(Clone, Debug, Default)]
pub struct TaskTracker {
    next_id: u64,
    open: Option<OpenTask>,
    /// A quiescent close instant awaiting confirmation from the next event.
    deferred_close: Option<(i64, i64, TaskCloseReason)>,
    report: TaskReport,
}

impl TaskTracker {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn open_task(&self) -> Option<u64> {
        self.open.as_ref().map(|t| t.id)
    }

    pub fn report(&self) -> TaskReport {
        self.report.clone()
    }

    /// Fold one abstract event and return the boundaries it decided.
    pub fn observe(&mut self, event: TaskEvent) -> Vec<TaskBoundary> {
        // An explicit settled cancel is a terminal close in its own right.
        if let TaskEvent::Cancelled {
            mono_us,
            wall_unix_ms,
        } = event
        {
            if let Some(open) = self.open.as_mut() {
                open.bump_terminal(mono_us, wall_unix_ms);
            }
            if self.open.is_some() {
                self.deferred_close = Some((mono_us, wall_unix_ms, TaskCloseReason::Cancelled));
                return self.finalize_close();
            }
            return Vec::new();
        }
        let mut out = Vec::new();
        let is_stream = matches!(
            event,
            TaskEvent::StreamDispatched { .. } | TaskEvent::StreamTerminal { .. }
        );
        if self.deferred_close.is_some() {
            if is_stream {
                // A descendant prolongs the task: withdraw the candidate.
                self.deferred_close = None;
            } else {
                out.extend(self.finalize_close());
            }
        }
        out.extend(self.observe_inner(event));
        out
    }

    /// Flush a deferred close at end of stream. The harness (W26/W27) calls
    /// this when no further events for the task can arrive.
    pub fn finish(&mut self) -> Vec<TaskBoundary> {
        self.finalize_close()
    }

    fn observe_inner(&mut self, event: TaskEvent) -> Vec<TaskBoundary> {
        match event {
            TaskEvent::Input {
                user,
                turn,
                mono_us,
                wall_unix_ms,
            } => {
                if self.open.is_none() {
                    if !user {
                        // Steer/child/model-switch/cancel/scheduled never open a task.
                        return Vec::new();
                    }
                    let id = self.next_id;
                    self.next_id += 1;
                    self.open = Some(OpenTask {
                        id,
                        open_mono_us: mono_us,
                        open_wall_ms: wall_unix_ms,
                        turns: 1,
                        live_turns: vec![turn],
                        pending_streams: 0,
                        wall_uncertain: false,
                        last_terminal: None,
                    });
                    return vec![TaskBoundary::Opened {
                        task_id: id,
                        turn,
                        mono_us,
                        wall_unix_ms,
                    }];
                }
                if let Some(open) = self.open.as_mut() {
                    if user {
                        open.turns += 1;
                    }
                    // Any input starts/renews a turn: it is live until its
                    // terminal outcome arrives.
                    if !open.live_turns.contains(&turn) {
                        open.live_turns.push(turn);
                    }
                    return vec![TaskBoundary::Extended { task_id: open.id }];
                }
                Vec::new()
            }
            TaskEvent::TurnTerminal {
                turn,
                mono_us,
                wall_unix_ms,
            } => {
                if let Some(open) = self.open.as_mut() {
                    open.live_turns.retain(|t| *t != turn);
                    open.bump_terminal(mono_us, wall_unix_ms);
                    return self.schedule_close();
                }
                Vec::new()
            }
            TaskEvent::StreamDispatched { .. } => {
                if let Some(open) = self.open.as_mut() {
                    open.pending_streams = open.pending_streams.saturating_add(1);
                }
                Vec::new()
            }
            TaskEvent::StreamTerminal {
                mono_us,
                wall_unix_ms,
            } => {
                if let Some(open) = self.open.as_mut() {
                    open.pending_streams = open.pending_streams.saturating_sub(1);
                    open.bump_terminal(mono_us, wall_unix_ms);
                    return self.schedule_close();
                }
                Vec::new()
            }
            TaskEvent::Resume { mono_us: _ } => {
                if let Some(open) = self.open.as_mut() {
                    open.wall_uncertain = true;
                }
                Vec::new()
            }
            TaskEvent::Abandoned { mono_us: _ } => {
                if let Some(open) = self.open.take() {
                    self.report.truncated.push(TruncatedTask {
                        task_id: open.id,
                        turns: open.turns,
                        wall_uncertain: true,
                    });
                    return vec![TaskBoundary::Truncated {
                        task_id: open.id,
                        wall_uncertain: true,
                    }];
                }
                Vec::new()
            }
            // Handled directly in `observe` (it is a terminal close, not a
            // deferred candidate).
            TaskEvent::Cancelled { .. } => Vec::new(),
        }
    }

    /// Record a quiescent close candidate without closing: the next stream
    /// event may still extend the task (descendant at the turn tail).
    fn schedule_close(&mut self) -> Vec<TaskBoundary> {
        let candidate = self.open.as_ref().and_then(|t| {
            if t.live_turns.is_empty() && t.pending_streams == 0 && t.last_terminal.is_some() {
                t.last_terminal
            } else {
                None
            }
        });
        if let Some((mono, wall)) = candidate {
            self.deferred_close = Some((mono, wall, TaskCloseReason::Completed));
        }
        Vec::new()
    }

    /// Commit a deferred close. A non-positive or unknown span truncates the
    /// task rather than emitting a signed duration.
    fn finalize_close(&mut self) -> Vec<TaskBoundary> {
        let Some((close_mono, close_wall, reason)) = self.deferred_close.take() else {
            return Vec::new();
        };
        let Some(open) = self.open.take() else {
            return Vec::new();
        };
        let started = ClockTriad::new(open.open_mono_us, 0, open.open_wall_ms);
        let finished = ClockTriad::new(close_mono, 0, close_wall);
        // Route through the sanctioned monotonic/wall span functions. A
        // non-positive or unknown span is a malformed close: the task is
        // truncated, never a signed duration in the completed stratum.
        match (
            duration_us(started, finished),
            wall_span_ms(started, finished),
        ) {
            (Some(active_us), Some(wall_ms)) if active_us > 0 => {
                self.report.completed.push(ClosedTask {
                    task_id: open.id,
                    turns: open.turns,
                    active_us,
                    wall_us: wall_ms.saturating_mul(1_000),
                    wall_uncertain: open.wall_uncertain,
                });
                vec![TaskBoundary::Closed {
                    task_id: open.id,
                    reason,
                    active_us,
                    wall_us: wall_ms.saturating_mul(1_000),
                    wall_uncertain: open.wall_uncertain,
                }]
            }
            _ => {
                self.report.truncated.push(TruncatedTask {
                    task_id: open.id,
                    turns: open.turns,
                    wall_uncertain: true,
                });
                vec![TaskBoundary::Truncated {
                    task_id: open.id,
                    wall_uncertain: true,
                }]
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn input(user: bool, turn: u64, mono: i64, wall: i64) -> TaskEvent {
        TaskEvent::Input {
            user,
            turn,
            mono_us: mono,
            wall_unix_ms: wall,
        }
    }
    fn terminal(turn: u64, mono: i64, wall: i64) -> TaskEvent {
        TaskEvent::TurnTerminal {
            turn,
            mono_us: mono,
            wall_unix_ms: wall,
        }
    }

    /// ROADMAP W24 control anchor: the close event is what makes a per-task wall
    /// report exist. Removing it (control) must redden this test.
    #[test]
    fn close_pairs_and_reports_wall() {
        let mut t = TaskTracker::new();
        let opened = t.observe(input(true, 0, 1_000_000, 1_700_000_000_000));
        assert!(
            matches!(opened.as_slice(), [TaskBoundary::Opened { task_id: 0, .. }]),
            "{opened:?}"
        );
        let closed = {
            let _ = t.observe(terminal(0, 2_500_000, 1_700_000_001_500));
            t.finish()
        };
        assert!(
            matches!(
                closed.as_slice(),
                [TaskBoundary::Closed {
                    task_id: 0,
                    active_us: 1_500_000,
                    wall_us: 1_500_000,
                    reason: TaskCloseReason::Completed,
                    wall_uncertain: false,
                }]
            ),
            "{closed:?}"
        );
        let report = t.report();
        assert_eq!(report.completed.len(), 1);
        let wall = report.completed_wall();
        assert_eq!(wall.n, 1);
        assert_eq!(wall.p50_us, Some(1_500_000));
        assert_eq!(wall.p90_us, Some(1_500_000));
        assert_eq!(wall.total_us, 1_500_000);
    }

    /// Review probe 1 — out-of-order terminals close at the maximum terminal
    /// mono, never at the last-arriving (smaller) instant.
    #[test]
    fn out_of_order_terminals_close_at_max_mono() {
        let mut t = TaskTracker::new();
        t.observe(input(true, 0, 1_000_000, 1_700_000_000_000));
        t.observe(TaskEvent::StreamDispatched {
            turn: 0,
            mono_us: 1_100_000,
        });
        t.observe(terminal(0, 2_500_000, 1_700_000_001_500));
        let closed = {
            let _ = t.observe(TaskEvent::StreamTerminal {
                mono_us: 100_000,
                wall_unix_ms: 100_000,
            });
            t.finish()
        };
        assert!(
            matches!(
                closed.as_slice(),
                [TaskBoundary::Closed {
                    active_us: 1_500_000,
                    wall_us: 1_500_000,
                    ..
                }]
            ),
            "close instant MUST be max(terminal mono): {closed:?}"
        );
    }

    /// A close instant before the open is malformed: the task is truncated, and
    /// no signed duration reaches the completed stratum.
    #[test]
    fn a_close_before_open_is_truncated_not_negative() {
        let mut t = TaskTracker::new();
        t.observe(input(true, 0, 1_000_000, 1_000_000));
        let closed = {
            let _ = t.observe(terminal(0, 500_000, 500_000));
            t.finish()
        };
        assert!(
            matches!(closed.as_slice(), [TaskBoundary::Truncated { .. }]),
            "negative span MUST be truncated, not Closed: {closed:?}"
        );
        let wall = t.report().completed_wall();
        assert_eq!(wall.n, 0, "no fabricated completed task");
        assert_eq!(wall.truncated_n, 1);
    }

    /// Review probe 2 — an earlier turn's terminal must not close a task whose
    /// continuation turn is still live.
    #[test]
    fn a_stale_turn_terminal_does_not_close_a_live_continuation() {
        let mut t = TaskTracker::new();
        t.observe(input(true, 0, 0, 0));
        t.observe(input(true, 1, 1_000, 1_000));
        let stale = t.observe(terminal(0, 2_000, 2_000));
        assert!(
            stale.is_empty(),
            "turn 0's terminal must not close a task whose turn 1 is live: {stale:?}"
        );
        assert_eq!(t.open_task(), Some(0));
        let closed = {
            let _ = t.observe(terminal(1, 3_000, 3_000));
            t.finish()
        };
        assert!(
            matches!(
                closed.as_slice(),
                [TaskBoundary::Closed {
                    active_us: 3_000,
                    ..
                }]
            ),
            "{closed:?}"
        );
    }

    /// Review probe 3 — a child dispatched at the turn tail is not dropped; the
    /// close instant is the descendant's terminal.
    #[test]
    fn a_late_child_dispatch_extends_the_task() {
        let mut t = TaskTracker::new();
        t.observe(input(true, 0, 0, 0));
        let early = t.observe(terminal(0, 1_000, 1_000));
        assert!(
            early.is_empty(),
            "a candidate close is deferred one step: {early:?}"
        );
        t.observe(TaskEvent::StreamDispatched {
            turn: 0,
            mono_us: 1_500,
        });
        let late = t.observe(TaskEvent::StreamTerminal {
            mono_us: 3_000,
            wall_unix_ms: 3_000,
        });
        assert!(late.is_empty(), "still deferred: {late:?}");
        let closed = t.finish();
        assert!(
            matches!(
                closed.as_slice(),
                [TaskBoundary::Closed {
                    active_us: 3_000,
                    ..
                }]
            ),
            "close MUST be the descendant terminal: {closed:?}"
        );
    }

    /// An explicit settled cancel closes as `Cancelled`; abandonment (no close
    /// evidence) stays a truncated stratum.
    #[test]
    fn an_explicit_cancel_closes_with_reason_cancelled() {
        let mut t = TaskTracker::new();
        t.observe(input(true, 0, 0, 0));
        let out = t.observe(TaskEvent::Cancelled {
            mono_us: 500,
            wall_unix_ms: 500,
        });
        assert!(
            matches!(
                out.as_slice(),
                [TaskBoundary::Closed {
                    reason: TaskCloseReason::Cancelled,
                    active_us: 500,
                    ..
                }]
            ),
            "{out:?}"
        );
        assert_eq!(t.report().completed.len(), 1);
        assert!(t.report().truncated.is_empty());
    }

    #[test]
    fn a_user_input_before_quiescence_extends_not_opens() {
        let mut t = TaskTracker::new();
        t.observe(input(true, 0, 0, 0));
        let second = t.observe(input(true, 1, 1_000, 1_000));
        assert!(
            matches!(second.as_slice(), [TaskBoundary::Extended { task_id: 0 }]),
            "continuation must not open a new task: {second:?}"
        );
        assert_eq!(t.open_task(), Some(0));
        // A non-user input also never opens one and never increments turns.
        t.observe(TaskEvent::Input {
            user: false,
            turn: 2,
            mono_us: 2_000,
            wall_unix_ms: 2_000,
        });
        assert_eq!(t.open_task(), Some(0));
    }

    #[test]
    fn streams_keep_the_task_open_until_they_are_terminal() {
        let mut t = TaskTracker::new();
        t.observe(input(true, 0, 0, 0));
        t.observe(TaskEvent::StreamDispatched {
            turn: 0,
            mono_us: 10,
        });
        let after_turn = t.observe(terminal(0, 100, 100));
        assert!(after_turn.is_empty(), "pending child keeps it open");
        let closed = {
            let _ = t.observe(TaskEvent::StreamTerminal {
                mono_us: 250,
                wall_unix_ms: 250,
            });
            t.finish()
        };
        assert!(
            matches!(
                closed.as_slice(),
                [TaskBoundary::Closed { active_us: 250, .. }]
            ),
            "{closed:?}"
        );
    }

    #[test]
    fn abandonment_is_truncated_and_excluded_from_the_report() {
        let mut t = TaskTracker::new();
        t.observe(input(true, 0, 0, 0));
        let cut = t.observe(TaskEvent::Abandoned { mono_us: 99 });
        assert!(
            matches!(cut.as_slice(), [TaskBoundary::Truncated { task_id: 0, .. }]),
            "{cut:?}"
        );
        let wall = t.report().completed_wall();
        assert_eq!(wall.n, 0);
        assert_eq!(wall.truncated_n, 1);
        assert_eq!(wall.p50_us, None, "no completed task: unknown, not zero");
    }

    #[test]
    fn wall_strata_report_p99_and_mean_per_stratum() {
        let mut t = TaskTracker::new();
        // Two monotonic tasks (wall spans 2 ms and 5 ms).
        t.observe(input(true, 0, 0, 0));
        let _ = t.observe(terminal(0, 10, 2));
        t.finish();
        t.observe(input(true, 0, 0, 0));
        let _ = t.observe(terminal(0, 20, 5));
        t.finish();
        // One resumed task (active 40 us, wall span 100 ms).
        t.observe(input(true, 0, 0, 0));
        t.observe(TaskEvent::Resume { mono_us: 1 });
        let _ = t.observe(terminal(0, 40, 100));
        t.finish();

        let s = t.report().wall_strata();
        assert_eq!(s.monotonic.n, 2);
        assert_eq!(s.monotonic.p50_us, Some(2_000));
        assert_eq!(s.monotonic.p90_us, Some(5_000));
        assert_eq!(s.monotonic.p99_us, Some(5_000));
        assert_eq!(s.monotonic.mean_us, Some(3_500));
        assert_eq!(s.monotonic.total_us, 7_000);
        assert_eq!(
            s.resumed.n, 1,
            "monotonic wall_us and resumed active_us split"
        );
        assert_eq!(s.resumed.p50_us, Some(40));
        assert_eq!(s.resumed.mean_us, Some(40));
        assert_eq!(s.truncated_n, 0);
    }

    #[test]
    fn a_resumed_task_is_a_separate_wall_uncertain_stratum() {
        let mut t = TaskTracker::new();
        t.observe(input(true, 0, 0, 0));
        t.observe(TaskEvent::Resume { mono_us: 50 });
        let _ = t.observe(terminal(0, 200, 200));
        t.finish();
        let wall = t.report().completed_wall();
        assert_eq!(wall.n, 0, "resumed tasks are not in the monotonic stratum");
        assert_eq!(wall.wall_uncertain_n, 1);
    }
}
