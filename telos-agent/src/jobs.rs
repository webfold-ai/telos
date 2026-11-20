//! W09 job-event fold: the scheduler's job table is derived state, rebuilt from
//! the append-only session log (`docs/ARCHITECTURE.md` §11). The log is the
//! authority for identity and state, so a crash mid-job is recovered by folding
//! the rows — never from in-memory counters — and a redelivered recovery over
//! the same log is idempotent.
//!
//! The `schedule` tool and the daemon both go through this module, so a job's
//! identity is content-addressed once and the same string names the same job
//! everywhere.

use serde::{Deserialize, Serialize};

use crate::types::{Event, EventKind};

/// The three job shapes a companion profile admits.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum JobClass {
    /// A recurring wall-clock cron entry.
    Cron,
    /// A fixed-interval liveness tick.
    Heartbeat,
    /// A single fire-at instant, consumed on success.
    OneShot,
}

impl JobClass {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Cron => "cron",
            Self::Heartbeat => "heartbeat",
            Self::OneShot => "one_shot",
        }
    }

    pub fn parse(s: &str) -> Result<Self, String> {
        match s {
            "cron" => Ok(Self::Cron),
            "heartbeat" => Ok(Self::Heartbeat),
            "one_shot" | "oneshot" => Ok(Self::OneShot),
            other => Err(format!(
                "invalid job class {other:?}: expected cron|heartbeat|one_shot"
            )),
        }
    }
}

/// The persisted lifecycle state of a job. `Removed` is a tombstone: the job
/// stays in the fold so a later redelivery cannot resurrect it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum JobState {
    /// Ready to be admitted when due.
    Pending,
    /// Claimed by a run; a crash leaves this state and recovery re-queues it.
    Running,
    /// A one-shot that finished successfully.
    Done,
    /// A one-shot that finished with an error.
    Failed,
    /// Operator-removed.
    Removed,
}

/// One job as the daemon holds it (derived from the log).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct JobRecord {
    pub id: String,
    pub class: JobClass,
    pub prompt: String,
    /// The schedule spelling: a cron expression, `@every <secs>`, or
    /// `@at <epoch_secs>`.
    pub schedule: String,
    pub state: JobState,
    /// The last recorded reason (remove/requeue/finish).
    pub reason: Option<String>,
    /// How many times the job was started.
    pub runs: u64,
    /// The last finish verdict; absent until the first finish.
    pub last_ok: Option<bool>,
}

impl JobRecord {
    pub fn is_active(&self) -> bool {
        !matches!(
            self.state,
            JobState::Removed | JobState::Done | JobState::Failed
        )
    }
}

/// The content-addressed job identity. Two identical submissions name the same
/// job; the daemon never runs one twice over.
pub fn identity(class: JobClass, prompt: &str, schedule: &str) -> String {
    let canonical = format!("{}\u{1f}{prompt}\u{1f}{schedule}", class.as_str());
    let digest = telos_core::store::hash::sha256_hex(canonical.as_bytes());
    format!("job-{}", &digest[..12])
}

/// Fold the session log into the job table, in first-submission order.
pub fn project(events: &[Event]) -> Vec<JobRecord> {
    let mut out: Vec<JobRecord> = Vec::new();
    for event in events {
        let EventKind::Job(payload) = &event.kind else {
            continue;
        };
        let id = payload.job.clone();
        let existing = out.iter().position(|j| j.id == id);
        match payload.op {
            crate::types::JobOp::Submit => {
                let class = payload
                    .class
                    .as_deref()
                    .and_then(|c| JobClass::parse(c).ok())
                    .unwrap_or(JobClass::OneShot);
                let record = JobRecord {
                    id: id.clone(),
                    class,
                    prompt: payload.prompt.clone().unwrap_or_default(),
                    schedule: payload.schedule.clone().unwrap_or_default(),
                    state: JobState::Pending,
                    reason: None,
                    runs: 0,
                    last_ok: None,
                };
                match existing {
                    // A resubmission refreshes the definition but MUST NOT
                    // downgrade a running job (that would lose the claim).
                    Some(i) if out[i].state != JobState::Running => out[i] = record,
                    Some(_) => {}
                    None => out.push(record),
                }
            }
            crate::types::JobOp::Remove => {
                if let Some(i) = existing {
                    out[i].state = JobState::Removed;
                    out[i].reason = payload.reason.clone();
                }
            }
            crate::types::JobOp::Start => {
                if let Some(i) = existing {
                    out[i].state = JobState::Running;
                    out[i].runs += 1;
                }
            }
            crate::types::JobOp::Finish => {
                if let Some(i) = existing {
                    out[i].last_ok = payload.ok;
                    out[i].reason = payload.reason.clone();
                    out[i].state = match out[i].class {
                        // A recurring job returns to the queue for its next
                        // period; a one-shot is consumed.
                        JobClass::Cron | JobClass::Heartbeat => JobState::Pending,
                        JobClass::OneShot => {
                            if payload.ok.unwrap_or(false) {
                                JobState::Done
                            } else {
                                JobState::Failed
                            }
                        }
                    };
                }
            }
            crate::types::JobOp::Requeue => {
                if let Some(i) = existing {
                    out[i].state = JobState::Pending;
                    out[i].reason = payload.reason.clone();
                }
            }
        }
    }
    out
}

/// The ids whose last folded state is `Running` — the jobs a restart must
/// re-queue. Exactly-once is decided by the LOG, not by in-memory state: once a
/// `requeue` row is durable the state is `Pending`, so a redelivered recovery
/// over the same record returns nothing.
pub fn recover_running(events: &[Event]) -> Vec<String> {
    project(events)
        .into_iter()
        .filter(|j| j.state == JobState::Running)
        .map(|j| j.id)
        .collect()
}

/// The prompt of the latest submission of `job`, if any.
pub fn prompt_for(events: &[Event], job: &str) -> Option<String> {
    events.iter().rev().find_map(|e| match &e.kind {
        EventKind::Job(p) if p.job == job && p.op == crate::types::JobOp::Submit => {
            p.prompt.clone()
        }
        _ => None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::{Event, JobEvent};

    fn job(seq: u64, payload: JobEvent) -> Event {
        Event::new(seq, EventKind::Job(Box::new(payload)))
    }

    #[test]
    fn identity_is_content_addressed_and_stable() {
        let a = identity(JobClass::Heartbeat, "ping", "@every 60");
        let b = identity(JobClass::Heartbeat, "ping", "@every 60");
        let c = identity(JobClass::Cron, "ping", "@every 60");
        assert_eq!(a, b);
        assert_ne!(a, c);
    }

    #[test]
    fn running_job_is_recovered_exactly_once_from_the_log() {
        let id = identity(JobClass::OneShot, "sync", "@at 10");
        let events = vec![
            job(0, JobEvent::submit(&id, "one_shot", "sync", "@at 10", None)),
            job(1, JobEvent::start(&id, None)),
        ];
        assert_eq!(recover_running(&events), vec![id.clone()]);
        // After the durable requeue the state is Pending: a redelivered
        // recovery over the same record re-queues nothing.
        let mut after = events.clone();
        after.push(job(2, JobEvent::requeue(&id, "restart", None)));
        assert!(recover_running(&after).is_empty());
    }

    #[test]
    fn fold_tracks_state_and_one_shot_consumption() {
        let id = identity(JobClass::OneShot, "sync", "@at 10");
        let events = vec![
            job(0, JobEvent::submit(&id, "one_shot", "sync", "@at 10", None)),
            job(1, JobEvent::start(&id, None)),
            job(2, JobEvent::finish(&id, true, "complete", None)),
        ];
        let folded = project(&events);
        assert_eq!(folded.len(), 1);
        assert_eq!(folded[0].state, JobState::Done);
        assert_eq!(folded[0].runs, 1);
        assert_eq!(folded[0].last_ok, Some(true));
        assert_eq!(prompt_for(&events, &id).as_deref(), Some("sync"));
    }

    #[test]
    fn a_recurring_job_returns_to_pending_after_finish() {
        let id = identity(JobClass::Heartbeat, "ping", "@every 60");
        let events = vec![
            job(
                0,
                JobEvent::submit(&id, "heartbeat", "ping", "@every 60", None),
            ),
            job(1, JobEvent::start(&id, None)),
            job(2, JobEvent::finish(&id, false, "error", None)),
        ];
        assert_eq!(project(&events)[0].state, JobState::Pending);
    }
}
