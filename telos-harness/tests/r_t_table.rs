//! R-T plain-text-description floor regression table, in-process half (Operately task
//! `orchestrate-active-pi-11-FJNEflstpE6xKp7tB2o4OR`). The rows live in `r_t_table.tsv`, shared with
//! `telos-hook/tests/r_t_table.rs`, which runs the same rows through the real `telos-hook` binary.
//!
//! The table is the floor's statement of scope: every refused row is a `description` value that IS the stored
//! rich-text wrapper - the value a read returned, written back - and every allowed row is plain text, an empty
//! description, a mention of the shape in prose, JSON that is not a document, a read, another rich-text field, or a
//! shell command that carries the wrapper on its command line.

use serde_json::Value;
use telos_harness::owner_floor::{check, is_description_wrapper, plain_description_text, Host};

pub const TABLE: &str = include_str!("r_t_table.tsv");

pub fn rows() -> Vec<(i32, &'static str, String)> {
    TABLE
        .lines()
        .filter(|l| !l.trim().is_empty() && !l.starts_with('#'))
        .map(|l| {
            let mut it = l.splitn(3, '\t');
            let code = it.next().unwrap();
            let tool = it.next().unwrap();
            let payload = it.next().unwrap();
            (
                code.trim().parse().unwrap(),
                tool.trim(),
                payload.to_string(),
            )
        })
        .collect()
}

pub fn input_of(payload: &str) -> Value {
    serde_json::from_str(payload).unwrap_or_else(|e| panic!("bad JSON payload {payload:?}: {e}"))
}

fn exit_of(tool: &str, payload: &str) -> i32 {
    match check(tool, &input_of(payload), &Host::default()) {
        Ok(()) => 0,
        Err(_) => 2,
    }
}

#[test]
fn every_row_has_the_expected_exit() {
    let bad: Vec<String> = rows()
        .into_iter()
        .filter_map(|(want, tool, payload)| {
            let got = exit_of(tool, &payload);
            (got != want).then(|| format!("want {want} got {got} :: {tool} :: {payload}"))
        })
        .collect();
    assert!(
        bad.is_empty(),
        "{} row(s) wrong:\n{}",
        bad.len(),
        bad.join("\n")
    );
}

#[test]
fn every_refused_row_carries_the_r_t_tag_and_names_the_peel() {
    let mut bad = Vec::new();
    for (_, tool, payload) in rows().into_iter().filter(|(w, _, _)| *w == 2) {
        match check(tool, &input_of(&payload), &Host::default()) {
            Err(r)
                if r.rule == "R-T"
                    && r.message.contains("[owner-floor R-T]")
                    && r.message.contains("plain_description_text") => {}
            Err(r) => bad.push(format!(
                "wrong rule or message ({}) :: {tool} :: {payload}",
                r.rule
            )),
            Ok(()) => bad.push(format!("allowed :: {tool} :: {payload}")),
        }
    }
    assert!(
        bad.is_empty(),
        "{} refused row(s) without the tag and the peel: \n{}",
        bad.len(),
        bad.join("\n")
    );
}

#[test]
fn the_table_is_not_trivial() {
    let rows = rows();
    let refused = rows.iter().filter(|(w, _, _)| *w == 2).count();
    let allowed = rows.iter().filter(|(w, _, _)| *w == 0).count();
    assert!(
        refused >= 12 && allowed >= 10,
        "{refused} refused / {allowed} allowed rows"
    );
    // the rule is not a one-tool rule: the refused rows name several tools, and the wrapper tool among them
    let mut tools: Vec<&str> = rows
        .iter()
        .filter(|(w, _, _)| *w == 2)
        .map(|(_, t, _)| *t)
        .collect();
    tools.sort_unstable();
    tools.dedup();
    assert!(
        tools.len() >= 5,
        "the refused rows name {} tool(s): {tools:?}",
        tools.len()
    );
    assert!(tools.contains(&"operately_call"), "{tools:?}");
    assert!(tools.contains(&"update_task_description"), "{tools:?}");
}

#[test]
fn the_helper_peels_a_refused_row_and_leaves_an_allowed_one_alone() {
    // the first refused row is the stored wrapper as the interface returns it: a JSON-encoded string
    let (_, tool, payload) = rows()
        .into_iter()
        .find(|(w, _, _)| *w == 2)
        .expect("a refused row");
    let input = input_of(&payload);
    let stored = input
        .get("description")
        .and_then(Value::as_str)
        .unwrap_or_else(|| panic!("{tool} :: {payload} carries no description string"));
    assert!(
        is_description_wrapper(&Value::String(stored.to_string())),
        "{stored}"
    );
    assert_eq!(
        plain_description_text(stored),
        "Definition of Done: refuse a nested description write"
    );

    // the first allowed description row is plain text: not a wrapper, and the helper returns it unchanged
    let (_, tool, payload) = rows()
        .into_iter()
        .find(|(w, t, _)| *w == 0 && *t == "update_task_description")
        .expect("an allowed description row");
    let input = input_of(&payload);
    let plain = input
        .get("description")
        .and_then(Value::as_str)
        .unwrap_or_else(|| panic!("{tool} :: {payload} carries no description string"));
    assert!(
        !is_description_wrapper(&Value::String(plain.to_string())),
        "{plain}"
    );
    assert_eq!(plain_description_text(plain), plain);
}
