//! Plan-graph frame compatibility inspection for a trusted, disposable
//! migration snapshot. No writer open, recovery, sweep, truncation, or model
//! execution. This is a schema ceiling check, not a claim of old-binary
//! semantic equivalence or rollback of work performed by a newer writer.
use super::{err, Coordinator, Result};
use serde::Serialize;
use std::fs::{self, File};
use std::io::ErrorKind;

/// Exact acceptance ceiling in Peregrine's Telos pin
/// 9e8f96daa4085027971b42d6a593965fe3194a61, plan_graph.rs:
/// !(1..=7).contains(&change.schema) || change.scope != self.scope.
pub const PEREGRINE_PINNED_READER_MAX_SCHEMA: u32 = 7;

#[derive(Debug, Default, PartialEq, Eq, Serialize)]
pub struct PlanJournalSchemaReport {
    pub graph_present: bool,
    pub frame_count: u64,
    pub highest_schema: Option<u32>,
    /// One-based index of first verified frame beyond the pinned reader.
    pub first_incompatible_frame: Option<u64>,
    pub first_incompatible_schema: Option<u32>,
    pub verified_bytes: u64,
}

impl PlanJournalSchemaReport {
    /// Missing graph is not evidence of rollback compatibility.
    pub fn fits_pinned_reader_schema(&self) -> bool {
        self.graph_present && self.first_incompatible_frame.is_none()
    }

    fn observe(&mut self, schema: u32, offset: u64, payload_len: u64) {
        self.frame_count += 1;
        self.highest_schema = Some(self.highest_schema.map_or(schema, |n| n.max(schema)));
        self.verified_bytes = offset + iotadb_log::HEADER_LEN as u64 + payload_len;
        if schema > PEREGRINE_PINNED_READER_MAX_SCHEMA && self.first_incompatible_frame.is_none() {
            self.first_incompatible_frame = Some(self.frame_count);
            self.first_incompatible_schema = Some(schema);
        }
    }
}

impl Coordinator {
    /// Inspect existing graph frames in an operator-owned immutable copy
    /// of this coordinator's state directory. Never use as a web/API file
    /// input. A successful report is point-in-time schema evidence only.
    /// It does not inspect any separate legacy context or runtime journal.
    pub fn inspect_plan_journal_schema(&self) -> Result<PlanJournalSchemaReport> {
        let dir = self.scope_directory()?;
        let path = dir.join("plan-graph-v1.log");
        let lock = match File::open(dir.join("writer.lock")) {
            Ok(lock) => lock,
            Err(e) if e.kind() == ErrorKind::NotFound => {
                return match fs::symlink_metadata(&path) {
                    Err(e) if e.kind() == ErrorKind::NotFound => Ok(Default::default()),
                    Ok(_) => Err(err("plan journal exists without a writer lock")),
                    Err(e) => Err(err(e)),
                };
            }
            Err(e) => return Err(err(e)),
        };
        lock.lock_shared().map_err(err)?;
        let metadata = match fs::symlink_metadata(&path) {
            Ok(meta) if meta.file_type().is_file() => meta,
            Ok(_) => return Err(err("plan journal snapshot must be a regular file")),
            Err(e) if e.kind() == ErrorKind::NotFound => return Ok(Default::default()),
            Err(e) => return Err(err(e)),
        };
        let mut report = PlanJournalSchemaReport { graph_present: true, ..Default::default() };
        self.read_plan_locked_observing(false, |_| {}, |schema, offset, len| report.observe(schema, offset, len))?;
        // Verify the complete physical byte length, not merely decodable
        // prefix. A torn tail or concurrent modifications are not a pass.
        if report.verified_bytes != metadata.len() || fs::metadata(&path).map_err(err)?.len() != metadata.len() {
            return Err(err("incomplete or changed plan journal snapshot"));
        }
        Ok(report)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::{
        context::{ContextCommand, ContextKind}, promotion::PromotionCommand,
        PlanAuthority, PlanCommand, ReadyFilter, TaskView,
    };
    use crate::workspace::{Actor, Scope};
    use serde_json::json;

    fn scope() -> Scope { Scope { tenant: "migration-fixture".into(), repo: "repo".into() } }
    fn actor(name: &str) -> Actor { Actor { task: "fixture".into(), agent: name.into() } }
    fn at(c: &Coordinator, who: &Actor, op: PlanCommand, now: u64) -> Vec<TaskView> {
        c.run_plan_at(Some((who, op)), PlanAuthority::Agent, false, now).unwrap().0.tasks
    }

    #[test]
    fn pinned_schema7_replays_exact_state_and_first_new_write_blocks_rollback() {
        let dir = tempfile::tempdir().unwrap();
        let c = Coordinator::new(dir.path(), scope()).unwrap();
        let who = actor("worker");
        let reviewer = actor("reviewer");
        // Shape from actual pinned Change/Task/WorkState/Selection/ContextDelta
        // source. No schema 8 fields (claimed_ms, sweep_reason) or promotion.
        let legacy = json!({"schema":7,"scope":scope(),"tasks":[{
            "spec":{"id":"old","title":"held task","requires_approval":true,"depends_on":[]},
            "parent":null,"owner":who,"completed":false,
            "work":{"phase":"running","generation":4,"started_ms":1000,"heartbeat_ms":1010,"order":0,
                    "approval":{"actor":reviewer,"generation":4},"progress":20}
        }],"selection":{"actor":who,"request_id":"original","filter":{},"start":true,"ids":["old"]},
        "context":{"put":[{"id":"note-1","task":"old","kind":"note","content":"legacy fixture","author":"worker","tags":[]}],"removed":[]}});
        {
            let (_lock, mut log) = c.open_scoped_log("plan-graph-v1.log").unwrap();
            log.append(&wirefold::serde_bridge::to_msgpack(&legacy).unwrap()).unwrap();
            log.sync().unwrap();
        }
        let path = c.scope_directory().unwrap().join("plan-graph-v1.log");
        let old_bytes = fs::read(&path).unwrap();
        let report = c.inspect_plan_journal_schema().unwrap();
        assert!(report.fits_pinned_reader_schema());
        assert_eq!(report.highest_schema, Some(7));
        assert_eq!(report.frame_count, 1);
        assert_eq!(report.verified_bytes, old_bytes.len() as u64);
        assert_eq!(fs::read(&path).unwrap(), old_bytes);

        let go = || PlanCommand::Go { request_id: Some("original".into()), filter: ReadyFilter::default() };
        let replay = at(&c, &who, go(), 1020);
        assert_eq!(replay[0].state, "running");
        assert_eq!(replay[0].task.owner, Some(who.clone()));
        assert_eq!(replay[0].task.work.generation, 4);
        assert_eq!(replay[0].task.work.approval.as_ref().unwrap().actor, reviewer);
        assert_eq!(replay[0].task.work.approval.as_ref().unwrap().generation, 4);
        let context = c.plan_context(&who, ContextCommand::List { task: Some("old".into()), kind: Some(ContextKind::Note), after: None, limit: 10 }, PlanAuthority::Agent).unwrap();
        assert_eq!(context[0].content, "legacy fixture");
        assert_eq!(fs::read(&path).unwrap(), old_bytes, "read and idempotent replay must not append");

        // Real newer writer produces schema 8, not a forged changed schema number.
        let changed = at(&c, &who, PlanCommand::Progress { id: "old".into(), generation: Some(4), percent: 40, note: Some("new progress".into()) }, 1030);
        assert_eq!(changed[0].task.work.progress, Some(40));
        let new_bytes = fs::read(&path).unwrap();
        assert!(new_bytes.starts_with(&old_bytes));
        let report = c.inspect_plan_journal_schema().unwrap();
        assert_eq!(report.frame_count, 2);
        assert_eq!(report.highest_schema, Some(8));
        assert_eq!(report.first_incompatible_frame, Some(2));
        assert_eq!(report.first_incompatible_schema, Some(8));
        assert!(!report.fits_pinned_reader_schema());
        assert_eq!(fs::read(&path).unwrap(), new_bytes);
        let reopened = Coordinator::new(dir.path(), scope()).unwrap();
        let read = at(&reopened, &who, PlanCommand::Get { id: "old".into() }, 1040);
        assert_eq!(read[0].task.work.generation, 4);
        assert_eq!(read[0].task.work.progress, Some(40));
    }

    #[test]
    fn actual_promotion_writer_requires_schema9_and_cannot_rollback_to_pinned_reader() {
        let dir = tempfile::tempdir().unwrap();
        let c = Coordinator::new(dir.path(), scope()).unwrap();
        let absent = c.inspect_plan_journal_schema().unwrap();
        assert!(!absent.graph_present && !absent.fits_pinned_reader_schema());
        assert!(!c.scope_directory().unwrap().exists());
        let command: PromotionCommand = serde_json::from_value(json!({"action":"apply","request_id":"promote-fixture","template":{"version":1,"tasks":[{"task":{"id":"task","title":"Task"}}]}})).unwrap();
        c.promote_workflow(&actor("editor"), command, PlanAuthority::Editor).unwrap();
        let path = c.scope_directory().unwrap().join("plan-graph-v1.log");
        let before = fs::read(&path).unwrap();
        let report = c.inspect_plan_journal_schema().unwrap();
        assert_eq!(report.first_incompatible_schema, Some(9));
        assert_eq!(report.highest_schema, Some(9));
        assert_eq!(report.first_incompatible_frame, Some(1));
        assert!(!report.fits_pinned_reader_schema());
        assert_eq!(fs::read(&path).unwrap(), before);
    }

    #[test]
    fn corrupted_or_unlocked_snapshot_is_not_accepted_or_repaired() {
        use std::io::Write;
        let dir = tempfile::tempdir().unwrap();
        let c = Coordinator::new(dir.path(), scope()).unwrap();
        let path = c.scope_directory().unwrap().join("plan-graph-v1.log");
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, b"unlocked fixture").unwrap();
        assert!(c.inspect_plan_journal_schema().is_err());
        fs::remove_file(&path).unwrap();
        {
            let (_lock, mut log) = c.open_scoped_log("plan-graph-v1.log").unwrap();
            let old = json!({"schema":7,"scope":scope(),"tasks":[]});
            log.append(&wirefold::serde_bridge::to_msgpack(&old).unwrap()).unwrap();
            log.sync().unwrap();
        }
        // An incomplete extra frame is never valid rollback evidence.
        fs::OpenOptions::new().append(true).open(&path).unwrap().write_all(&[0,0,0,32,0,0,0,0,1]).unwrap();
        let corrupt = fs::read(&path).unwrap();
        assert!(c.inspect_plan_journal_schema().is_err());
        assert_eq!(fs::read(&path).unwrap(), corrupt, "inspection must not truncate");
    }
}
