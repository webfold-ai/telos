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
}
impl Phase {
    pub(super) fn name(self) -> Option<&'static str> {
        match self {
            Self::Open => None,
            Self::Running => Some("running"),
            Self::Failed => Some("failed"),
            Self::Cancelled => Some("cancelled"),
        }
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
    pub order: u64,
    pub heartbeat_ms: Option<u64>,
    pub progress: Option<u8>,
    pub note: Option<String>,
    pub failure: Option<String>,
    pub retries: u32,
    pub previous_owner: Option<Actor>,
    pub successor: Option<String>,
}

type Changes = (Vec<String>, Vec<Task>);

fn ready(tasks: &Tasks, filter: &ReadyFilter) -> Result<Vec<String>> {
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
        if view(tasks, id)?.blocked_by.is_empty() {
            ranked.push((Reverse(task.spec.priority), task.work.order, id.clone()));
        }
    }
    ranked.sort();
    Ok(ranked.into_iter().map(|(_, _, id)| id).collect())
}

fn now_ms() -> Result<u64> {
    let time = SystemTime::now().duration_since(UNIX_EPOCH).map_err(err)?;
    u64::try_from(time.as_millis()).map_err(err)
}
fn assign(task: &mut Task, actor: &Actor, start: bool) -> Result<()> {
    task.owner = Some(actor.clone());
    task.work.phase = if start { Phase::Running } else { Phase::Open };
    task.work.heartbeat_ms = Some(now_ms()?);
    Ok(())
}

fn next(
    tasks: &Tasks,
    actor: &Actor,
    filter: &ReadyFilter,
    claim: bool,
    start: bool,
) -> Result<Changes> {
    let Some(id) = ready(tasks, filter)?.into_iter().next() else {
        return Ok((vec![], vec![]));
    };
    if !claim && !start {
        return Ok((vec![id], vec![]));
    }
    let mut task = find(tasks, &id)?.clone();
    assign(&mut task, actor, start)?;
    Ok((vec![id], vec![task]))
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
) -> Result<Changes> {
    let mut task = find(tasks, &id)?.clone();
    if task.owner.as_ref() != Some(actor) {
        return Err(err("only the claimant may complete this task"));
    }
    let mut ids = vec![id.clone()];
    if task.completed {
        if filter.is_some() {
            ids.extend(task.work.successor);
        }
        return Ok((ids, vec![]));
    }
    active(&task)?;
    task.completed = true;
    task.work.phase = Phase::Open;
    tasks.insert(id, task.clone());
    let mut changes = Vec::new();
    if let Some(filter) = filter {
        let (successors, claimed) = next(tasks, actor, &filter, true, true)?;
        task.work.successor = successors.first().cloned();
        ids.extend(successors);
        changes.extend(claimed);
    }
    changes.push(task);
    Ok((ids, changes))
}

pub(super) fn apply(tasks: &mut Tasks, actor: &Actor, command: PlanCommand) -> Result<Changes> {
    use PlanCommand::*;
    let id = match &command {
        Ready { filter } => return Ok((ready(tasks, filter)?, vec![])),
        Next {
            filter,
            claim,
            start,
            ..
        } => return next(tasks, actor, filter, *claim, *start),
        Go { filter, .. } => return next(tasks, actor, filter, true, true),
        Complete { id } => return complete(tasks, actor, id.clone(), None),
        CompleteNext { id, filter } => {
            return complete(tasks, actor, id.clone(), Some(filter.clone()))
        }
        Claim { id }
        | Start { id }
        | Heartbeat { id }
        | Progress { id, .. }
        | Pause { id, .. }
        | Fail { id, .. }
        | Retry { id }
        | Cancel { id } => id.clone(),
        _ => unreachable!("graph read and creation are handled by the caller"),
    };
    let mut task = find(tasks, &id)?.clone();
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
            assign(&mut task, actor, false)?;
        }
        Start { .. } | Heartbeat { .. } | Progress { .. } | Pause { .. } | Fail { .. } => {
            require_owner(&task, actor)?;
            active(&task)?;
            match command {
                Start { .. } => {
                    if task.work.phase == Phase::Running {
                        return Ok((vec![id], vec![]));
                    }
                    task.work.phase = Phase::Running;
                    task.work.heartbeat_ms = Some(now_ms()?);
                }
                Heartbeat { .. } => {
                    task.work.heartbeat_ms = Some(now_ms()?);
                }
                Progress { percent, note, .. } => progress(&mut task, Some(percent), note)?,
                Pause { percent, note, .. } => {
                    progress(&mut task, percent, note)?;
                    task.work.previous_owner = task.owner.take();
                    task.work.phase = Phase::Open;
                    task.work.heartbeat_ms = None;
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
                }
                _ => unreachable!(),
            }
        }
        Retry { .. } => {
            require_owner(&task, actor)?;
            if task.work.phase != Phase::Failed {
                return Err(err("only a failed task may be retried"));
            }
            task.work.retries = task
                .work
                .retries
                .checked_add(1)
                .ok_or_else(|| err("retry counter exhausted"))?;
            task.work.previous_owner = task.owner.take();
            task.work.phase = Phase::Open;
            task.work.heartbeat_ms = None;
        }
        Cancel { .. } => {
            if task.owner.is_some() {
                require_owner(&task, actor)?;
            }
            if task.completed {
                return Err(err("task is complete"));
            }
            if task.work.phase == Phase::Cancelled {
                return Ok((vec![id], vec![]));
            }
            task.work.phase = Phase::Cancelled;
        }
        _ => unreachable!(),
    }
    Ok((vec![id], vec![task]))
}
