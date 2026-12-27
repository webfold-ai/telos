use std::sync::{Arc, Barrier};
use telos_harness::workspace::*;
const SOURCE: &str = "fn shared() -> u8 { 1 }\nfn alpha() -> u8 { shared() + 2 }\nfn beta() -> u8 { shared() + 3 }\n";
fn actor(n: &str) -> Actor {
    Actor {
        task: format!("task-{n}"),
        agent: format!("agent-{n}"),
    }
}
fn ids(s: &str) -> Vec<String> {
    vec![format!("lib.rs::{s}")]
}
fn fixture() -> (tempfile::TempDir, Coordinator) {
    let base = std::env::var_os("TELOS_TEST_TMPDIR")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| {
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../.cache/workspace139/tmp")
        });
    std::fs::create_dir_all(&base).unwrap();
    let d = tempfile::tempdir_in(base).unwrap();
    std::fs::write(d.path().join("lib.rs"), SOURCE).unwrap();
    let c = Coordinator::new(
        d.path().join("state"),
        Scope {
            tenant: "fixture".into(),
            repo: "fixture/repo".into(),
        },
    )
    .unwrap();
    c.index_rust(d.path(), "lib.rs", 100).unwrap();
    (d, c)
}
#[test]
fn durable_same_symbol_queue_and_restart_release() {
    let (d, c) = fixture();
    let a = c.claim(actor("a"), &ids("alpha"), &[], 60, 100).unwrap();
    let b = c.claim(actor("b"), &ids("alpha"), &[], 60, 100).unwrap();
    assert_eq!(a.admission, Admission::Active);
    assert_eq!(b.admission, Admission::Queued { position: 1 });
    drop(c);
    let c = Coordinator::new(
        d.path().join("state"),
        Scope {
            tenant: "fixture".into(),
            repo: "fixture/repo".into(),
        },
    )
    .unwrap();
    assert_eq!(c.status(101).unwrap().tickets[1].admission, b.admission);
    assert!(c
        .edit(
            &actor("b"),
            b.id,
            d.path(),
            "lib.rs",
            "shared() + 2",
            "shared() + 4",
            101
        )
        .is_err());
    c.release(&actor("a"), a.id, 101).unwrap();
    assert_eq!(
        c.status(101).unwrap().tickets[1].admission,
        Admission::Active
    );
    c.edit(
        &actor("b"),
        b.id,
        d.path(),
        "lib.rs",
        "shared() + 2",
        "shared() + 4",
        101,
    )
    .unwrap();
}
#[test]
fn claim_request_replay_survives_restart_without_renewing_or_reacquiring() {
    let (d, c) = fixture();
    // Schema 1 records without claim_requests remain readable.
    assert_eq!(c.status(100).unwrap().schema, 1);
    let a = c
        .claim_with_request(actor("a"), &ids("alpha"), &[], 60, Some("claim-1"), 100)
        .unwrap();
    let c = Coordinator::new(d.path().join("state"), c.status(100).unwrap().scope).unwrap();
    let before = c.status(101).unwrap();
    assert_eq!(before.schema, 2);
    assert_eq!(before.claim_requests.len(), 1);
    assert_eq!(
        c.claim_with_request(actor("a"), &ids("alpha"), &[], 60, Some("claim-1"), 101)
            .unwrap(),
        a
    );
    assert_eq!(c.status(101).unwrap().revision, before.revision);
    c.heartbeat(&actor("a"), a.id, 30, 101).unwrap();
    let renewed = c
        .claim_with_request(actor("a"), &ids("alpha"), &[], 60, Some("claim-1"), 102)
        .unwrap();
    assert_eq!(renewed.expires, 131);
    assert_eq!(renewed.ttl, 30);
    c.release(&actor("a"), a.id, 103).unwrap();
    assert_eq!(
        c.claim_with_request(actor("a"), &ids("alpha"), &[], 60, Some("claim-1"), 104)
            .unwrap()
            .admission,
        Admission::Released
    );
    let fresh = c
        .claim_with_request(actor("a"), &ids("alpha"), &[], 60, Some("claim-2"), 104)
        .unwrap();
    assert_ne!(fresh.id, a.id);
    assert_eq!(fresh.admission, Admission::Active);
    let expired = c
        .claim_with_request(actor("a"), &ids("alpha"), &[], 60, Some("claim-2"), 165)
        .unwrap();
    assert_eq!(expired.id, fresh.id);
    assert_eq!(expired.admission, Admission::Expired);
    assert_eq!(c.status(165).unwrap().tickets.len(), 2);
}
#[test]
fn claim_request_binds_actor_scope_and_exact_inputs() {
    let (d, c) = fixture();
    let a = c
        .claim_with_request(actor("a"), &ids("alpha"), &[], 60, Some("request"), 100)
        .unwrap();
    for (writes, reads, ttl) in [
        (ids("beta"), vec![], 60),
        (ids("alpha"), ids("beta"), 60),
        (ids("alpha"), vec![], 61),
    ] {
        assert!(c
            .claim_with_request(actor("a"), &writes, &reads, ttl, Some("request"), 100)
            .is_err());
    }
    for id in ["", " "] {
        assert!(c
            .claim_with_request(actor("a"), &ids("alpha"), &[], 60, Some(id), 100)
            .is_err());
    }
    let b = c
        .claim_with_request(actor("b"), &ids("alpha"), &[], 60, Some("request"), 100)
        .unwrap();
    assert_ne!(b.id, a.id);
    assert_eq!(b.admission, Admission::Queued { position: 1 });
    let mut same_task = actor("a");
    same_task.agent = "another-agent".into();
    let other = c
        .claim_with_request(same_task, &ids("beta"), &[], 60, Some("request"), 100)
        .unwrap();
    assert_ne!(other.id, a.id);
    let scope = Scope {
        tenant: "another-tenant".into(),
        repo: "fixture/repo".into(),
    };
    let isolated = Coordinator::new(d.path().join("state"), scope).unwrap();
    isolated.index_rust(d.path(), "lib.rs", 100).unwrap();
    assert_eq!(
        isolated
            .claim_with_request(actor("a"), &ids("alpha"), &[], 60, Some("request"), 100)
            .unwrap()
            .admission,
        Admission::Active
    );
    // Legacy callers deliberately still create distinct tickets.
    let legacy = c.claim(actor("a"), &ids("alpha"), &[], 60, 100).unwrap();
    assert_ne!(legacy.id, a.id);
    assert_eq!(c.status(100).unwrap().claim_requests.len(), 3);
}
#[test]
fn disjoint_writes_and_shared_dependency_reads_succeed() {
    let (d, c) = fixture();
    let a = c.claim(actor("a"), &ids("alpha"), &[], 60, 100).unwrap();
    let b = c.claim(actor("b"), &ids("beta"), &[], 60, 100).unwrap();
    assert_eq!(b.admission, Admission::Active);
    assert!(a
        .claims
        .iter()
        .any(|x| x.symbol == "lib.rs::shared" && x.mode == Mode::Read));
    c.edit(
        &actor("a"),
        a.id,
        d.path(),
        "lib.rs",
        "shared() + 2",
        "shared() + 200",
        101,
    )
    .unwrap();
    c.edit(
        &actor("b"),
        b.id,
        d.path(),
        "lib.rs",
        "shared() + 3",
        "shared() + 300",
        101,
    )
    .unwrap();
    assert!(std::fs::read_to_string(d.path().join("lib.rs"))
        .unwrap()
        .contains("shared() + 300"));
    let blocked = c.claim(actor("c"), &ids("shared"), &[], 60, 101).unwrap();
    assert_eq!(blocked.admission, Admission::Queued { position: 1 });
}
#[test]
fn expiry_promotes_after_restart_and_old_ticket_cannot_write() {
    let (d, c) = fixture();
    let a = c.claim(actor("a"), &ids("alpha"), &[], 2, 100).unwrap();
    let b = c.claim(actor("b"), &ids("alpha"), &[], 60, 100).unwrap();
    let c = Coordinator::new(d.path().join("state"), c.status(100).unwrap().scope).unwrap();
    let s = c.gc(103).unwrap();
    assert_eq!(s.tickets[0].admission, Admission::Expired);
    assert_eq!(s.tickets[1].admission, Admission::Active);
    assert!(c.heartbeat(&actor("a"), a.id, 60, 103).is_err());
    assert!(c
        .edit(
            &actor("a"),
            a.id,
            d.path(),
            "lib.rs",
            "shared() + 2",
            "shared() + 5",
            103
        )
        .is_err());
    c.edit(
        &actor("b"),
        b.id,
        d.path(),
        "lib.rs",
        "shared() + 2",
        "shared() + 5",
        103,
    )
    .unwrap();
}
#[test]
fn fifo_prevents_readers_bypassing_waiting_writer() {
    let (_d, c) = fixture();
    let a = c.claim(actor("a"), &[], &ids("alpha"), 60, 100).unwrap();
    let b = c.claim(actor("b"), &ids("alpha"), &[], 60, 100).unwrap();
    let late = c.claim(actor("c"), &[], &ids("alpha"), 60, 100).unwrap();
    assert_eq!(late.admission, Admission::Queued { position: 2 });
    c.release(&actor("a"), a.id, 101).unwrap();
    assert_eq!(
        c.status(101).unwrap().tickets[1].admission,
        Admission::Active
    );
    c.release(&actor("b"), b.id, 101).unwrap();
    assert_eq!(
        c.status(101).unwrap().tickets[2].admission,
        Admission::Active
    );
}
#[test]
fn actor_scope_and_heartbeat_are_fenced() {
    let (d, c) = fixture();
    let t = c.claim(actor("a"), &ids("alpha"), &[], 2, 100).unwrap();
    assert!(c.release(&actor("b"), t.id, 100).is_err());
    assert!(c.heartbeat(&actor("b"), t.id, 60, 100).is_err());
    c.heartbeat(&actor("a"), t.id, 60, 101).unwrap();
    assert_eq!(
        c.status(103).unwrap().tickets[0].admission,
        Admission::Active
    );
    assert!(c
        .edit(
            &actor("b"),
            t.id,
            d.path(),
            "lib.rs",
            "shared() + 2",
            "5",
            103
        )
        .is_err());
    assert!(c
        .edit(
            &actor("a"),
            t.id,
            d.path(),
            "lib.rs",
            "shared() + 3",
            "5",
            103
        )
        .is_err());
}
#[test]
fn file_wide_authority_and_stale_index_fail_closed() {
    let (d, c) = fixture();
    let t = c.claim(actor("a"), &ids("alpha"), &[], 60, 100).unwrap();
    assert!(c.authorize_file(&actor("a"), "lib.rs", 100).is_err());
    std::fs::write(d.path().join("lib.rs"), SOURCE.replace("+ 2", "+ 77")).unwrap();
    assert!(c
        .edit(
            &actor("a"),
            t.id,
            d.path(),
            "lib.rs",
            "shared() + 77",
            "5",
            101
        )
        .is_err());
    assert!(c.index_rust(d.path(), "lib.rs", 101).is_err());
    c.release(&actor("a"), t.id, 101).unwrap();
    c.index_rust(d.path(), "lib.rs", 101).unwrap();
    c.claim(actor("a"), &ids("*"), &[], 60, 101).unwrap();
    c.authorize_file(&actor("a"), "lib.rs", 101).unwrap();
    assert!(matches!(
        c.claim(actor("b"), &ids("beta"), &[], 60, 101)
            .unwrap()
            .admission,
        Admission::Queued { .. }
    ));
}
#[test]
fn snapshot_intent_is_serialized_and_recovers_without_clearing_unknown_result() {
    let (d, c) = fixture();
    let t = c.claim(actor("a"), &ids("alpha"), &[], 60, 100).unwrap();
    let op = SnapshotOperation::Merge {
        source_ref: "child@1".into(),
    };
    assert!(c
        .prepare_snapshot(
            actor("a"),
            "finish-1".into(),
            "main@1".into(),
            "authorized-mount".into(),
            op.clone(),
            101
        )
        .is_err());
    c.release(&actor("a"), t.id, 101).unwrap();
    let request = c
        .prepare_snapshot(
            actor("a"),
            "finish-1".into(),
            "main@1".into(),
            "authorized-mount".into(),
            op.clone(),
            101,
        )
        .unwrap();
    let c = Coordinator::new(d.path().join("state"), request.scope.clone()).unwrap();
    assert_eq!(c.status(102).unwrap().pending, Some(request.clone()));
    assert_eq!(
        c.prepare_snapshot(
            actor("a"),
            "finish-1".into(),
            "main@1".into(),
            "authorized-mount".into(),
            op,
            102
        )
        .unwrap(),
        request
    );
    assert!(c.claim(actor("b"), &ids("alpha"), &[], 60, 102).is_err());
    let mut forged = request.clone();
    forged.fencing_revision += 1;
    assert!(c.complete_snapshot(&forged, "main@2", 102).is_err());
    assert!(c.complete_snapshot(&request, "", 102).is_err());
    c.complete_snapshot(&request, "main@2", 102).unwrap();
    assert!(c.status(102).unwrap().files.is_empty());
}
#[test]
fn serialized_snapshot_adapter_recovers_durable_result_without_reapplying() {
    struct Backend {
        calls: usize,
        version: Option<String>,
    }
    impl SnapshotBackend for Backend {
        fn apply(&mut self, r: &SnapshotRequest) -> Result<String> {
            assert_eq!(r.mount_id, "authorized-mount");
            self.calls += 1;
            self.version = Some("native-version-2".into());
            Err(Error("response lost after AgentVFS durable commit".into()))
        }
        fn lookup(&mut self, _: &SnapshotRequest) -> Result<Option<String>> {
            Ok(self.version.clone())
        }
    }
    let (d, c) = fixture();
    let request = c
        .prepare_snapshot(
            actor("a"),
            "op-1".into(),
            "native-version-1".into(),
            "authorized-mount".into(),
            SnapshotOperation::Rewind {
                target_ref: "native-version-0".into(),
            },
            100,
        )
        .unwrap();
    let mut backend = Backend {
        calls: 0,
        version: None,
    };
    assert!(c.recover_snapshot(&mut backend, 100).is_err());
    assert!(c.dispatch_snapshot(&request, &mut backend, 100).is_err());
    let c = Coordinator::new(d.path().join("state"), request.scope.clone()).unwrap();
    assert_eq!(
        c.recover_snapshot(&mut backend, 101).unwrap(),
        Some("native-version-2".into())
    );
    assert_eq!(
        c.dispatch_snapshot(&request, &mut backend, 101).unwrap(),
        "native-version-2"
    );
    assert_eq!(backend.calls, 1);
    assert!(c.status(101).unwrap().pending.is_none());
    assert_eq!(
        c.status(101).unwrap().completed["op-1"].committed_ref,
        "native-version-2"
    );
}
#[test]
fn independent_writers_cannot_both_win() {
    let (_d, c) = fixture();
    let barrier = Arc::new(Barrier::new(3));
    let handles: Vec<_> = ["a", "b"]
        .into_iter()
        .map(|a| {
            let barrier = barrier.clone();
            let c = c.clone();
            std::thread::spawn(move || {
                barrier.wait();
                c.claim(actor(a), &ids("alpha"), &[], 60, 100).unwrap()
            })
        })
        .collect();
    barrier.wait();
    let results: Vec<_> = handles.into_iter().map(|h| h.join().unwrap()).collect();
    assert_eq!(
        results
            .iter()
            .filter(|t| t.admission == Admission::Active)
            .count(),
        1
    );
    assert_eq!(c.status(100).unwrap().tickets.len(), 2);
}
#[test]
fn watch_uses_durable_revision_and_clock_rollback_does_not_revive() {
    let (_d, c) = fixture();
    let rev = c.status(100).unwrap().revision;
    assert!(c.watch(rev, 100).unwrap().is_none());
    c.claim(actor("a"), &ids("alpha"), &[], 1, 100).unwrap();
    assert!(c.watch(rev, 100).unwrap().is_some());
    assert_eq!(c.gc(102).unwrap().tickets[0].admission, Admission::Expired);
    assert_eq!(c.gc(99).unwrap().tickets[0].admission, Admission::Expired);
}
fn request(d: &tempfile::TempDir, who: &str, command: serde_json::Value) -> serde_json::Value {
    let mut r = serde_json::json!({"state_dir":d.path().join("state"), "scope":{"tenant":"fixture","repo":"fixture/repo"},
        "actor":actor(who), "root":d.path()});
    r.as_object_mut()
        .unwrap()
        .extend(command.as_object().unwrap().clone());
    r
}
fn start_cli(request: serde_json::Value) -> std::process::Child {
    use std::io::Write;
    let mut child = std::process::Command::new(env!("CARGO_BIN_EXE_telos-workspace"))
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(request.to_string().as_bytes())
        .unwrap();
    child
}
fn cli(request: serde_json::Value) -> serde_json::Value {
    let output = start_cli(request).wait_with_output().unwrap();
    serde_json::from_slice(&output.stdout).unwrap()
}
#[test]
fn two_os_processes_arbitrate_and_normal_json_edit_honors_authority() {
    let (d, _c) = fixture();
    let command =
        serde_json::json!({"command":"claim","writes":["lib.rs::alpha"],"reads":[],"ttl":60});
    let children: Vec<_> = ["a", "b"]
        .into_iter()
        .map(|a| start_cli(request(&d, a, command.clone())))
        .collect();
    let tickets: Vec<serde_json::Value> = children
        .into_iter()
        .map(|child| {
            let output = child.wait_with_output().unwrap();
            assert!(output.status.success());
            serde_json::from_slice::<serde_json::Value>(&output.stdout).unwrap()["result"].clone()
        })
        .collect();
    assert_eq!(
        tickets
            .iter()
            .filter(|t| t["admission"]["state"] == "active")
            .count(),
        1
    );
    let winner = tickets
        .iter()
        .position(|t| t["admission"]["state"] == "active")
        .unwrap();
    let loser = 1 - winner;
    let names = ["a", "b"];
    let edit = |ticket: &serde_json::Value| serde_json::json!({"command":"edit","ticket":ticket["id"],"path":"lib.rs","old":"shared() + 2","new":"shared() + 9"});
    assert_eq!(
        cli(request(&d, names[loser], edit(&tickets[loser])))["ok"],
        false
    );
    assert_eq!(
        cli(request(&d, names[winner], edit(&tickets[winner])))["ok"],
        true
    );
    assert_eq!(
        cli(request(
            &d,
            names[winner],
            serde_json::json!({"command":"release","ticket":tickets[winner]["id"]})
        ))["ok"],
        true
    );
    let next = serde_json::json!({"command":"edit","ticket":tickets[loser]["id"],"path":"lib.rs","old":"shared() + 9","new":"shared() + 8"});
    assert_eq!(cli(request(&d, names[loser], next))["ok"], true);
}
#[test]
fn claim_request_two_process_retry_promotes_one_ticket_and_edits_without_orca() {
    let (d, c) = fixture();
    let command = serde_json::json!({"command":"claim","writes":["lib.rs::alpha"],
        "reads":[],"ttl":60,"request_id":"lost-response"});
    // Two independent clients retry the SAME actor/request concurrently.
    let children: Vec<_> = (0..2)
        .map(|_| start_cli(request(&d, "a", command.clone())))
        .collect();
    let tickets: Vec<serde_json::Value> = children
        .into_iter()
        .map(|child| {
            let output = child.wait_with_output().unwrap();
            assert!(output.status.success());
            serde_json::from_slice::<serde_json::Value>(&output.stdout).unwrap()["result"].clone()
        })
        .collect();
    assert_eq!(tickets[0], tickets[1]);
    assert_eq!(c.status(100).unwrap().tickets.len(), 1);
    let waiter = cli(request(&d, "b", command.clone()));
    assert_eq!(waiter["result"]["admission"]["state"], "queued");
    let before = std::fs::read(d.path().join("lib.rs")).unwrap();
    let edit = |ticket: &serde_json::Value, old: &str, new: &str| serde_json::json!({"command":"edit","ticket":ticket["id"],"path":"lib.rs","old":old,"new":new});
    assert_eq!(
        cli(request(
            &d,
            "b",
            edit(&waiter["result"], "shared() + 2", "shared() + 9")
        ))["ok"],
        false
    );
    assert_eq!(std::fs::read(d.path().join("lib.rs")).unwrap(), before);
    assert_eq!(
        cli(request(
            &d,
            "a",
            edit(&tickets[0], "shared() + 2", "shared() + 9")
        ))["ok"],
        true
    );
    assert_eq!(
        cli(request(
            &d,
            "a",
            serde_json::json!({"command":"release","ticket":tickets[0]["id"]})
        ))["ok"],
        true
    );
    let promoted = cli(request(&d, "b", command.clone()));
    assert_eq!(promoted["result"]["id"], waiter["result"]["id"]);
    assert_eq!(promoted["result"]["admission"]["state"], "active");
    assert_eq!(
        cli(request(
            &d,
            "b",
            edit(&promoted["result"], "shared() + 9", "shared() + 8")
        ))["ok"],
        true
    );
    assert_eq!(c.status(100).unwrap().tickets.len(), 2);
    assert!(std::fs::read_to_string(d.path().join("lib.rs"))
        .unwrap()
        .contains("shared() + 8"));
}
#[test]
fn interrupted_edit_is_fenced_and_recovers_old_or_committed_bytes() {
    let (d, c) = fixture();
    let a = c.claim(actor("a"), &ids("alpha"), &[], 60, 100).unwrap();
    // Deterministically fail after durable intent but before write/rename.
    let next_revision = c.status(100).unwrap().revision + 1;
    let obstruction = d.path().join(format!("lib.telos-edit-{next_revision}"));
    std::fs::write(&obstruction, "fixture obstruction").unwrap();
    assert!(c
        .edit(
            &actor("a"),
            a.id,
            d.path(),
            "lib.rs",
            "shared() + 2",
            "shared() + 9",
            100
        )
        .is_err());
    assert!(c.status(100).unwrap().pending_edit.is_some());
    assert!(c.claim(actor("b"), &ids("beta"), &[], 60, 100).is_err());
    assert!(c
        .edit(
            &actor("a"),
            a.id,
            d.path(),
            "lib.rs",
            "shared() + 2",
            "shared() + 9",
            100
        )
        .is_err());
    let c = Coordinator::new(d.path().join("state"), c.status(100).unwrap().scope).unwrap();
    c.recover_edit(d.path(), 100).unwrap();
    assert!(c.status(100).unwrap().pending_edit.is_none());
    // Same interrupted operation, now model the rename having committed.
    let rev = c.status(100).unwrap().revision + 1;
    std::fs::write(
        d.path().join(format!("lib.telos-edit-{rev}")),
        "fixture obstruction",
    )
    .unwrap();
    assert!(c
        .edit(
            &actor("a"),
            a.id,
            d.path(),
            "lib.rs",
            "shared() + 2",
            "shared() + 9",
            100
        )
        .is_err());
    std::fs::write(d.path().join("lib.rs"), "fn unknown() {}\n").unwrap();
    assert!(c.recover_edit(d.path(), 100).is_err());
    assert!(c.status(100).unwrap().pending_edit.is_some());
    std::fs::write(
        d.path().join("lib.rs"),
        SOURCE.replace("shared() + 2", "shared() + 9"),
    )
    .unwrap();
    c.recover_edit(d.path(), 100).unwrap();
    c.edit(
        &actor("a"),
        a.id,
        d.path(),
        "lib.rs",
        "shared() + 9",
        "shared() + 8",
        100,
    )
    .unwrap();
}
#[test]
fn torn_tail_recovers_durable_queue_without_two_winners() {
    use std::io::Write;
    let (d, c) = fixture();
    c.claim(actor("a"), &ids("alpha"), &[], 60, 100).unwrap();
    c.claim(actor("b"), &ids("alpha"), &[], 60, 100).unwrap();
    let scope_dir = std::fs::read_dir(d.path().join("state"))
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path();
    let log = scope_dir.join("coordination.log");
    let len = std::fs::metadata(&log).unwrap().len();
    let mut file = std::fs::OpenOptions::new().append(true).open(&log).unwrap();
    file.write_all(b"torn").unwrap();
    file.sync_all().unwrap();
    drop(file);
    let c = Coordinator::new(d.path().join("state"), c.status(100).unwrap().scope).unwrap();
    let s = c.status(100).unwrap();
    assert_eq!(
        s.tickets
            .iter()
            .filter(|t| t.admission == Admission::Active)
            .count(),
        1
    );
    assert_eq!(s.tickets[1].admission, Admission::Queued { position: 1 });
    assert_eq!(std::fs::metadata(log).unwrap().len(), len);
}
#[test]
fn guarded_reads_require_a_live_actor_ticket() {
    let (d, c) = fixture();
    let a = c.claim(actor("a"), &[], &ids("alpha"), 60, 100).unwrap();
    assert!(c
        .read(&actor("a"), a.id, d.path(), "lib.rs::alpha", 100)
        .unwrap()
        .contains("fn alpha"));
    assert!(c
        .read(&actor("b"), a.id, d.path(), "lib.rs::alpha", 100)
        .is_err());
    assert!(c
        .read(&actor("a"), a.id, d.path(), "lib.rs::beta", 100)
        .is_err());
    assert!(c
        .edit(
            &actor("a"),
            a.id,
            d.path(),
            "lib.rs",
            "shared() + 2",
            "shared() + 8",
            100
        )
        .is_err());
}
#[test]
fn file_wide_claims_include_cross_file_dependencies() {
    let (d, c) = fixture();
    std::fs::write(d.path().join("dep.rs"), "fn external() -> u8 { 1 }\n").unwrap();
    c.index_rust(d.path(), "dep.rs", 100).unwrap();
    std::fs::write(
        d.path().join("lib.rs"),
        SOURCE.replace("shared() + 2", "external() + 2"),
    )
    .unwrap();
    c.index_rust(d.path(), "lib.rs", 100).unwrap();
    let a = c.claim(actor("a"), &ids("*"), &[], 60, 100).unwrap();
    assert!(a
        .claims
        .iter()
        .any(|c| c.symbol == "dep.rs::external" && c.mode == Mode::Read));
    let b = c
        .claim(actor("b"), &["dep.rs::external".into()], &[], 60, 100)
        .unwrap();
    assert_eq!(b.admission, Admission::Queued { position: 1 });
}
#[test]
fn file_wide_replacement_preserves_utf8_bom_and_crlf_bytes() {
    let (d, c) = fixture();
    let original = format!("\u{feff}{}", SOURCE.replace('\n', "\r\n"));
    std::fs::write(d.path().join("lib.rs"), original.as_bytes()).unwrap();
    c.index_rust(d.path(), "lib.rs", 100).unwrap();
    let ticket = c.claim(actor("a"), &ids("*"), &[], 60, 100).unwrap();
    let updated = original.replace("shared() + 2", "shared() + 9");
    c.edit(
        &actor("a"),
        ticket.id,
        d.path(),
        "lib.rs",
        &original,
        &updated,
        100,
    )
    .unwrap();
    assert_eq!(
        std::fs::read(d.path().join("lib.rs")).unwrap(),
        updated.as_bytes()
    );
    assert!(updated.as_bytes().starts_with(&[0xef, 0xbb, 0xbf]));
    assert_eq!(updated.matches("\r\n").count(), 3);
}
#[test]
fn new_dependency_and_structural_edits_need_replanning() {
    let (d, c) = fixture();
    let a = c.claim(actor("a"), &ids("alpha"), &[], 60, 100).unwrap();
    assert!(c
        .edit(
            &actor("a"),
            a.id,
            d.path(),
            "lib.rs",
            "shared() + 2",
            "beta() + 2",
            100
        )
        .is_err());
    assert!(c
        .edit(
            &actor("a"),
            a.id,
            d.path(),
            "lib.rs",
            "fn alpha()",
            "fn renamed()",
            100
        )
        .is_err());
    assert_eq!(
        std::fs::read_to_string(d.path().join("lib.rs")).unwrap(),
        SOURCE
    );
}
#[test]
fn traversal_symlinks_invalid_rust_and_empty_claims_refused() {
    let (d, c) = fixture();
    assert!(c.index_rust(d.path(), "../lib.rs", 100).is_err());
    std::fs::write(d.path().join("bad.rs"), "fn {").unwrap();
    assert!(c.index_rust(d.path(), "bad.rs", 100).is_err());
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(d.path().join("lib.rs"), d.path().join("link.rs")).unwrap();
        assert!(c.index_rust(d.path(), "link.rs", 100).is_err());
    }
    assert!(c.claim(actor("a"), &[], &[], 60, 100).is_err());
    assert!(c.claim(actor("a"), &ids("missing"), &[], 60, 100).is_err());
    assert!(c.claim(actor("a"), &ids("alpha"), &[], 0, 100).is_err());
}
