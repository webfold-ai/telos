use super::{err, PlanAuthority, Result, Task, TaskSpec, Tasks, WorkState};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

const MAX_TASKS: usize = 100;

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PlanTemplate {
    pub version: u8,
    pub tasks: Vec<TemplateTask>,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TemplateTask {
    pub task: TaskSpec,
    pub parent: Option<String>,
}

fn relabel(row: &mut TemplateTask, ids: &BTreeMap<String, String>) -> Result<()> {
    let resolve = |id: &str| {
        ids.get(id)
            .cloned()
            .ok_or_else(|| err("template references a missing task"))
    };
    row.task.id = resolve(&row.task.id)?;
    row.parent = row.parent.as_deref().map(&resolve).transpose()?;
    for id in &mut row.task.depends_on {
        *id = resolve(id)?;
    }
    for edge in &mut row.task.dependencies {
        edge.id = resolve(&edge.id)?;
    }
    Ok(())
}

pub(super) fn export(tasks: &Tasks) -> Result<PlanTemplate> {
    let mut selected: Vec<_> = tasks
        .iter()
        .filter(|(_, task)| !task.work.superseded)
        .map(|(_, task)| task)
        .collect();
    if selected.len() > MAX_TASKS {
        return Err(err("plan template contains too many tasks"));
    }
    selected.sort_by_key(|task| task.work.order);
    let ids: BTreeMap<_, _> = selected
        .iter()
        .enumerate()
        .map(|(i, task)| (task.spec.id.clone(), format!("task-{}", i + 1)))
        .collect();
    let tasks = selected
        .into_iter()
        .map(|task| {
            let mut row = TemplateTask {
                task: task.spec.clone(),
                parent: task.parent.clone(),
            };
            relabel(&mut row, &ids)?;
            Ok(row)
        })
        .collect::<Result<Vec<_>>>()?;
    Ok(PlanTemplate { version: 1, tasks })
}

fn portable_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 64
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-_".contains(&b))
}

pub(super) fn import(
    tasks: &mut Tasks,
    prefix: String,
    mut template: PlanTemplate,
    authority: PlanAuthority,
) -> Result<(Vec<String>, Vec<Task>)> {
    if authority != PlanAuthority::Editor {
        return Err(err("plan edit authority required"));
    }
    if template.version != 1
        || !portable_id(&prefix)
        || template.tasks.is_empty()
        || template.tasks.len() > MAX_TASKS
    {
        return Err(err("invalid plan template"));
    }
    let mut ids = BTreeMap::new();
    for row in &template.tasks {
        let id = &row.task.id;
        if !portable_id(id) || row.task.title.trim().is_empty() {
            return Err(err("invalid plan template"));
        }
        row.task.recovery.validate()?;
        let mapped = format!("{prefix}/{id}");
        if tasks.get(&mapped).is_some() || ids.insert(id.clone(), mapped).is_some() {
            return Err(err("plan template task ID already exists"));
        }
    }
    for row in &mut template.tasks {
        relabel(row, &ids)?;
    }
    let mut pending = template.tasks;
    let mut changes = Vec::with_capacity(pending.len());
    while !pending.is_empty() {
        let before = pending.len();
        let mut deferred = Vec::new();
        for row in pending {
            if row
                .parent
                .as_ref()
                .is_some_and(|parent| tasks.get(parent).is_none())
            {
                deferred.push(row);
                continue;
            }
            let task = Task {
                spec: row.task,
                parent: row.parent,
                owner: None,
                completed: false,
                work: WorkState {
                    order: tasks.len() as u64,
                    ..Default::default()
                },
            };
            tasks.insert(task.spec.id.clone(), task.clone());
            changes.push(task);
        }
        if deferred.len() == before {
            return Err(err("cycle in plan template ancestry"));
        }
        pending = deferred;
    }
    super::edits::validate_dependencies(tasks)?;
    Ok((
        changes.iter().map(|task| task.spec.id.clone()).collect(),
        changes,
    ))
}
