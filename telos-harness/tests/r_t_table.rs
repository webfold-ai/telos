//! R-T plain-text-description floor regression table, in-process half (Operately task
//! `orchestrate-active-pi-11-FJNEflstpE6xKp7tB2o4OR`). The rows live in `r_t_table.tsv`, shared with
//! `telos-hook/tests/r_t_table.rs`, which runs the same rows through the real `telos-hook` binary.
//!
//! The table is the floor's statement of scope: every refused row is a description WRITE whose `description` value IS
//! the stored rich-text wrapper - the document, one of its nodes on its own (including a text node whose text holds
//! the stored wrapper), a fragment of them, an array of them or of their encoded strings, or a string that parses to
//! any of those - and every allowed row is plain text, an empty description, a mention of the shape in prose, JSON
//! that is not a wrapper, a node with no payload, a read (even one whose input carries a wrapper), a tool whose name
//! carries no write verb, the runtime's own file tools, another rich-text field, a shell command line, or one of the
//! stated bounds.

use serde_json::Value;
use telos_harness::owner_floor::{check, is_description_wrapper, peel_description, Host};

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
                    && r.message.contains("peel_description") => {}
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
fn the_table_names_every_kind_of_row_the_rule_decides() {
    let rows = rows();
    let refused = rows.iter().filter(|(w, _, _)| *w == 2).count();
    let allowed = rows.iter().filter(|(w, _, _)| *w == 0).count();
    assert!(
        refused >= 30 && allowed >= 25,
        "{refused} refused / {allowed} allowed rows"
    );
    // the rule is not a one-tool rule: the refused rows name several write tools, and the wrapper tool among them
    let mut tools: Vec<&str> = rows
        .iter()
        .filter(|(w, _, _)| *w == 2)
        .map(|(_, t, _)| *t)
        .collect();
    tools.sort_unstable();
    tools.dedup();
    assert!(
        tools.len() >= 8,
        "the refused rows name {} tool(s): {tools:?}",
        tools.len()
    );
    assert!(tools.contains(&"operately_call"), "{tools:?}");
    assert!(tools.contains(&"update_task_description"), "{tools:?}");
    // a read that carries a wrapper in its input is an allowed row: the false refusal the review found
    let read_with_wrapper = rows.iter().any(|(w, t, p)| {
        *w == 0
            && *t == "get_task"
            && input_of(p)
                .get("description")
                .map(|d| is_description_wrapper(d))
                .unwrap_or(false)
    });
    assert!(
        read_with_wrapper,
        "the table must name a read whose input carries a wrapper"
    );
    // and the shape that matters most is a refused row: one text node whose text holds the stored wrapper
    let node_holding_wrapper = rows.iter().any(|(w, t, p)| {
        *w == 2
            && *t == "update_task_description"
            && input_of(p)
                .get("description")
                .and_then(Value::as_object)
                .and_then(|m| m.get("text"))
                .map(|text| {
                    is_description_wrapper(&Value::String(text.as_str().unwrap_or("").to_string()))
                })
                .unwrap_or(false)
    });
    assert!(
        node_holding_wrapper,
        "the table must name a text node whose text holds the stored wrapper"
    );
}

#[test]
fn the_helper_peels_a_refused_row_and_reports_its_bound() {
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
    let peeled = peel_description(stored);
    assert_eq!(
        peeled.text,
        "Definition of Done: refuse a nested description write"
    );
    assert_eq!(peeled.layers, 1);
    assert!(peeled.complete);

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
    let peeled = peel_description(plain);
    assert_eq!(peeled.text, plain);
    assert_eq!(peeled.layers, 0);
    assert!(peeled.complete);

    // past the bound the helper says so: a nine-layer record comes back incomplete, still a wrapper
    let mut nine = "first description".to_string();
    for _ in 0..9 {
        nine = serde_json::json!({
            "content": [{"content": [{"text": nine, "type": "text"}], "type": "paragraph"}],
            "type": "doc"
        })
        .to_string();
    }
    let peeled = peel_description(&nine);
    assert!(
        !peeled.complete,
        "nine layers cannot be peeled in eight rounds"
    );
    assert!(
        is_description_wrapper(&Value::String(peeled.text.clone())),
        "the text it returns is still a wrapper: {}",
        peeled.text
    );
}
