//! Shared task-binding floor regression table (Orca item 996).
//! Every row runs with and without a binding; refused rows must name `bind_task`.

use serde_json::Value;
use telos_harness::task_binding::{classify_call, refusal, CallClass};

const TABLE: &str = include_str!("task_binding_table.tsv");
const TASK: &str = "orchestrate-active-pi-11-FJNEflstpE6xKp7tB2o4OR";

fn rows() -> Vec<(i32, i32, &'static str, Value)> {
    TABLE
        .lines()
        .filter(|line| !line.trim().is_empty() && !line.starts_with('#'))
        .map(|line| {
            let mut columns = line.splitn(4, '\t');
            let unbound = columns.next().unwrap().trim().parse().unwrap();
            let bound = columns.next().unwrap().trim().parse().unwrap();
            let tool = columns.next().unwrap().trim();
            let input = serde_json::from_str(columns.next().unwrap()).unwrap();
            (unbound, bound, tool, input)
        })
        .collect()
}

fn outcome(tool: &str, input: &Value, bound: Option<&str>) -> (i32, CallClass, Option<String>) {
    let class = classify_call(tool, input);
    let refusal = refusal(class, bound);
    (if refusal.is_some() { 2 } else { 0 }, class, refusal)
}

#[test]
fn every_row_has_the_expected_unbound_and_bound_exit() {
    let mut bad = Vec::new();
    for (unbound, bound, tool, input) in rows() {
        let (got_unbound, _, refusal) = outcome(tool, &input, None);
        let (got_bound, _, _) = outcome(tool, &input, Some(TASK));
        if got_unbound != unbound || got_bound != bound {
            bad.push(format!(
                "want {unbound}/{bound}, got {got_unbound}/{got_bound}: {tool} {input}"
            ));
        }
        if unbound == 2 && !refusal.as_deref().unwrap_or_default().contains("bind_task") {
            bad.push(format!(
                "refusal does not name the fix: {tool} {input}: {refusal:?}"
            ));
        }
    }
    assert!(
        bad.is_empty(),
        "{} row(s) wrong:\n{}",
        bad.len(),
        bad.join("\n")
    );
}

#[test]
fn the_table_is_not_trivial_and_bind_is_a_distinct_class() {
    let rows = rows();
    let refused = rows
        .iter()
        .filter(|(unbound, _, _, _)| *unbound == 2)
        .count();
    let reads = rows
        .iter()
        .filter(|(unbound, _, _, _)| *unbound == 0)
        .count();
    assert!(
        refused >= 20 && reads >= 10,
        "{refused} refused / {reads} allowed"
    );
    let (_, class, refusal) = outcome("bind_task", &serde_json::json!({"task_id": TASK}), None);
    assert_eq!(class, CallClass::Bind);
    assert_eq!(refusal, None);
}
