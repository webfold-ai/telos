//! The fold of one state file into a verdict — `INTENT-SUP-W1-T3`, moved down
//! from `intent_cli::fleet_cmd` so a caller inside or above the runtime can
//! read it. Pure: no read, no write, no clock.
//!
//! | figure | source |
//! |---|---|
//! | `active` | tasks in `leased` or `running` ([`FleetState::active`]) |
//! | `capacity` | `target_active − active`, saturating |
//! | `eligible` | approved ∧ `pending` ∧ every dependency verified ∧ no owned path held by another live lease |
//! | refusals | `lease_conflict`, `accepted_without_receipt`, `state_invalid` |
//! | blockers | `dispatch_disabled` |
//! | per-task causes | `not_approved`, `in_flight`, `dependency_unverified`, `path_leased` |
//!
//! Cost of [`fold`]: one pass over `tasks` building the id index and the
//! path→holders map, then one pass testing every task's dependencies and
//! owned paths against those two maps. O(tasks · (depends_on + owned_paths))
//! comparisons and O(lease-holding owned_paths) records — for the 150-task
//! acceptance population, a few thousand map/btree lookups per tick. The
//! duplicate-id scan inside [`FleetState::validate`] is O(tasks²) and is the
//! larger term; it is the state module's, not this fold's.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use super::{FleetState, FleetTask, StateError, TaskState};

/// The closed set of machine-readable cause codes this fold emits. Every
/// refusal, blocker and per-task cause is one of these, and each names the
/// task it is about, so a red verdict is traceable from the printed lines
/// without any harness state surviving the run.
///
/// Causes that need an observation the state file does not carry are
/// deliberately absent: `previous_writer_alive` and `opencode_unavailable` are
/// ledger facts (W3) and transport facts (W2), and emitting them from a file
/// read would be a claim with no evidence behind it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cause {
    /// A [`FleetState::validate`] line: the file is not a well-formed fleet.
    StateInvalid,
    /// Two live leases name one owned path — the no-overlapping-writers
    /// property, read from the durable record rather than from `/proc`.
    LeaseConflict,
    /// `state = "integrated"` with no `receipt`.
    AcceptedWithoutReceipt,
    /// `[fleet] refill = false` while eligible work and free capacity exist.
    DispatchDisabled,
    /// The lead has not approved this task.
    NotApproved,
    /// Already leased, running or integrated: not launchable again.
    InFlight,
    /// A dependency is absent, not integrated, or integrated with no receipt.
    DependencyUnverified,
    /// Another task's live lease names one of this task's owned paths.
    PathLeased,
}

impl Cause {
    /// The code as printed and as carried in `--json`.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::StateInvalid => "state_invalid",
            Self::LeaseConflict => "lease_conflict",
            Self::AcceptedWithoutReceipt => "accepted_without_receipt",
            Self::DispatchDisabled => "dispatch_disabled",
            Self::NotApproved => "not_approved",
            Self::InFlight => "in_flight",
            Self::DependencyUnverified => "dependency_unverified",
            Self::PathLeased => "path_leased",
        }
    }
}

/// One named observation: a cause code, the task it is about when it is about
/// one, and the sentence that makes it checkable.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Finding {
    /// The closed-set code.
    pub cause: Cause,
    /// The task this is about, when there is exactly one.
    pub task: Option<String>,
    /// What was observed.
    pub detail: String,
}

impl Finding {
    fn new(cause: Cause, task: Option<&str>, detail: impl Into<String>) -> Self {
        Self {
            cause,
            task: task.map(str::to_string),
            detail: detail.into(),
        }
    }

    /// `cause task `id`: detail`, or `cause: detail` when no single task is at
    /// fault. The line every surface prints.
    pub fn line(&self) -> String {
        match &self.task {
            Some(task) => format!("{} task `{task}`: {}", self.cause.as_str(), self.detail),
            None => format!("{}: {}", self.cause.as_str(), self.detail),
        }
    }

    fn to_json(&self) -> serde_json::Value {
        serde_json::json!({
            "cause": self.cause.as_str(),
            "task": self.task,
            "detail": self.detail,
        })
    }
}

/// One live lease read from the file: who holds it, at which generation, over
/// which paths. There is no timestamp on a lease, so its age is not knowable
/// here — see [`Verdict::recovery_permitted`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LeaseHold {
    /// The holding task's id.
    pub task: String,
    /// Lease generation; `0` is no lease and is itself a `state_invalid` line.
    pub generation: u64,
    /// The paths this lease reserves.
    pub paths: Vec<PathBuf>,
}

/// The fold of one state file: what is running, what may launch, and every
/// refusal or blocker that stands in the way.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Verdict {
    /// The absolute path this verdict was read from.
    pub state: PathBuf,
    /// Tasks holding a lease.
    pub active: u32,
    /// `target_active` from `[fleet]`.
    pub target_active: u32,
    /// `target_active − active`, saturating at 0.
    pub capacity: u32,
    /// Task ids launchable now, in file order.
    pub eligible: Vec<String>,
    /// Every live lease in the file, in file order.
    pub leases: Vec<LeaseHold>,
    /// Hard refusals: the fleet is not well-formed, or two writers share a path,
    /// or acceptance is claimed without a receipt.
    pub refusals: Vec<Finding>,
    /// Launchable work that the tick would not launch. Named causes, never
    /// silence (`docs/SWARM.md` §8, invariant 4).
    pub blockers: Vec<Finding>,
    /// Per-task reasons a task is not launchable, including the ordinary ones
    /// (already running, not approved). Reported, not a failure.
    pub not_launchable: Vec<Finding>,
}

impl Verdict {
    /// Whether the fleet is admissible as it stands: no refusal, no blocker.
    pub fn ok(&self) -> bool {
        self.refusals.is_empty() && self.blockers.is_empty()
    }

    /// Whether this record authorises recovering a live lease. Always `false`,
    /// by construction: a lease is recoverable only after the previous writer
    /// is *observed stopped*, and the state file carries no observation of
    /// liveness at all. `stale_after_secs` is a quarantine threshold, so an
    /// expired lease is still a held lease here — expiry is a reason to look,
    /// never a recovery. W3 adds the observed-liveness probe to the ledger;
    /// this function is where its answer is read.
    pub const fn recovery_permitted(&self) -> bool {
        false
    }

    /// The verdict as JSON: the same facts, machine-readable, so a red verdict
    /// can be attributed without screen-scraping the text surface.
    pub fn to_json(&self) -> serde_json::Value {
        let strings = |items: &[String]| {
            serde_json::Value::Array(
                items
                    .iter()
                    .map(|item| serde_json::Value::String(item.clone()))
                    .collect(),
            )
        };
        let findings = |items: &[Finding]| {
            serde_json::Value::Array(items.iter().map(Finding::to_json).collect())
        };
        serde_json::json!({
            "state": self.state.display().to_string(),
            "ok": self.ok(),
            "active": self.active,
            "target_active": self.target_active,
            "capacity": self.capacity,
            "eligible": strings(&self.eligible),
            "leases": self.leases.iter().map(|lease| serde_json::json!({
                "task": lease.task,
                "generation": lease.generation,
                "paths": lease.paths.iter().map(|path| path.display().to_string())
                    .collect::<Vec<String>>(),
            })).collect::<Vec<serde_json::Value>>(),
            "recovery_permitted": self.recovery_permitted(),
            "refusals": findings(&self.refusals),
            "blockers": findings(&self.blockers),
            "not_launchable": findings(&self.not_launchable),
        })
    }
}

/// Fold a parsed state into its verdict. Pure: no read, no write, no clock.
pub fn fold(state: &FleetState) -> Verdict {
    let active = state.active();
    let target_active = state.config.target_active;
    let capacity = target_active.saturating_sub(active);

    let mut refusals: Vec<Finding> = state
        .validate()
        .into_iter()
        .map(|problem| Finding::new(Cause::StateInvalid, None, problem))
        .collect();

    // Every live lease, and the tasks holding each reserved path. Two distinct
    // tasks under one path is the overlap this command exists to name.
    let mut leases: Vec<LeaseHold> = Vec::new();
    let mut holders: BTreeMap<&Path, Vec<&str>> = BTreeMap::new();
    for task in &state.tasks {
        if !task.state.holds_lease() {
            continue;
        }
        leases.push(LeaseHold {
            task: task.id.clone(),
            generation: task.lease,
            paths: task.owned_paths.clone(),
        });
        for path in &task.owned_paths {
            let held = holders.entry(path.as_path()).or_default();
            if !held.contains(&task.id.as_str()) {
                held.push(task.id.as_str());
            }
        }
    }
    for (path, held) in &holders {
        if held.len() < 2 {
            continue;
        }
        refusals.push(Finding::new(
            Cause::LeaseConflict,
            Some(held[0]),
            format!(
                "{} live leases name the owned path `{}`: {}",
                held.len(),
                path.display(),
                held.iter()
                    .map(|id| format!("`{id}`"))
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
        ));
    }

    // Acceptance is a separate act from a returned receipt, and it must name
    // the receipt it accepted.
    for task in &state.tasks {
        if task.state == TaskState::Integrated && task.receipt.is_none() {
            refusals.push(Finding::new(
                Cause::AcceptedWithoutReceipt,
                Some(&task.id),
                "state = integrated with no `receipt`: acceptance a receipt cannot be found for is unverifiable",
            ));
        }
    }

    // Ids resolved once: a dependency test is a map lookup, not a scan. A
    // duplicate id is already a `state_invalid` line, so last-wins here is a
    // reporting choice on an already-refused file, never a dispatch decision.
    let by_id: BTreeMap<&str, &FleetTask> = state
        .tasks
        .iter()
        .map(|task| (task.id.as_str(), task))
        .collect();

    let mut eligible: Vec<String> = Vec::new();
    let mut not_launchable: Vec<Finding> = Vec::new();
    for task in &state.tasks {
        if !task.approved {
            not_launchable.push(Finding::new(
                Cause::NotApproved,
                Some(&task.id),
                "the lead has not approved this task; it is never dispatched",
            ));
            continue;
        }
        if task.state != TaskState::Pending {
            not_launchable.push(Finding::new(
                Cause::InFlight,
                Some(&task.id),
                format!(
                    "state = {}: launched, returned or accepted already",
                    task.state
                ),
            ));
            continue;
        }
        let mut unverified: Vec<String> = Vec::new();
        for dependency in &task.depends_on {
            match by_id.get(dependency.as_str()) {
                None => unverified.push(format!("`{dependency}` names no task in the file")),
                Some(other) if other.state != TaskState::Integrated => {
                    unverified.push(format!("`{dependency}` is {}", other.state))
                }
                Some(other) if other.receipt.is_none() => unverified.push(format!(
                    "`{dependency}` is integrated with no `receipt`, so its integration is unverified"
                )),
                Some(_) => {}
            }
        }
        if !unverified.is_empty() {
            not_launchable.push(Finding::new(
                Cause::DependencyUnverified,
                Some(&task.id),
                format!("unverified dependencies: {}", unverified.join("; ")),
            ));
            continue;
        }
        let taken: Vec<String> = task
            .owned_paths
            .iter()
            .filter(|path| {
                holders
                    .get(path.as_path())
                    .is_some_and(|held| held.iter().any(|id| *id != task.id.as_str()))
            })
            .map(|path| path.display().to_string())
            .collect();
        if !taken.is_empty() {
            not_launchable.push(Finding::new(
                Cause::PathLeased,
                Some(&task.id),
                format!(
                    "another live lease names {} owned path(s): {}",
                    taken.len(),
                    taken.join(", ")
                ),
            ));
            continue;
        }
        eligible.push(task.id.clone());
    }

    // The measured negative: dispatch switched off with launchable work and
    // free capacity is a named blocker, never a quiet pass.
    let mut blockers: Vec<Finding> = Vec::new();
    if !state.config.refill && !eligible.is_empty() && capacity > 0 {
        for id in &eligible {
            blockers.push(Finding::new(
                Cause::DispatchDisabled,
                Some(id),
                format!(
                    "[fleet] refill = false with {} eligible task(s) and capacity {capacity}: the tick would not launch it",
                    eligible.len()
                ),
            ));
        }
    }

    Verdict {
        state: state.path.clone(),
        active,
        target_active,
        capacity,
        eligible,
        leases,
        refusals,
        blockers,
        not_launchable,
    }
}

/// Read the state and fold it. Every refusal is this `Result`: `Err` is the
/// state module's typed refusal, `Ok` is a verdict that may still be red.
pub fn check(path: &Path) -> Result<Verdict, StateError> {
    Ok(fold(&FleetState::load(path)?))
}

/// One lane's vents, read by the status pass and printed **after** its verdict.
///
/// This is advisory output and nothing more: it is not a [`Finding`], it never
/// enters [`Verdict::ok`], and the pass's exit status is computed from the
/// verdict exactly as it was before any vent existed. A vent is recorded, not
/// sent: nothing here wakes a lane or a coordinator.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Vents {
    by_task: BTreeMap<String, Vec<telos_harness::Vent>>,
}

impl Vents {
    pub fn new() -> Self {
        Self::default()
    }

    /// Attach the vents already read for one lane. This does no I/O: the
    /// caller's one read is `KeyedLogStore::vents_for_task`.
    pub fn attach(&mut self, task: &str, vents: Vec<telos_harness::Vent>) {
        if !vents.is_empty() {
            self.by_task.insert(task.to_string(), vents);
        }
    }

    pub fn get(&self, task: &str) -> &[telos_harness::Vent] {
        self.by_task.get(task).map(Vec::as_slice).unwrap_or(&[])
    }

    pub fn is_empty(&self) -> bool {
        self.by_task.is_empty()
    }

    pub fn len(&self) -> usize {
        self.by_task.values().map(Vec::len).sum()
    }

    /// The printed lines: one per vent, always prefixed `fleet: vent: task`, so
    /// a reader sees them beside the report and never as a refusal.
    pub fn lines(&self) -> Vec<String> {
        let mut out = Vec::new();
        for (task, vents) in &self.by_task {
            for vent in vents {
                out.push(format!(
                    "fleet: vent: task `{task}`: {} (id {}, turn {})",
                    vent.payload.summary(),
                    vent.id,
                    vent.turn
                ));
            }
        }
        out
    }

    /// The same facts for `--json`, as one object keyed by task. Kept beside
    /// the verdict's own JSON, never inside it.
    pub fn to_json(&self) -> serde_json::Value {
        let mut map = serde_json::Map::new();
        for (task, vents) in &self.by_task {
            map.insert(
                task.clone(),
                serde_json::to_value(vents).unwrap_or(serde_json::Value::Null),
            );
        }
        serde_json::Value::Object(map)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn verdict() -> Verdict {
        Verdict {
            state: PathBuf::from("/work/fleet.toml"),
            active: 1,
            target_active: 2,
            capacity: 1,
            eligible: vec!["task-a".into()],
            leases: vec![LeaseHold {
                task: "task-a".into(),
                generation: 1,
                paths: vec![PathBuf::from("src/lib.rs")],
            }],
            refusals: Vec::new(),
            blockers: Vec::new(),
            not_launchable: Vec::new(),
        }
    }

    fn vent(task: &str, turn: u64) -> telos_harness::Vent {
        telos_harness::Vent {
            id: format!("vent-{task}-{turn}"),
            ts: 1_700_000_000 + turn as i64,
            task_id: Some(task.into()),
            dispatch_id: None,
            session_id: "ses".into(),
            agent: "telos-agent".into(),
            turn,
            payload: telos_harness::VentPayload {
                frustrated_by: Some("a flaky test".into()),
                ..Default::default()
            },
            transcript_path: None,
        }
    }

    /// The vent is printed beside the report and changes neither the verdict
    /// nor its JSON: no `Finding`, no cause, no effect on `ok()`.
    #[test]
    fn vents_are_printed_after_the_verdict_and_change_nothing() {
        let verdict = verdict();
        let before_ok = verdict.ok();
        let before_json = verdict.to_json();

        let mut vents = Vents::new();
        vents.attach("task-a", vec![vent("task-a", 1), vent("task-a", 2)]);

        assert_eq!(verdict.ok(), before_ok, "the verdict is unchanged");
        assert_eq!(
            verdict.to_json(),
            before_json,
            "the verdict JSON is unchanged"
        );
        assert_eq!(vents.len(), 2);
        let lines = vents.lines();
        assert_eq!(lines.len(), 2);
        assert!(
            lines[0].starts_with("fleet: vent: task `task-a`: frustrated_by: a flaky test"),
            "{}",
            lines[0]
        );
        assert!(vents.to_json()["task-a"].is_array());
        assert!(
            verdict.to_json().get("vents").is_none(),
            "vents live beside the verdict, never inside it"
        );
    }

    /// A lane with no vents is indistinguishable from one that never had the
    /// tool: attaching nothing renders nothing and no lane is penalised.
    #[test]
    fn a_lane_without_vents_renders_nothing() {
        let mut vents = Vents::new();
        vents.attach("task-a", Vec::new());
        assert!(vents.is_empty());
        assert!(vents.lines().is_empty());
        assert!(vents.get("task-a").is_empty());
    }
}
