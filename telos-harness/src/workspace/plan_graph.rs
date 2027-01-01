//! Task decomposition and assignment for a single tenant/repository. Both the
//! caller's scan and its assignment use the coordinator's existing writer lock.
//! A separate record stream lets older workspace clients keep their own format.
use super::{err, validate_actor, Actor, Coordinator, Result, Scope};
use apeiron::map::hashtrinity::Table;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Default, Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TaskSpec {
    pub id: String,
    pub title: String,
    #[serde(default)]
    pub depends_on: Vec<String>,
    #[serde(default)]
    pub priority: i32,
    #[serde(default)]
    pub kind: Option<String>,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub recovery: RecoveryPolicy,
    #[serde(default)]
    pub dependencies: Vec<Dependency>,
    #[serde(default)]
    pub requires_approval: bool,
    /// Completing this source requires a separately scheduled independent review.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub requires_review: bool,
    #[serde(default)]
    pub pre_condition: Option<String>,
    #[serde(default)]
    pub post_condition: Option<String>,
    #[serde(default)]
    pub description: Option<String>,
    /// Advisory repository-relative file declarations.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub files: Vec<String>,
}

impl TaskSpec {
    fn validate_files(&mut self) -> Result<()> {
        if self.files.len() > 100
            || self.files.iter().any(|path| {
                path.len() > 1024
                    || !super::is_relative_path(path)
                    || path.contains(['\\', ':'])
                    || path.chars().any(char::is_control)
                    || path.split('/').any(|part| matches!(part, "" | "." | ".."))
            })
        {
            return Err(err("invalid plan task file paths"));
        }
        self.files.sort();
        self.files.dedup();
        Ok(())
    }
}

#[derive(Debug, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
pub enum PlanCommand {
    SubmitReview {
        repository: String,
        pull: u64,
        head: String,
        recovery: RecoveryPolicy,
    },
    ImportTemplate {
        prefix: String,
        template: PlanTemplate,
    },
    BatchCreate {
        tasks: Vec<TaskSpec>,
    },
    Create {
        task: TaskSpec,
    },
    Decompose {
        parent: String,
        children: Vec<TaskSpec>,
    },
    Adapt {
        adaptation: Adaptation,
    },
    AddDependency {
        id: String,
        edge: Dependency,
    },
    RemoveDependency {
        id: String,
        edge: Dependency,
    },
    Amend {
        id: String,
        prepend: String,
    },
    CancelCascade {
        id: String,
    },
    Edit {
        id: String,
        patch: TaskPatch,
    },
    Approve {
        id: String,
        generation: u64,
    },
    Claim {
        id: String,
    },
    Complete {
        id: String,
        #[serde(default)]
        generation: Option<u64>,
        #[serde(default)]
        output: Option<Completion>,
    },
    Ready {
        #[serde(default)]
        filter: ReadyFilter,
    },
    Next {
        #[serde(default)]
        filter: ReadyFilter,
        #[serde(default)]
        claim: bool,
        #[serde(default)]
        start: bool,
        #[serde(default)]
        request_id: Option<String>,
    },
    Go {
        #[serde(default)]
        request_id: Option<String>,
        #[serde(default)]
        filter: ReadyFilter,
    },
    Start {
        id: String,
        #[serde(default)]
        generation: Option<u64>,
    },
    Heartbeat {
        id: String,
        #[serde(default)]
        generation: Option<u64>,
    },
    Progress {
        id: String,
        #[serde(default)]
        generation: Option<u64>,
        percent: u8,
        #[serde(default)]
        note: Option<String>,
    },
    Pause {
        id: String,
        #[serde(default)]
        generation: Option<u64>,
        #[serde(default)]
        percent: Option<u8>,
        #[serde(default)]
        note: Option<String>,
    },
    Fail {
        id: String,
        #[serde(default)]
        generation: Option<u64>,
        reason: String,
    },
    Retry {
        id: String,
        #[serde(default)]
        generation: Option<u64>,
    },
    Cancel {
        id: String,
        #[serde(default)]
        generation: Option<u64>,
    },
    CompleteNext {
        id: String,
        #[serde(default)]
        generation: Option<u64>,
        #[serde(default)]
        output: Option<Completion>,
        #[serde(default)]
        filter: ReadyFilter,
    },
    Get {
        id: String,
    },
    /// Apply every retry delay, lease lapse and expiry due now, under the
    /// writer lock, and return the tasks it changed. Every other operation
    /// runs the same sweep first; this one only reports it. The adapter
    /// supplies the clock; the request carries none.
    Sweep {},
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Task {
    pub spec: TaskSpec,
    pub parent: Option<String>,
    pub owner: Option<Actor>,
    pub completed: bool,
    #[serde(default)]
    pub work: WorkState,
}

#[derive(Debug, Serialize)]
pub struct TaskView {
    pub task: Task,
    pub state: &'static str,
    pub blocked_by: BTreeSet<String>,
}

#[derive(Debug, Serialize)]
pub struct FileConflict {
    pub path: String,
    pub task_id: String,
    pub agent_id: String,
    pub status: &'static str,
}

#[derive(Debug, Serialize)]
pub struct PlanGoView {
    pub tasks: Vec<TaskView>,
    pub file_conflicts: Vec<FileConflict>,
}

fn selection_view(tasks: &Tasks, selected: Vec<TaskView>, report_files: bool) -> PlanGoView {
    let mut file_conflicts = Vec::new();
    if let Some(selection) = selected.first().filter(|_| report_files) {
        for (id, task) in tasks.iter() {
            let Some(owner) = &task.owner else {
                continue;
            };
            if id == &selection.task.spec.id || task.completed {
                continue;
            }
            let status = match task.work.phase.name() {
                Some("running") => "running",
                None => "claimed",
                _ => continue,
            };
            for path in &task.spec.files {
                file_conflicts.push(FileConflict {
                    path: path.clone(),
                    task_id: id.clone(),
                    agent_id: owner.agent.clone(),
                    status,
                });
            }
        }
        file_conflicts.sort_by(|a, b| (&a.path, &a.task_id).cmp(&(&b.path, &b.task_id)));
    }
    PlanGoView {
        tasks: selected,
        file_conflicts,
    }
}

// One iotaDB CRC frame contains the whole accepted operation, including all
// children in one decomposition. Never rewrite the graph on a rejected claim.
#[derive(Serialize, Deserialize)]
struct Selection {
    actor: Actor,
    request_id: String,
    filter: ReadyFilter,
    start: bool,
    ids: Vec<String>,
}

impl Selection {
    fn requested(actor: &Actor, command: &PlanCommand) -> Result<Option<Self>> {
        let (id, filter, start) = match command {
            PlanCommand::Next {
                request_id: Some(id),
                filter,
                claim,
                start,
            } => {
                if !claim && !start {
                    return Err(err("request ID requires a mutating selection"));
                }
                (id, filter, *start)
            }
            PlanCommand::Go {
                request_id: Some(id),
                filter,
            } => (id, filter, true),
            _ => return Ok(None),
        };
        if id.trim().is_empty() || id.len() > 128 {
            return Err(err("request ID must contain 1 to 128 bytes"));
        }
        let mut filter = filter.clone();
        filter.tags.sort();
        filter.tags.dedup();
        Ok(Some(Self {
            actor: actor.clone(),
            request_id: id.clone(),
            filter,
            start,
            ids: vec![],
        }))
    }
}

/// Journal schema written by this binary. Schema 8 adds the expired phase,
/// claim time, sweep reason and lease policy; earlier binaries refuse it.
const TASK_SCHEMA: u32 = 8;
// Only frames that carry a durable promotion require a version 9 reader.
pub(super) const SCHEMA: u32 = 9;

#[derive(Serialize, Deserialize)]
struct Change {
    schema: u32,
    scope: Scope,
    tasks: Vec<Task>,
    #[serde(default)]
    selection: Option<Selection>,
    #[serde(default)]
    context: context::ContextDelta,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    promotion: Option<promotion::Record>,
}

mod adaptations;
pub mod context;
pub mod sparse;
pub mod events;
mod review;
mod templates;
pub use adaptations::Adaptation;
pub use templates::PlanTemplate;
mod projection;
mod compatibility;
pub use compatibility::{PlanJournalSchemaReport, PEREGRINE_PINNED_READER_MAX_SCHEMA};
pub mod projects;
pub mod promotion;
mod promotion_definition;
pub use projection::{GraphQuery, GraphView, MutationEffect};
mod edits;
pub use edits::{Approval, Dependency, DependencyKind, PlanAuthority, TaskPatch};
mod lifecycle;
mod maintenance;
mod operators;
#[cfg(test)]
mod sweeper_tests;
pub use lifecycle::{ReadyFilter, WorkState};
pub use maintenance::{Backoff, LeaseAction, RecoveryPolicy};
pub use operators::{ArtifactFile, Completion};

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
        for dependency in node.spec.blocking_dependencies() {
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
    } else if let Some(state) = task.work.phase.name() {
        state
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
        spec.recovery.validate()?;
        spec.validate_files()?;
        spec.dependencies.sort();
        spec.dependencies.dedup();
        spec.tags.sort();
        spec.tags.dedup();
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
            work: WorkState {
                order: tasks.len() as u64,
                ..Default::default()
            },
        };
        tasks.insert(task.spec.id.clone(), task.clone());
        changes.push(task);
    }
    if !changes.is_empty() {
        edits::validate_dependencies(tasks)?;
    }
    Ok((ids, changes))
}

impl Coordinator {
    /// Apply an authorized local caller's operation and return the affected tasks.
    pub fn plan_tasks(&self, actor: &Actor, op: PlanCommand) -> Result<Vec<TaskView>> {
        self.plan_tasks_with_authority(actor, op, PlanAuthority::Agent)
    }

    /// The service must derive authority from the authenticated caller.
    pub fn plan_tasks_with_authority(
        &self,
        actor: &Actor,
        op: PlanCommand,
        authority: PlanAuthority,
    ) -> Result<Vec<TaskView>> {
        validate_actor(actor)?;
        Ok(self.run_plan(Some((actor, op)), authority, false)?.0.tasks)
    }

    /// Apply an authorized operation and report the affected tasks with the
    /// readiness effect of the change. Only an operation that changes the graph
    /// carries an effect; a read or a lifecycle change carries none.
    pub fn plan_tasks_with_effect(
        &self,
        actor: &Actor,
        op: PlanCommand,
        authority: PlanAuthority,
    ) -> Result<(Vec<TaskView>, Option<MutationEffect>)> {
        validate_actor(actor)?;
        let (view, effect) = self.run_plan(Some((actor, op)), authority, false)?;
        Ok((view.tasks, effect))
    }

    /// Select work and report active peer declarations under one journal lock.
    pub fn plan_go_with_file_conflicts(
        &self,
        actor: &Actor,
        filter: ReadyFilter,
        request_id: Option<String>,
        authority: PlanAuthority,
    ) -> Result<PlanGoView> {
        validate_actor(actor)?;
        Ok(self
            .run_plan(
                Some((actor, PlanCommand::Go { filter, request_id })),
                authority,
                true,
            )?
            .0)
    }

    fn run_plan(
        &self,
        request: Option<(&Actor, PlanCommand)>,
        authority: PlanAuthority,
        report_files: bool,
    ) -> Result<(PlanGoView, Option<MutationEffect>)> {
        self.run_plan_at(request, authority, report_files, lifecycle::now_ms()?)
    }

    /// One locked replay, sweep, decision and append at the clock `now`.
    fn run_plan_at(
        &self,
        request: Option<(&Actor, PlanCommand)>,
        authority: PlanAuthority,
        report_files: bool,
        now: u64,
    ) -> Result<(PlanGoView, Option<MutationEffect>)> {
        let (_lock, mut log) = self.open_scoped_log("plan-graph-v1.log")?;
        let mut tasks = Tasks::new();
        let mut selection = request
            .as_ref()
            .map(|(actor, op)| Selection::requested(actor, op))
            .transpose()?
            .flatten();
        let mut replay = None;
        let importing = request
            .as_ref()
            .is_some_and(|(_, op)| matches!(op, PlanCommand::ImportTemplate { .. }));
        let mut entries = if importing {
            self.legacy_context()?
        } else {
            Default::default()
        };
        for row in log.read_from(0) {
            let row = row.map_err(|e| err(format!("corrupt plan graph log: {e:?}")))?;
            let change: Change = wirefold::serde_bridge::from_msgpack(&row.payload).map_err(err)?;
            let mut change = change;
            self.apply_plan_frame(&mut tasks, &mut change)?;
            if importing {
                change.context.apply(&mut entries);
            }
            if let (Some(wanted), Some(saved)) = (&selection, change.selection) {
                if wanted.actor == saved.actor && wanted.request_id == saved.request_id {
                    if wanted.filter != saved.filter || wanted.start != saved.start {
                        return Err(err("request ID already has another selection"));
                    }
                    // Reconstruct the original receipt at its journal offset, including its fence.
                    replay = Some(
                        saved
                            .ids
                            .iter()
                            .map(|id| view(&tasks, id))
                            .collect::<Result<Vec<_>>>()?,
                    );
                }
            }
        }
        let due = maintenance::sweep(&mut tasks, now)?;
        let mut swept = Vec::new();
        for task in &due {
            if !swept.contains(&task.spec.id) {
                swept.push(task.spec.id.clone());
            }
        }
        if !due.is_empty() {
            self.append_plan(&mut log, due, None, Default::default())?;
        }
        if let Some(original) = replay {
            let result = original
                .into_iter()
                .map(|prior| {
                    let id = &prior.task.spec.id;
                    let current = find(&tasks, id)?;
                    if current.work.generation == prior.task.work.generation
                        && current.owner == prior.task.owner
                    {
                        view(&tasks, id)
                    } else {
                        Ok(prior)
                    }
                })
                .collect::<Result<Vec<_>>>()?;
            return Ok((selection_view(&tasks, result, report_files), None));
        }
        let Some((actor, op)) = request else {
            return Ok((selection_view(&tasks, Vec::new(), false), None));
        };
        let mut context = context::ContextDelta::default();
        let mut effect_before: Option<BTreeMap<String, &'static str>> = None;
        let (ids, mut changes) = match op {
            PlanCommand::Get { id } => {
                return Ok((
                    selection_view(&tasks, vec![view(&tasks, &id)?], false),
                    None,
                ))
            }
            PlanCommand::Sweep {} => {
                let changed = swept
                    .iter()
                    .map(|id| view(&tasks, id))
                    .collect::<Result<Vec<_>>>()?;
                return Ok((selection_view(&tasks, changed, false), None));
            }
            PlanCommand::ImportTemplate { prefix, template } => {
                let (ids, tasks, imported) =
                    templates::import(&mut tasks, &entries, actor, prefix, template, authority)?;
                context.put = imported;
                (ids, tasks)
            }
            PlanCommand::SubmitReview {
                repository,
                pull,
                head,
                recovery,
            } => {
                if authority != PlanAuthority::Editor
                    || !repository.eq_ignore_ascii_case(&self.scope.repo)
                {
                    return Err(err(
                        "review qualification requires the bound repository and editor authority",
                    ));
                }
                review::submit(&mut tasks, actor, &repository, pull, &head, recovery, now)?
            }
            PlanCommand::BatchCreate { tasks: specs } => {
                if specs.is_empty() || specs.len() > 100 {
                    return Err(err("task batch must contain 1 to 100 tasks"));
                }
                add_tasks(&mut tasks, None, specs, actor)?
            }
            PlanCommand::Create { task } => add_tasks(&mut tasks, None, vec![task], actor)?,
            PlanCommand::Decompose { parent, children } => {
                add_tasks(&mut tasks, Some(parent), children, actor)?
            }
            PlanCommand::Adapt { adaptation } => {
                effect_before = Some(projection::state_map(&tasks)?);
                adaptations::apply(&mut tasks, actor, adaptation, authority)?
            }
            PlanCommand::AddDependency { id, edge } => {
                operators::dependency(&mut tasks, id, edge, true, authority)?
            }
            PlanCommand::RemoveDependency { id, edge } => {
                operators::dependency(&mut tasks, id, edge, false, authority)?
            }
            PlanCommand::Amend { id, prepend } => operators::amend(&tasks, id, prepend, authority)?,
            PlanCommand::CancelCascade { id } => operators::cascade(&tasks, id, authority)?,
            PlanCommand::Edit { id, patch } => edits::edit(&mut tasks, id, patch, authority)?,
            PlanCommand::Approve { id, generation } => {
                edits::approve(&tasks, actor, id, generation, authority)?
            }
            command => lifecycle::apply(&mut tasks, actor, command, now)?,
        };
        for task in &changes {
            tasks.insert(task.spec.id.clone(), task.clone());
        }
        changes.extend(maintenance::roll_up(&mut tasks, now)?);
        let effect = match effect_before {
            Some(before) => Some(projection::mutation_effect(
                &tasks,
                &before,
                &projection::state_map(&tasks)?,
            )?),
            None => None,
        };
        let result = ids
            .iter()
            .map(|id| view(&tasks, id))
            .collect::<Result<Vec<_>>>()?;
        if !changes.is_empty() || selection.is_some() {
            if let Some(selected) = &mut selection {
                selected.ids = ids;
            }
            self.append_plan(&mut log, changes, selection, context)?;
        }
        Ok((selection_view(&tasks, result, report_files), effect))
    }
    fn apply_plan_frame(&self, tasks: &mut Tasks, change: &mut Change) -> Result<()> {
        if !(1..=SCHEMA).contains(&change.schema) || change.scope != self.scope {
            return Err(err("plan scope or schema mismatch"));
        }
        for mut t in change.tasks.drain(..) {
            if change.schema == 1 {
                t.work.order = tasks
                    .get(&t.spec.id)
                    .map_or(tasks.len() as u64, |old| old.work.order);
            }
            if change.schema < 3 {
                let prior = tasks.get(&t.spec.id);
                let generation = prior.map_or(0, |p| p.work.generation);
                let new_owner =
                    t.owner.is_some() && prior.and_then(|p| p.owner.as_ref()) != t.owner.as_ref();
                t.work.generation = generation
                    .checked_add(u64::from(new_owner))
                    .ok_or_else(|| err("claim generation exhausted"))?;
            }
            tasks.insert(t.spec.id.clone(), t);
        }
        Ok(())
    }

    fn append_plan(
        &self,
        log: &mut iotadb_log::Log<iotadb_log::FileWriter>,
        changes: Vec<Task>,
        selection: Option<Selection>,
        context: context::ContextDelta,
    ) -> Result<()> {
        self.append_frame(
            log,
            Change {
                schema: TASK_SCHEMA,
                scope: self.scope.clone(),
                tasks: changes,
                selection,
                context,
                promotion: None,
            },
        )
    }

    fn append_frame(
        &self,
        log: &mut iotadb_log::Log<iotadb_log::FileWriter>,
        record: Change,
    ) -> Result<()> {
        let bytes = wirefold::serde_bridge::to_msgpack(&record).map_err(err)?;
        log.append(&bytes).map_err(err)?;
        log.sync().map_err(err)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn older_failed_task_without_retry_policy_reopens_for_explicit_retry() {
        let dir = tempfile::tempdir().unwrap();
        let scope = Scope {
            tenant: "team".into(),
            repo: "repo".into(),
        };
        let actor = Actor {
            task: "work".into(),
            agent: "alice".into(),
        };
        let coordinator = Coordinator::new(dir.path(), scope.clone()).unwrap();
        {
            let (_lock, mut log) = coordinator.open_scoped_log("plan-graph-v1.log").unwrap();
            let old = json!({"schema":2,"scope":scope,"tasks":[{
                "spec":{"id":"old","title":"old","depends_on":[]},
                "parent":null,"owner":actor,"completed":false,
                "work":{"phase":"failed","failure":"old fixture","retries":0,"order":0}
            }]});
            log.append(&wirefold::serde_bridge::to_msgpack(&old).unwrap())
                .unwrap();
            log.sync().unwrap();
        }
        Coordinator::maintain_plan_graphs(dir.path()).unwrap();
        let query = PlanCommand::Get { id: "old".into() };
        let prior = coordinator.plan_tasks(&actor, query).unwrap();
        assert_eq!(prior[0].state, "failed");
        assert_eq!(prior[0].task.spec.recovery.max_retries, None);
        let resumed = coordinator
            .plan_tasks(
                &actor,
                PlanCommand::Retry {
                    id: "old".into(),
                    generation: Some(1),
                },
            )
            .unwrap();
        assert_eq!(resumed[0].state, "ready");
        assert_eq!(resumed[0].task.work.retries, 1);
    }

    #[test]
    fn opens_original_wirefold_schema_and_preserves_creation_order() {
        let dir = tempfile::tempdir().unwrap();
        let scope = Scope {
            tenant: "team".into(),
            repo: "repo".into(),
        };
        let actor = Actor {
            task: "work".into(),
            agent: "alice".into(),
        };
        let coordinator = Coordinator::new(dir.path(), scope.clone()).unwrap();
        {
            let (_lock, mut log) = coordinator.open_scoped_log("plan-graph-v1.log").unwrap();
            for id in ["z", "a"] {
                let original = json!({"schema":1,"scope":scope,"tasks":[{
                    "spec":{"id":id,"title":"legacy","depends_on":[]},
                    "parent":null,"owner":null,"completed":false
                }]});
                log.append(&wirefold::serde_bridge::to_msgpack(&original).unwrap())
                    .unwrap();
            }
            log.sync().unwrap();
        }
        let go = || PlanCommand::Go {
            request_id: None,
            filter: ReadyFilter::default(),
        };
        let assigned = coordinator.plan_tasks(&actor, go()).unwrap();
        assert_eq!(assigned[0].task.spec.id, "z");
        let reopened = Coordinator::new(dir.path(), scope).unwrap();
        assert_eq!(
            reopened.plan_tasks(&actor, go()).unwrap()[0].task.spec.id,
            "a"
        );
    }
}
