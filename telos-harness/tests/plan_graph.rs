#![cfg(feature = "plan-graph")]

use serde_json::{json, Value};
use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::Barrier;

fn call(dir: &Path, tenant: &str, agent: &str, op: Value) -> Value {
    let input = json!({
        "command":"task_graph", "scope":{"tenant":tenant,"repo":"repo"},
        "actor":{"task":"plan-test","agent":agent}, "state_dir":"plan-state","op":op
    });
    let mut child = Command::new(env!("CARGO_BIN_EXE_telos-workspace"))
        .current_dir(dir)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(input.to_string().as_bytes())
        .unwrap();
    let out = child.wait_with_output().unwrap();
    let reply: Value =
        serde_json::from_slice(&out.stdout).expect("JSON response from the ordinary Telos caller");
    assert_eq!(out.status.success(), reply["ok"] == true, "{reply}");
    reply
}

fn spec(id: &str, deps: &[&str]) -> Value {
    json!({"id":id,"title":id,"depends_on":deps})
}

#[test]
fn nested_claim_checks_every_dependency_and_has_one_durable_winner() {
    let state = tempfile::tempdir().unwrap();
    let run = |actor: &str, op: Value| call(state.path(), "team", actor, op);
    for name in ["root-gate", "middle-gate", "leaf-gate"] {
        assert_eq!(
            run("planner", json!({"action":"create","task":spec(name,&[])}))["ok"],
            true
        );
    }
    assert_eq!(
        run(
            "planner",
            json!({"action":"create","task":spec("root",&["root-gate"])})
        )["ok"],
        true
    );
    for (parent, child, gate) in [
        ("root", "middle", "middle-gate"),
        ("middle", "leaf", "leaf-gate"),
    ] {
        let req = json!({"action":"decompose","parent":parent,"children":[spec(child,&[gate])]});
        assert_eq!(
            run("planner", req.clone()),
            run("planner", req),
            "retry of decomposition"
        );
    }
    let claim = json!({"action":"claim","id":"leaf"});
    for (gate, remaining) in [("leaf-gate", 3), ("middle-gate", 2), ("root-gate", 1)] {
        let view = run("reader", json!({"action":"get","id":"leaf"}));
        assert_eq!(view["result"][0]["state"], "blocked");
        assert_eq!(
            view["result"][0]["blocked_by"].as_array().unwrap().len(),
            remaining
        );
        let refused = run("early", claim.clone());
        assert_eq!(refused["ok"], false);
        assert!(refused["error"].as_str().unwrap().contains(gate));
        assert_eq!(
            run("owner", json!({"action":"claim","id":gate}))["ok"],
            true
        );
        assert_eq!(
            run("other", json!({"action":"complete","id":gate}))["ok"],
            false
        );
        assert_eq!(
            run("owner", json!({"action":"complete","id":gate}))["ok"],
            true
        );
    }
    assert_eq!(
        run("reader", json!({"action":"get","id":"leaf"}))["result"][0]["state"],
        "ready"
    );
    let barrier = Barrier::new(2);
    let replies = std::thread::scope(|s| {
        let request = |actor| {
            barrier.wait();
            (actor, run(actor, claim.clone()))
        };
        let first = s.spawn(move || request("one"));
        let second = s.spawn(move || request("two"));
        [first.join().unwrap(), second.join().unwrap()]
    });
    let winners: Vec<_> = replies.iter().filter(|(_, r)| r["ok"] == true).collect();
    assert_eq!(winners.len(), 1, "{replies:?}");
    let (winner, _) = winners[0];
    let (other, refused) = replies.iter().find(|(actor, _)| actor != winner).unwrap();
    assert!(refused["error"]
        .as_str()
        .unwrap()
        .contains("already claimed"));
    // Each caller exits. Reopen the iotaDB log in an independent process.
    let reopened = run("reader", json!({"action":"get","id":"leaf"}));
    assert_eq!(reopened["result"][0]["task"]["owner"]["agent"], *winner);
    assert_eq!(reopened["result"][0]["state"], "claimed");
    assert_eq!(run(other, claim.clone())["ok"], false);
    assert_eq!(run(winner, claim)["result"], reopened["result"]);
    println!(
        "two independent claims: winner={winner}, refused={other}, reopened owner={}",
        reopened["result"][0]["task"]["owner"]["agent"]
    );
    assert_eq!(
        call(
            state.path(),
            "other-team",
            "reader",
            json!({"action":"get","id":"leaf"})
        )["ok"],
        false
    );
}

#[test]
fn failed_decompositions_install_no_children() {
    let state = tempfile::tempdir().unwrap();
    let run = |x| call(state.path(), "team", "planner", x);
    assert_eq!(
        run(json!({"action":"create","task":spec("parent",&[])}))["ok"],
        true
    );
    for children in [
        vec![spec("a", &["b"]), spec("b", &["a"])],
        vec![spec("a", &[]), spec("b", &["missing"])],
    ] {
        assert_eq!(
            run(json!({"action":"decompose","parent":"parent","children":children}))["ok"],
            false
        );
        assert_eq!(run(json!({"action":"get","id":"a"}))["ok"], false);
    }
    let accepted = run(
        json!({"action":"decompose","parent":"parent","children":[spec("a",&["b"]),spec("b",&[])]}),
    );
    assert_eq!(accepted["result"][0]["state"], "blocked");
    assert_eq!(accepted["result"][1]["state"], "ready");
}

#[test]
fn filtered_work_races_transitions_and_completion_replay() {
    let dir = tempfile::tempdir().unwrap();
    let run = |who: &str, op: Value| call(dir.path(), "tenant", who, op);
    let ok = |res: Value| {
        assert_eq!(res["ok"], true, "{res}");
        res["result"].clone()
    };
    let rejected = |res: Value| assert_eq!(res["ok"], false, "{res}");
    for task in [
        json!({"id":"gate","title":"gate","kind":"admin"}),
        json!({"id":"root","title":"root","depends_on":["gate"]}),
        json!({"id":"late","title":"late","priority":1,"kind":"test","tags":["blue"]}),
    ] {
        ok(run("alice", json!({"action":"create","task":task})));
    }
    ok(run(
        "alice",
        json!({"action":"decompose","parent":"root","children":[{"id":"inner","title":"inner"}]}),
    ));
    ok(run(
        "alice",
        json!({"action":"decompose","parent":"inner","children":[
            {"id":"first","title":"first","priority":9,"kind":"test","tags":["blue"]},
            {"id":"second","title":"second","priority":9,"kind":"test","tags":["blue","green"],"depends_on":["first"]}
        ]}),
    ));
    let filter = json!({"parent":"inner","kind":"test","tags":["blue"]});
    assert_eq!(
        ok(run("alice", json!({"action":"go","filter":filter}))),
        json!([])
    );
    ok(run("alice", json!({"action":"claim","id":"gate"})));
    ok(run("alice", json!({"action":"complete","id":"gate"})));
    let ready = ok(run(
        "alice",
        json!({"action":"ready","filter":{"kind":"test","tags":["blue"]}}),
    ));
    assert_eq!(ready[0]["task"]["spec"]["id"], "first");
    assert_eq!(ready[1]["task"]["spec"]["id"], "late");
    assert_eq!(
        ok(run("alice", json!({"action":"next","filter":filter})))[0]["state"],
        "ready"
    );
    let barrier = Barrier::new(2);
    let (a, b) = std::thread::scope(|threads| {
        let h = threads.spawn(|| {
            barrier.wait();
            ok(run(
                "alice",
                json!({"action":"next","claim":true,"filter":filter}),
            ))
        });
        barrier.wait();
        let other = ok(run("bob", json!({"action":"go","filter":filter})));
        (h.join().unwrap(), other)
    });
    let (winner, other) = match (a.as_array().unwrap().len(), b.as_array().unwrap().len()) {
        (1, 0) => ("alice", "bob"),
        (0, 1) => ("bob", "alice"),
        bad => panic!("double assignment or lost assignment: {bad:?}"),
    };
    let op = |who, action| run(who, json!({"action":action,"id":"first"}));
    rejected(op(other, "heartbeat"));
    ok(op(winner, "start"));
    assert!(ok(op(winner, "heartbeat"))[0]["task"]["work"]["heartbeat_ms"].is_u64());
    rejected(run(
        winner,
        json!({"action":"progress","id":"first","percent":101}),
    ));
    ok(run(
        winner,
        json!({"action":"progress","id":"first","percent":37,"note":"verified"}),
    ));
    let paused = ok(op(winner, "pause"));
    assert_eq!(paused[0]["state"], "ready");
    assert_eq!(paused[0]["task"]["work"]["progress"], 37);
    assert_eq!(paused[0]["task"]["work"]["previous_owner"]["agent"], winner);
    ok(run(other, json!({"action":"go","filter":filter})));
    rejected(op(winner, "cancel"));
    let failed = ok(run(
        other,
        json!({"action":"fail","id":"first","reason":"fixture failure","generation":2}),
    ));
    assert_eq!(failed[0]["state"], "failed");
    assert_eq!(
        ok(run(winner, json!({"action":"go","filter":filter}))),
        json!([])
    );
    rejected(op(winner, "retry"));
    assert_eq!(
        ok(run(
            other,
            json!({"action":"retry","id":"first","generation":2})
        ))[0]["task"]["work"]["retries"],
        1
    );
    ok(run(winner, json!({"action":"go","filter":filter})));
    let finish = json!({"action":"complete_next","id":"first","generation":3,"filter":{"kind":"test","tags":["blue"]}});
    let handoff = ok(run(winner, finish.clone()));
    assert_eq!(handoff[0]["state"], "completed");
    assert_eq!(handoff[1]["task"]["spec"]["id"], "second");
    assert_eq!(handoff[1]["state"], "running");
    assert_eq!(ok(run(winner, finish.clone())), handoff);
    rejected(run(other, finish));
    assert_eq!(
        ok(run(winner, json!({"action":"get","id":"late"})))[0]["state"],
        "ready"
    );
    assert_eq!(
        ok(run(winner, json!({"action":"cancel","id":"second"})))[0]["state"],
        "cancelled"
    );
    rejected(run(winner, json!({"action":"complete","id":"second"})));
    println!("independent process winner {winner}, pause/retry restored readiness, completion safely replayed with the same successor");
}

#[test]
fn lost_selection_response_replays_after_restart_without_assigning_more_work() {
    let d = tempfile::tempdir().unwrap();
    let run = |actor, cmd| call(d.path(), "tenant", actor, cmd);
    for id in ["one", "two", "three"] {
        assert_eq!(
            run("admin", json!({"action":"create","task":spec(id,&[])}))["ok"],
            true
        );
    }
    let go = json!({"action":"go","request_id":"r-1"});
    let selected = run("alice", go.clone());
    assert_eq!(selected["result"][0]["task"]["spec"]["id"], "one");
    assert_eq!(run("alice", go.clone()), selected);
    assert_eq!(
        run(
            "alice",
            json!({"action":"go","filter":{"kind":"other"},"request_id":"r-1"})
        )["ok"],
        false
    );
    assert_eq!(run("bob", go)["result"][0]["task"]["spec"]["id"], "two");
    assert_eq!(
        run("alice", json!({"action":"ready"}))["result"][0]["task"]["spec"]["id"],
        "three"
    );
}

#[test]
fn sweep_action_expires_due_work_through_the_adapter_clock() {
    let d = tempfile::tempdir().unwrap();
    let run = |actor, cmd| call(d.path(), "tenant", actor, cmd);
    let past = json!({"id":"stale","title":"stale","recovery":{"expires_at_ms":1}});
    assert_eq!(
        run("admin", json!({"action":"create","task":past}))["ok"],
        true
    );
    let swept = run("admin", json!({"action":"sweep"}));
    assert_eq!(swept["result"][0]["task"]["spec"]["id"], "stale", "{swept}");
    assert_eq!(swept["result"][0]["state"], "expired");
    assert_eq!(
        swept["result"][0]["task"]["work"]["sweep_reason"],
        "expired"
    );
    assert_eq!(run("admin", json!({"action":"sweep"}))["result"], json!([]));
    // The JSON adapter supplies the clock; a caller cannot pass one.
    assert_eq!(
        run("admin", json!({"action":"sweep","now_ms":9}))["ok"],
        false
    );
}
