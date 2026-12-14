//! Install versioned templates in a scoped plan graph. A promotion and its
//! tasks and context share one journal frame. Selection is a pointer for workers
//! that consume revisions; it does not claim, cancel or restart any task.
use super::context::{ContextDelta, ContextEntry};
pub use super::promotion_definition::BindingRef;
use super::{
    err, promotion_definition::prepare, templates, validate_actor, Actor, Change, Coordinator,
    PlanAuthority, PlanTemplate, Result, Task, Tasks, SCHEMA,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
pub enum PromotionCommand {
    Validate {
        template: PlanTemplate,
        #[serde(default)]
        bindings: Vec<BindingRef>,
    },
    Preview {
        template: PlanTemplate,
        #[serde(default)]
        bindings: Vec<BindingRef>,
    },
    Status,
    Apply {
        request_id: String,
        template: PlanTemplate,
        #[serde(default)]
        bindings: Vec<BindingRef>,
        #[serde(default)]
        select: Option<bool>,
    },
    Select {
        revision: String,
        #[serde(default)]
        request_id: Option<String>,
    },
    Revert {
        #[serde(default)]
        revision: Option<String>,
        #[serde(default)]
        request_id: Option<String>,
    },
}

#[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case")]
enum Intent {
    Apply { revision: String, select: bool },
    Select { revision: String },
    Revert { revision: Option<String> },
}

#[derive(Serialize, Deserialize)]
struct Installation {
    task_ids: Vec<String>,
    bindings: Vec<BindingRef>,
}

#[derive(Serialize, Deserialize)]
pub(super) struct Record {
    request_id: String,
    sequence: u64,
    intent: Intent,
    pub(super) revision: String,
    // Only the first apply stores installation metadata. Later selections and
    // request retries refer back to the same revision.
    installation: Option<Installation>,
}

impl Record {
    fn selected(&self) -> bool {
        !matches!(self.intent, Intent::Apply { select: false, .. })
    }
}

#[derive(Default)]
struct History {
    records: Vec<Record>,
}

impl History {
    fn selected(&self) -> Option<&str> {
        self.records
            .iter()
            .rev()
            .find(|row| row.selected())
            .map(|row| row.revision.as_str())
    }

    fn installations(&self) -> impl DoubleEndedIterator<Item = (&Record, &Installation)> {
        self.records
            .iter()
            .filter_map(|row| row.installation.as_ref().map(|install| (row, install)))
    }

    fn installation(&self, revision: &str) -> Option<&Installation> {
        self.installations()
            .find(|(row, _)| row.revision == revision)
            .map(|(_, install)| install)
    }

    /// A new apply promotes an existing revision again in release order.
    /// Replaying an old request and selecting a revision leave that order intact.
    fn releases(&self) -> Vec<(&Record, &Installation)> {
        let mut releases = BTreeMap::new();
        for row in &self.records {
            if let Some(install) = &row.installation {
                releases.insert(&row.revision, (row, install));
            } else if matches!(row.intent, Intent::Apply { .. }) {
                if let Some((latest, _)) = releases.get_mut(&row.revision) {
                    *latest = row;
                }
            }
        }
        let mut releases: Vec<_> = releases.into_values().collect();
        releases.sort_by_key(|(row, _)| row.sequence);
        releases
    }

    fn preceding(&self) -> Result<&str> {
        let missing = || err("promotion has no previous revision");
        let current = self.selected().ok_or_else(missing)?;
        let releases = self.releases();
        releases
            .windows(2)
            .find(|pair| pair[1].0.revision == current)
            .map(|pair| pair[0].0.revision.as_str())
            .ok_or_else(missing)
    }

    fn receipt(&self, row: &Record, replayed: bool) -> Result<Value> {
        let install = row
            .installation
            .as_ref()
            .or_else(|| self.installation(&row.revision))
            .ok_or_else(|| err("promotion installation missing from journal"))?;
        Ok(
            json!({"request_id":row.request_id, "sequence":row.sequence, "revision":row.revision,
            "prefix":prefix(&row.revision), "task_ids":install.task_ids, "bindings":install.bindings,
            "selected":row.selected(), "replayed":replayed, "warnings":[]}),
        )
    }

    fn replay(&self, id: &str, intent: &Intent) -> Result<Option<Value>> {
        let Some(row) = self.records.iter().find(|row| row.request_id == id) else {
            return Ok(None);
        };
        if &row.intent != intent {
            return Err(err("promotion request ID already has another definition"));
        }
        self.receipt(row, true).map(Some)
    }

    fn status(&self) -> Value {
        let selected = self.selected();
        let revisions = self.releases().into_iter().map(|(row, install)| {
            json!({"revision":row.revision, "prefix":prefix(&row.revision), "task_ids":install.task_ids,
                "bindings":install.bindings, "latest_request_id":row.request_id, "sequence":row.sequence,
                "selected":selected == Some(row.revision.as_str())})
        }).collect::<Vec<_>>();
        json!({"selected":selected,"revisions":revisions})
    }
}

fn prefix(revision: &str) -> String {
    format!("promote-{}", revision.chars().take(16).collect::<String>())
}

fn check_id(id: &str) -> Result<()> {
    if id.trim().is_empty() || id.len() > 128 {
        return Err(err("promotion request ID must contain 1 to 128 bytes"));
    }
    Ok(())
}

struct Definition {
    template: PlanTemplate,
    revision: String,
    bindings: Vec<BindingRef>,
}

impl Definition {
    fn new(template: PlanTemplate, bindings: Vec<BindingRef>) -> Result<Self> {
        let (template, revision, bindings) = prepare(template, bindings)?;
        Ok(Self {
            template,
            revision,
            bindings,
        })
    }

    /// Check all graph and context rules before opening a target writer.
    fn validate(&self, actor: &Actor) -> Result<()> {
        templates::import(
            &mut Tasks::new(),
            &BTreeMap::new(),
            actor,
            prefix(&self.revision),
            self.template.clone(),
            PlanAuthority::Editor,
        )?;
        Ok(())
    }

    fn import(
        self,
        actor: &Actor,
        tasks: &mut Tasks,
        entries: &BTreeMap<String, ContextEntry>,
    ) -> Result<(Installation, Vec<Task>, Vec<ContextEntry>)> {
        let (task_ids, tasks, context) = templates::import(
            tasks,
            entries,
            actor,
            prefix(&self.revision),
            self.template,
            PlanAuthority::Editor,
        )?;
        Ok((
            Installation {
                task_ids,
                bindings: self.bindings,
            },
            tasks,
            context,
        ))
    }
}

impl Coordinator {
    /// Managed adapters supply authority from the authenticated operator. Reads
    /// use a shared snapshot; each mutation holds the graph's normal writer lock.
    pub fn promote_workflow(
        &self,
        actor: &Actor,
        command: PromotionCommand,
        authority: PlanAuthority,
    ) -> Result<Value> {
        validate_actor(actor)?;
        match command {
            PromotionCommand::Validate { template, bindings } => {
                let def = Definition::new(template, bindings)?;
                let reply = json!({"valid":true, "revision":def.revision, "prefix":prefix(&def.revision),
                    "tasks":def.template.tasks.len(), "context":def.template.context.len(), "bindings":def.bindings, "warnings":[]});
                def.validate(actor)?;
                Ok(reply)
            }
            PromotionCommand::Status => {
                let mut history = History::default();
                self.read_plan_snapshot(false, |row| history.records.push(row))?;
                Ok(history.status())
            }
            PromotionCommand::Preview { template, bindings } => {
                let def = Definition::new(template, bindings)?;
                let mut history = History::default();
                let (mut tasks, entries) =
                    self.read_plan_snapshot(true, |row| history.records.push(row))?;
                let existing = history.installation(&def.revision).is_some();
                let state = if existing { "unchanged" } else { "create" };
                let prefix = prefix(&def.revision);
                let mut incoming = BTreeSet::new();
                let changes = def
                    .template
                    .tasks
                    .iter()
                    .map(|row| {
                        let id = format!("{prefix}/{}", row.task.id);
                        incoming.insert(id.clone());
                        json!({"id":id, "action":state, "title":row.task.title,
                        "parent":row.parent.as_ref().map(|p| format!("{prefix}/{p}"))})
                    })
                    .collect::<Vec<_>>();
                let kept = tasks
                    .iter()
                    .map(|(id, _)| id)
                    .filter(|id| !incoming.contains(*id))
                    .collect::<BTreeSet<_>>();
                let warnings = if kept.is_empty() {
                    vec![]
                } else {
                    vec!["W_PROMOTE_TARGET_ONLY"]
                };
                let reply = json!({"revision":def.revision, "content_id":def.revision, "prefix":prefix,
                    "state":state, "existing":existing, "selected":history.selected(), "changes":changes,
                    "kept":kept, "warnings":warnings, "bindings":def.bindings});
                if !existing {
                    def.import(actor, &mut tasks, &entries)?;
                }
                Ok(reply)
            }
            mutation => {
                if authority != PlanAuthority::Editor {
                    return Err(err("promotion requires plan edit authority"));
                }
                self.write_promotion(actor, mutation)
            }
        }
    }

    fn write_promotion(&self, actor: &Actor, command: PromotionCommand) -> Result<Value> {
        let (request_id, intent, definition) = match command {
            PromotionCommand::Apply {
                request_id,
                template,
                bindings,
                select,
            } => {
                let def = Definition::new(template, bindings)?;
                let intent = Intent::Apply {
                    revision: def.revision.clone(),
                    select: select.unwrap_or(true),
                };
                (Some(request_id), intent, Some(def))
            }
            PromotionCommand::Select {
                request_id,
                revision,
            } => (request_id, Intent::Select { revision }, None),
            PromotionCommand::Revert {
                request_id,
                revision,
            } => (request_id, Intent::Revert { revision }, None),
            _ => unreachable!("only mutations reach the writer"),
        };
        if let Some(id) = &request_id {
            check_id(id)?;
        }
        if let Some(def) = &definition {
            def.validate(actor)?;
        } else if !self
            .scope_directory()?
            .join("plan-graph-v1.log")
            .try_exists()
            .map_err(err)?
        {
            return Err(err("no promotion revisions in this scope"));
        }
        let (_lock, mut log) = self.open_scoped_log("plan-graph-v1.log")?;
        let mut history = History::default();
        let (mut snapshot, entries) =
            self.read_plan_locked(definition.is_some(), |row| history.records.push(row))?;
        if let Some(id) = &request_id {
            if let Some(original) = history.replay(id, &intent)? {
                return Ok(original);
            }
        }
        let revision = match &intent {
            Intent::Apply { revision, .. }
            | Intent::Select { revision }
            | Intent::Revert {
                revision: Some(revision),
            } => revision.clone(),
            Intent::Revert { revision: None } => history.preceding()?.to_owned(),
        };
        let mut tasks = Vec::new();
        let mut context = ContextDelta::default();
        let mut installation = None;
        if history.installation(&revision).is_none() {
            let def = definition.ok_or_else(|| err("unknown promotion revision"))?;
            let (metadata, imported, notes) = def.import(actor, &mut snapshot, &entries)?;
            installation = Some(metadata);
            tasks = imported;
            context.put = notes;
        }
        let sequence = history
            .records
            .last()
            .map_or(0, |row| row.sequence)
            .checked_add(1)
            .ok_or_else(|| err("promotion sequence overflow"))?;
        let request_id = match request_id {
            Some(id) => id,
            None => {
                let mut id = format!("select-{revision}-{sequence}");
                // A supplied identifier may already use the generated spelling.
                while history.records.iter().any(|row| row.request_id == id) {
                    id.push('_');
                }
                check_id(&id)?;
                id
            }
        };
        let row = Record {
            request_id,
            sequence,
            intent,
            revision,
            installation,
        };
        let receipt = history.receipt(&row, false)?;
        self.append_frame(
            &mut log,
            Change {
                schema: SCHEMA,
                scope: self.scope.clone(),
                tasks,
                selection: None,
                context,
                promotion: Some(row),
            },
        )?;
        Ok(receipt)
    }
}
