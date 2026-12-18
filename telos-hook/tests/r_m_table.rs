//! R-M model-pool floor regression table through the REAL `telos-hook` binary (Orca item: owner floors in telos-hook).
//!
//! The clock-independent rows (`r_m_table.tsv`) go through the gate, the pi seam and the in-process check, and the
//! three must agree. The exhausted pools (`r_m_exhausted.tsv`) are time dependent, so through the binary they are
//! checked against the policy at the REAL clock: a pool whose `until` is in the future must refuse with the tag, and
//! one whose `until` has passed must be allowed. The exact before/after semantics are pinned in process with a fixed
//! clock in `telos-harness/tests/r_m_table.rs`.
//!
//! `TELOS_HOOK_UNDER_TEST=/path/to/telos-hook` runs the table against another build (used to prove the table is red on
//! main); `RM_REPORT=1` prints one line per row, and run with `--nocapture`.

use serde_json::{json, Value};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use telos_harness::owner_floor::{check, model_operands, now_unix, parse_pools, Host, POOLS_POLICY};

const TABLE: &str = include_str!("../../telos-harness/tests/r_m_table.tsv");
const EXHAUSTED: &str = include_str!("../../telos-harness/tests/r_m_exhausted.tsv");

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

fn exhausted_rows() -> Vec<(i32, &'static str, String, String)> {
    EXHAUSTED
        .lines()
        .filter(|l| !l.trim().is_empty() && !l.starts_with('#'))
        .map(|l| {
            let mut it = l.splitn(4, '\t');
            let code = it.next().unwrap();
            let tool = it.next().unwrap();
            let payload = it.next().unwrap();
            let when = it.next().unwrap();
            (code.trim().parse().unwrap(), tool.trim(), if tool.trim() == "Bash" { unescape(payload) } else { payload.to_string() }, when.trim().to_string())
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
    let home = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("r-m-table-home");
    std::fs::create_dir_all(home.join("work/.git")).unwrap();
    // The hook's binding record is the source of a bound session (never a tool argument).
    let binding = home.join(".pi/state/peregrine-governance");
    std::fs::create_dir_all(&binding).unwrap();
    std::fs::write(
        binding.join("binding.json"),
        r#"{"taskId":"orchestrate-active-pi-11-FJNEflstpE6xKp7tB2o4OR","sessionId":null,"cwd":"","verified":true,"at":"2026-12-18T00:00:00+00:00"}"#,
    )
    .unwrap();
    std::fs::write(home.join("work/.git/config"), "[core]\n bare = false\n[remote \"origin\"]\n url = https://example.invalid/synthetic/r-m-table.git\n").unwrap();
    home
}

struct Out {
    code: i32,
    text: String,
}

fn run(home: &Path, args: &[&str], stdin: Option<&str>) -> Out {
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
    let mut child = c.spawn().expect("spawn telos-hook");
    {
        let mut si = child.stdin.take().unwrap();
        let _ = si.write_all(stdin.unwrap_or("").as_bytes());
    }
    let o = child.wait_with_output().unwrap();
    Out { code: o.status.code().unwrap_or(-1), text: format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr)) }
}

fn via_gate(home: &Path, tool: &str, payload: &str) -> Out {
    let body = json!({"tool_name": tool, "tool_input": input_of(tool, payload), "cwd": home.join("work"), "session_id": "r-m-table"}).to_string();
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
    let tool_arg = if tool == "Bash" { "bash" } else { "write" };
    run(home, &["harness", "check", "--runtime", "pi", "--tool", tool_arg, "--input", &input], None)
}

fn in_process(tool: &str, payload: &str) -> i32 {
    match check(tool, &input_of(tool, payload), &Host::default()) {
        Ok(()) => 0,
        Err(_) => 2,
    }
}

const TAG: &str = "[owner-floor R-M]";

#[test]
fn every_row_has_the_expected_exit_through_the_gate_binary_with_the_r_m_tag() {
    let home = fixture();
    let report = std::env::var_os("RM_REPORT").is_some();
    let mut bad = Vec::new();
    for (want, tool, payload) in rows() {
        let o = via_gate(&home, tool, &payload);
        let tagged = o.text.contains(TAG);
        if report {
            println!("gate exit={} want={} rm_tag={} :: {} :: {}", o.code, want, tagged, tool, payload.replace('\n', "\\n"));
        }
        let ok = o.code == want && (want == 0 || tagged);
        if !ok {
            bad.push(format!("want {want} got {} (R-M tag {tagged}) :: {tool} :: {}   [{}]", o.code, payload.replace('\n', "\\n"), o.text.lines().next().unwrap_or("").chars().take(120).collect::<String>()));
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
fn an_exhausted_pool_refuses_through_the_binary_until_its_until_time_passes() {
    // The expectation is derived from the policy at the REAL clock, so the table stays true after 2026-12-11 without
    // anyone editing it; the fixed-clock before/after proof lives in telos-harness/tests/r_m_table.rs. Resolution here
    // is the policy's own order: the model's own entry, then its provider's, then the unlisted default (refused).
    let home = fixture();
    let (pools, models) = parse_pools(POOLS_POLICY);
    let now = now_unix();
    let mut seen = 0;
    for (_, tool, payload, _) in exhausted_rows() {
        // a Write row's payload is JSON whose inner quotes are escaped, so take the first operand that has the shape
        // provider/model rather than whatever the raw scan sees first
        let Some(op) = model_operands(&payload).into_iter().find(|o| o.contains('/')) else { continue };
        let pool = op.split('/').next().unwrap_or("").to_string();
        let entry = models.iter().find(|m| m.name == op).or_else(|| pools.iter().find(|p| p.name == pool));
        let want = match entry {
            None => 2, // unlisted: refused
            Some(e) if e.state == "allowed" => 0,
            Some(e) => match e.lapses_at(now) {
                Some(until) if now < until => 2,
                Some(_) => 0,
                None => 2,
            },
        };
        let o = via_gate(&home, tool, &payload);
        assert_eq!(o.code, want, "model {op} :: {tool} :: {} :: {}", payload.replace('\n', "\\n"), o.text);
        if want == 2 {
            assert!(o.text.contains(TAG), "{}", o.text);
            assert!(o.text.contains(&op), "the refusal must name the model: {}", o.text);
        }
        seen += 1;
    }
    assert!(seen >= 30, "the exhausted table lost rows ({seen})");
}

/// A row is one line; `\n` stands for a newline and `\t` for a tab.
fn unescape(cmd: &str) -> String {
    if cmd.contains("\\n") || cmd.contains("\\t") {
        cmd.replace("\\n", "\n").replace("\\t", "\t")
    } else {
        cmd.to_string()
    }
}
