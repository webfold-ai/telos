use super::edits::{ensure_editable, validate_dependencies, DependencyKind};
use super::lifecycle::Phase;
use super::{add_tasks, err, find, Actor, PlanAuthority, Result, Task, TaskSpec, Tasks};
use serde::Deserialize;
use std::collections::BTreeSet;

#[derive(Debug, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
pub enum Adaptation {
    Insert {
        after: String,
        before: Option<String>,
        task: TaskSpec,
    },
    Split {
        id: String,
        children: Vec<TaskSpec>,
    },
    Pivot {
        id: String,
        children: Vec<TaskSpec>,
    },
    Replan {
        id: String,
        children: Vec<TaskSpec>,
    },
}

pub(super) fn insert(
    tasks: &mut Tasks,
    actor: &Actor,
    after: String,
    before: Option<String>,
    mut task: TaskSpec,
) -> Result<(Vec<String>, Vec<Task>)> {
    find(tasks, &after)?;
    if tasks.get(&task.id).is_some() {
        return Err(err("adaptation requires new task IDs"));
    }
    let successor = before
        .map(|id| {
            ensure_editable(tasks, &id)?;
            let successor = find(tasks, &id)?.clone();
            if successor.work.phase != Phase::Open {
                return Err(err("adaptation target must be open"));
            }
            if !successor
                .spec
                .blocking_dependencies()
                .any(|dep| dep == &after)
            {
                return Err(err("insert requires a direct blocking edge"));
            }
            Ok(successor)
        })
        .transpose()?;
    task.depends_on.push(after.clone());
    let new_id = task.id.clone();
    let parent = successor.as_ref().and_then(|s| s.parent.clone());
    let (mut ids, mut changes) = add_tasks(tasks, parent, vec![task], actor)?;
    if let Some(mut successor) = successor {
        for id in &mut successor.spec.depends_on {
            if *id == after {
                *id = new_id.clone();
            }
        }
        for edge in &mut successor.spec.dependencies {
            if edge.id == after
                && matches!(
                    edge.kind,
                    DependencyKind::Blocks | DependencyKind::FeedsInto
                )
            {
                edge.id = new_id.clone();
            }
        }
        if successor
            .spec
            .dependencies
            .iter()
            .any(|edge| edge.id == after && edge.kind == DependencyKind::IndependentReview)
        {
            successor.spec.depends_on.push(new_id.clone());
        }
        successor.spec.depends_on.sort();
        successor.spec.depends_on.dedup();
        successor.spec.dependencies.sort();
        ids.push(successor.spec.id.clone());
        tasks.insert(successor.spec.id.clone(), successor.clone());
        changes.push(successor);
    }
    validate_dependencies(tasks)?;
    Ok((ids, changes))
}

fn is_descendant(tasks: &Tasks, task: &Task, id: &String) -> Result<bool> {
    let mut parent = task.parent.as_ref();
    while let Some(ancestor) = parent {
        if ancestor == id {
            return Ok(true);
        }
        parent = find(tasks, ancestor)?.parent.as_ref();
    }
    Ok(false)
}

fn cancel_descendants(tasks: &Tasks, id: &String) -> Result<Vec<(String, Task)>> {
    let mut retired = Vec::new();
    for (child_id, child) in tasks.iter() {
        if is_descendant(tasks, child, id)? && !child.completed && !child.work.superseded {
            let mut child = child.clone();
            child.work.phase = Phase::Cancelled;
            retired.push((child_id.clone(), child));
        }
    }
    Ok(retired)
}

fn replace_children(
    tasks: &mut Tasks,
    actor: &Actor,
    id: String,
    children: Vec<TaskSpec>,
    mode: Replacement,
) -> Result<(Vec<String>, Vec<Task>)> {
    ensure_editable(tasks, &id)?;
    if find(tasks, &id)?.work.phase != Phase::Open {
        return Err(err("adaptation target must be open"));
    }
    if children.iter().any(|task| tasks.get(&task.id).is_some()) {
        return Err(err("adaptation requires new task IDs"));
    }
    let has_children = tasks
        .iter()
        .any(|(_, task)| task.parent.as_ref() == Some(&id));
    if mode == Replacement::Split && has_children {
        return Err(err("split requires a leaf task"));
    }
    if mode == Replacement::Pivot && !has_children {
        return Err(err("pivot requires a decomposition"));
    }
    let mut retired = BTreeSet::new();
    let mut changes = Vec::new();
    for (child_id, mut child) in cancel_descendants(tasks, &id)? {
        child.work.superseded = true;
        retired.insert(child_id.clone());
        tasks.insert(child_id, child.clone());
        changes.push(child);
    }
    let (mut ids, added) = add_tasks(tasks, Some(id.clone()), children, actor)?;
    ids.extend(retired);
    ids.push(id);
    changes.extend(added);
    Ok((ids, changes))
}

#[derive(PartialEq, Eq)]
enum Replacement {
    Split,
    Pivot,
    Replan,
}

pub(super) fn apply(
    tasks: &mut Tasks,
    actor: &Actor,
    adaptation: Adaptation,
    authority: PlanAuthority,
) -> Result<(Vec<String>, Vec<Task>)> {
    if authority != PlanAuthority::Editor {
        return Err(err("plan edit authority required"));
    }
    match adaptation {
        Adaptation::Insert {
            after,
            before,
            task,
        } => insert(tasks, actor, after, before, task),
        Adaptation::Split { id, children } => {
            replace_children(tasks, actor, id, children, Replacement::Split)
        }
        Adaptation::Pivot { id, children } => {
            replace_children(tasks, actor, id, children, Replacement::Pivot)
        }
        Adaptation::Replan { id, children } => {
            replace_children(tasks, actor, id, children, Replacement::Replan)
        }
    }
}
