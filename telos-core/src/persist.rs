//! Persist Intent/Spec/Plan/Task records through memoryfold. One shared
//! helper, not one per record kind -- `telos-receipt::persist::persist_receipt`
//! already proved (Phase 1, confirmed by direct testing, not assumed) that
//! `RoomStore::put_drawer`/`record_decision` accept any free-form
//! title/kind with zero memoryfold source changes. Same two-write pattern:
//! `put_drawer` files the full content-addressed JSON body under
//! `"<kind>:<id>"`, `record_decision` files a cheap searchable pointer row.

use memoryfold::room::core::{Decision, Drawer, RoomError, RoomStore};
use serde::Serialize;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RecordKind {
    Intent,
    Spec,
    Plan,
    Task,
}

impl RecordKind {
    pub fn as_str(self) -> &'static str {
        match self {
            RecordKind::Intent => "intent",
            RecordKind::Spec => "spec",
            RecordKind::Plan => "plan",
            RecordKind::Task => "task",
        }
    }
}

/// Persist any `Serialize` completion-loop record. `pointer_text` is the
/// free-form searchable summary for the `Decision` row -- callers supply
/// their own per-kind summary (Intent/Spec/Plan/Task don't share a common
/// summarizable shape the way `DecisionReceipt`'s `receipt=... hash=...
/// action=...` does in telos-receipt).
// telos-receipt's own `persist_receipt` takes 5 args plus `&self`; this
// helper generalizes across four record kinds, which costs the `kind`/`id`/
// `pointer_text` params `persist_receipt` didn't need. Splitting these into
// a params struct would only move the same information one level of
// indirection away, not reduce it.
#[allow(clippy::too_many_arguments)]
pub fn persist_record<T: Serialize>(
    store: &mut RoomStore,
    room_id: &str,
    run_id: &str,
    kind: RecordKind,
    id: &str,
    record: &T,
    pointer_text: &str,
    at: u64,
) -> Result<(Drawer, Decision), RoomError> {
    let body = serde_json::to_string(record)
        .map_err(|e| RoomError::Io(std::io::Error::new(std::io::ErrorKind::InvalidData, e)))?;
    let drawer = store.put_drawer(
        room_id,
        &format!("{}:{}", kind.as_str(), id),
        &body,
        run_id,
        at,
    )?;
    let decision = store.record_decision(room_id, kind.as_str(), pointer_text, at)?;
    Ok((drawer, decision))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dod::{Check, DefinitionOfDone, VerificationMethod};
    use crate::task::Task;
    use memoryfold::room::core::RoomKind;
    use uuid::Uuid;

    /// Mirrors telos-receipt's own round-trip test pattern
    /// (`persist::tests::receipt_round_trips_through_memoryfold`).
    #[test]
    fn task_round_trips_through_memoryfold() {
        let tmp = tempfile::tempdir().unwrap();
        let mut store = RoomStore::open(tmp.path().to_path_buf());
        store
            .create_room(
                "test-room".into(),
                "Test Room".into(),
                RoomKind::Bet,
                String::new(),
            )
            .unwrap();

        let check = Check::new(
            "true exits 0",
            VerificationMethod::Command {
                cmd: "true".into(),
                expect_exit: 0,
            },
        );
        let dod = DefinitionOfDone::new(vec![check]).unwrap();
        let plan_id = Uuid::new_v4();
        let mut task = Task::new(plan_id, "agent-a", dod);
        task.dod.checks_mut()[0].apply_verification().unwrap();
        task.try_mark_done().unwrap();

        let pointer = format!("task={} owner={} status=done", task.id, task.owner);
        let (drawer, decision) = persist_record(
            &mut store,
            "test-room",
            "run-1",
            RecordKind::Task,
            &task.id.to_string(),
            &task,
            &pointer,
            1,
        )
        .unwrap();

        assert_eq!(decision.kind, "task");
        assert_eq!(drawer.title, format!("task:{}", task.id));

        let body = store.drawer_body(&drawer.id).unwrap();
        let round_tripped: Task = serde_json::from_str(&body).unwrap();
        assert_eq!(round_tripped.id, task.id);
        assert_eq!(round_tripped.plan_id, plan_id);
        assert_eq!(*round_tripped.status(), *task.status());
        assert_eq!(round_tripped.dod.checks().len(), 1);
        assert!(round_tripped.dod.all_satisfied());
    }

    #[test]
    fn record_kind_strings_match_memoryfold_kind_convention() {
        assert_eq!(RecordKind::Intent.as_str(), "intent");
        assert_eq!(RecordKind::Spec.as_str(), "spec");
        assert_eq!(RecordKind::Plan.as_str(), "plan");
        assert_eq!(RecordKind::Task.as_str(), "task");
    }
}
