use telos_agent::eventlog::EventLog;
use telos_runtime::fleet::{fold, FleetState};
use telos_runtime::fleet_ledger::fold_ledger;
use telos_runtime::opencode::OpenCodeRoute;
use serde_json::{json, Value};

use crate::options::Options;

/// `intent_state` — the read.
///
/// Cost: one pass over the state's bytes, one over the ledger's rows, and
/// [`FleetState::validate`] over the task list. O(bytes + rows + tasks²) — the
/// quadratic term is `validate`'s duplicate-id scan (`fleet_cmd.rs:57-59`) and is
/// the state module's, not this function's. Resident cost is O(tasks) task
/// records plus the ledger's reconstructed records.
pub(crate) fn intent_state(options: &Options, arguments: &Value) -> Result<Value, String> {
    let filter = match arguments.get("task_id") {
        None | Some(Value::Null) => None,
        Some(value) => Some(
            value
                .as_str()
                .ok_or_else(|| format!("task_id must be a string, got {}", value))?
                .to_string(),
        ),
    };
    let state = FleetState::load(&options.state)
        .map_err(|error| format!("fleet state {}: {error}", options.state.display()))?;
    if let Some(id) = &filter {
        if state.task(id).is_none() {
            return Err(format!(
                "no task `{id}` in {}: {} task(s) approved",
                options.state.display(),
                state.tasks.len()
            ));
        }
    }
    let tasks: Vec<&telos_runtime::fleet::FleetTask> = state
        .tasks
        .iter()
        .filter(|task| filter.as_ref().is_none_or(|id| &task.id == id))
        .collect();

    // The ledger is opened, never created: `EventLog::create` truncates and
    // resets the chain head, so a read that used it would erase the record. An
    // absent ledger is reported, not invented.
    let (present, ledger) = if options.events.exists() {
        let log = EventLog::open(&options.events)
            .map_err(|error| format!("fleet ledger {}: {error}", options.events.display()))?;
        (true, fold_ledger(log.events()))
    } else {
        (false, fold_ledger(&[]))
    };

    // One network read, and only when asked for. A route or transport that
    // refuses is reported in `sessions.refusal`: an absent session list is
    // never rendered as an empty fleet.
    let sessions = if options.sessions {
        match OpenCodeRoute::from_env() {
            Err(refusal) => json!({ "requested": true, "ids": [], "refusal": refusal }),
            Ok(route) => match route.active() {
                Ok(ids) => json!({ "requested": true, "ids": ids, "refusal": Value::Null }),
                Err(refusal) => json!({ "requested": true, "ids": [], "refusal": refusal }),
            },
        }
    } else {
        json!({
            "requested": false,
            "ids": [],
            "refusal": "session.active not requested: --no-sessions"
        })
    };

    let config = state.config;
    // The dispatch verdict, computed here: `telos_runtime::fleet::fold` is in
    // this crate, so this read answers the eligibility question instead of
    // naming it absent. Pure — no read, no write, no clock — and it folds the
    // same `FleetState` the rows below are rendered from, so `tasks` and
    // `dispatch_fold.eligible` cannot disagree about the same file.
    let verdict = fold(&state);
    Ok(json!({
        "state_path": options.state.display().to_string(),
        "events_path": options.events.display().to_string(),
        "config": {
            "target_active": config.target_active,
            "floor_active": config.floor_active,
            "tick_ms": config.tick_ms,
            "stale_after_secs": config.stale_after_secs,
            "refill": config.refill,
        },
        "active": state.active(),
        "target_active": config.target_active,
        "capacity": config.target_active.saturating_sub(state.active()),
        "task_filter": filter,
        "tasks": tasks.iter().map(|task| json!({
            "id": task.id,
            "state": task.state.as_str(),
            "lease": task.lease,
            "approved": task.approved,
            "depends_on": task.depends_on,
            "owned_paths": task.owned_paths.iter()
                .map(|path| path.display().to_string()).collect::<Vec<String>>(),
            "base_revision": task.base_revision,
            "receipt": task.receipt.as_ref()
                .map(|path| path.display().to_string()),
        })).collect::<Vec<Value>>(),
        // `FleetState::validate` is the state-invariant half of the dispatch
        // fold, and it is in this crate.
        "state_problems": state.validate(),
        "ledger": {
            "present": present,
            "records": ledger.records.iter().map(|record| json!({
                "task": record.task,
                "generation": record.generation,
                "paths": record.paths,
                "base_revision": record.base_revision,
                "taken": record.taken,
                "refused": record.refused.as_ref().map(|cause| cause.as_str()),
                "refused_detail": record.refused_detail,
                "receipt": record.receipt,
                "session": record.session,
            })).collect::<Vec<Value>>(),
            "open": ledger.open_tasks(),
            "blockers": ledger.blockers.iter().map(|blocker| json!({
                "task": blocker.task,
                "cause": blocker.cause.as_str(),
                "detail": blocker.detail,
            })).collect::<Vec<Value>>(),
            "malformed": ledger.malformed,
        },
        "sessions": sessions,
        // The dispatch verdict, answered. `available` is `true` because the
        // fold is now in this crate; `recovery_permitted` is carried verbatim
        // from the fold and is unconditionally `false`, because no observation
        // of the previous writer's liveness lives in a state file. A caller
        // reading `eligible` still reads a *permission to reserve*, not a
        // permission to launch: `intent_run` is the only thing that launches,
        // and it re-derives capacity at tick time.
        "dispatch_fold": {
            "available": true,
            "source": "telos_runtime::fleet::fold",
            "ok": verdict.ok(),
            "active": verdict.active,
            "target_active": verdict.target_active,
            "capacity": verdict.capacity,
            "eligible": verdict.eligible,
            "recovery_permitted": verdict.recovery_permitted(),
            "leases": verdict.leases.iter().map(|lease| json!({
                "task": lease.task,
                "generation": lease.generation,
                "paths": lease.paths.iter().map(|path| path.display().to_string())
                    .collect::<Vec<String>>(),
            })).collect::<Vec<Value>>(),
            "refusals": verdict.refusals.iter().map(|finding| json!({
                "cause": finding.cause.as_str(),
                "task": finding.task,
                "detail": finding.detail,
            })).collect::<Vec<Value>>(),
            "blockers": verdict.blockers.iter().map(|finding| json!({
                "cause": finding.cause.as_str(),
                "task": finding.task,
                "detail": finding.detail,
            })).collect::<Vec<Value>>(),
            "not_launchable": verdict.not_launchable.iter().map(|finding| json!({
                "cause": finding.cause.as_str(),
                "task": finding.task,
                "detail": finding.detail,
            })).collect::<Vec<Value>>()
        }
    }))
}
