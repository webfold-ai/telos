//! Task decomposition and assignment for a single tenant/repository. Both the
//! caller's scan and its assignment use the coordinator's existing writer lock.
//! A separate record stream lets older workspace clients keep their own format.
use super::{err, validate_actor, Actor, Coordinator, Result, Scope};
use apeiron::map::hashtrinity::Table;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TaskSpec {
    pub id: String,
    pub title: String,
    #[serde(default)]
    pub depends_on: Vec<String>,
}

#[derive(Debug, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
pub enum PlanCommand {
    Create {
        task: TaskSpec,
    },
    Decompose {
        parent: String,
        children: Vec<TaskSpec>,
    },
    Claim {
        id: String,
    },
    Complete {
        id: String,
    },
    Get {
        id: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Task {
    pub spec: TaskSpec,
    pub parent: Option<String>,
    pub owner: Option<Actor>,
    pub completed: bool,
}

#[derive(Debug, Serialize)]
pub struct TaskView {
    pub task: Task,
    pub state: &'static str,
    pub blocked_by: BTreeSet<String>,
}

// One iotaDB CRC frame contains the whole accepted operation, including all
// children in one decomposition. Never rewrite the graph on a rejected claim.
#[derive(Serialize, Deserialize)]
struct Change {
    schema: u32,
    scope: Scope,
    tasks: Vec<Task>,
}

type Tasks = Table<String, Task>;

fn find<'a>(tasks: &'a Tasks, id: &String) -> Result<&'a Task> {
    tasks
        .get(id)
        .ok_or_else(|| err(format!("unknown task {id}")))
}

fn view(tasks: &Tasks, id: &String) -> Result<TaskView> {
    let task = find(tasks, id)?;
    let mut blocked_by = BTreeSet::new();
    let mut seen = BTreeSet::new();
    let mut current = Some(task);
    while let Some(node) = current {
        if !seen.insert(&node.spec.id) {
            return Err(err("cycle in plan ancestry"));
        }
        for dependency in &node.spec.depends_on {
            if !find(tasks, dependency)?.completed {
                blocked_by.insert(dependency.clone());
            }
        }
        current = node
            .parent
            .as_ref()
            .map(|parent| find(tasks, parent))
            .transpose()?;
    }
    let state = if task.completed {
        "completed"
    } else if task.owner.is_some() {
        "claimed"
    } else if blocked_by.is_empty() {
        "ready"
    } else {
        "blocked"
    };
    Ok(TaskView {
        task: task.clone(),
        state,
        blocked_by,
    })
}

fn add_tasks(
    tasks: &mut Tasks,
    parent: Option<String>,
    specs: Vec<TaskSpec>,
    actor: &Actor,
) -> Result<(Vec<String>, Vec<Task>)> {
    if specs.is_empty() {
        return Err(err("empty decomposition"));
    }
    if let Some(ref p) = parent {
        find(tasks, p)?;
    }
    let mut ids = Vec::new();
    let mut unique = BTreeSet::new();
    let mut changes = Vec::new();
    for mut spec in specs {
        if spec.id.trim().is_empty()
            || spec.title.trim().is_empty()
            || !unique.insert(spec.id.clone())
        {
            return Err(err(
                "tasks require distinct nonempty ids and nonempty titles",
            ));
        }
        spec.depends_on.sort();
        spec.depends_on.dedup();
        ids.push(spec.id.clone());
        if let Some(existing) = tasks.get(&spec.id) {
            if existing.parent != parent || existing.spec != spec {
                return Err(err("task id has a different definition"));
            }
            continue;
        }
        if let Some(ref p) = parent {
            let p = find(tasks, p)?;
            if p.completed || p.owner.as_ref().is_some_and(|owner| owner != actor) {
                return Err(err("parent is completed or belongs to another actor"));
            }
        }
        let task = Task {
            spec,
            parent: parent.clone(),
            owner: None,
            completed: false,
        };
        tasks.insert(task.spec.id.clone(), task.clone());
        changes.push(task);
    }
    // Existing dependencies and parents are immutable. A newly introduced
    // cycle must therefore involve the proposed batch. Kahn's algorithm also
    // allows forward references between siblings without relying on input order.
    let new_ids: BTreeSet<_> = changes.iter().map(|t| &t.spec.id).collect();
    let mut unsatisfied = BTreeMap::new();
    let mut dependent = BTreeMap::<&String, Vec<&String>>::new();
    let mut ready = Vec::new();
    for t in &changes {
        let mut count = 0;
        for dep in &t.spec.depends_on {
            find(tasks, dep)?;
            if new_ids.contains(dep) {
                count += 1;
                dependent.entry(dep).or_default().push(&t.spec.id);
            }
        }
        unsatisfied.insert(&t.spec.id, count);
        if count == 0 {
            ready.push(&t.spec.id);
        }
    }
    let mut visited = 0;
    while let Some(id) = ready.pop() {
        visited += 1;
        for next in dependent.get(id).into_iter().flatten() {
            let count = unsatisfied.get_mut(next).expect("batch dependency");
            *count -= 1;
            if *count == 0 {
                ready.push(next);
            }
        }
    }
    if visited != changes.len() {
        return Err(err("cycle in task dependencies"));
    }
    Ok((ids, changes))
}

impl Coordinator {
    /// Apply an authorized local caller's operation and return the affected tasks.
    pub fn plan_tasks(&self, actor: &Actor, op: PlanCommand) -> Result<Vec<TaskView>> {
        validate_actor(actor)?;
        let (_lock, mut log) = self.open_scoped_log("plan-graph-v1.log")?;
        let mut tasks = Tasks::new();
        for row in log.read_from(0) {
            let row = row.map_err(|e| err(format!("corrupt plan graph log: {e:?}")))?;
            let change: Change = wirefold::serde_bridge::from_msgpack(&row.payload).map_err(err)?;
            if change.schema != 1 || change.scope != self.scope {
                return Err(err("plan scope or schema mismatch"));
            }
            for t in change.tasks {
                tasks.insert(t.spec.id.clone(), t);
            }
        }
        let (ids, changes) = match op {
            PlanCommand::Get { id } => return Ok(vec![view(&tasks, &id)?]),
            PlanCommand::Create { task } => add_tasks(&mut tasks, None, vec![task], actor)?,
            PlanCommand::Decompose { parent, children } => {
                add_tasks(&mut tasks, Some(parent), children, actor)?
            }
            PlanCommand::Claim { id } => {
                let current = view(&tasks, &id)?;
                if current.task.completed {
                    return Err(err("task is complete"));
                }
                if current.task.owner.as_ref() == Some(actor) {
                    return Ok(vec![current]);
                }
                if current.task.owner.is_some() {
                    return Err(err("task is already claimed"));
                }
                if !current.blocked_by.is_empty() {
                    return Err(err(format!(
                        "unfinished dependencies: {:?}",
                        current.blocked_by
                    )));
                }
                let mut updated = current.task;
                updated.owner = Some(actor.clone());
                tasks.insert(id.clone(), updated.clone());
                (vec![id], vec![updated])
            }
            PlanCommand::Complete { id } => {
                let mut updated = find(&tasks, &id)?.clone();
                if updated.owner.as_ref() != Some(actor) {
                    return Err(err("only the claimant may complete this task"));
                }
                if updated.completed {
                    return Ok(vec![view(&tasks, &id)?]);
                }
                updated.completed = true;
                tasks.insert(id.clone(), updated.clone());
                (vec![id], vec![updated])
            }
        };
        let result = ids
            .iter()
            .map(|id| view(&tasks, id))
            .collect::<Result<Vec<_>>>()?;
        if !changes.is_empty() {
            let record = Change {
                schema: 1,
                scope: self.scope.clone(),
                tasks: changes,
            };
            let bytes = wirefold::serde_bridge::to_msgpack(&record).map_err(err)?;
            log.append(&bytes).map_err(err)?;
            log.sync().map_err(err)?;
        }
        Ok(result)
    }
}
