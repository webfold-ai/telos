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
