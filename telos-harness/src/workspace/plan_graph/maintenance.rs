//! Time-based transitions for one locked plan graph: the sweeper.
//!
//! The sweep runs inside the coordinator's writer lock after the journal has
//! been replayed and before the caller's operation is decided, so every read
//! and write sees due transitions applied. Its result is one journal frame.
//! Given the replayed graph and `now` it is deterministic, and a second sweep
//! at the same `now` changes nothing: each pass applies at most one transition
//! per task and passes repeat until none is due.
//!
//! The behaviour follows Agent-Field/PlanDB `src/db/sweeper.rs` at `ccc37155`
//! (Apache-2.0): reclaim after three missed heartbeats, `timeout` failure,
//! delayed retry with fixed, linear or exponential backoff, and composite
//! roll-up. It is reimplemented here; no PlanDB code is copied. Claimed (not
//! only running) leases, the fail-on-lapse policy, claim TTLs, task expiry and
//! the recorded reasons are Telos additions with no PlanDB counterpart.
use super::lifecycle::Phase;
use super::{err, find, Change, Coordinator, Result, Task, Tasks};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{collections::BTreeMap, fs, io::ErrorKind, path::Path};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Backoff {
    #[default]
    Fixed,
    Linear,
    Exponential,
}

/// What the sweeper does to a claimed or running task whose lease lapsed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LeaseAction {
    /// Release the claim so another actor can take the task.
    #[default]
    Release,
    /// Fail the attempt; `max_retries` and `retry_delay_ms` then apply.
    Fail,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct RecoveryPolicy {
    /// The lease is three intervals since the last heartbeat or claim.
    pub heartbeat_interval_ms: Option<u64>,
    pub timeout_ms: Option<u64>,
    /// None retains the existing explicit-retry behavior.
    pub max_retries: Option<u32>,
    pub retry_delay_ms: u64,
    pub retry_backoff: Backoff,
    /// Applied when the heartbeat lease or the claim TTL lapses.
    pub on_lease_lapse: LeaseAction,
    /// A claim older than this lapses even while heartbeats continue.
    pub claim_ttl_ms: Option<u64>,
    /// Absolute Unix milliseconds after which an unfinished task expires.
    pub expires_at_ms: Option<u64>,
}

impl RecoveryPolicy {
    pub(super) fn validate(&self) -> Result<()> {
        if self.heartbeat_interval_ms == Some(0)
            || self.timeout_ms == Some(0)
            || self.claim_ttl_ms == Some(0)
        {
            return Err(err("recovery intervals must be positive"));
        }
        Ok(())
    }
    fn retry_delay(&self, retries: u32) -> u64 {
        let attempt = u64::from(retries) + 1;
        let factor = match self.retry_backoff {
            Backoff::Fixed => 1,
            Backoff::Linear => attempt,
            Backoff::Exponential => 2u64.saturating_pow(retries.saturating_add(1)),
        };
        self.retry_delay_ms.saturating_mul(factor)
    }
}

fn due(start: Option<u64>, delay: Option<u64>, now: u64) -> bool {
    start
        .zip(delay)
        .is_some_and(|(s, d)| now.saturating_sub(s) >= d && now >= s)
}
fn release(task: &mut Task) {
    if task.owner.is_some() {
        task.work.previous_owner = task.owner.take();
    }
    task.work.phase = Phase::Open;
    task.work.heartbeat_ms = None;
    task.work.started_ms = None;
    task.work.claimed_ms = None;
}
fn lapse(task: &mut Task, reason: &str, now: u64) {
    match task.spec.recovery.on_lease_lapse {
        LeaseAction::Release => release(task),
        LeaseAction::Fail => {
            // The lease is over, so the owner that stopped heartbeating loses
            // its hold exactly as under `release`, and as PlanDB's reclaim
            // does. The attempt is failed; with no owner left to ask, the
            // claim generation is the fence for a retry or a cancel, and an
            // editor can cascade the task.
            if task.owner.is_some() {
                task.work.previous_owner = task.owner.take();
            }
            task.work.phase = Phase::Failed;
            task.work.failed_ms = Some(now);
            task.work.failure = Some(reason.into());
            task.work.heartbeat_ms = None;
            task.work.started_ms = None;
            task.work.claimed_ms = None;
        }
    }
    task.work.sweep_reason = Some(reason.into());
}

/// Apply at most one due transition to `task`.
fn advance(task: &mut Task, now: u64) -> bool {
    if task.completed || task.work.phase.retired() {
        return false;
    }
    let policy = task.spec.recovery.clone();
    if policy.expires_at_ms.is_some_and(|at| now >= at) {
        if task.owner.is_some() {
            task.work.previous_owner = task.owner.take();
        }
        task.work.phase = Phase::Expired;
        task.work.heartbeat_ms = None;
        task.work.started_ms = None;
        task.work.claimed_ms = None;
        task.work.sweep_reason = Some("expired".into());
        return true;
    }
    let leased = task.owner.is_some() && matches!(task.work.phase, Phase::Open | Phase::Running);
    if leased {
        let lease = policy.heartbeat_interval_ms.map(|n| n.saturating_mul(3));
        if due(task.work.heartbeat_ms, lease, now) {
            lapse(task, "heartbeat_lapsed", now);
            return true;
        }
        if due(task.work.claimed_ms, policy.claim_ttl_ms, now) {
            lapse(task, "claim_expired", now);
            return true;
        }
    }
    if task.work.phase == Phase::Running && due(task.work.started_ms, policy.timeout_ms, now) {
        task.work.phase = Phase::Failed;
        task.work.failed_ms = Some(now);
        task.work.failure = Some("timeout".into());
        task.work.sweep_reason = Some("timeout".into());
        return true;
    }
    if task.work.phase == Phase::Failed
        && !task.work.permanent_child_failure
        && policy
            .max_retries
            .is_some_and(|limit| task.work.retries < limit)
        && due(
            task.work.failed_ms,
            Some(policy.retry_delay(task.work.retries)),
            now,
        )
    {
        task.work.retries += 1;
        task.work.failed_ms = None;
        task.work.failure = None;
        release(task);
        task.work.sweep_reason = Some("retry_due".into());
        return true;
    }
    false
}

#[cfg(test)]
thread_local! {
    /// Negative control: tests switch the sweeper off to show they need it.
    pub(super) static SWEEP_OFF: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Every task moves through at most expiry, or lapse/timeout then retry; the
/// bound only guards a future transition that could cycle.
const MAX_PASSES: usize = 8;

/// Apply every transition due at `now`, to a fixpoint. The returned tasks are
/// the successive states in order; a task may appear once per pass, so the
/// journal frame records, for example, a timeout before the retry it allows.
pub(super) fn sweep(tasks: &mut Tasks, now: u64) -> Result<Vec<Task>> {
    #[cfg(test)]
    if SWEEP_OFF.with(std::cell::Cell::get) {
        return Ok(Vec::new());
    }
    let mut changed = Vec::new();
    for _ in 0..MAX_PASSES {
        let mut pass = Vec::new();
        for (_, task) in tasks.iter() {
            let mut next = task.clone();
            if advance(&mut next, now) {
                pass.push(next);
            }
        }
        if pass.is_empty() {
            break;
        }
        for task in &pass {
            tasks.insert(task.spec.id.clone(), task.clone());
        }
        changed.extend(pass);
    }
    changed.extend(retire_below_expired(tasks)?);
    changed.extend(roll_up(tasks, now)?);
    Ok(changed)
}

/// Expiry is inherited: an expired composite parent retires every unfinished
/// descendant in the same sweep, with `parent_expired` as the reason, so
/// nothing beneath it is handed out again. Parents precede their children in
/// durable creation order, so one ascending pass reaches the whole subtree,
/// including a child decomposed after the parent expired.
fn retire_below_expired(tasks: &mut Tasks) -> Result<Vec<Task>> {
    let mut nodes: Vec<_> = tasks
        .iter()
        .map(|(id, t)| (t.work.order, id.clone()))
        .collect();
    nodes.sort_unstable();
    let mut changed = Vec::new();
    for (_, id) in nodes {
        let task = find(tasks, &id)?.clone();
        let Some(parent) = task.parent.as_ref() else {
            continue;
        };
        if find(tasks, parent)?.work.phase != Phase::Expired
            || task.completed
            || task.work.phase.retired()
        {
            continue;
        }
        let mut updated = task;
        if updated.owner.is_some() {
            updated.work.previous_owner = updated.owner.take();
        }
        updated.work.phase = Phase::Expired;
        updated.work.heartbeat_ms = None;
        updated.work.started_ms = None;
        updated.work.claimed_ms = None;
        updated.work.sweep_reason = Some("parent_expired".into());
        tasks.insert(id, updated.clone());
        changed.push(updated);
    }
    Ok(changed)
}

pub(super) fn roll_up(tasks: &mut Tasks, now: u64) -> Result<Vec<Task>> {
    // Parents always precede their children in durable creation order. Visit each
    // node once, passing the children's aggregate to their parent.
    let mut nodes: Vec<_> = tasks
        .iter()
        .map(|(id, t)| (t.work.order, id.clone()))
        .collect();
    nodes.sort_unstable_by(|a, b| b.cmp(a));
    let mut children = BTreeMap::<String, (bool, bool)>::new();
    let mut changed = Vec::new();
    for (_, id) in nodes {
        let current = find(tasks, &id)?;
        if let Some((all_done, permanent)) = children.remove(&id) {
            if !current.completed
                && matches!(current.work.phase, Phase::Open | Phase::Running)
                && (permanent
                    || (all_done
                        && (!current.spec.requires_review || current.owner.is_some())
                        && super::edits::has_review_successor(tasks, current)
                        && super::edits::can_complete(current)
                        && super::lifecycle::independent_reviewer(
                            tasks,
                            current,
                            current.owner.as_ref(),
                        )?))
            {
                let mut updated = current.clone();
                if permanent {
                    updated.work.phase = Phase::Failed;
                    updated.work.permanent_child_failure = true;
                    updated.work.failed_ms = Some(now);
                    updated.work.failure = Some("child task permanently failed".into());
                } else {
                    updated.completed = true;
                    updated.work.phase = Phase::Open;
                }
                tasks.insert(id.clone(), updated.clone());
                changed.push(updated);
            }
        }
        let child = find(tasks, &id)?;
        if let Some(parent) = child.parent.as_ref().filter(|_| !child.work.superseded) {
            let entry = children.entry(parent.clone()).or_insert((true, false));
            entry.0 &= child.completed;
            // An expired child can never complete, so its parent fails
            // instead of waiting forever.
            entry.1 |= child.work.phase == Phase::Expired;
            entry.1 |= child.work.phase == Phase::Failed
                && (child.work.permanent_child_failure
                    || child
                        .spec
                        .recovery
                        .max_retries
                        .is_some_and(|limit| child.work.retries >= limit));
        }
    }
    Ok(changed)
}

impl Coordinator {
    /// Advance persisted graphs in a service-owned directory, including graphs
    /// with no connected clients. Each tenant uses its normal writer lock.
    pub fn maintain_plan_graphs(root: &Path) -> Result<()> {
        let entries = match fs::read_dir(root) {
            Ok(entries) => entries,
            Err(e) if e.kind() == ErrorKind::NotFound => return Ok(()),
            Err(e) => return Err(err(e)),
        };
        let mut first_error = None;
        for entry in entries {
            let result = entry
                .map_err(err)
                .and_then(|e| Self::maintain_entry(root, e));
            if let Err(e) = result {
                first_error.get_or_insert(e);
            }
        }
        first_error.map_or(Ok(()), Err)
    }

    fn maintain_entry(root: &Path, entry: fs::DirEntry) -> Result<()> {
        if !entry.file_type().map_err(err)?.is_dir() {
            return Ok(());
        }
        let file = entry.path().join("plan-graph-v1.log");
        if !file.try_exists().map_err(err)? {
            return Ok(());
        }
        // The first immutable frame supplies the scope after a restart. Read it
        // under its existing lock so first creation and tail repair cannot race.
        let lock = fs::File::open(entry.path().join("writer.lock")).map_err(err)?;
        lock.lock().map_err(err)?;
        let mut reader = iotadb_log::reader::open_chunked_reader(&file).map_err(err)?;
        let Some(frame) = reader
            .next_frame()
            .map_err(|e| err(format!("invalid plan header: {e:?}")))?
        else {
            return Ok(());
        };
        let first: Change = wirefold::serde_bridge::from_msgpack(&frame.payload).map_err(err)?;
        let hash = format!(
            "{:x}",
            Sha256::digest(serde_json::to_vec(&first.scope).map_err(err)?)
        );
        if entry.file_name().to_str() != Some(&hash) {
            return Err(err("plan scope or schema mismatch"));
        }
        drop(lock);
        Self::new(root, first.scope)?.run_plan(None, super::PlanAuthority::Agent, false)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::workspace::plan_graph::{TaskSpec, WorkState};

    #[test]
    fn retry_delays_and_budget_are_applied_once() {
        for (backoff, delay) in [
            (Backoff::Fixed, 10),
            (Backoff::Linear, 20),
            (Backoff::Exponential, 40),
        ] {
            let mut task = Task {
                spec: TaskSpec {
                    id: "t".into(),
                    title: "t".into(),
                    depends_on: vec![],
                    priority: 0,
                    kind: None,
                    tags: vec![],
                    dependencies: vec![],
                    requires_approval: false,
                    requires_review: false,
                    pre_condition: None,
                    post_condition: None,
                    description: None,
                    files: vec![],
                    recovery: RecoveryPolicy {
                        max_retries: Some(2),
                        retry_delay_ms: 10,
                        retry_backoff: backoff,
                        ..Default::default()
                    },
                },
                parent: None,
                owner: None,
                completed: false,
                work: WorkState {
                    phase: Phase::Failed,
                    retries: 1,
                    failed_ms: Some(100),
                    ..Default::default()
                },
            };
            assert!(!advance(&mut task, 100 + delay - 1));
            assert!(advance(&mut task, 100 + delay));
            assert_eq!(task.work.retries, 2);
            assert!(!advance(&mut task, 100 + delay));
            task.work.phase = Phase::Failed;
            task.work.failed_ms = Some(200);
            assert!(!advance(&mut task, 1000));
        }
    }
}
