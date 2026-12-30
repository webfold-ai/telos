use super::adaptations;
use super::lifecycle::Phase;
use super::{err, find, view, Actor, Change, Coordinator, Result, TaskSpec, Tasks};
use serde::{Deserialize, Serialize};
use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet};
use std::fs::File;
use std::io::ErrorKind;

#[derive(Debug, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
pub enum GraphQuery {
    ExportTemplate,
    Dag,
    CompletionResult {
        id: String,
    },
    ListTasks {
        limit: usize,
        after: Option<String>,
        state: Option<String>,
        parent: Option<String>,
        kind: Option<String>,
        owner: Option<String>,
        tag: Option<String>,
    },
    Overview,
    CriticalPath,
    Bottlenecks {
        limit: usize,
    },
    WhatUnlocks {
        id: String,
    },
    Ahead {
        limit: usize,
    },
    PreviewCancel {
        id: String,
    },
    PreviewInsert {
        after: String,
        before: Option<String>,
        title: String,
    },
}

#[derive(Debug, Serialize)]
pub struct Bottleneck {
    id: String,
    downstream: usize,
}

#[derive(Debug, Serialize)]
pub struct StateDiff {
    id: String,
    before: Option<&'static str>,
    after: &'static str,
    blocked_by: BTreeSet<String>,
}

#[derive(Debug, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum GraphView {
    Dag {
        nodes: Vec<super::TaskView>,
        edges: Vec<super::operators::DagEdge>,
    },
    CompletionResult {
        completion: Option<super::Completion>,
    },
    ExportTemplate {
        template: super::PlanTemplate,
    },
    ListTasks {
        tasks: Vec<super::TaskView>,
    },
    Overview {
        counts: BTreeMap<&'static str, usize>,
    },
    CriticalPath {
        path: Vec<String>,
    },
    Bottlenecks {
        tasks: Vec<Bottleneck>,
    },
    WhatUnlocks {
        tasks: Vec<String>,
    },
    Ahead {
        tasks: Vec<String>,
    },
    Preview {
        changes: Vec<StateDiff>,
        effect: MutationEffect,
    },
}

/// The readiness effect of one graph mutation: which tasks became ready or
/// blocked, which were accelerated or delayed, and the project's longest
/// blocking chain after the change.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct MutationEffect {
    pub delayed: Vec<String>,
    pub accelerated: Vec<String>,
    pub ready_now: Vec<String>,
    pub blocked_now: Vec<String>,
    pub critical_path: Vec<String>,
    pub depth: usize,
}

/// Availability rank of one task state. A task that cannot be worked on yet
/// ranks below a ready one, work in progress outranks ready work, and a
/// finished task outranks every open one. Retired tasks rank lowest.
fn availability(state: &str) -> i32 {
    match state {
        "blocked" => 0,
        "ready" => 1,
        "claimed" => 2,
        "running" => 3,
        "completed" => 4,
        _ => -1,
    }
}

pub(super) fn state_map(tasks: &Tasks) -> Result<BTreeMap<String, &'static str>> {
    tasks
        .iter()
        .map(|(id, _)| Ok((id.clone(), view(tasks, id)?.state)))
        .collect()
}

/// Compare the state of every task before and after one mutation and report
/// the readiness effect. A task that appears for the first time counts as
/// accelerated, because it was not available before.
pub(super) fn mutation_effect(
    tasks: &Tasks,
    before: &BTreeMap<String, &'static str>,
    after: &BTreeMap<String, &'static str>,
) -> Result<MutationEffect> {
    let path = critical_path(tasks, &open_nodes(tasks))?;
    let depth = path.len();
    Ok(mutation_effect_over(before, after, path, depth))
}

fn mutation_effect_over(
    before: &BTreeMap<String, &'static str>,
    after: &BTreeMap<String, &'static str>,
    path: Vec<String>,
    depth: usize,
) -> MutationEffect {
    let mut delayed = Vec::new();
    let mut accelerated = Vec::new();
    let mut ready_now = Vec::new();
    let mut blocked_now = Vec::new();
    for (id, state) in after {
        let prior = before.get(id).copied();
        if prior == Some(*state) {
            continue;
        }
        let before_rank = prior.map_or(-1, availability);
        let after_rank = availability(state);
        match (prior, *state) {
            (prior, "ready") if prior != Some("ready") => {
                ready_now.push(id.clone());
                accelerated.push(id.clone());
            }
            (Some("ready" | "claimed" | "running"), "blocked") => {
                blocked_now.push(id.clone());
                delayed.push(id.clone());
            }
            _ if after_rank > before_rank => accelerated.push(id.clone()),
            _ if after_rank < before_rank => delayed.push(id.clone()),
            _ => {}
        }
    }
    for set in [
        &mut delayed,
        &mut accelerated,
        &mut ready_now,
        &mut blocked_now,
    ] {
        set.sort();
        set.dedup();
    }
    MutationEffect {
        delayed,
        accelerated,
        ready_now,
        blocked_now,
        critical_path: path,
        depth,
    }
}

fn checked_limit(limit: usize) -> Result<usize> {
    if (1..=100).contains(&limit) {
        Ok(limit)
    } else {
        Err(err("graph limit must be between 1 and 100"))
    }
}

fn outstanding(tasks: &Tasks, id: &String) -> Result<BTreeSet<String>> {
    Ok(view(tasks, id)?.blocked_by)
}

fn open_nodes(tasks: &Tasks) -> BTreeSet<String> {
    tasks
        .iter()
        .filter(|(_, task)| !task.completed && !task.work.phase.retired())
        .map(|(id, _)| id.clone())
        .collect()
}

fn critical_path(tasks: &Tasks, nodes: &BTreeSet<String>) -> Result<Vec<String>> {
    let mut counts = BTreeMap::new();
    let mut forward = BTreeMap::<String, Vec<String>>::new();
    let mut ready = BTreeSet::new();
    for id in nodes {
        let deps = outstanding(tasks, id)?;
        let incoming = deps.intersection(nodes).count();
        counts.insert(id.clone(), incoming);
        if incoming == 0 {
            ready.insert(id.clone());
        }
        for dep in deps.intersection(nodes) {
            forward.entry(dep.clone()).or_default().push(id.clone());
        }
    }
    let mut best = None;
    let mut lengths = BTreeMap::<String, (usize, Option<String>)>::new();
    while let Some(id) = ready.pop_first() {
        let len = lengths.entry(id.clone()).or_insert((1, None)).0;
        if best.as_ref().is_none_or(|(_, prior)| len > *prior) {
            best = Some((id.clone(), len));
        }
        for child in forward.get(&id).into_iter().flatten() {
            let candidate = lengths.entry(child.clone()).or_insert((0, None));
            if len + 1 > candidate.0 {
                *candidate = (len + 1, Some(id.clone()));
            }
            let count = counts.get_mut(child).expect("indexed task");
            *count -= 1;
            if *count == 0 {
                ready.insert(child.clone());
            }
        }
    }
    let mut path = Vec::new();
    let mut current = best.map(|(id, _)| id);
    while let Some(id) = current {
        current = lengths[&id].1.clone();
        path.push(id);
    }
    path.reverse();
    Ok(path)
}

fn ahead(tasks: &Tasks, nodes: &BTreeSet<String>, limit: usize) -> Result<Vec<String>> {
    let mut ranked = Vec::new();
    let mut remaining = BTreeMap::new();
    for id in nodes {
        let task = find(tasks, id)?;
        if task.owner.is_none() && task.work.phase == Phase::Open {
            remaining.insert(id.clone(), outstanding(tasks, id)?);
            ranked.push((Reverse(task.spec.priority), task.work.order, id));
        }
    }
    ranked.sort();
    let mut output = Vec::new();
    while output.len() < limit {
        let Some((_, _, id)) = ranked
            .iter()
            .find(|(_, _, id)| remaining.get(*id).is_some_and(BTreeSet::is_empty))
        else {
            break;
        };
        remaining.remove(*id);
        for deps in remaining.values_mut() {
            deps.remove(*id);
        }
        output.push((*id).clone());
    }
    Ok(output)
}

fn states(tasks: &Tasks) -> Result<BTreeMap<String, (&'static str, BTreeSet<String>)>> {
    tasks
        .iter()
        .map(|(id, _)| {
            let view = view(tasks, id)?;
            Ok((id.clone(), (view.state, view.blocked_by)))
        })
        .collect()
}

fn preview(mut tasks: Tasks, actor: &Actor, query: GraphQuery) -> Result<GraphView> {
    let before = states(&tasks)?;
    let before_states: BTreeMap<String, &'static str> = before
        .iter()
        .map(|(id, (state, _))| (id.clone(), *state))
        .collect();
    // The chain belongs to the project as it stands; only the readiness sets
    // describe the simulated change.
    let live_path = critical_path(&tasks, &open_nodes(&tasks))?;
    let depth = live_path.len();
    match query {
        GraphQuery::PreviewCancel { id } => {
            let mut task = find(&tasks, &id)?.clone();
            if task.completed {
                return Err(err("task is complete"));
            }
            task.work.phase = Phase::Cancelled;
            tasks.insert(id, task);
        }
        GraphQuery::PreviewInsert {
            after,
            before,
            title,
        } => {
            let mut index = 0;
            let id = loop {
                let candidate = format!("@preview:{index}");
                if tasks.get(&candidate).is_none() {
                    break candidate;
                }
                index += 1;
            };
            let task = TaskSpec {
                id,
                title,
                depends_on: vec![],
                priority: 0,
                kind: None,
                tags: vec![],
                recovery: Default::default(),
                dependencies: vec![],
                requires_approval: false,
                requires_review: false,
                pre_condition: None,
                post_condition: None,
                description: None,
                files: vec![],
            };
            adaptations::insert(&mut tasks, actor, after, before, task)?;
        }
        _ => unreachable!("only preview queries reach this path"),
    }
    let mut changes = Vec::new();
    for (id, (after, blocked_by)) in states(&tasks)? {
        let previous = before.get(&id);
        if !previous.is_some_and(|(state, blockers)| *state == after && blockers == &blocked_by) {
            changes.push(StateDiff {
                id,
                before: previous.map(|(state, _)| *state),
                after,
                blocked_by,
            });
        }
    }
    let after_states = state_map(&tasks)?;
    let effect = mutation_effect_over(&before_states, &after_states, live_path, depth);
    Ok(GraphView::Preview { changes, effect })
}

impl Coordinator {
    /// Load a consistent graph using read-only file handles. Missing scopes are
    /// empty. This path does not run maintenance, recovery or log initialization.
    pub(super) fn plan_snapshot(&self) -> Result<Tasks> {
        Ok(self.read_plan_snapshot(false, |_| {})?.0)
    }

    pub(super) fn plan_snapshot_with_context(
        &self,
    ) -> Result<(Tasks, BTreeMap<String, super::context::ContextEntry>)> {
        self.read_plan_snapshot(true, |_| {})
    }

    pub(super) fn read_plan_snapshot(
        &self,
        context: bool,
        on_promotion: impl FnMut(super::promotion::Record),
    ) -> Result<(Tasks, BTreeMap<String, super::context::ContextEntry>)> {
        let dir = self.scope_directory()?;
        let lock = match File::open(dir.join("writer.lock")) {
            Ok(lock) => lock,
            Err(e) if e.kind() == ErrorKind::NotFound => {
                return Ok((Tasks::new(), BTreeMap::new()))
            }
            Err(e) => return Err(err(e)),
        };
        lock.lock_shared().map_err(err)?;
        self.read_plan_locked(context, on_promotion)
    }

    /// The caller holds the scope's shared or exclusive journal lock.
    pub(super) fn read_plan_locked(
        &self,
        context: bool,
        on_promotion: impl FnMut(super::promotion::Record),
    ) -> Result<(Tasks, BTreeMap<String, super::context::ContextEntry>)> {
        self.read_plan_locked_observing(context, on_promotion, |_, _, _| {})
    }

    // One decoder and replay path for normal read projections and migration
    // inspection. The observer only receives verified frame metadata.
    pub(super) fn read_plan_locked_observing(
        &self,
        context: bool,
        mut on_promotion: impl FnMut(super::promotion::Record),
        mut on_frame: impl FnMut(u32, u64, u64),
    ) -> Result<(Tasks, BTreeMap<String, super::context::ContextEntry>)> {
        let dir = self.scope_directory()?;
        let mut tasks = Tasks::new();
        let mut entries = if context {
            self.legacy_context()?
        } else {
            BTreeMap::new()
        };
        let mut reader =
            match iotadb_log::reader::open_chunked_reader(&dir.join("plan-graph-v1.log")) {
                Ok(reader) => reader,
                Err(e) if e.kind() == ErrorKind::NotFound => return Ok((tasks, entries)),
                Err(e) => return Err(err(e)),
            };
        while let Some(row) = reader
            .next_frame()
            .map_err(|e| err(format!("corrupt plan graph log: {e:?}")))?
        {
            let mut change: Change =
                wirefold::serde_bridge::from_msgpack(&row.payload).map_err(err)?;
            self.apply_plan_frame(&mut tasks, &mut change)?;
            on_frame(change.schema, row.offset, row.payload.len() as u64);
            if let Some(record) = change.promotion {
                on_promotion(record);
            }
            if context {
                change.context.apply(&mut entries);
            }
        }
        Ok((tasks, entries))
    }

    /// Capture a portable template under a shared scope lock.
    pub fn export_plan_template(&self, actor: &Actor) -> Result<super::PlanTemplate> {
        super::validate_actor(actor)?;
        let (tasks, entries) = self.plan_snapshot_with_context()?;
        super::templates::export(&tasks, entries)
    }

    pub fn query_plan(&self, actor: &Actor, query: GraphQuery) -> Result<GraphView> {
        if matches!(query, GraphQuery::ExportTemplate) {
            return Ok(GraphView::ExportTemplate {
                template: self.export_plan_template(actor)?,
            });
        }
        super::validate_actor(actor)?;
        let tasks = self.plan_snapshot()?;
        let nodes = open_nodes(&tasks);
        match query {
            GraphQuery::Dag => super::operators::dag(&tasks),
            GraphQuery::CompletionResult { id } => Ok(GraphView::CompletionResult {
                completion: find(&tasks, &id)?.work.completion.clone(),
            }),
            GraphQuery::ExportTemplate => unreachable!("template export has a context snapshot"),
            GraphQuery::ListTasks {
                limit,
                after,
                state,
                parent,
                kind,
                owner,
                tag,
            } => {
                let limit = checked_limit(limit)?;
                let mut ids: Vec<_> = tasks.iter().map(|(id, _)| id).collect();
                ids.sort();
                let mut output = Vec::new();
                for id in ids
                    .into_iter()
                    .filter(|id| after.as_ref().is_none_or(|start| *id > start))
                {
                    let row = view(&tasks, id)?;
                    if state.as_deref().is_some_and(|state| state != row.state) {
                        continue;
                    }
                    if parent
                        .as_ref()
                        .is_some_and(|parent| row.task.parent.as_ref() != Some(parent))
                        || kind
                            .as_ref()
                            .is_some_and(|kind| row.task.spec.kind.as_ref() != Some(kind))
                        || owner.as_ref().is_some_and(|owner| {
                            row.task.owner.as_ref().map(|actor| &actor.agent) != Some(owner)
                        })
                        || tag
                            .as_ref()
                            .is_some_and(|tag| !row.task.spec.tags.contains(tag))
                    {
                        continue;
                    }
                    output.push(row);
                    if output.len() == limit {
                        break;
                    }
                }
                Ok(GraphView::ListTasks { tasks: output })
            }
            GraphQuery::Overview => {
                let mut counts = BTreeMap::new();
                for (id, _) in tasks.iter() {
                    *counts.entry(view(&tasks, id)?.state).or_default() += 1;
                }
                Ok(GraphView::Overview { counts })
            }
            GraphQuery::CriticalPath => Ok(GraphView::CriticalPath {
                path: critical_path(&tasks, &nodes)?,
            }),
            GraphQuery::Bottlenecks { limit } => {
                let limit = checked_limit(limit)?;
                let mut downstream = BTreeMap::<String, usize>::new();
                for id in &nodes {
                    for dep in outstanding(&tasks, id)?.intersection(&nodes) {
                        *downstream.entry(dep.clone()).or_default() += 1;
                    }
                }
                let mut tasks: Vec<_> = downstream
                    .into_iter()
                    .map(|(id, downstream)| Bottleneck { id, downstream })
                    .collect();
                tasks.sort_by(|a, b| {
                    b.downstream
                        .cmp(&a.downstream)
                        .then_with(|| a.id.cmp(&b.id))
                });
                tasks.truncate(limit);
                Ok(GraphView::Bottlenecks { tasks })
            }
            GraphQuery::WhatUnlocks { id } => {
                find(&tasks, &id)?;
                let mut unlocked = Vec::new();
                for node in &nodes {
                    let current = view(&tasks, node)?;
                    if current.state == "blocked"
                        && current.blocked_by.len() == 1
                        && current.blocked_by.contains(&id)
                    {
                        unlocked.push(node.clone());
                    }
                }
                Ok(GraphView::WhatUnlocks { tasks: unlocked })
            }
            GraphQuery::Ahead { limit } => Ok(GraphView::Ahead {
                tasks: ahead(&tasks, &nodes, checked_limit(limit)?)?,
            }),
            query => preview(tasks, actor, query),
        }
    }
}
