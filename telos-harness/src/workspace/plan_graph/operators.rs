use super::edits::{ensure_editable, validate_dependencies, DependencyKind};
use super::lifecycle::Phase;
use super::{err, find, view, Dependency, GraphView, PlanAuthority, Result, Task, Tasks};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct ArtifactFile {
    pub id: String,
    pub workspace: Option<String>,
    pub revision: Option<u32>,
    pub path: Option<String>,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Completion {
    pub result: Option<String>,
    #[serde(default)]
    pub files: Vec<ArtifactFile>,
}

fn segment(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 128
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-_".contains(&b))
}

impl Completion {
    pub(super) fn validate(&self) -> Result<()> {
        if self
            .result
            .as_ref()
            .is_some_and(|result| result.len() > 16_384)
            || self.files.len() > 50
            || self.files.iter().any(|file| {
                !segment(&file.id)
                    || file
                        .workspace
                        .as_ref()
                        .is_some_and(|workspace| !segment(workspace))
                    || file.revision == Some(0)
                    || file
                        .path
                        .as_ref()
                        .is_some_and(|path| path.len() > 1024 || path.contains('\0'))
            })
        {
            return Err(err("invalid plan completion output"));
        }
        Ok(())
    }
}

type Rows = (Vec<String>, Vec<Task>);

fn authorize(authority: PlanAuthority) -> Result<()> {
    if authority == PlanAuthority::Editor {
        Ok(())
    } else {
        Err(err("plan edit authority required"))
    }
}

pub(super) fn dependency(
    tasks: &mut Tasks,
    id: String,
    edge: Dependency,
    add: bool,
    authority: PlanAuthority,
) -> Result<Rows> {
    authorize(authority)?;
    ensure_editable(tasks, &id)?;
    find(tasks, &edge.id)?;
    let mut task = find(tasks, &id)?.clone();
    if add {
        if task.spec.dependencies.contains(&edge)
            || (edge.kind == DependencyKind::Blocks && task.spec.depends_on.contains(&edge.id))
        {
            return Ok((vec![id], vec![]));
        }
        task.spec.dependencies.push(edge);
        task.spec.dependencies.sort();
    } else {
        let before = task.spec.dependencies.len() + task.spec.depends_on.len();
        task.spec.dependencies.retain(|current| current != &edge);
        if edge.kind == DependencyKind::Blocks {
            task.spec
                .depends_on
                .retain(|predecessor| predecessor != &edge.id);
        }
        if task.spec.dependencies.len() + task.spec.depends_on.len() == before {
            return Ok((vec![id], vec![]));
        }
    }
    tasks.insert(id.clone(), task.clone());
    validate_dependencies(tasks)?;
    Ok((vec![id], vec![task]))
}

pub(super) fn amend(
    tasks: &Tasks,
    id: String,
    prepend: String,
    authority: PlanAuthority,
) -> Result<Rows> {
    authorize(authority)?;
    ensure_editable(tasks, &id)?;
    let mut task = find(tasks, &id)?.clone();
    if prepend.trim().is_empty() {
        return Err(err("invalid plan amendment"));
    }
    let description = match &task.spec.description {
        Some(existing) => format!("{prepend}\n\n{existing}"),
        None => prepend,
    };
    if description.len() > 16_384 {
        return Err(err("invalid plan amendment"));
    }
    task.spec.description = Some(description);
    Ok((vec![id], vec![task]))
}

pub(super) fn cascade(tasks: &Tasks, id: String, authority: PlanAuthority) -> Result<Rows> {
    authorize(authority)?;
    if find(tasks, &id)?.completed {
        return Err(err("task is complete"));
    }
    let mut forward = BTreeMap::<String, Vec<String>>::new();
    for (id, task) in tasks.iter() {
        if task.completed || task.work.superseded {
            continue;
        }
        for predecessor in view(tasks, id)?.blocked_by {
            forward.entry(predecessor).or_default().push(id.clone());
        }
    }
    let mut visited = BTreeSet::new();
    let mut pending = vec![id];
    let mut changes = Vec::new();
    while let Some(id) = pending.pop() {
        if !visited.insert(id.clone()) {
            continue;
        }
        let mut task = find(tasks, &id)?.clone();
        if task.owner.is_some() && task.work.phase != Phase::Cancelled {
            return Err(err("cascade would cancel an assigned task"));
        }
        if task.work.phase != Phase::Cancelled {
            task.work.phase = Phase::Cancelled;
            changes.push(task);
        }
        pending.extend(forward.remove(&id).unwrap_or_default());
    }
    Ok((visited.into_iter().collect(), changes))
}

#[derive(Debug, Serialize, PartialEq, Eq, PartialOrd, Ord)]
pub struct DagEdge {
    from: String,
    to: String,
    kind: DependencyKind,
}

pub(super) fn dag(tasks: &Tasks) -> Result<GraphView> {
    if tasks.len() > 1000 {
        return Err(err("plan DAG contains too many tasks"));
    }
    let mut ids: Vec<_> = tasks.iter().map(|(id, _)| id).collect();
    ids.sort();
    let mut nodes = Vec::new();
    let mut edges = BTreeSet::new();
    for id in ids {
        let node = view(tasks, id)?;
        for from in &node.task.spec.depends_on {
            edges.insert(DagEdge {
                from: from.clone(),
                to: id.clone(),
                kind: DependencyKind::Blocks,
            });
        }
        for edge in &node.task.spec.dependencies {
            edges.insert(DagEdge {
                from: edge.id.clone(),
                to: id.clone(),
                kind: edge.kind,
            });
        }
        nodes.push(node);
    }
    Ok(GraphView::Dag {
        nodes,
        edges: edges.into_iter().collect(),
    })
}
