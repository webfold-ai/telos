//! The sweeper (retry delay, lease lapse, expiry) at a fixed clock. Each
//! behaviour is a scenario that returns `Err` when it is not observed; the
//! positive tests require `Ok` and the negative control requires `Err` for
//! every scenario with the sweeper switched off.
use super::maintenance::SWEEP_OFF;
use super::*;
use serde_json::{json, Value};
use std::path::PathBuf;

type Outcome = std::result::Result<(), String>;
type Scenario = (&'static str, fn() -> Outcome);

macro_rules! ensure {
    ($cond:expr, $($msg:tt)+) => {
        if !$cond {
            return Err(format!($($msg)+));
        }
    };
}

struct Fixture {
    dir: tempfile::TempDir,
    coordinator: Coordinator,
}

fn scope() -> Scope {
    Scope {
        tenant: "team".into(),
        repo: "repo".into(),
    }
}

fn actor(agent: &str) -> Actor {
    Actor {
        task: "work".into(),
        agent: agent.into(),
    }
}

impl Fixture {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let coordinator = Coordinator::new(dir.path(), scope()).unwrap();
        Self { dir, coordinator }
    }

    fn at(&self, who: &str, op: PlanCommand, now: u64) -> Result<Vec<TaskView>> {
        Ok(self
            .coordinator
            .run_plan_at(Some((&actor(who), op)), PlanAuthority::Agent, false, now)?
            .0
            .tasks)
    }

    fn op(&self, who: &str, op: Value, now: u64) -> Result<Vec<TaskView>> {
        self.at(who, serde_json::from_value(op).map_err(err)?, now)
    }

    fn create(&self, task: Value, now: u64) {
        self.op("planner", json!({"action":"create","task":task}), now)
            .unwrap();
    }

    fn get(&self, id: &str, now: u64) -> TaskView {
        self.op("planner", json!({"action":"get","id":id}), now)
            .unwrap()
            .remove(0)
    }

    fn ready(&self, now: u64) -> Vec<String> {
        self.op("planner", json!({"action":"ready"}), now)
            .unwrap()
            .into_iter()
            .map(|t| t.task.spec.id)
            .collect()
    }

    fn sweep(&self, now: u64) -> Vec<TaskView> {
        self.op("planner", json!({"action":"sweep"}), now).unwrap()
    }

    fn log_path(&self) -> PathBuf {
        self.coordinator
            .scope_directory()
            .unwrap()
            .join("plan-graph-v1.log")
    }

    fn frames(&self) -> Vec<Change> {
        let mut reader = iotadb_log::reader::open_chunked_reader(&self.log_path()).unwrap();
        let mut frames = Vec::new();
        while let Some(frame) = reader.next_frame().unwrap() {
            frames.push(wirefold::serde_bridge::from_msgpack(&frame.payload).unwrap());
        }
        frames
    }
}

fn task(id: &str, recovery: Value) -> Value {
    json!({"id":id,"title":id,"recovery":recovery})
}

fn retry_waits_for_its_delay() -> Outcome {
    let f = Fixture::new();
    f.create(
        task("t", json!({"max_retries":1,"retry_delay_ms":100})),
        1000,
    );
    f.op("alice", json!({"action":"go"}), 1000).unwrap();
    f.op(
        "alice",
        json!({"action":"fail","id":"t","generation":1,"reason":"flaky"}),
        1010,
    )
    .unwrap();
    ensure!(
        f.ready(1109).is_empty(),
        "retry became ready before its delay"
    );
    ensure!(f.get("t", 1109).state == "failed", "task left failed early");
    ensure!(f.ready(1110) == ["t"], "retry not ready when due");
    let view = f.get("t", 1110);
    ensure!(
        view.state == "ready",
        "state {} after the delay",
        view.state
    );
    ensure!(view.task.work.retries == 1, "retry not counted");
    ensure!(
        view.task.work.sweep_reason.as_deref() == Some("retry_due"),
        "no recorded reason"
    );
    Ok(())
}

fn claimed_task_released_when_heartbeats_stop() -> Outcome {
    let f = Fixture::new();
    f.create(task("t", json!({"heartbeat_interval_ms":10})), 1000);
    f.op("alice", json!({"action":"claim","id":"t"}), 1000)
        .unwrap();
    f.op(
        "alice",
        json!({"action":"heartbeat","id":"t","generation":1}),
        1020,
    )
    .unwrap();
    ensure!(f.sweep(1049).is_empty(), "lease lapsed before 3 intervals");
    ensure!(f.get("t", 1049).state == "claimed", "claim lost early");
    let swept = f.sweep(1050);
    ensure!(swept.len() == 1, "sweep reported {} tasks", swept.len());
    let view = &swept[0];
    ensure!(view.state == "ready", "state {} after lapse", view.state);
    ensure!(view.task.owner.is_none(), "owner kept after lapse");
    ensure!(
        view.task.work.previous_owner == Some(actor("alice")),
        "previous owner not recorded"
    );
    ensure!(
        view.task.work.sweep_reason.as_deref() == Some("heartbeat_lapsed"),
        "no recorded reason"
    );
    ensure!(
        f.op(
            "alice",
            json!({"action":"heartbeat","id":"t","generation":1}),
            1051
        )
        .is_err(),
        "lapsed owner still heartbeats"
    );
    ensure!(
        f.op("bob", json!({"action":"claim","id":"t"}), 1051)
            .is_ok(),
        "released task not claimable"
    );
    Ok(())
}

fn running_task_fails_on_lapse_by_policy() -> Outcome {
    let f = Fixture::new();
    f.create(
        task(
            "t",
            json!({"heartbeat_interval_ms":10,"on_lease_lapse":"fail"}),
        ),
        1000,
    );
    f.op("alice", json!({"action":"go"}), 1000).unwrap();
    let view = f.get("t", 1030);
    ensure!(view.state == "failed", "state {} after lapse", view.state);
    ensure!(
        view.task.work.failure.as_deref() == Some("heartbeat_lapsed"),
        "failure reason missing"
    );
    ensure!(view.task.owner.is_none(), "lapsed owner kept the task");
    ensure!(
        view.task.work.previous_owner == Some(actor("alice")),
        "lapsed owner not recorded"
    );
    Ok(())
}

fn claim_ttl_lapses_despite_heartbeats() -> Outcome {
    let f = Fixture::new();
    f.create(task("t", json!({"claim_ttl_ms":100})), 1000);
    f.op("alice", json!({"action":"claim","id":"t"}), 1000)
        .unwrap();
    for now in [1050, 1099] {
        f.op(
            "alice",
            json!({"action":"heartbeat","id":"t","generation":1}),
            now,
        )
        .unwrap();
    }
    let view = f.get("t", 1100);
    ensure!(view.state == "ready", "state {} after the TTL", view.state);
    ensure!(
        view.task.work.sweep_reason.as_deref() == Some("claim_expired"),
        "no recorded reason"
    );
    Ok(())
}

fn expired_tasks_and_claims_are_collected() -> Outcome {
    let f = Fixture::new();
    let mut held = task("held", json!({"expires_at_ms":2000}));
    held["files"] = json!(["src/held.rs"]);
    f.create(held, 1000);
    f.create(task("idle", json!({"expires_at_ms":2000})), 1000);
    f.create(task("other", json!({})), 1000);
    f.op("alice", json!({"action":"claim","id":"held"}), 1000)
        .unwrap();
    ensure!(f.get("held", 1999).state == "claimed", "expired early");
    let go = f
        .coordinator
        .run_plan_at(
            Some((
                &actor("bob"),
                PlanCommand::Go {
                    request_id: None,
                    filter: ReadyFilter::default(),
                },
            )),
            PlanAuthority::Agent,
            true,
            2000,
        )
        .unwrap()
        .0;
    ensure!(
        go.tasks.first().map(|t| t.task.spec.id.as_str()) == Some("other"),
        "go selected {:?}",
        go.tasks.first().map(|t| &t.task.spec.id)
    );
    ensure!(
        go.file_conflicts.is_empty(),
        "expired claim still reports its files"
    );
    for id in ["held", "idle"] {
        let view = f.get(id, 2000);
        ensure!(view.state == "expired", "{id} is {}", view.state);
        ensure!(view.task.owner.is_none(), "{id} kept its claim");
        ensure!(
            view.task.work.sweep_reason.as_deref() == Some("expired"),
            "{id} has no recorded reason"
        );
    }
    ensure!(f.ready(2000).is_empty(), "expired task still ready");
    ensure!(
        f.op("bob", json!({"action":"claim","id":"idle"}), 2001)
            .is_err(),
        "expired task claimable"
    );
    Ok(())
}

/// Graph with a retry, a lapse and an expiry all due at 2000.
fn due_graph(f: &Fixture) {
    f.create(
        task(
            "retry",
            json!({"timeout_ms":10,"max_retries":1,"retry_delay_ms":0}),
        ),
        1000,
    );
    f.create(task("lease", json!({"heartbeat_interval_ms":10})), 1000);
    f.create(task("expiry", json!({"expires_at_ms":2000})), 1000);
    f.op("alice", json!({"action":"claim","id":"retry"}), 1000)
        .unwrap();
    f.op(
        "alice",
        json!({"action":"start","id":"retry","generation":1}),
        1000,
    )
    .unwrap();
    f.op("bob", json!({"action":"claim","id":"lease"}), 1000)
        .unwrap();
}

fn resweep_at_the_same_clock_changes_nothing() -> Outcome {
    let f = Fixture::new();
    due_graph(&f);
    let before = f.frames().len();
    let swept = f.sweep(2000);
    ensure!(
        swept.len() == 3,
        "first sweep changed {} tasks",
        swept.len()
    );
    let frames = f.frames();
    ensure!(
        frames.len() == before + 1,
        "sweep wrote {} frames",
        frames.len() - before
    );
    // The timeout is journalled before the retry it allows, in one frame.
    let retry: Vec<_> = frames[before]
        .tasks
        .iter()
        .filter(|t| t.spec.id == "retry")
        .map(|t| t.work.sweep_reason.clone())
        .collect();
    ensure!(
        retry == [Some("timeout".into()), Some("retry_due".into())],
        "retry frame {retry:?}"
    );
    ensure!(f.get("retry", 2000).state == "ready", "retry not ready");
    ensure!(f.sweep(2000).is_empty(), "second sweep changed tasks");
    ensure!(f.frames().len() == before + 1, "second sweep wrote a frame");
    Ok(())
}

fn crash_before_the_sweep_frame_replays_identically() -> Outcome {
    let f = Fixture::new();
    due_graph(&f);
    let prefix = std::fs::read(f.log_path()).unwrap();
    f.sweep(2000);
    let full = std::fs::read(f.log_path()).unwrap();
    ensure!(full.len() > prefix.len(), "sweep wrote nothing");
    // A second store that crashed part-way through appending the same frame.
    let crashed = Fixture::new();
    let path = crashed.log_path();
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, &full[..full.len() - 3]).unwrap();
    std::fs::write(path.parent().unwrap().join("writer.lock"), b"").unwrap();
    let replayed = crashed.sweep(2000);
    ensure!(replayed.len() == 3, "replay swept {} tasks", replayed.len());
    let recovered = std::fs::read(&path).unwrap();
    ensure!(
        recovered == full,
        "replayed journal differs from the original"
    );
    for id in ["retry", "lease", "expiry"] {
        let (a, b) = (f.get(id, 2000), crashed.get(id, 2000));
        ensure!(
            serde_json::to_value(&a).unwrap() == serde_json::to_value(&b).unwrap(),
            "{id} differs after replay"
        );
    }
    Ok(())
}

fn daemon_maintenance_applies_expiry() -> Outcome {
    let f = Fixture::new();
    // Created at the real clock with an expiry long past.
    f.coordinator
        .plan_tasks(
            &actor("planner"),
            serde_json::from_value(
                json!({"action":"create","task":task("t",json!({"expires_at_ms":1}))}),
            )
            .unwrap(),
        )
        .unwrap();
    let before = f.frames().len();
    Coordinator::maintain_plan_graphs(f.dir.path()).map_err(|e| e.to_string())?;
    ensure!(f.frames().len() == before + 1, "maintenance wrote no frame");
    let last = f.frames().pop().unwrap();
    ensure!(
        last.tasks
            .iter()
            .any(|t| t.work.phase == lifecycle::Phase::Expired),
        "maintenance did not expire the task"
    );
    Ok(())
}

fn expired_child_fails_its_parent() -> Outcome {
    let f = Fixture::new();
    f.create(task("parent", json!({})), 1000);
    f.op(
        "planner",
        json!({"action":"decompose","parent":"parent","children":[
            task("child", json!({"expires_at_ms":2000})),
            {"id":"after","title":"after","depends_on":["child"]}
        ]}),
        1000,
    )
    .unwrap();
    ensure!(
        f.get("parent", 1999).state == "ready",
        "parent changed early"
    );
    let parent = f.get("parent", 2000);
    ensure!(parent.state == "failed", "parent is {}", parent.state);
    ensure!(
        parent.task.work.permanent_child_failure,
        "parent failure not marked permanent"
    );
    // A dependant of an expired task stays blocked, as after a cancel.
    let after = f.get("after", 2000);
    ensure!(after.state == "blocked", "dependant is {}", after.state);
    Ok(())
}

/// Expiry is inherited: when a composite parent expires, every unfinished
/// descendant retires in the same sweep, so `go`, `next` and `ready` hand out
/// nothing beneath it and a completed child keeps its result.
fn expired_parent_retires_its_open_descendants() -> Outcome {
    let f = Fixture::new();
    f.create(task("parent", json!({"expires_at_ms":2000})), 1000);
    let mut held = task("held", json!({}));
    held["files"] = json!(["src/held.rs"]);
    f.op(
        "planner",
        json!({"action":"decompose","parent":"parent","children":[
            {"id":"finished","title":"finished"},
            task("open", json!({})),
            held
        ]}),
        1000,
    )
    .unwrap();
    f.op(
        "planner",
        json!({"action":"decompose","parent":"held","children":[task("nested", json!({}))]}),
        1000,
    )
    .unwrap();
    f.op("alice", json!({"action":"claim","id":"finished"}), 1000)
        .unwrap();
    f.op("alice", json!({"action":"complete","id":"finished"}), 1000)
        .unwrap();
    f.op("bob", json!({"action":"claim","id":"held"}), 1000)
        .unwrap();
    for id in ["parent", "open", "nested"] {
        ensure!(
            f.get(id, 1999).state == "ready",
            "{id} changed before the parent expired"
        );
    }
    let swept = f.sweep(2000);
    let mut ids: Vec<_> = swept.iter().map(|t| t.task.spec.id.as_str()).collect();
    ids.sort_unstable();
    ensure!(
        ids == ["held", "nested", "open", "parent"],
        "one sweep changed {ids:?}"
    );
    for (id, reason) in [
        ("parent", "expired"),
        ("open", "parent_expired"),
        ("held", "parent_expired"),
        ("nested", "parent_expired"),
    ] {
        let view = f.get(id, 2000);
        ensure!(view.state == "expired", "{id} is {}", view.state);
        ensure!(view.task.owner.is_none(), "{id} kept its claim");
        ensure!(
            view.task.work.sweep_reason.as_deref() == Some(reason),
            "{id} records {:?}",
            view.task.work.sweep_reason
        );
    }
    let held = f.get("held", 2000);
    ensure!(
        held.task.work.previous_owner == Some(actor("bob")),
        "retired claim not recorded as the previous owner"
    );
    let finished = f.get("finished", 2000);
    ensure!(
        finished.state == "completed",
        "completed child is {}",
        finished.state
    );
    let go = |now: u64| {
        f.coordinator
            .run_plan_at(
                Some((
                    &actor("carol"),
                    PlanCommand::Go {
                        request_id: None,
                        filter: ReadyFilter::default(),
                    },
                )),
                PlanAuthority::Agent,
                true,
                now,
            )
            .unwrap()
            .0
    };
    let selected = go(2000);
    ensure!(
        selected.tasks.is_empty(),
        "go selected {:?} under the expired parent",
        selected
            .tasks
            .iter()
            .map(|t| &t.task.spec.id)
            .collect::<Vec<_>>()
    );
    ensure!(
        selected.file_conflicts.is_empty(),
        "a retired claim still reports its files"
    );
    ensure!(f.ready(2000).is_empty(), "ready listed retired work");
    ensure!(
        f.op("carol", json!({"action":"claim","id":"open"}), 2000)
            .is_err(),
        "retired child is claimable"
    );
    ensure!(
        f.op(
            "bob",
            json!({"action":"heartbeat","id":"held","generation":1}),
            2000
        )
        .is_err(),
        "the owner of a retired child still heartbeats"
    );
    // A child decomposed under the expired parent afterwards is retired by the
    // next sweep, before any selection can hand it out.
    f.op(
        "planner",
        json!({"action":"decompose","parent":"parent","children":[task("late", json!({}))]}),
        2001,
    )
    .unwrap();
    let selected = go(2001);
    ensure!(
        selected.tasks.is_empty(),
        "go selected {:?} including a late child",
        selected
            .tasks
            .iter()
            .map(|t| &t.task.spec.id)
            .collect::<Vec<_>>()
    );
    let late = f.get("late", 2001);
    ensure!(late.state == "expired", "late child is {}", late.state);
    ensure!(
        late.task.work.sweep_reason.as_deref() == Some("parent_expired"),
        "late child records {:?}",
        late.task.work.sweep_reason
    );
    let before = f.frames().len();
    ensure!(f.sweep(2002).is_empty(), "second sweep changed tasks");
    ensure!(f.frames().len() == before, "second sweep wrote a frame");
    Ok(())
}

/// A lease that lapses under `on_lease_lapse: fail` ends the lapsed owner's
/// hold on the task, as a lapse under `release` does. Without `max_retries` or
/// `expires_at_ms` the task still has a way out: another actor can retry or
/// cancel it with its generation, and an editor can cascade it.
fn lapsed_failure_without_retries_is_not_stranded() -> Outcome {
    let f = Fixture::new();
    let policy = json!({"heartbeat_interval_ms":10,"on_lease_lapse":"fail"});
    for id in ["running", "claimed", "blocked"] {
        f.create(task(id, policy.clone()), 1000);
    }
    f.create(
        json!({"id":"after","title":"after","depends_on":["blocked"]}),
        1000,
    );
    f.op("alice", json!({"action":"go"}), 1000).unwrap();
    f.op("alice", json!({"action":"claim","id":"claimed"}), 1000)
        .unwrap();
    f.op("alice", json!({"action":"claim","id":"blocked"}), 1000)
        .unwrap();
    for (id, state) in [("running", "running"), ("claimed", "claimed")] {
        let view = f.get(id, 1029);
        ensure!(view.state == state, "{id} lapsed early: {}", view.state);
    }
    let view = f.get("running", 1030);
    ensure!(view.state == "failed", "state {} after lapse", view.state);
    ensure!(
        view.task.work.failure.as_deref() == Some("heartbeat_lapsed"),
        "failure reason missing"
    );
    ensure!(
        view.task.owner.is_none(),
        "the owner that stopped heartbeating still holds the failed task"
    );
    ensure!(
        view.task.work.previous_owner == Some(actor("alice")),
        "lapsed owner not recorded"
    );
    ensure!(
        f.op(
            "alice",
            json!({"action":"heartbeat","id":"running","generation":1}),
            1030
        )
        .is_err(),
        "lapsed owner still heartbeats"
    );
    ensure!(
        f.op(
            "bob",
            json!({"action":"retry","id":"running","generation":7}),
            1031
        )
        .is_err(),
        "retry accepted a stale generation"
    );
    f.op(
        "bob",
        json!({"action":"retry","id":"running","generation":1}),
        1031,
    )
    .map_err(|e| format!("another actor's retry was refused: {e}"))?;
    let view = f.get("running", 1031);
    ensure!(
        view.state == "ready",
        "state {} after another actor's retry",
        view.state
    );
    ensure!(view.task.work.retries == 1, "retry not counted");
    ensure!(
        view.task.work.previous_owner == Some(actor("alice")),
        "retry lost the lapsed owner"
    );
    ensure!(
        f.op("carol", json!({"action":"claim","id":"running"}), 1031)
            .is_ok(),
        "retried task not claimable by a third actor"
    );
    f.op(
        "bob",
        json!({"action":"cancel","id":"claimed","generation":1}),
        1031,
    )
    .map_err(|e| format!("another actor's cancel was refused: {e}"))?;
    let claimed = f.get("claimed", 1031);
    ensure!(
        claimed.state == "cancelled",
        "cancel left {}",
        claimed.state
    );
    ensure!(
        f.get("after", 1030).state == "blocked",
        "dependant not blocked by the lapsed task"
    );
    let cascade = |now: u64| {
        f.coordinator
            .run_plan_at(
                Some((
                    &actor("editor"),
                    PlanCommand::CancelCascade {
                        id: "blocked".into(),
                    },
                )),
                PlanAuthority::Editor,
                false,
                now,
            )
            .map(|(view, _)| view.tasks)
    };
    let cascaded = cascade(1032).map_err(|e| format!("cascade refused: {e}"))?;
    let mut states: Vec<_> = cascaded
        .iter()
        .map(|t| (t.task.spec.id.as_str(), t.state))
        .collect();
    states.sort_unstable();
    ensure!(
        states == [("after", "cancelled"), ("blocked", "cancelled")],
        "cascade produced {states:?}"
    );
    Ok(())
}

const SCENARIOS: [Scenario; 11] = [
    ("retry delay", retry_waits_for_its_delay),
    (
        "heartbeat lapse",
        claimed_task_released_when_heartbeats_stop,
    ),
    ("lapse policy", running_task_fails_on_lapse_by_policy),
    ("claim ttl", claim_ttl_lapses_despite_heartbeats),
    ("expiry", expired_tasks_and_claims_are_collected),
    ("idempotent", resweep_at_the_same_clock_changes_nothing),
    (
        "crash replay",
        crash_before_the_sweep_frame_replays_identically,
    ),
    ("daemon", daemon_maintenance_applies_expiry),
    ("expired child", expired_child_fails_its_parent),
    (
        "expired parent",
        expired_parent_retires_its_open_descendants,
    ),
    (
        "lapsed failure",
        lapsed_failure_without_retries_is_not_stranded,
    ),
];

#[test]
fn failed_task_with_retry_delay_becomes_ready_only_when_due() {
    retry_waits_for_its_delay().unwrap();
}

#[test]
fn claimed_task_whose_owner_stops_heartbeating_is_released_with_a_reason() {
    claimed_task_released_when_heartbeats_stop().unwrap();
}

#[test]
fn lapsed_running_task_fails_when_its_policy_says_fail() {
    running_task_fails_on_lapse_by_policy().unwrap();
}

#[test]
fn claim_ttl_expires_a_claim_even_while_it_heartbeats() {
    claim_ttl_lapses_despite_heartbeats().unwrap();
}

#[test]
fn expired_tasks_and_their_claims_are_collected() {
    expired_tasks_and_claims_are_collected().unwrap();
}

#[test]
fn second_sweep_at_the_same_clock_is_a_no_op() {
    resweep_at_the_same_clock_changes_nothing().unwrap();
}

#[test]
fn crash_between_sweep_and_write_replays_to_the_same_journal() {
    crash_before_the_sweep_frame_replays_identically().unwrap();
}

#[test]
fn expired_child_fails_its_parent_and_blocks_its_dependants() {
    expired_child_fails_its_parent().unwrap();
}

#[test]
fn service_maintenance_loop_runs_the_sweep() {
    daemon_maintenance_applies_expiry().unwrap();
}

#[test]
fn expired_parent_retires_its_open_descendants_so_go_hands_out_none() {
    expired_parent_retires_its_open_descendants().unwrap();
}

#[test]
fn lapsed_fail_policy_task_without_retries_or_expiry_is_not_stranded() {
    lapsed_failure_without_retries_is_not_stranded().unwrap();
}

#[test]
fn negative_control_every_scenario_fails_without_the_sweeper() {
    SWEEP_OFF.with(|off| off.set(true));
    let passed: Vec<_> = SCENARIOS
        .iter()
        .filter(|(_, scenario)| scenario().is_ok())
        .map(|(name, _)| *name)
        .collect();
    SWEEP_OFF.with(|off| off.set(false));
    assert!(passed.is_empty(), "passed without the sweeper: {passed:?}");
}

#[test]
fn schema_seven_running_task_reopens_and_lapses() {
    let f = Fixture::new();
    {
        let (_lock, mut log) = f.coordinator.open_scoped_log("plan-graph-v1.log").unwrap();
        let old = json!({"schema":7,"scope":scope(),"tasks":[{
            "spec":{"id":"old","title":"old","depends_on":[],
                    "recovery":{"heartbeat_interval_ms":10}},
            "parent":null,"owner":actor("alice"),"completed":false,
            "work":{"phase":"running","generation":1,"heartbeat_ms":1000,
                    "started_ms":1000,"order":0}
        }]});
        log.append(&wirefold::serde_bridge::to_msgpack(&old).unwrap())
            .unwrap();
        log.sync().unwrap();
    }
    assert_eq!(f.get("old", 1029).state, "running");
    let swept = f.sweep(1030);
    assert_eq!(swept.len(), 1);
    assert_eq!(swept[0].state, "ready");
    assert_eq!(
        swept[0].task.work.sweep_reason.as_deref(),
        Some("heartbeat_lapsed")
    );
    assert_eq!(f.frames().last().unwrap().schema, TASK_SCHEMA);
}
