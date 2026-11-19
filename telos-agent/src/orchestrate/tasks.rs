//! W27/T0 — the task driver: the quiescence `finish()` and the exactly-once
//! `task_open`/`task_close` pair across resume/fork folds.
//!
//! `TaskTracker` (W24) decides the boundary one step late: when a task looks
//! quiescent it records the candidate close but keeps the task open so a
//! descendant stream at the turn tail can still extend it. A harness that never
//! flushes leaves the last task of a session open. [`tracker_from_log`] rebuilds
//! the fold from the durable record and [`emit_boundaries`] writes the pair,
//! stamping the common `task_id`; a log that already carries a `task_close`
//! flushes to empty, so a resumed/forked fold cannot close twice.

use telos_core::clock::task::{TaskBoundary, TaskEvent, TaskTracker};

use crate::types::{
    AgentError, Event, EventKind, Host, TaskCloseEvent, TaskId, TaskOpenEvent, TurnInput,
};

/// Map one concrete durable event onto the abstract task fold. `None` when the
/// event carries no task meaning, or when no clock triad was sampled (unknown
/// timing cannot decide a boundary and is not defaulted to zero).
pub fn task_event(event: &Event) -> Option<TaskEvent> {
    let triad = event.triad()?;
    match &event.kind {
        EventKind::TurnStarted(t) => Some(TaskEvent::Input {
            user: matches!(t.input, TurnInput::User { .. }),
            turn: t.turn,
            mono_us: triad.mono_us,
            wall_unix_ms: triad.wall_unix_ms,
        }),
        EventKind::TurnFinished(t) => Some(TaskEvent::TurnTerminal {
            turn: t.turn,
            mono_us: triad.mono_us,
            wall_unix_ms: triad.wall_unix_ms,
        }),
        EventKind::StreamDispatch(_) => Some(TaskEvent::StreamDispatched {
            turn: 0,
            mono_us: triad.mono_us,
        }),
        EventKind::StreamResult(_) | EventKind::StreamCancel(_) => {
            Some(TaskEvent::StreamTerminal {
                mono_us: triad.mono_us,
                wall_unix_ms: triad.wall_unix_ms,
            })
        }
        EventKind::Resume(_) => Some(TaskEvent::Resume {
            mono_us: triad.mono_us,
        }),
        _ => None,
    }
}

/// Rebuild the task fold from the durable record. A durable `task_close`
/// commits the fold's deferred candidate (and is discarded: the close already
/// exists), so `finish()` on a replayed/forked log yields nothing rather than a
/// second close. This is the exactly-once property across resume and fork.
pub fn tracker_from_log(events: &[Event]) -> TaskTracker {
    let mut tracker = TaskTracker::new();
    for event in events {
        if let Some(task_event) = task_event(event) {
            let _ = tracker.observe(task_event);
        }
        if matches!(event.kind, EventKind::TaskClose(_)) {
            // The durable close already decided this task: flush and discard.
            let _ = tracker.finish();
        }
    }
    tracker
}

/// Write the boundaries the fold decided. `task_id` is stamped while the task
/// is open, so both the `task_open` and its paired `task_close` carry it; the
/// id is cleared after the close (no open task, never task zero).
pub fn emit_boundaries(
    host: &mut impl Host,
    boundaries: &[TaskBoundary],
) -> Result<(), AgentError> {
    for boundary in boundaries {
        match *boundary {
            TaskBoundary::Opened { task_id, turn, .. } => {
                host.set_task(Some(task_id as TaskId));
                host.append(EventKind::TaskOpen(TaskOpenEvent { turn }))?;
            }
            TaskBoundary::Extended { .. } => {}
            TaskBoundary::Closed {
                reason,
                active_us,
                wall_us,
                wall_uncertain,
                ..
            } => {
                host.append(EventKind::TaskClose(TaskCloseEvent {
                    reason,
                    active_us,
                    wall_us,
                    wall_uncertain,
                }))?;
                host.set_task(None);
            }
            TaskBoundary::Truncated { .. } => {
                // A truncated task has no close evidence; it MUST NOT emit a
                // completed `task_close`. Clear the identity.
                host.set_task(None);
            }
        }
    }
    Ok(())
}

/// The session id of the log's `session_started`, if any.
pub fn session_id(events: &[Event]) -> Option<String> {
    events.iter().find_map(|e| match &e.kind {
        EventKind::SessionStarted(s) => Some(s.session_id.clone()),
        _ => None,
    })
}

/// A stable, unique coverage subject for one turn.
pub fn turn_subject(session: &str, turn: u64) -> String {
    format!("turn:{session}:{turn}")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::{
        ApprovalMode, EventKind, OutcomeClass, SessionStarted, Toolset, TurnFinish, TurnFinished,
        TurnStarted,
    };
    use telos_core::clock::ClockTriad;

    fn at(seq: u64, mono: i64, kind: EventKind) -> Event {
        Event::with_clock(
            seq,
            kind,
            ClockTriad::new(mono, mono, 1_700_000_000_000 + mono),
        )
    }

    fn user_turn(seq: u64, turn: u64, mono: i64) -> Event {
        at(
            seq,
            mono,
            EventKind::TurnStarted(TurnStarted {
                turn,
                input: TurnInput::User {
                    text: "do it".into(),
                },
            }),
        )
    }

    fn finished(seq: u64, turn: u64, mono: i64) -> Event {
        at(
            seq,
            mono,
            EventKind::TurnFinished(TurnFinished {
                turn,
                reason: TurnFinish::Complete,
            }),
        )
    }

    fn session(seq: u64) -> Event {
        Event::new(
            seq,
            EventKind::SessionStarted(SessionStarted {
                session_id: "s".into(),
                model: "mock/recorded".into(),
                approval: ApprovalMode::Sovereign,
                toolset: Toolset::Coding,
                title: None,
            }),
        )
    }

    /// The last task of a session is still open after the fold (deferred close),
    /// so a harness MUST flush it; a log that already carries the close is empty.
    #[test]
    fn a_replayed_close_is_not_re_emitted() {
        let events = vec![
            session(0),
            user_turn(1, 0, 1_000),
            finished(2, 0, 2_000),
            Event::with_clock(
                3,
                EventKind::TaskClose(crate::types::TaskCloseEvent {
                    reason: telos_core::clock::task::TaskCloseReason::Completed,
                    active_us: 1_000,
                    wall_us: 1_000,
                    wall_uncertain: false,
                }),
                ClockTriad::new(2_000, 2_000, 1_700_000_002_000),
            ),
        ];
        let mut tracker = tracker_from_log(&events);
        assert!(
            tracker.finish().is_empty(),
            "an already-closed task MUST NOT close twice"
        );
    }

    #[test]
    fn a_quiescent_open_task_flushes_once_then_never_again() {
        let events = vec![
            session(0),
            user_turn(1, 0, 1_000),
            Event::new(
                2,
                EventKind::Outcome(crate::types::OutcomeEvent {
                    subject: "x".into(),
                    phase: crate::types::OutcomePhase::Finished,
                    class: Some(OutcomeClass::Ok),
                    duration_us: None,
                }),
            ),
            finished(3, 0, 2_500),
        ];
        let mut tracker = tracker_from_log(&events);
        let flushed = tracker.finish();
        assert!(
            matches!(flushed.as_slice(), [TaskBoundary::Closed { .. }]),
            "{flushed:?}"
        );
        assert!(
            tracker.finish().is_empty(),
            "the second flush MUST be a no-op (exactly once)"
        );
    }
}
