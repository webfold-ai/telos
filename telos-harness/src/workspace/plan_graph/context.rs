use super::{err, find, view, Actor, Coordinator, PlanAuthority, Result, Scope};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::fs::File;
use std::io::ErrorKind;

const LOG: &str = "plan-context-v1.log";

#[derive(Debug, Clone, Copy, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ContextKind {
    Note,
    Shared,
    Artifact,
    Result,
}

#[derive(Debug, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
pub enum ContextCommand {
    Add {
        id: String,
        task: Option<String>,
        kind: ContextKind,
        content: String,
        #[serde(default)]
        tags: Vec<String>,
    },
    List {
        task: Option<String>,
        kind: Option<ContextKind>,
        after: Option<String>,
        limit: usize,
    },
    Search {
        query: String,
        task: Option<String>,
        limit: usize,
    },
    Prune {
        ids: BTreeSet<String>,
    },
    Artifacts {
        task: String,
        upstream: bool,
        results_only: bool,
        after: Option<String>,
        limit: usize,
    },
}
impl ContextCommand {
    pub fn writes(&self) -> bool {
        matches!(self, Self::Add { .. } | Self::Prune { .. })
    }
}

#[derive(Debug, Clone, Deserialize, Serialize, PartialEq, Eq)]
pub struct ContextEntry {
    pub id: String,
    pub task: Option<String>,
    pub kind: ContextKind,
    pub content: String,
    pub author: String,
    #[serde(default)]
    pub tags: Vec<String>,
}

#[derive(Default, Deserialize, Serialize)]
pub(super) struct ContextDelta {
    pub put: Vec<ContextEntry>,
    pub removed: BTreeSet<String>,
}

impl ContextDelta {
    pub fn apply(self, entries: &mut BTreeMap<String, ContextEntry>) {
        for id in self.removed {
            entries.remove(&id);
        }
        for entry in self.put {
            entries.insert(entry.id.clone(), entry);
        }
    }
}

#[derive(Deserialize, Serialize)]
struct Frame {
    scope: Scope,
    put: Option<ContextEntry>,
    removed: BTreeSet<String>,
}

fn read_frame(
    scope: &Scope,
    payload: &[u8],
    entries: &mut BTreeMap<String, ContextEntry>,
) -> Result<()> {
    let frame: Frame = wirefold::serde_bridge::from_msgpack(payload).map_err(err)?;
    if &frame.scope != scope {
        return Err(err("plan context scope mismatch"));
    }
    for id in &frame.removed {
        entries.remove(id);
    }
    if let Some(entry) = frame.put {
        entries.insert(entry.id.clone(), entry);
    }
    Ok(())
}

impl Coordinator {
    // The caller already holds the graph reader or writer lock. Earlier releases
    // stored notes in a separate journal. New context frames follow it in replay.
    pub(super) fn legacy_context(&self) -> Result<BTreeMap<String, ContextEntry>> {
        let dir = self.scope_directory()?;
        let mut entries = BTreeMap::new();
        let mut reader = match iotadb_log::reader::open_chunked_reader(&dir.join(LOG)) {
            Ok(reader) => reader,
            Err(e) if e.kind() == ErrorKind::NotFound => return Ok(entries),
            Err(e) => return Err(err(e)),
        };
        while let Some(frame) = reader
            .next_frame()
            .map_err(|e| err(format!("invalid plan context journal: {e:?}")))?
        {
            read_frame(&self.scope, &frame.payload, &mut entries)?;
        }
        Ok(entries)
    }

    pub fn plan_context(
        &self,
        actor: &Actor,
        command: ContextCommand,
        authority: PlanAuthority,
    ) -> Result<Vec<ContextEntry>> {
        super::validate_actor(actor)?;
        if !command.writes() {
            return self.query_context(command);
        }
        if let ContextCommand::Add { task: Some(id), .. } = &command {
            // Task IDs are retained permanently, including cancelled tasks.
            find(&self.plan_snapshot()?, id)?;
        }
        let (_lock, mut log) = self.open_scoped_log("plan-graph-v1.log")?;
        let mut entries = self.legacy_context()?;
        for row in log.read_from(0) {
            let row = row.map_err(|e| err(format!("invalid plan context journal: {e:?}")))?;
            let frame: super::Change =
                wirefold::serde_bridge::from_msgpack(&row.payload).map_err(err)?;
            if frame.scope != self.scope || !(1..=6).contains(&frame.schema) {
                return Err(err("plan scope or schema mismatch"));
            }
            frame.context.apply(&mut entries);
        }
        let (put, removed) = match command {
            ContextCommand::Add {
                id,
                task,
                kind,
                content,
                mut tags,
            } => {
                let reference = matches!(kind, ContextKind::Artifact | ContextKind::Result);
                if id.trim().is_empty()
                    || id.len() > 128
                    || content.trim().is_empty()
                    || content.len() > 16_384
                    || (task.is_none() && kind != ContextKind::Shared)
                    || (reference
                        && (content.len() > 128
                            || !content
                                .bytes()
                                .all(|b| b.is_ascii_alphanumeric() || b"_-".contains(&b))))
                {
                    return Err(err("invalid plan context entry"));
                }
                if !valid_tags(&tags) {
                    return Err(err("invalid plan context entry"));
                }
                tags.sort();
                tags.dedup();
                let row = ContextEntry {
                    id,
                    task,
                    kind,
                    content,
                    author: actor.agent.clone(),
                    tags,
                };
                if let Some(existing) = entries.get(&row.id) {
                    if existing == &row {
                        return Ok(vec![row]);
                    }
                    return Err(err("plan context ID already exists"));
                }
                (Some(row), BTreeSet::new())
            }
            ContextCommand::Prune { ids } => {
                if ids.is_empty() || ids.len() > 100 {
                    return Err(err("context prune must contain 1 to 100 IDs"));
                }
                for id in &ids {
                    let entry = entries
                        .get(id)
                        .ok_or_else(|| err("unknown plan context entry"))?;
                    if entry.author != actor.agent && authority != PlanAuthority::Editor {
                        return Err(err("plan context author or editor required"));
                    }
                }
                (None, ids)
            }
            _ => unreachable!("reads return before opening a writer"),
        };
        let context = ContextDelta {
            put: put.clone().into_iter().collect(),
            removed,
        };
        self.append_plan(&mut log, vec![], None, context)?;
        Ok(put.into_iter().collect())
    }

    fn query_context(&self, command: ContextCommand) -> Result<Vec<ContextEntry>> {
        let (task, kind, after, query, artifacts, limit) = match command {
            ContextCommand::List {
                task,
                kind,
                after,
                limit,
            } => (task, kind, after, None, None, limit),
            ContextCommand::Search { query, task, limit } => {
                if query.trim().is_empty() || query.len() > 256 {
                    return Err(err("invalid plan context search"));
                }
                (task, None, None, Some(query.to_lowercase()), None, limit)
            }
            ContextCommand::Artifacts {
                task,
                upstream,
                results_only,
                after,
                limit,
            } => (
                Some(task),
                None,
                after,
                None,
                Some((upstream, results_only)),
                limit,
            ),
            _ => unreachable!("only reads reach context query"),
        };
        if !(1..=100).contains(&limit) {
            return Err(err("graph limit must be between 1 and 100"));
        }
        let (tasks, entries) = self.plan_snapshot_with_context()?;
        let mut included = BTreeSet::new();
        if let Some(task) = task {
            find(&tasks, &task)?;
            if artifacts.is_some_and(|(upstream, _)| upstream) {
                let mut pending = vec![task];
                while let Some(id) = pending.pop() {
                    let row = view(&tasks, &id)?;
                    let mut node = Some(&row.task);
                    while let Some(parent) = node {
                        for predecessor in parent.spec.blocking_dependencies() {
                            if included.insert(predecessor.clone()) {
                                pending.push(predecessor.clone());
                            }
                        }
                        node = parent
                            .parent
                            .as_ref()
                            .map(|ancestor| find(&tasks, ancestor))
                            .transpose()?;
                    }
                }
            } else {
                included.insert(task);
            }
        }
        let has_task_filter = !included.is_empty() || artifacts.is_some();
        Ok(entries
            .into_values()
            .filter(|row| {
                (!has_task_filter || row.task.as_ref().is_some_and(|id| included.contains(id)))
                    && kind.is_none_or(|kind| row.kind == kind)
                    && after.as_ref().is_none_or(|after| &row.id > after)
                    && query.as_ref().is_none_or(|needle| {
                        matches!(row.kind, ContextKind::Note | ContextKind::Shared)
                            && (row.content.to_lowercase().contains(needle)
                                || row
                                    .tags
                                    .iter()
                                    .any(|tag| tag.to_lowercase().contains(needle)))
                    })
                    && artifacts.is_none_or(|(_, results_only)| {
                        row.kind == ContextKind::Result
                            || (!results_only && row.kind == ContextKind::Artifact)
                    })
            })
            .take(limit)
            .collect())
    }
}

pub(super) fn valid_tags(tags: &[String]) -> bool {
    tags.len() <= 50
        && tags
            .iter()
            .all(|tag| !tag.trim().is_empty() && tag.len() <= 128)
}
