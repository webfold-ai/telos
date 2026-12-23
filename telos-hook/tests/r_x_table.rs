//! R-X bounded-experiment-loop floor through the REAL `telos-hook` binary (Orca item 308).
//!
//! The same rows as `telos-harness/tests/r_x_table.rs` go through the gate, the Pi seam and the in-process check, and
//! the three must agree - that is the divergence test: the floor is active in the live gate binary, not only in
//! process. The audit receipt is checked through the binary too.
//!
//! `TELOS_HOOK_UNDER_TEST=/path/to/telos-hook` runs the table against another build (used to prove the table is red on
//! main); `RX_REPORT=1` prints one line per row, and run with `--nocapture`.

use serde_json::{json, Value};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use telos_harness::owner_floor::{check, Host};

const TABLE: &str = include_str!("../../telos-harness/tests/r_x_table.tsv");
const TAG: &str = "[owner-floor R-X]";

fn rows() -> Vec<(i32, &'static str, String)> {
    TABLE
        .lines()
        .filter(|l| !l.trim().is_empty() && !l.starts_with('#'))
        .map(|l| {
            let mut it = l.splitn(3, '\t');
            let code = it.next().unwrap();
            let tool = it.next().unwrap();
            let payload = it.next().unwrap();
            (code.trim().parse().unwrap(), tool.trim(), if tool.trim() == "Bash" { unescape(payload) } else { payload.to_string() })
        })
        .collect()
}

fn input_of(tool: &str, payload: &str) -> Value {
    match tool {
        "Bash" => json!({ "command": payload }),
        _ => serde_json::from_str(payload).unwrap_or_else(|e| panic!("bad JSON payload {payload:?}: {e}")),
    }
}

fn bin() -> PathBuf {
    std::env::var_os("TELOS_HOOK_UNDER_TEST").map(PathBuf::from).unwrap_or_else(|| PathBuf::from(env!("CARGO_BIN_EXE_telos-hook")))
}

fn fixture() -> PathBuf {
    let home = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("r-x-table-home");
    std::fs::create_dir_all(home.join("work/.git")).unwrap();
    // The hook's binding record is the source of a bound session (never a tool argument).
    let binding = home.join(".pi/state/peregrine-governance");
    std::fs::create_dir_all(&binding).unwrap();
    std::fs::write(
        binding.join("binding.json"),
        r#"{"taskId":"orchestrate-active-pi-11-FJNEflstpE6xKp7tB2o4OR","sessionId":null,"cwd":"","verified":true,"at":"2026-12-18T00:00:00+00:00"}"#,
    )
    .unwrap();
    std::fs::write(home.join("work/.git/config"), "[core]\n bare = false\n[remote \"origin\"]\n url = https://example.invalid/synthetic/r-x-table.git\n").unwrap();
    home
}

struct Out {
    code: i32,
    text: String,
}

fn run_with(home: &Path, args: &[&str], stdin: Option<&str>, env: &[(&str, &str)]) -> Out {
    let mut c = Command::new(bin());
    c.args(args)
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .env("HOME", home)
        .env("TELOS_HARNESS_GATE", "off")
        .current_dir(home.join("work"))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    for (k, v) in env {
        c.env(k, v);
    }
    let mut child = c.spawn().expect("spawn telos-hook");
    {
        let mut si = child.stdin.take().unwrap();
        let _ = si.write_all(stdin.unwrap_or("").as_bytes());
    }
    let o = child.wait_with_output().unwrap();
    Out { code: o.status.code().unwrap_or(-1), text: format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr)) }
}

fn run(home: &Path, args: &[&str], stdin: Option<&str>) -> Out {
    run_with(home, args, stdin, &[])
}

fn via_gate(home: &Path, tool: &str, payload: &str) -> Out {
    let body = json!({"tool_name": tool, "tool_input": input_of(tool, payload), "cwd": home.join("work"), "session_id": "r-x-table"}).to_string();
    run(home, &["gate"], Some(&body))
}

const BOUND_TASK: &str = "orchestrate-active-pi-11-FJNEflstpE6xKp7tB2o4OR";
fn via_pi(home: &Path, tool: &str, payload: &str) -> Out {
    let mut input = input_of(tool, payload);
    if let Some(m) = input.as_object_mut() {
        m.insert("cwd".into(), json!(home.join("work")));
        m.insert("bound_task".into(), json!(BOUND_TASK));
    }
    let input = input.to_string();
    let tool_arg = match tool {
        "Bash" => "bash",
        "Edit" => "edit",
        _ => "write",
    };
    run(home, &["harness", "check", "--runtime", "pi", "--tool", tool_arg, "--input", &input], None)
}

fn in_process(tool: &str, payload: &str) -> i32 {
    match check(tool, &input_of(tool, payload), &Host::default()) {
        Ok(()) => 0,
        Err(_) => 2,
    }
}

#[test]
fn every_row_has_the_expected_exit_through_the_gate_binary_with_the_r_x_tag() {
    let home = fixture();
    let report = std::env::var_os("RX_REPORT").is_some();
    let mut bad = Vec::new();
    for (want, tool, payload) in rows() {
        let o = via_gate(&home, tool, &payload);
        let tagged = o.text.contains(TAG);
        if report {
            println!("gate exit={} want={} rx_tag={} :: {} :: {}", o.code, want, tagged, tool, payload.replace('\n', "\\n"));
        }
        let ok = o.code == want && (want == 0 || tagged);
        if !ok {
            bad.push(format!("want {want} got {} (R-X tag {tagged}) :: {tool} :: {}   [{}]", o.code, payload.replace('\n', "\\n"), o.text.lines().next().unwrap_or("").chars().take(160).collect::<String>()));
        }
    }
    assert!(bad.is_empty(), "{} row(s) wrong through the gate binary:\n{}", bad.len(), bad.join("\n"));
}

#[test]
fn gate_pi_and_in_process_check_agree_on_every_row() {
    let home = fixture();
    let mut bad = Vec::new();
    for (_, tool, payload) in rows() {
        let g = via_gate(&home, tool, &payload).code;
        let p = via_pi(&home, tool, &payload).code;
        let i = in_process(tool, &payload);
        if !(g == p && p == i) {
            bad.push(format!("gate={g} pi={p} in-process={i} :: {tool} :: {}", payload.replace('\n', "\\n")));
        }
    }
    assert!(bad.is_empty(), "the entry points diverge on {} row(s):\n{}", bad.len(), bad.join("\n"));
}

#[test]
fn the_floor_is_on_without_the_workstation_variable() {
    // R-X is not a workstation rule: with no TELOS_WORKSTATION and no display session the loop rows still refuse.
    let home = fixture();
    let o = via_gate(&home, "Write", &json!({"file_path": home.join("work/brief.md"), "content": "Loop until green."}).to_string());
    assert_eq!(o.code, 2, "{}", o.text);
    assert!(o.text.contains(TAG), "{}", o.text);
}

#[test]
fn an_allowed_row_is_allowed_through_both_entry_points() {
    let home = fixture();
    for (tool, payload) in [
        ("Write", json!({"file_path": home.join("work/brief.md"), "content": "Loop until green.\nmax_rounds: 6"}).to_string()),
        ("Bash", "echo 'Wait until the build finishes.'".to_string()),
        ("Bash", "mkdir -p /repo/work".to_string()),
    ] {
        let g = via_gate(&home, tool, &payload);
        let p = via_pi(&home, tool, &payload);
        assert_eq!(g.code, 0, "gate refused an allowed row: {tool} {payload} :: {}", g.text);
        assert_eq!(p.code, 0, "pi refused an allowed row: {tool} {payload} :: {}", p.text);
    }
}

/// A private HOME for a test that lets the hook choose its own audit path: a lane may not redirect it (item 824
/// S2), and the shared fixture's HOME would let parallel tests append to one audit file.
fn private_home(tag: &str) -> PathBuf {
    let home = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("r-x-audit-{tag}"));
    let _ = std::fs::remove_dir_all(&home);
    std::fs::create_dir_all(home.join("work/.git")).unwrap();
    std::fs::write(home.join("work/.git/config"), "[core]\n bare = false\n").unwrap();
    home
}

#[test]
fn a_refused_unbounded_loop_writes_one_audit_line() {
    let home = private_home("loop");
    let harness = home.join("harness");
    let harness_s = harness.to_str().unwrap();
    let audit = harness.join("audit.jsonl");
    let body = json!({
        "tool_name": "Write",
        "tool_input": {"file_path": home.join("work/brief.md"), "content": "Review until the reviewer is satisfied."},
        "cwd": home.join("work"),
        "session_id": "r-x-audit"
    })
    .to_string();
    let o = run_with(&home, &["gate"], Some(&body), &[("TELOS_HARNESS_DIR", harness_s), ("TELOS_LANE", "telos-floor"), ("TELOS_TASK_ID", "item-308")]);
    assert_eq!(o.code, 2, "{}", o.text);
    let text = std::fs::read_to_string(&audit).expect("the audit line was written");
    let lines: Vec<&str> = text.lines().collect();
    assert_eq!(lines.len(), 1, "{text}");
    let v: Value = serde_json::from_str(lines[0]).expect("JSONL");
    assert_eq!(v["rule"], "R-X");
    assert_eq!(v["event"], "unbounded_loop_refused");
    assert_eq!(v["loop"], "until the reviewer is satisfied");
    // Provenance is harness-derived (item 824 S2): TELOS_LANE/TELOS_TASK_ID above are a caller's claim and are
    // not recorded, and this HOME has no binding.
    assert_eq!(v["lane"], "unknown");
    assert_eq!(v["item"], "unknown");
    // an allowed call writes nothing
    let body = json!({"tool_name": "Bash", "tool_input": {"command": "echo ok"}, "cwd": home.join("work"), "session_id": "r-x-audit"}).to_string();
    assert_eq!(run_with(&home, &["gate"], Some(&body), &[("TELOS_HARNESS_DIR", harness_s)]).code, 0);
    assert_eq!(std::fs::read_to_string(&audit).unwrap().lines().count(), 1);
}

/// A row is one line; `\n` stands for a newline and `\t` for a tab.
fn unescape(cmd: &str) -> String {
    cmd.replace("\\n", "\n").replace("\\t", "\t")
}

#[test]
fn an_exhausted_verdict_budget_writes_an_audit_line_and_exits_2() {
    let home = private_home("verdict");
    let harness = home.join("harness");
    let harness_s = harness.to_str().unwrap();
    let audit = harness.join("audit.jsonl");
    let o = run_with(
        &home,
        &["harness", "verdict", "--text", "MERGE-AFTER-DISPOSITION: one more look. rounds left: 0", "--rounds", "3"],
        None,
        &[("TELOS_HARNESS_DIR", harness_s), ("TELOS_LANE", "telos-floor"), ("TELOS_TASK_ID", "item-308")],
    );
    assert_eq!(o.code, 2, "{}", o.text);
    let text = std::fs::read_to_string(&audit).expect("the exhausted-budget audit line was written");
    let v: Value = serde_json::from_str(text.lines().next().unwrap()).expect("JSONL");
    assert_eq!(v["event"], "rounds_exhausted");
    assert_eq!(v["rounds"], 0);
    // a refine with budget left is accepted and writes nothing
    let o = run_with(&home, &["harness", "verdict", "--text", "MERGE-AFTER-DISPOSITION: fix it. rounds left: 2", "--rounds", "3"], None, &[("TELOS_HARNESS_DIR", harness_s), ("TELOS_LANE", "telos-floor")]);
    assert_eq!(o.code, 0, "{}", o.text);
    assert!(o.text.contains("\"rounds_left\":2"), "{}", o.text);
    assert_eq!(std::fs::read_to_string(&audit).unwrap().lines().count(), 1);
}
