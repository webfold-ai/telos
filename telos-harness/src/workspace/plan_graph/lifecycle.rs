//! All mutations below execute under the same coordinator lock and are returned
//! as one journal change, including completion with discovery of a successor.
use super::{err, find, view, Actor, PlanCommand, Result, Task, Tasks};
use serde::{Deserialize, Serialize};
use std::{
    cmp::Reverse,
    time::{SystemTime, UNIX_EPOCH},
};

#[derive(Clone, Copy, Default, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Phase {
    #[default]
    Open,
    Running,
    Failed,
    Cancelled,
    /// Terminal: the task's `expires_at_ms` passed before it completed.
    Expired,
}
impl Phase {
    pub(super) fn name(self) -> Option<&'static str> {
        match self {
            Self::Open => None,
            Self::Running => Some("running"),
            Self::Failed => Some("failed"),
            Self::Cancelled => Some("cancelled"),
            Self::Expired => Some("expired"),
        }
    }
    /// Cancelled and expired tasks never run again.
    pub(super) fn retired(self) -> bool {
        matches!(self, Self::Cancelled | Self::Expired)
    }
}

#[derive(Clone, Default, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ReadyFilter {
    pub parent: Option<String>,
    pub kind: Option<String>,
    pub tags: Vec<String>,
}

#[derive(Clone, Default, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct WorkState {
    pub phase: Phase,
    pub generation: u64,
    pub started_ms: Option<u64>,
    pub failed_ms: Option<u64>,
    pub permanent_child_failure: bool,
    pub successor_generation: Option<u64>,
    pub superseded: bool,
    pub completion: Option<super::Completion>,
    pub approval: Option<super::edits::Approval>,
    pub order: u64,
    pub heartbeat_ms: Option<u64>,
    pub progress: Option<u8>,
    pub note: Option<String>,
    pub failure: Option<String>,
    pub retries: u32,
    pub previous_owner: Option<Actor>,
    pub successor: Option<String>,
    /// When the current claim was taken; the start of `claim_ttl_ms`.
    pub claimed_ms: Option<u64>,
    /// Why the sweeper last changed this task: `heartbeat_lapsed`,
    /// `claim_expired`, `timeout`, `retry_due` or `expired`. Cleared by the
    /// next claim; the journal frame keeps the history.
    pub sweep_reason: Option<String>,
}

type Changes = (Vec<String>, Vec<Task>);

// Review work can move between runtimes, but the submitting agent remains the same
// principal across its sessions. Children inherit their parent's review boundaries.
pub(super) fn independent_reviewer(
    tasks: &Tasks,
    task: &Task,
    reviewer: Option<&Actor>,
) -> Result<bool> {
    let mut ancestor = Some(task);
    while let Some(current) = ancestor {
        for edge in &current.spec.dependencies {
            if edge.kind != super::DependencyKind::IndependentReview {
                continue;
            }
            let author = find(tasks, &edge.id)?.owner.as_ref();
            match (author, reviewer) {
                (Some(author), Some(reviewer)) if author.agent != reviewer.agent => {}
                _ => return Ok(false),
            }
        }
        ancestor = current
            .parent
            .as_ref()
            .map(|id| find(tasks, id))
            .transpose()?;
    }
    Ok(true)
}

fn ready(tasks: &Tasks, actor: &Actor, filter: &ReadyFilter) -> Result<Vec<String>> {
    let mut ranked = Vec::new();
    for (id, task) in tasks.iter() {
        if task.completed || task.owner.is_some() || task.work.phase != Phase::Open {
            continue;
        }
        if filter.parent.is_some() && task.parent != filter.parent {
            continue;
        }
        if filter.kind.is_some() && task.spec.kind != filter.kind {
            continue;
        }
        if !filter.tags.is_empty() && !task.spec.tags.iter().any(|tag| filter.tags.contains(tag)) {
            continue;
        }
        if view(tasks, id)?.blocked_by.is_empty() && independent_reviewer(tasks, task, Some(actor))?
        {
            ranked.push((Reverse(task.spec.priority), task.work.order, id.clone()));
        }
    }
    ranked.sort();
    Ok(ranked.into_iter().map(|(_, _, id)| id).collect())
}

pub(super) fn now_ms() -> Result<u64> {
    let time = SystemTime::now().duration_since(UNIX_EPOCH).map_err(err)?;
    u64::try_from(time.as_millis()).map_err(err)
}
fn assign(task: &mut Task, actor: &Actor, start: bool, now: u64) -> Result<()> {
    task.work.approval = None;
    task.work.generation = task
        .work
        .generation
        .checked_add(1)
        .ok_or_else(|| err("claim generation exhausted"))?;
    task.work.started_ms = start.then_some(now);
    task.owner = Some(actor.clone());
    task.work.phase = if start { Phase::Running } else { Phase::Open };
    task.work.heartbeat_ms = Some(now);
    task.work.claimed_ms = Some(now);
    task.work.sweep_reason = None;
    Ok(())
}

fn next(
    tasks: &Tasks,
    actor: &Actor,
    filter: &ReadyFilter,
    claim: bool,
    start: bool,
    now: u64,
) -> Result<Changes> {
    let Some(id) = ready(tasks, actor, filter)?.into_iter().next() else {
        return Ok((vec![], vec![]));
    };
    if !claim && !start {
        return Ok((vec![id], vec![]));
    }
    let mut task = find(tasks, &id)?.clone();
    assign(&mut task, actor, start, now)?;
    Ok((vec![id], vec![task]))
}

fn check_generation(task: &Task, expected: Option<u64>) -> Result<()> {
    if expected.map_or(task.work.generation > 1, |g| g != task.work.generation) {
        return Err(err("claim generation is stale or missing"));
    }
    Ok(())
}

fn require_owner(task: &Task, actor: &Actor) -> Result<()> {
    if task.owner.as_ref() != Some(actor) {
        return Err(err("only the claimant may change this task"));
    }
    Ok(())
}
fn active(task: &Task) -> Result<()> {
    if task.completed
        || task.owner.is_none()
        || !matches!(task.work.phase, Phase::Running | Phase::Open)
    {
        return Err(err("task is not active"));
    }
    Ok(())
}
fn progress(task: &mut Task, percent: Option<u8>, note: Option<String>) -> Result<()> {
    if let Some(value) = percent {
        if value > 100 {
            return Err(err("progress must be between 0 and 100"));
        }
        task.work.progress = Some(value);
    }
    if note.is_some() {
        task.work.note = note;
    }
    Ok(())
}

fn complete(
    tasks: &mut Tasks,
    actor: &Actor,
    id: String,
    filter: Option<ReadyFilter>,
    generation: Option<u64>,
    output: Option<super::Completion>,
    now: u64,
) -> Result<Changes> {
    let mut task = find(tasks, &id)?.clone();
    if task.owner.as_ref() != Some(actor) {
        return Err(err("only the claimant may complete this task"));
    }
    check_generation(&task, generation)?;
    let mut ids = vec![id.clone()];
    if task.completed {
        if output.is_some() && output != task.work.completion {
            return Err(err("completion output already recorded"));
        }
        if filter.is_some() {
            if let Some(id) = task.work.successor {
                let successor = find(tasks, &id)?;
                if successor.work.generation != task.work.successor_generation.unwrap_or(1)
                    || successor.owner.as_ref() != Some(actor)
                {
                    return Err(err("successor claim has been released"));
                }
                ids.push(id);
            }
        }
        return Ok((ids, vec![]));
    }
    active(&task)?;
    if !super::edits::has_review_successor(tasks, &task) {
        return Err(err("independent review task is no longer active"));
    }
    if !super::edits::can_complete(&task) {
        return Err(err("approval required for this claim"));
    }
    if let Some(output) = &output {
        output.validate()?;
    }
    task.work.completion = output;
    task.completed = true;
    task.work.phase = Phase::Open;
    tasks.insert(id, task.clone());
    let mut changes = super::maintenance::roll_up(tasks, now)?;
    if let Some(filter) = filter {
        let (successors, claimed) = next(tasks, actor, &filter, true, true, now)?;
        task.work.successor = successors.first().cloned();
        task.work.successor_generation = claimed.first().map(|t| t.work.generation);
        ids.extend(successors);
        changes.extend(claimed);
    }
    changes.push(task);
    Ok((ids, changes))
}

pub(super) fn apply(
    tasks: &mut Tasks,
    actor: &Actor,
    command: PlanCommand,
    now: u64,
) -> Result<Changes> {
    use PlanCommand::*;
    let id = match &command {
        Ready { filter } => return Ok((ready(tasks, actor, filter)?, vec![])),
        Next {
            filter,
            claim,
            start,
            ..
        } => return next(tasks, actor, filter, *claim, *start, now),
        Go { filter, .. } => return next(tasks, actor, filter, true, true, now),
        Complete {
            id,
            generation,
            output,
        } => {
            return complete(
                tasks,
                actor,
                id.clone(),
                None,
                *generation,
                output.clone(),
                now,
            )
        }
        CompleteNext {
            id,
            filter,
            generation,
            output,
        } => {
            return complete(
                tasks,
                actor,
                id.clone(),
                Some(filter.clone()),
                *generation,
                output.clone(),
                now,
            )
        }
        Claim { id }
        | Start { id, .. }
        | Heartbeat { id, .. }
        | Progress { id, .. }
        | Pause { id, .. }
        | Fail { id, .. }
        | Retry { id, .. }
        | Cancel { id, .. } => id.clone(),
        _ => unreachable!("graph read and creation are handled by the caller"),
    };
    let mut task = find(tasks, &id)?.clone();
    let fence = match &command {
        Start { generation, .. }
        | Heartbeat { generation, .. }
        | Progress { generation, .. }
        | Pause { generation, .. }
        | Fail { generation, .. }
        | Retry { generation, .. }
        | Cancel { generation, .. } => *generation,
        _ => None,
    };
    match command {
        Claim { .. } => {
            if task.completed {
                return Err(err("task is complete"));
            }
            if !matches!(task.work.phase, Phase::Open | Phase::Running) {
                return Err(err("task is not eligible for claim"));
            }
            if task.owner.as_ref() == Some(actor) {
                return Ok((vec![id], vec![]));
            }
            if task.owner.is_some() {
                return Err(err("task is already claimed"));
            }
            let blockers = view(tasks, &id)?.blocked_by;
            if !blockers.is_empty() {
                return Err(err(format!("unfinished dependencies: {blockers:?}")));
            }
            if !independent_reviewer(tasks, &task, Some(actor))? {
                return Err(err(
                    "review requires an agent independent of the submitting agent",
                ));
            }
            assign(&mut task, actor, false, now)?;
        }
        Start { .. } | Heartbeat { .. } | Progress { .. } | Pause { .. } | Fail { .. } => {
            require_owner(&task, actor)?;
            check_generation(&task, fence)?;
            active(&task)?;
            match command {
                Start { .. } => {
                    if task.work.phase == Phase::Running {
                        return Ok((vec![id], vec![]));
                    }
                    task.work.phase = Phase::Running;
                    task.work.started_ms = Some(now);
                    task.work.heartbeat_ms = Some(now);
                }
                Heartbeat { .. } => {
                    task.work.heartbeat_ms = Some(now);
                }
                Progress { percent, note, .. } => progress(&mut task, Some(percent), note)?,
                Pause { percent, note, .. } => {
                    progress(&mut task, percent, note)?;
                    task.work.previous_owner = task.owner.take();
                    task.work.phase = Phase::Open;
                    task.work.heartbeat_ms = None;
                    task.work.claimed_ms = None;
                }
                Fail { reason, .. } => {
                    if task.work.phase != Phase::Running {
                        return Err(err("only a running task may fail"));
                    }
                    if reason.trim().is_empty() {
                        return Err(err("failure reason is required"));
                    }
                    task.work.phase = Phase::Failed;
                    task.work.failure = Some(reason);
                    task.work.failed_ms = Some(now);
                }
                _ => unreachable!(),
            }
        }
        Retry { .. } => {
            if task.owner.is_some() {
                require_owner(&task, actor)?;
                check_generation(&task, fence)?;
            } else if task.work.generation > 0 {
                // A lapsed lease left no owner to ask, so the claim generation
                // is the only fence left.
                if fence.is_none() {
                    return Err(err("only the claimant may change this task"));
                }
                check_generation(&task, fence)?;
            }
            if task.work.phase != Phase::Failed {
                return Err(err("only a failed task may be retried"));
            }
            if task.work.permanent_child_failure
                || task
                    .spec
                    .recovery
                    .max_retries
                    .is_some_and(|n| task.work.retries >= n)
            {
                return Err(err("retry budget exhausted"));
            }
            task.work.failed_ms = None;
            task.work.failure = None;
            task.work.retries = task
                .work
                .retries
                .checked_add(1)
                .ok_or_else(|| err("retry counter exhausted"))?;
            task.work.previous_owner = task.owner.take().or(task.work.previous_owner);
            task.work.phase = Phase::Open;
            task.work.heartbeat_ms = None;
            task.work.claimed_ms = None;
        }
        Cancel { .. } => {
            if task.owner.is_some() {
                require_owner(&task, actor)?;
                check_generation(&task, fence)?;
            } else if task.work.generation > 0 {
                // A lapsed lease left no owner to ask, so the claim generation
                // is the only fence left.
                if fence.is_none() {
                    return Err(err("only the claimant may change this task"));
                }
                check_generation(&task, fence)?;
            }
            if task.completed {
                return Err(err("task is complete"));
            }
            if task.work.phase == Phase::Cancelled {
                return Ok((vec![id], vec![]));
            }
            if task.work.phase == Phase::Expired {
                return Err(err("task has expired"));
            }
            task.work.phase = Phase::Cancelled;
        }
        _ => unreachable!(),
    }
    Ok((vec![id], vec![task]))
}
