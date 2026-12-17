use super::lifecycle::Phase;
use super::{err, find, Actor, Result, Task, TaskSpec, Tasks};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlanAuthority {
    Agent,
    Editor,
    Approver,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "snake_case")]
pub enum DependencyKind {
    Blocks,
    FeedsInto,
    IndependentReview,
    Suggests,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq, PartialOrd, Ord)]
#[serde(deny_unknown_fields)]
pub struct Dependency {
    pub id: String,
    pub kind: DependencyKind,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TaskPatch {
    pub title: Option<String>,
    pub priority: Option<i32>,
    pub depends_on: Option<Vec<String>>,
    pub dependencies: Option<Vec<Dependency>>,
    pub requires_approval: Option<bool>,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct Approval {
    pub actor: Actor,
    pub generation: u64,
}

impl TaskSpec {
    pub(super) fn blocking_dependencies(&self) -> impl Iterator<Item = &String> {
        self.depends_on.iter().chain(
            self.dependencies
                .iter()
                .filter_map(|edge| (edge.kind != DependencyKind::Suggests).then_some(&edge.id)),
        )
    }
}

pub(super) fn can_complete(task: &Task) -> bool {
    !task.spec.requires_approval
        || task.work.approval.as_ref().is_some_and(|approval| {
            approval.generation == task.work.generation
                && task
                    .owner
                    .as_ref()
                    .is_some_and(|owner| owner != &approval.actor)
        })
}

pub(super) fn has_review_successor(tasks: &Tasks, task: &Task) -> bool {
    !task.spec.requires_review
        || tasks.iter().any(|(_, review)| {
            !review.work.superseded
                && !review.work.phase.retired()
                && review.spec.dependencies.iter().any(|edge| {
                    edge.kind == DependencyKind::IndependentReview && edge.id == task.spec.id
                })
        })
}

/// Validate inherited edges as well as direct edges before appending an edit.
pub(super) fn validate_dependencies(tasks: &Tasks) -> Result<()> {
    let review_sources: BTreeSet<_> = tasks
        .iter()
        .flat_map(|(_, task)| task.spec.dependencies.iter())
        .filter(|edge| edge.kind == DependencyKind::IndependentReview)
        .map(|edge| &edge.id)
        .collect();
    for (id, task) in tasks.iter() {
        if task.spec.requires_review && !review_sources.contains(id) {
            return Err(err(format!("missing independent review task for {id}")));
        }
    }
    let mut outstanding = BTreeMap::new();
    let mut dependents = BTreeMap::<&String, Vec<&String>>::new();
    let mut ready = Vec::new();
    for (id, task) in tasks.iter() {
        for edge in &task.spec.dependencies {
            find(tasks, &edge.id)?;
        }
        let mut required = BTreeSet::new();
        let mut ancestor = Some(task);
        while let Some(node) = ancestor {
            required.extend(node.spec.blocking_dependencies());
            ancestor = node.parent.as_ref().map(|p| find(tasks, p)).transpose()?;
        }
        for dependency in &required {
            find(tasks, dependency)?;
            dependents.entry(dependency).or_default().push(id);
        }
        outstanding.insert(id, required.len());
        if required.is_empty() {
            ready.push(id);
        }
    }
    let mut visited = 0;
    while let Some(id) = ready.pop() {
        visited += 1;
        if let Some(children) = dependents.get(id) {
            for child in children {
                let count = outstanding.get_mut(child).expect("indexed task");
                *count -= 1;
                if *count == 0 {
                    ready.push(child);
                }
            }
        }
    }
    if visited != tasks.len() {
        return Err(err("cycle in task dependencies"));
    }
    Ok(())
}

pub(super) fn ensure_editable(tasks: &Tasks, id: &String) -> Result<()> {
    let task = find(tasks, id)?;
    if task.completed || task.owner.is_some() {
        return Err(err("cannot edit an assigned or completed task"));
    }
    for (_, task) in tasks.iter() {
        if task.owner.is_none() || task.completed {
            continue;
        }
        let mut parent = task.parent.as_ref();
        while let Some(ancestor) = parent {
            if ancestor == id {
                return Err(err("cannot edit an ancestor of an assigned task"));
            }
            parent = find(tasks, ancestor)?.parent.as_ref();
        }
    }
    Ok(())
}

pub(super) fn edit(
    tasks: &mut Tasks,
    id: String,
    patch: TaskPatch,
    authority: PlanAuthority,
) -> Result<(Vec<String>, Vec<Task>)> {
    if authority != PlanAuthority::Editor {
        return Err(err("plan edit authority required"));
    }
    ensure_editable(tasks, &id)?;
    let mut updated = find(tasks, &id)?.clone();
    if let Some(title) = patch.title {
        if title.trim().is_empty() {
            return Err(err("task title is required"));
        }
        updated.spec.title = title;
    }
    if let Some(priority) = patch.priority {
        updated.spec.priority = priority;
    }
    if let Some(mut depends_on) = patch.depends_on {
        depends_on.sort();
        depends_on.dedup();
        updated.spec.depends_on = depends_on;
    }
    if let Some(mut dependencies) = patch.dependencies {
        dependencies.sort();
        dependencies.dedup();
        updated.spec.dependencies = dependencies;
    }
    if let Some(required) = patch.requires_approval {
        updated.spec.requires_approval = required;
    }
    tasks.insert(id.clone(), updated.clone());
    validate_dependencies(tasks)?;
    Ok((vec![id], vec![updated]))
}

pub(super) fn approve(
    tasks: &Tasks,
    actor: &Actor,
    id: String,
    generation: u64,
    authority: PlanAuthority,
) -> Result<(Vec<String>, Vec<Task>)> {
    if authority != PlanAuthority::Approver {
        return Err(err("plan approval authority required"));
    }
    let mut task = find(tasks, &id)?.clone();
    if !task.spec.requires_approval
        || generation != task.work.generation
        || task.completed
        || !matches!(task.work.phase, Phase::Open | Phase::Running)
    {
        return Err(err("approval requires the current assigned claim"));
    }
    let Some(owner) = &task.owner else {
        return Err(err("approval requires the current assigned claim"));
    };
    if owner == actor {
        return Err(err("claimants cannot approve their own task"));
    }
    if task
        .work
        .approval
        .as_ref()
        .is_some_and(|existing| existing.generation == generation)
    {
        return Ok((vec![id], Vec::new()));
    }
    task.work.approval = Some(Approval {
        actor: actor.clone(),
        generation,
    });
    Ok((vec![id], vec![task]))
}
