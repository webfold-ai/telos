//! The long-lived shared record behind the evaluation freeze: the three
//! persisted holder events, the log fold that reconstructs the active holder,
//! the liveness probe that separates a live holder from a dead one, and the
//! wall clock the events are stamped with.
//!
//! Every public item is re-exported by the parent `model_switch` module, so no
//! path above is changed by the split. `current_time_ms` is `pub(super)` only so
//! `EvalGuard::begin_record` and `EvalGuard::close_record` can stamp a record
//! the log has no clock triad for.

use serde::{Deserialize, Serialize};

use crate::types::{Event, EventKind};

/// The persisted marker recording an eval job holding a long-lived shared record.
///
/// Persisted into the append-only event log on [`super::EvalGuard::begin_record`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EvalMarkerEvent {
    pub pid: u32,
    pub job_id: String,
    pub opened_at: u64,
}

/// The receipted event emitted when a stale holder (dead PID) is reclaimed.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EvalReclaimEvent {
    pub stale_pid: u32,
    pub stale_job_id: String,
    pub stale_opened_at: u64,
    pub reclaimed_by_pid: u32,
    pub reclaimed_by_job_id: String,
    pub reclaimed_at: u64,
}

/// The event emitted when an eval job cleanly closes its hold on a shared record.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EvalClosedEvent {
    pub pid: u32,
    pub job_id: String,
    pub closed_at: u64,
}

/// An active evaluation job holder snapshot reconstructed from the log record.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EvalHolder {
    pub pid: u32,
    pub job_id: String,
    pub opened_at: u64,
}

/// Recompute the active eval holder from the event log record in append order.
/// Not a side counter: computed purely from the append-only log events.
pub fn active_eval_holder(events: &[Event]) -> Option<EvalHolder> {
    let mut holder: Option<EvalHolder> = None;
    for event in events {
        match &event.kind {
            EventKind::EvalMarker(m) => {
                holder = Some(EvalHolder {
                    pid: m.pid,
                    job_id: m.job_id.clone(),
                    opened_at: m.opened_at,
                });
            }
            EventKind::EvalReclaim(_) => {
                holder = None;
            }
            EventKind::EvalClosed(c)
                if holder.as_ref().map(|h| h.job_id.as_str()) == Some(c.job_id.as_str()) =>
            {
                holder = None;
            }
            _ => {}
        }
    }
    holder
}

/// Check whether a process with the given PID is currently alive on the host.
pub fn is_process_alive(pid: u32) -> bool {
    if pid == 0 {
        return false;
    }
    #[cfg(unix)]
    {
        let res = unsafe { libc::kill(pid as libc::pid_t, 0) };
        if res == 0 {
            return true;
        }
        matches!(
            std::io::Error::last_os_error().raw_os_error(),
            Some(libc::EPERM)
        )
    }
    #[cfg(not(unix))]
    {
        false
    }
}

pub(super) fn current_time_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}
