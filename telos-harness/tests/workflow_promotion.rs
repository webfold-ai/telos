#![cfg(feature = "plan-graph")]

use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::fs;
use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::Barrier;
use telos_harness::workspace::plan_graph::{
    context::{ContextCommand, ContextKind},
    promotion::PromotionCommand,
    GraphQuery, GraphView, PlanAuthority,
};
use telos_harness::workspace::{Actor, Coordinator, Scope};

fn call(dir: &Path, command: &str, op: Value) -> Value {
    call_workspace(dir, "target", command, op)
}

fn call_workspace(dir: &Path, repo: &str, command: &str, op: Value) -> Value {
    let request = json!({
        "state_dir": dir.join("state"),
        "scope": {"tenant":"team","repo":repo},
        "actor": {"task":"workflow","agent":"operator"},
        "command": command,
        "op": op,
    });
    let mut child = Command::new(env!("CARGO_BIN_EXE_telos-workspace"))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(request.to_string().as_bytes())
        .unwrap();
    let output = child.wait_with_output().unwrap();
    let reply: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(reply["ok"], output.status.success(), "{reply}");
    reply
}

fn ok(reply: Value) -> Value {
    assert_eq!(reply["ok"], true, "{reply}");
    reply["result"].clone()
}

fn template(title: &str) -> Value {
    json!({"version":1,"tasks":[{"task":{"id":"digest","title":title}}]})
}

fn apply(request: &str, title: &str) -> Value {
    json!({"action":"apply","request_id":request,"template":template(title)})
}

fn coordinator(dir: &Path) -> Coordinator {
    Coordinator::new(
        dir.join("state"),
        Scope {
            tenant: "team".into(),
            repo: "target".into(),
        },
    )
    .unwrap()
}

fn actor() -> Actor {
    Actor {
        task: "workflow".into(),
        agent: "operator".into(),
    }
}

fn journal(dir: &Path) -> Vec<u8> {
    let scope = fs::read_dir(dir.join("state"))
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path();
    fs::read(scope.join("plan-graph-v1.log")).unwrap()
}

#[test]
fn preview_and_validation_are_read_only_and_binding_values_are_rejected() {
    let dir = tempfile::tempdir().unwrap();
    let promote = |op| call(dir.path(), "promotion", op);
    let mut source = template("Compute a digest");
    source["tasks"][0]["task"]["tags"] = json!(["env:REGION"]);
    let binding = json!({"name":"REGION","target":"TARGET_REGION"});
    for action in ["validate", "preview"] {
        let missing = promote(json!({"action":action,"template":source}));
        assert_eq!(missing["ok"], false, "{missing}");
        let with_value = promote(json!({
            "action":action,"template":source,"bindings":[{"name":"REGION","value":"example"}]
        }));
        assert_eq!(with_value["ok"], false, "{with_value}");
    }
    let validated = ok(promote(
        json!({"action":"validate","template":source,"bindings":[binding]}),
    ));
    let preview = ok(promote(
        json!({"action":"preview","template":source,"bindings":[binding]}),
    ));
    assert_eq!(validated["revision"], preview["revision"]);
    assert_eq!(preview["revision"].as_str().unwrap().len(), 64);
    assert_eq!(preview["state"], "create");
    assert!(ok(promote(json!({"action":"status"})))["revisions"]
        .as_array()
        .unwrap()
        .is_empty());
    assert!(!dir.path().join("state").exists());

    ok(call(
        dir.path(),
        "task_graph",
        json!({"action":"create","task":{"id":"local","title":"Local work"}}),
    ));
    let before = journal(dir.path());
    let target = ok(promote(
        json!({"action":"preview","template":source,"bindings":[binding]}),
    ));
    assert_eq!(target["kept"], json!(["local"]));
    assert_eq!(target["warnings"], json!(["W_PROMOTE_TARGET_ONLY"]));
    assert_eq!(journal(dir.path()), before);
    let refused = promote(json!({"action":"apply","request_id":"invalid","template":source}));
    assert_eq!(refused["ok"], false, "{refused}");
    assert_eq!(journal(dir.path()), before);
}

#[test]
fn selection_and_relative_revert_replay_after_a_later_selection_and_worker_completion() {
    let dir = tempfile::tempdir().unwrap();
    let promote = |op| ok(call(dir.path(), "promotion", op));
    let graph = |op| ok(call(dir.path(), "task_graph", op));
    let mut first = apply("one", "Compute digest");
    first["template"]["tasks"][0]["task"]["description"] = json!("earlier revision input");
    let mut second = apply("two", "Compute digest");
    second["template"]["tasks"][0]["task"]["description"] = json!("abc");
    let v1 = promote(first);
    let v2 = promote(second);
    assert_ne!(v1["revision"], v2["revision"]);

    let undo = json!({"action":"revert","request_id":"undo"});
    let undone = promote(undo.clone());
    assert_eq!(undone["revision"], v1["revision"]);
    let reselected =
        promote(json!({"action":"select","revision":v2["revision"],"request_id":"restore"}));
    assert_eq!(reselected["revision"], v2["revision"]);
    let replay = promote(undo);
    assert_eq!(replay["replayed"], true);
    assert_eq!(replay["revision"], undone["revision"]);
    assert_eq!(replay["sequence"], undone["sequence"]);
    let status = promote(json!({"action":"status"}));
    assert_eq!(status["selected"], v2["revision"]);
    let pinned = status["revisions"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["revision"] == status["selected"])
        .unwrap();
    let id = pinned["task_ids"][0].as_str().unwrap();
    let earlier = v1["task_ids"][0].as_str().unwrap();
    assert_ne!(id, earlier);

    let claimed = graph(json!({"action":"claim","id":id}));
    let generation = claimed[0]["task"]["work"]["generation"].as_u64().unwrap();
    graph(json!({"action":"start","id":id,"generation":generation}));
    let input = claimed[0]["task"]["spec"]["description"].as_str().unwrap();
    let digest = format!("{:x}", Sha256::digest(input.as_bytes()));
    graph(json!({"action":"complete","id":id,"generation":generation,"output":{"result":digest}}));
    let finished = graph(json!({"action":"get","id":id}));
    assert_eq!(finished[0]["state"], "completed");
    assert_eq!(
        finished[0]["task"]["work"]["completion"]["result"],
        "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
    );
    let old_task = graph(json!({"action":"get","id":earlier}));
    assert_eq!(old_task[0]["state"], "ready");
    assert!(old_task[0]["task"]["work"]["completion"].is_null());
    assert_eq!(
        old_task[0]["task"]["spec"]["description"],
        "earlier revision input"
    );
    assert_eq!(
        promote(json!({"action":"status"}))["selected"],
        v2["revision"]
    );
}

#[test]
fn simultaneous_retries_import_once_and_conflicting_requests_leave_the_graph_intact() {
    let dir = tempfile::tempdir().unwrap();
    let barrier = Barrier::new(2);
    let attempt = || {
        barrier.wait();
        ok(call(dir.path(), "promotion", apply("same", "Compute")))
    };
    let [one, two] = std::thread::scope(|s| {
        let one = s.spawn(attempt);
        let two = s.spawn(attempt);
        [one.join().unwrap(), two.join().unwrap()]
    });
    assert_ne!(one["replayed"], two["replayed"]);
    assert_eq!(one["sequence"], two["sequence"]);
    assert_eq!(one["task_ids"], two["task_ids"]);
    let before = journal(dir.path());
    let rejected = call(dir.path(), "promotion", apply("same", "Different"));
    assert_eq!(rejected["ok"], false, "{rejected}");
    assert_eq!(journal(dir.path()), before);
    let status = ok(call(dir.path(), "promotion", json!({"action":"status"})));
    assert_eq!(status["revisions"].as_array().unwrap().len(), 1);
    assert_eq!(status["selected"], one["revision"]);
}

#[test]
fn library_agent_can_preview_but_cannot_apply_select_or_revert() {
    let dir = tempfile::tempdir().unwrap();
    let coordinator = coordinator(dir.path());
    let actor = actor();
    let run = |op| {
        let command: PromotionCommand = serde_json::from_value(op).unwrap();
        coordinator.promote_workflow(&actor, command, PlanAuthority::Agent)
    };
    assert!(run(json!({"action":"preview","template":template("One")})).is_ok());
    assert!(run(apply("unapproved", "One")).is_err());
    assert!(!dir.path().join("state").exists());
    let first = ok(call(dir.path(), "promotion", apply("first", "One")));
    ok(call(dir.path(), "promotion", apply("second", "Two")));
    let before = journal(dir.path());
    assert!(
        run(json!({"action":"select","revision":first["revision"],"request_id":"pick"})).is_err()
    );
    assert!(run(json!({"action":"revert","request_id":"back"})).is_err());
    assert_eq!(journal(dir.path()), before);
}

#[test]
fn one_graph_event_contains_the_revision_tasks_and_portable_context() {
    let dir = tempfile::tempdir().unwrap();
    let coordinator = coordinator(dir.path());
    let mut source = template("Digest");
    source["context"] = json!([{
        "id":"note", "task":"digest", "kind":"note", "content":"Digest the sample"
    }]);
    let request = json!({"action":"apply","request_id":"import","template":source});
    let receipt = ok(call(dir.path(), "promotion", request.clone()));
    assert_eq!(ok(call(dir.path(), "promotion", request))["replayed"], true);

    let page = coordinator.plan_events(None, 10).unwrap();
    assert_eq!(page.events.len(), 1);
    let event = &page.events[0];
    assert_eq!(event.promotion.as_deref(), receipt["revision"].as_str());
    assert_eq!(event.tasks.len(), 1);
    assert!(event
        .tasks
        .contains(receipt["task_ids"][0].as_str().unwrap()));
    assert_eq!(event.context.len(), 1);
    assert!(event
        .context
        .contains(&format!("{}/note", receipt["prefix"].as_str().unwrap())));

    let GraphView::ExportTemplate { template: exported } = coordinator
        .query_plan(&actor(), GraphQuery::ExportTemplate)
        .unwrap()
    else {
        panic!("unexpected template export")
    };
    assert_eq!(exported.context.len(), 1);
    assert_eq!(exported.context[0].content, "Digest the sample");
}

#[test]
fn export_from_one_workspace_promotes_into_another_without_copying_execution_state() {
    let dir = tempfile::tempdir().unwrap();
    let source = |command: &str, op| call_workspace(dir.path(), "source", command, op);
    let target = |command: &str, op| call(dir.path(), command, op);
    let create = |id: &str, title: &str| json!({"action":"create","task":{"id":id,"title":title}});
    let get = |id: &str| json!({"action":"get","id":id});
    ok(source("task_graph", create("author-task", "Verify sample")));
    ok(source(
        "task_graph",
        json!({"action":"claim","id":"author-task"}),
    ));
    ok(target("task_graph", create("existing", "Local work")));
    let exported = ok(source("export_template", Value::Null));
    assert_eq!(exported["version"], 1);
    assert_eq!(exported["tasks"][0]["task"]["title"], "Verify sample");
    let preview = ok(target(
        "promotion",
        json!({"action":"preview","template":exported}),
    ));
    assert_eq!(preview["kept"], json!(["existing"]));
    let receipt = ok(target(
        "promotion",
        json!({"action":"apply","request_id":"copy","template":exported}),
    ));
    assert_eq!(receipt["revision"], preview["revision"]);
    let pinned = receipt["task_ids"][0].as_str().unwrap();
    let copy = ok(target("task_graph", get(pinned)));
    assert_eq!(copy[0]["task"]["spec"]["title"], "Verify sample");
    assert_eq!(copy[0]["state"], "ready");
    assert_eq!(
        ok(source("task_graph", get("author-task")))[0]["state"],
        "claimed"
    );
    assert_eq!(
        ok(target("task_graph", get("existing")))[0]["state"],
        "ready"
    );
    assert_eq!(source("task_graph", get(pinned))["ok"], false);
    assert_eq!(target("task_graph", get("author-task"))["ok"], false);
    assert!(ok(source("promotion", json!({"action":"status"})))["selected"].is_null());
    assert_eq!(
        ok(target("promotion", json!({"action":"status"})))["selected"],
        receipt["revision"]
    );
}

#[test]
fn ordinary_context_writes_reopen_a_journal_containing_a_promotion() {
    let dir = tempfile::tempdir().unwrap();
    let receipt = ok(call(dir.path(), "promotion", apply("first", "Digest")));
    let task = receipt["task_ids"][0].as_str().unwrap();
    let coordinator = coordinator(dir.path());
    let entries = coordinator
        .plan_context(
            &actor(),
            ContextCommand::Add {
                id: "work-note".into(),
                task: Some(task.into()),
                kind: ContextKind::Note,
                content: "Ready for review".into(),
                tags: vec![],
            },
            PlanAuthority::Agent,
        )
        .unwrap();
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].task.as_deref(), Some(task));
    let exported = ok(call(dir.path(), "export_template", Value::Null));
    assert_eq!(exported["context"][0]["content"], "Ready for review");
    assert_eq!(
        ok(call(dir.path(), "promotion", json!({"action":"status"})))["selected"],
        receipt["revision"]
    );
}

#[test]
fn reapplying_a_revision_moves_it_to_the_end_of_the_rollback_order() {
    let dir = tempfile::tempdir().unwrap();
    let promote = |op| ok(call(dir.path(), "promotion", op));
    let a = promote(apply("first-a", "Version A"));
    let b = promote(apply("first-b", "Version B"));
    let latest_a = promote(apply("second-a", "Version A"));
    assert_eq!(latest_a["revision"], a["revision"]);
    assert_eq!(latest_a["replayed"], false);
    let order = promote(json!({"action":"status"}));
    assert_eq!(order["selected"], a["revision"]);
    let rows = order["revisions"].as_array().unwrap();
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0]["revision"], b["revision"]);
    assert_eq!(rows[1]["revision"], a["revision"]);
    assert_eq!(rows[1]["sequence"], latest_a["sequence"]);
    let reverted = promote(json!({"action":"revert","request_id":"previous-apply"}));
    assert_eq!(reverted["revision"], b["revision"]);
    assert_eq!(
        promote(json!({"action":"status"}))["selected"],
        b["revision"]
    );
}
