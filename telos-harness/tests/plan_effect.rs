#![cfg(feature = "plan-graph")]
//! The readiness effect of one graph change.
//!
//! Upstream PlanDB reports, next to every insert, split, pivot and what-if
//! preview, which tasks became ready, which became blocked, which were
//! accelerated or delayed, and the project's longest blocking chain. The
//! native graph reports the same sets, computed from the states it holds
//! before and after the change under one journal lock.

use telos_harness::workspace::plan_graph::{
    Adaptation, GraphQuery, GraphView, PlanAuthority, PlanCommand, TaskSpec,
};
use telos_harness::workspace::{Actor, Coordinator, Scope};

fn spec(id: &str, depends_on: &[&str]) -> TaskSpec {
    TaskSpec {
        id: id.into(),
        title: id.into(),
        depends_on: depends_on.iter().map(|id| (*id).into()).collect(),
        priority: 0,
        kind: None,
        tags: vec![],
        recovery: Default::default(),
        dependencies: vec![],
        requires_approval: false,
        requires_review: false,
        pre_condition: None,
        post_condition: None,
        description: None,
        files: vec![],
    }
}

fn coordinator(dir: &std::path::Path) -> Coordinator {
    Coordinator::new(
        dir,
        Scope {
            tenant: "team".into(),
            repo: "repo".into(),
        },
    )
    .unwrap()
}

fn actor(agent: &str) -> Actor {
    Actor {
        task: "plan-test".into(),
        agent: agent.into(),
    }
}

#[test]
fn inserting_between_a_finished_task_and_its_successor_blocks_the_successor() {
    let dir = tempfile::tempdir().unwrap();
    let coordinator = coordinator(dir.path());
    let planner = actor("planner");
    for task in [spec("a", &[]), spec("b", &["a"])] {
        coordinator
            .plan_tasks_with_authority(&planner, PlanCommand::Create { task }, PlanAuthority::Agent)
            .unwrap();
    }
    coordinator
        .plan_tasks_with_authority(
            &planner,
            PlanCommand::Claim { id: "a".into() },
            PlanAuthority::Agent,
        )
        .unwrap();
    coordinator
        .plan_tasks_with_authority(
            &planner,
            PlanCommand::Complete {
                id: "a".into(),
                generation: Some(1),
                output: None,
            },
            PlanAuthority::Agent,
        )
        .unwrap();
    let (tasks, effect) = coordinator
        .plan_tasks_with_effect(
            &planner,
            PlanCommand::Get { id: "b".into() },
            PlanAuthority::Agent,
        )
        .unwrap();
    assert_eq!(tasks[0].state, "ready");
    assert_eq!(effect, None);

    let (tasks, effect) = coordinator
        .plan_tasks_with_effect(
            &planner,
            PlanCommand::Adapt {
                adaptation: Adaptation::Insert {
                    after: "a".into(),
                    before: Some("b".into()),
                    task: spec("x", &[]),
                },
            },
            PlanAuthority::Editor,
        )
        .unwrap();
    let effect = effect.expect("an adaptation reports its effect");
    assert_eq!(effect.ready_now, vec!["x".to_string()]);
    assert_eq!(effect.accelerated, vec!["x".to_string()]);
    assert_eq!(effect.blocked_now, vec!["b".to_string()]);
    assert_eq!(effect.delayed, vec!["b".to_string()]);
    assert_eq!(effect.critical_path, vec!["x".to_string(), "b".to_string()]);
    assert_eq!(effect.depth, 2);
    let states: Vec<&str> = tasks.iter().map(|task| task.state).collect();
    assert_eq!(states, vec!["ready", "blocked"]);
}

#[test]
fn a_read_reports_no_effect_and_the_change_survives_a_reopen() {
    let dir = tempfile::tempdir().unwrap();
    let planner = actor("planner");
    {
        let coordinator = coordinator(dir.path());
        coordinator
            .plan_tasks_with_authority(
                &planner,
                PlanCommand::Create {
                    task: spec("a", &[]),
                },
                PlanAuthority::Agent,
            )
            .unwrap();
        let (_, effect) = coordinator
            .plan_tasks_with_effect(
                &planner,
                PlanCommand::Get { id: "a".into() },
                PlanAuthority::Agent,
            )
            .unwrap();
        assert_eq!(effect, None);
        coordinator
            .plan_tasks_with_effect(
                &planner,
                PlanCommand::Adapt {
                    adaptation: Adaptation::Insert {
                        after: "a".into(),
                        before: None,
                        task: spec("x", &[]),
                    },
                },
                PlanAuthority::Editor,
            )
            .unwrap();
    }
    let reopened = coordinator(dir.path());
    let (tasks, effect) = reopened
        .plan_tasks_with_effect(
            &planner,
            PlanCommand::Get { id: "x".into() },
            PlanAuthority::Agent,
        )
        .unwrap();
    assert_eq!(tasks[0].state, "blocked");
    assert!(tasks[0].blocked_by.contains("a"));
    assert_eq!(effect, None);
}

#[test]
fn pivoting_a_decomposition_reports_the_new_work_and_the_retired_child() {
    let dir = tempfile::tempdir().unwrap();
    let coordinator = coordinator(dir.path());
    let planner = actor("planner");
    coordinator
        .plan_tasks_with_authority(
            &planner,
            PlanCommand::Create {
                task: spec("parent", &[]),
            },
            PlanAuthority::Agent,
        )
        .unwrap();
    coordinator
        .plan_tasks_with_authority(
            &planner,
            PlanCommand::Decompose {
                parent: "parent".into(),
                children: vec![spec("old", &[])],
            },
            PlanAuthority::Agent,
        )
        .unwrap();
    coordinator
        .plan_tasks_with_authority(
            &planner,
            PlanCommand::Create {
                task: spec("watcher", &["old"]),
            },
            PlanAuthority::Agent,
        )
        .unwrap();
    let (tasks, effect) = coordinator
        .plan_tasks_with_effect(
            &planner,
            PlanCommand::Adapt {
                adaptation: Adaptation::Pivot {
                    id: "parent".into(),
                    children: vec![spec("new", &[]), spec("later", &["new"])],
                },
            },
            PlanAuthority::Editor,
        )
        .unwrap();
    let effect = effect.expect("a pivot reports its effect");
    assert_eq!(effect.ready_now, vec!["new".to_string()]);
    assert_eq!(
        effect.accelerated,
        vec!["later".to_string(), "new".to_string()]
    );
    assert_eq!(effect.delayed, vec!["old".to_string()]);
    assert!(effect.blocked_now.is_empty(), "{effect:?}");
    assert_eq!(effect.depth, effect.critical_path.len());
    let states: Vec<&str> = tasks.iter().map(|task| task.state).collect();
    assert!(states.contains(&"cancelled"), "{states:?}");
}

#[test]
fn the_preview_reports_an_effect_without_changing_the_graph() {
    let dir = tempfile::tempdir().unwrap();
    let coordinator = coordinator(dir.path());
    let planner = actor("planner");
    for task in [spec("a", &[]), spec("b", &["a"])] {
        coordinator
            .plan_tasks_with_authority(&planner, PlanCommand::Create { task }, PlanAuthority::Agent)
            .unwrap();
    }
    let view = coordinator
        .query_plan(&planner, GraphQuery::PreviewCancel { id: "b".into() })
        .unwrap();
    match view {
        GraphView::Preview { changes, effect } => {
            assert_eq!(effect.delayed, vec!["b".to_string()]);
            assert!(effect.blocked_now.is_empty(), "{effect:?}");
            assert_eq!(changes.len(), 1);
            let change = serde_json::to_value(&changes[0]).unwrap();
            assert_eq!(change["id"], "b");
            assert_eq!(change["before"], "blocked");
            assert_eq!(change["after"], "cancelled");
            assert_eq!(effect.critical_path, vec!["a".to_string(), "b".to_string()]);
            assert_eq!(effect.depth, 2);
        }
        other => panic!("unexpected view {other:?}"),
    }
    // The preview never writes: the graph keeps its own state.
    let (tasks, _) = coordinator
        .plan_tasks_with_effect(
            &planner,
            PlanCommand::Get { id: "b".into() },
            PlanAuthority::Agent,
        )
        .unwrap();
    assert_eq!(tasks[0].state, "blocked");
}
