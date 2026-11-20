//! `schedule` — add or remove a companion daemon job through the single
//! dispatch seam (W09 T3).
//!
//! The tool does not mutate an in-memory scheduler: it appends one `job` event
//! to the session log (`submit` / `remove`). The daemon folds the log into its
//! scheduler table, so a job added by a model turn survives a restart and a job
//! removed by one cannot be redelivered. Every call is an event, through the
//! same pipeline as any other tool call.

use agent_loop::action::ActionResult;
use serde_json::Value;

use crate::jobs::{identity, JobClass};
use crate::types::{EventKind, JobEvent};

/// Validated `schedule` arguments.
#[derive(Clone, Debug)]
pub struct ScheduleRequest {
    pub op: ScheduleOp,
    pub class: JobClass,
    pub prompt: String,
    pub schedule: String,
    pub job: Option<String>,
    pub session: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScheduleOp {
    Add,
    Remove,
}

impl ScheduleOp {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Add => "add",
            Self::Remove => "remove",
        }
    }
}

impl ScheduleRequest {
    pub fn parse(args: &Value) -> Result<Self, String> {
        let op = match args.get("op").and_then(Value::as_str) {
            Some("add") => ScheduleOp::Add,
            Some("remove") => ScheduleOp::Remove,
            Some(other) => {
                return Err(format!(
                    "invalid schedule op {other:?}: expected add|remove"
                ))
            }
            None => {
                return Err(
                    "invalid arguments for schedule: missing string field \"op\"".to_string(),
                )
            }
        };
        let session = args
            .get("session")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .ok_or_else(|| {
                "invalid arguments for schedule: missing string field \"session\"".to_string()
            })?;
        let prompt = args
            .get("prompt")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string();
        let schedule = args
            .get("schedule")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string();
        let class = match args.get("class").and_then(Value::as_str) {
            Some(c) => JobClass::parse(c)?,
            None if op == ScheduleOp::Remove => JobClass::OneShot,
            None => {
                return Err(
                    "invalid arguments for schedule add: missing string field \"class\""
                        .to_string(),
                )
            }
        };
        let job = args
            .get("job")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .map(str::to_string);
        match op {
            ScheduleOp::Add => {
                if prompt.is_empty() {
                    return Err(
                        "invalid arguments for schedule add: prompt is required".to_string()
                    );
                }
                if schedule.is_empty() {
                    return Err(
                        "invalid arguments for schedule add: schedule is required".to_string()
                    );
                }
            }
            ScheduleOp::Remove => {
                if job.is_none() {
                    return Err(
                        "invalid arguments for schedule remove: job is required".to_string()
                    );
                }
            }
        }
        Ok(Self {
            op,
            class,
            prompt,
            schedule,
            job,
            session,
        })
    }

    /// The identity this request acts on: the explicit `job` for a removal, the
    /// content-addressed id for an addition.
    pub fn job_id(&self) -> String {
        match self.job.clone() {
            Some(id) => id,
            None => identity(self.class, &self.prompt, &self.schedule),
        }
    }
}

/// Run `schedule`. Never executes anything else; the event is the effect.
pub fn run(req: &ScheduleRequest) -> (ActionResult, Option<EventKind>) {
    let id = req.job_id();
    match req.op {
        ScheduleOp::Add => {
            let event = JobEvent::submit(
                &id,
                req.class.as_str(),
                &req.prompt,
                &req.schedule,
                Some(&req.session),
            );
            (
                ok(format!(
                    "scheduled {} job {} ({})",
                    req.class.as_str(),
                    id,
                    req.schedule
                )),
                Some(EventKind::Job(Box::new(event))),
            )
        }
        ScheduleOp::Remove => {
            let event = JobEvent::remove(&id, "operator", Some(&req.session));
            (
                ok(format!("removed job {id}")),
                Some(EventKind::Job(Box::new(event))),
            )
        }
    }
}

fn ok(data: String) -> ActionResult {
    ActionResult {
        ok: true,
        data,
        error: None,
    }
}

/// The tool spec offered to the model (companion toolset).
pub(crate) fn spec(toolset: crate::types::Toolset) -> crate::types::ToolSpec {
    crate::types::ToolSpec {
        name: "schedule".into(),
        description: "Add or remove a companion daemon job. Adding a job records its prompt, \
                      class and schedule in the session log; removing names an existing job id."
            .into(),
        params: serde_json::json!({
            "type": "object",
            "properties": {
                "op": {"type": "string", "enum": ["add", "remove"]},
                "class": {"type": "string", "enum": ["cron", "heartbeat", "one_shot"]},
                "prompt": {"type": "string", "description": "The prompt the job runs"},
                "schedule": {
                    "type": "string",
                    "description": "cron expression, `@every <secs>` or `@at <epoch_secs>`"
                },
                "job": {"type": "string", "description": "Job id (required for remove)"},
                "session": {"type": "string", "description": "The daemon session id"}
            },
            "required": ["op", "session"],
        }),
        toolset,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn add() -> Value {
        serde_json::json!({
            "op": "add",
            "class": "heartbeat",
            "prompt": "check the inbox",
            "schedule": "@every 60",
            "session": "ses_companion",
        })
    }

    #[test]
    fn add_emits_one_submit_event_with_a_content_addressed_id() {
        let req = ScheduleRequest::parse(&add()).expect("parse");
        let id = req.job_id();
        let (result, event) = run(&req);
        assert!(result.ok, "{:?}", result.error);
        let Some(EventKind::Job(payload)) = event else {
            panic!("add MUST emit a job event");
        };
        assert_eq!(payload.op, crate::types::JobOp::Submit);
        assert_eq!(payload.job, id);
        assert_eq!(payload.class.as_deref(), Some("heartbeat"));
    }

    #[test]
    fn remove_requires_a_job_id_and_emits_a_tombstone() {
        let missing = serde_json::json!({"op": "remove", "session": "s"});
        assert!(ScheduleRequest::parse(&missing).is_err());
        let req = ScheduleRequest::parse(&serde_json::json!({
            "op": "remove", "session": "s", "job": "job-abc"
        }))
        .expect("parse");
        let (result, event) = run(&req);
        assert!(result.ok);
        let Some(EventKind::Job(payload)) = event else {
            panic!("remove MUST emit a job event");
        };
        assert_eq!(payload.op, crate::types::JobOp::Remove);
    }

    #[test]
    fn add_requires_prompt_class_and_schedule() {
        let mut args = add();
        args["prompt"] = serde_json::json!("");
        assert!(ScheduleRequest::parse(&args).is_err());
        let mut args = add();
        args["class"] = serde_json::json!("purge");
        assert!(ScheduleRequest::parse(&args).is_err());
        let mut args = add();
        args["schedule"] = serde_json::json!("");
        assert!(ScheduleRequest::parse(&args).is_err());
    }
}
