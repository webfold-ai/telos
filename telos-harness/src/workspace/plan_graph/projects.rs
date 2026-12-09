use super::{err, validate_actor, Actor, Coordinator, Result, Scope};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs::File,
    io::ErrorKind,
};

const LOG: &str = "plan-projects-v1.log";

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ProjectStatus {
    #[default]
    Active,
    Paused,
    Completed,
    Cancelled,
}

#[derive(Debug, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
pub enum ProjectCommand {
    Create {
        id: String,
        name: String,
        #[serde(default)]
        members: BTreeSet<String>,
    },
    Get {
        id: String,
    },
    List {
        #[serde(default)]
        after: Option<String>,
        limit: usize,
    },
    UpdateStatus {
        id: String,
        status: ProjectStatus,
    },
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Project {
    pub id: String,
    pub name: String,
    pub owner: String,
    pub members: BTreeSet<String>,
    pub status: ProjectStatus,
}

#[derive(Serialize, Deserialize)]
struct ProjectFrame {
    scope: Scope,
    project: Project,
}

fn validate_id(id: &str) -> Result<()> {
    if id.is_empty()
        || id.len() > 100
        || !id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-_".contains(&b))
    {
        return Err(err("invalid project ID"));
    }
    Ok(())
}

impl Project {
    fn includes(&self, principal: &str) -> bool {
        self.owner == principal || self.members.contains(principal)
    }
}

impl Coordinator {
    fn read_project_frame(
        &self,
        payload: &[u8],
        all: &mut BTreeMap<String, Project>,
    ) -> Result<()> {
        let row: ProjectFrame = wirefold::serde_bridge::from_msgpack(payload).map_err(err)?;
        if row.scope != self.scope {
            return Err(err("plan project scope mismatch"));
        }
        all.insert(row.project.id.clone(), row.project);
        Ok(())
    }

    fn project_snapshot(&self) -> Result<(Option<File>, BTreeMap<String, Project>)> {
        let dir = self.scope_directory()?;
        let mut all = BTreeMap::new();
        let lock = match File::open(dir.join("writer.lock")) {
            Ok(lock) => lock,
            Err(e) if e.kind() == ErrorKind::NotFound => return Ok((None, all)),
            Err(e) => return Err(err(e)),
        };
        lock.lock_shared().map_err(err)?;
        let mut reader = match iotadb_log::reader::open_chunked_reader(&dir.join(LOG)) {
            Ok(reader) => reader,
            Err(e) if e.kind() == ErrorKind::NotFound => return Ok((Some(lock), all)),
            Err(e) => return Err(err(e)),
        };
        while let Some(row) = reader
            .next_frame()
            .map_err(|e| err(format!("invalid plan project journal: {e:?}")))?
        {
            self.read_project_frame(&row.payload, &mut all)?;
        }
        Ok((Some(lock), all))
    }

    pub fn plan_projects(&self, actor: &Actor, command: ProjectCommand) -> Result<Vec<Project>> {
        validate_actor(actor)?;
        match command {
            ProjectCommand::Get { id } => {
                let (_lock, all) = self.project_snapshot()?;
                return all
                    .get(&id)
                    .filter(|p| p.includes(&actor.agent))
                    .cloned()
                    .map(|p| vec![p])
                    .ok_or_else(|| err("unknown plan project"));
            }
            ProjectCommand::List { after, limit } => {
                if !(1..=100).contains(&limit) {
                    return Err(err("graph limit must be between 1 and 100"));
                }
                let (_lock, all) = self.project_snapshot()?;
                return Ok(all
                    .into_values()
                    .filter(|p| {
                        p.includes(&actor.agent) && after.as_ref().is_none_or(|id| &p.id > id)
                    })
                    .take(limit)
                    .collect());
            }
            _ => {}
        }
        let (_lock, mut log) = self.open_scoped_log(LOG)?;
        let mut all = BTreeMap::new();
        for row in log.read_from(0) {
            let row = row.map_err(|e| err(format!("invalid plan project journal: {e:?}")))?;
            self.read_project_frame(&row.payload, &mut all)?;
        }
        let project = match command {
            ProjectCommand::Create { id, name, members } => {
                validate_id(&id)?;
                if name.trim().is_empty()
                    || name.len() > 256
                    || members.len() > 100
                    || members.iter().any(|s| s.trim().is_empty() || s.len() > 256)
                {
                    return Err(err("invalid plan project definition"));
                }
                if all.contains_key(&id) {
                    return Err(err("plan project ID already exists"));
                }
                Project {
                    id,
                    name,
                    owner: actor.agent.clone(),
                    members,
                    status: ProjectStatus::Active,
                }
            }
            ProjectCommand::UpdateStatus { id, status } => {
                let mut project = all
                    .remove(&id)
                    .filter(|p| p.includes(&actor.agent))
                    .ok_or_else(|| err("unknown plan project"))?;
                if project.owner != actor.agent {
                    return Err(err("plan project owner required"));
                }
                project.status = status;
                project
            }
            _ => unreachable!("read operations return before opening a writer"),
        };
        let data = wirefold::serde_bridge::to_msgpack(&ProjectFrame {
            scope: self.scope.clone(),
            project: project.clone(),
        })
        .map_err(err)?;
        log.append(&data).map_err(err)?;
        log.sync().map_err(err)?;
        Ok(vec![project])
    }

    /// Keep the registry's shared lock through the project operation so a status
    /// update cannot race admission of a batch or another graph mutation.
    pub fn with_plan_project<T>(
        &self,
        actor: &Actor,
        id: &str,
        write: bool,
        operation: impl FnOnce(Coordinator) -> Result<T>,
    ) -> Result<T> {
        validate_actor(actor)?;
        validate_id(id)?;
        let (_lock, all) = self.project_snapshot()?;
        let project = all
            .get(id)
            .filter(|p| p.includes(&actor.agent))
            .ok_or_else(|| err("unknown plan project"))?;
        if write && project.status != ProjectStatus::Active {
            return Err(err("plan project is not active"));
        }
        let scope = Scope {
            tenant: self.scope.tenant.clone(),
            repo: format!("{}/project/{id}", self.scope.repo),
        };
        operation(Coordinator::new(&self.dir, scope)?)
    }
}
