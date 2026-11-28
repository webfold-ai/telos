//! Cross-store isolation, in-process: the store guarantees, separately from the
//! two-process proof in `telos-hook/tests/harness_concurrency.rs`.
//!
//! The property under test is the one the repo-root slot could not provide: a
//! write under one key is invisible under every other key, and the history of a
//! key is its own record stream.

use std::path::Path;
use telos_harness::{
    compile, Body, Freshness, HarnessKey, HarnessStore, KeyedLogStore, MemStore, Receipt,
};

fn make(store: &dyn HarnessStore, work: &Path, repo: &str, task: &str, text: &str) {
    let key = HarnessKey::new(repo, task);
    let h = compile::generate(&key, work, text, None, 1_700_000_000);
    store.put_harness(&key, &h).unwrap();
}

#[test]
fn ten_tasks_in_one_repository_hold_ten_isolated_harnesses() {
    let store_dir = tempfile::tempdir().unwrap();
    let work = tempfile::tempdir().unwrap();
    std::fs::write(work.path().join("AGENTS.md"), "Never write to /tmp.\n").unwrap();
    let store = KeyedLogStore::new(store_dir.path());

    for i in 0..10 {
        make(
            &store,
            work.path(),
            "webfold-ai/telos",
            &format!("task-{i}"),
            &format!("task number {i}"),
        );
    }
    for i in 0..10 {
        let key = HarnessKey::new("webfold-ai/telos", format!("task-{i}"));
        let state = store.state(&key).unwrap().expect("its own state");
        assert_eq!(state.harness.task, format!("task number {i}"));
        assert_eq!(state.harness.task_id, format!("task-{i}"));
        // No other task's text is reachable through this key.
        for j in 0..10 {
            if i != j {
                assert!(
                    !state.harness.task.contains(&format!("task number {j}")),
                    "{i} saw {j}"
                );
            }
        }
    }
    assert_eq!(store.keys().unwrap().len(), 10);
}

#[test]
fn a_phase_move_in_one_task_leaves_the_other_task_alone() {
    let store = MemStore::new();
    let work = tempfile::tempdir().unwrap();
    let a = HarnessKey::new("webfold-ai/telos", "task-a");
    let b = HarnessKey::new("webfold-ai/telos", "task-b");
    make(&store, work.path(), "webfold-ai/telos", "task-a", "A");
    make(&store, work.path(), "webfold-ai/telos", "task-b", "B");

    store.set_phase(&a, "Build").unwrap();
    assert_eq!(store.state(&a).unwrap().unwrap().phase, "Build");
    assert_eq!(store.state(&b).unwrap().unwrap().phase, "Harness");
}

#[test]
fn a_receipt_belongs_to_the_key_that_recorded_it() {
    let store = MemStore::new();
    let work = tempfile::tempdir().unwrap();
    let a = HarnessKey::new("webfold-ai/telos", "task-a");
    let b = HarnessKey::new("webfold-ai/telos", "task-b");
    make(&store, work.path(), "webfold-ai/telos", "task-a", "A");
    make(&store, work.path(), "webfold-ai/telos", "task-b", "B");
    store
        .put_receipt(
            &a,
            Receipt {
                step_id: "test".into(),
                command: "cargo test".into(),
                exit_code: 1,
                passed: false,
                at_unix: 5,
                output_tail: "one failed".into(),
            },
        )
        .unwrap();
    assert_eq!(store.state(&a).unwrap().unwrap().receipts.len(), 1);
    assert_eq!(store.state(&b).unwrap().unwrap().receipts.len(), 0);
}

#[test]
fn the_same_task_in_two_repositories_is_two_harnesses() {
    let store = MemStore::new();
    let one = tempfile::tempdir().unwrap();
    let two = tempfile::tempdir().unwrap();
    make(
        &store,
        one.path(),
        "webfold-ai/telos",
        "shared-task",
        "in telos",
    );
    make(
        &store,
        two.path(),
        "webfold-ai/peregrine-agent",
        "shared-task",
        "in peregrine",
    );
    assert_eq!(
        store
            .state(&HarnessKey::new("webfold-ai/telos", "shared-task"))
            .unwrap()
            .unwrap()
            .harness
            .task,
        "in telos"
    );
    assert_eq!(
        store
            .state(&HarnessKey::new(
                "webfold-ai/peregrine-agent",
                "shared-task"
            ))
            .unwrap()
            .unwrap()
            .harness
            .task,
        "in peregrine"
    );
}

#[test]
fn the_history_is_append_only_so_a_regenerate_keeps_the_old_constraint_list() {
    let store = MemStore::new();
    let work = tempfile::tempdir().unwrap();
    std::fs::write(work.path().join("AGENTS.md"), "Never write to /tmp.\n").unwrap();
    let key = HarnessKey::new("webfold-ai/telos", "task-a");
    make(
        &store,
        work.path(),
        "webfold-ai/telos",
        "task-a",
        "first wording",
    );
    std::fs::write(
        work.path().join("AGENTS.md"),
        "Never write to /tmp or /var/tmp.\n",
    )
    .unwrap();
    make(
        &store,
        work.path(),
        "webfold-ai/telos",
        "task-a",
        "second wording",
    );

    let records = store.records(&key).unwrap();
    assert_eq!(
        records.len(),
        2,
        "regenerating appends, it does not overwrite"
    );
    match &records[0].body {
        Body::Harness(h) => assert_eq!(h.task, "first wording"),
        other => panic!("{other:?}"),
    }
    let state = store.state(&key).unwrap().unwrap();
    assert_eq!(state.harness.task, "second wording");
    assert_eq!(
        state.harness.freshness(),
        Freshness::Fresh,
        "re-generated after the edit: fresh again"
    );
    assert_eq!(records.len(), 2, "an earlier state is still readable");
}
