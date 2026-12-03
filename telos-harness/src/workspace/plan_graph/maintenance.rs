//! Time-based transitions for one locked plan graph.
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

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct RecoveryPolicy {
    pub heartbeat_interval_ms: Option<u64>,
    pub timeout_ms: Option<u64>,
    /// None retains the existing explicit-retry behavior.
    pub max_retries: Option<u32>,
    pub retry_delay_ms: u64,
    pub retry_backoff: Backoff,
}

impl RecoveryPolicy {
    pub(super) fn validate(&self) -> Result<()> {
        if self.heartbeat_interval_ms == Some(0) || self.timeout_ms == Some(0) {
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
    task.work.previous_owner = task.owner.take();
    task.work.phase = Phase::Open;
    task.work.heartbeat_ms = None;
    task.work.started_ms = None;
}
fn advance(task: &mut Task, now: u64) -> bool {
    if task.completed {
        return false;
    }
    if task.work.phase == Phase::Running {
        let heartbeat = task
            .spec
            .recovery
            .heartbeat_interval_ms
            .map(|n| n.saturating_mul(3));
        if due(task.work.heartbeat_ms, heartbeat, now) {
            release(task);
            return true;
        }
        if due(task.work.started_ms, task.spec.recovery.timeout_ms, now) {
            task.work.phase = Phase::Failed;
            task.work.failed_ms = Some(now);
            task.work.failure = Some("timeout".into());
            // Journal the timeout before any automatic retry.
            return true;
        }
    }
    let policy = &task.spec.recovery;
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
        return true;
    }
    false
}

pub(super) fn sweep(tasks: &mut Tasks, now: u64) -> Result<Vec<Task>> {
    let mut changed = Vec::new();
    for (_, task) in tasks.iter() {
        if task.completed || !matches!(task.work.phase, Phase::Running | Phase::Failed) {
            continue;
        }
        let mut next = task.clone();
        if advance(&mut next, now) {
            changed.push(next);
        }
    }
    for task in &changed {
        tasks.insert(task.spec.id.clone(), task.clone());
    }
    changed.extend(roll_up(tasks, now)?);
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
                && ((all_done && super::edits::can_complete(current)) || permanent)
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
