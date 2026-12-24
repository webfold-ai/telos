//! R-T rich-text floor through the REAL `telos-hook` binary (Operately task
//! `orchestrate-active-pi-11-FJNEflstpE6xKp7tB2o4OR`).
//!
//! The same rows as `telos-harness/tests/r_t_table.rs` go through the gate, the Pi seam and the in-process check, and
//! the three must agree - that is the divergence test: the floor is active in the live gate binary, not only in
//! process. The tool name is passed through VERBATIM (the rows name the interface's own tools, the harness's prefix
//! on them and the wrapper tool around them, which is what the Pi adapter hands the seam), so a row also proves the
//! floor does not depend on a runtime's spelling.
//!
//! `TELOS_HOOK_UNDER_TEST=/path/to/telos-hook` runs the table against another build (used to prove the table is red on
//! main); `RT_REPORT=1` prints one line per row, and run with `--nocapture`.

use serde_json::{json, Value};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use telos_harness::owner_floor::{check, Host};

const TABLE: &str = include_str!("../../telos-harness/tests/r_t_table.tsv");
const TAG: &str = "[owner-floor R-T]";
const BOUND_TASK: &str = "orchestrate-active-pi-11-FJNEflstpE6xKp7tB2o4OR";

fn rows() -> Vec<(i32, &'static str, String)> {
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

fn input_of(payload: &str) -> Value {
    serde_json::from_str(payload).unwrap_or_else(|e| panic!("bad JSON payload {payload:?}: {e}"))
}

fn bin() -> PathBuf {
    std::env::var_os("TELOS_HOOK_UNDER_TEST")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(env!("CARGO_BIN_EXE_telos-hook")))
}

fn fixture() -> PathBuf {
    let home = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("r-t-table-home");
    std::fs::create_dir_all(home.join("work/.git")).unwrap();
    // The hook's binding record is the source of a bound session (never a tool argument).
    let binding = home.join(".pi/state/peregrine-governance");
    std::fs::create_dir_all(&binding).unwrap();
    std::fs::write(
        binding.join("binding.json"),
        r#"{"taskId":"orchestrate-active-pi-11-FJNEflstpE6xKp7tB2o4OR","sessionId":null,"cwd":"","verified":true,"at":"2026-12-18T00:00:00+00:00"}"#,
    )
    .unwrap();
    std::fs::write(
        home.join("work/.git/config"),
        "[core]\n bare = false\n[remote \"origin\"]\n url = https://example.invalid/synthetic/r-t-table.git\n",
    )
    .unwrap();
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
    Out {
        code: o.status.code().unwrap_or(-1),
        text: format!(
            "{}{}",
            String::from_utf8_lossy(&o.stdout),
            String::from_utf8_lossy(&o.stderr)
        ),
    }
}

fn run(home: &Path, args: &[&str], stdin: Option<&str>) -> Out {
    run_with(home, args, stdin, &[])
}

fn via_gate(home: &Path, tool: &str, payload: &str) -> Out {
    let body = json!({
        "tool_name": tool,
        "tool_input": input_of(payload),
        "cwd": home.join("work"),
        "session_id": "r-t-table"
    })
    .to_string();
    run(home, &["gate"], Some(&body))
}

fn via_pi(home: &Path, tool: &str, payload: &str) -> Out {
    let mut input = input_of(payload);
    if let Some(m) = input.as_object_mut() {
        m.insert("cwd".into(), json!(home.join("work")));
        m.insert("bound_task".into(), json!(BOUND_TASK));
    }
    let input = input.to_string();
    run(
        home,
        &[
            "harness",
            "check",
            "--runtime",
            "pi",
            "--tool",
            tool,
            "--input",
            &input,
        ],
        None,
    )
}

fn in_process(tool: &str, payload: &str) -> i32 {
    match check(tool, &input_of(payload), &Host::default()) {
        Ok(()) => 0,
        Err(_) => 2,
    }
}

#[test]
fn every_row_has_the_expected_exit_through_the_gate_binary_with_the_r_t_tag() {
    let home = fixture();
    let report = std::env::var_os("RT_REPORT").is_some();
    let mut bad = Vec::new();
    for (want, tool, payload) in rows() {
        let o = via_gate(&home, tool, &payload);
        let tagged = o.text.contains(TAG);
        if report {
            println!(
                "gate exit={} want={} rt_tag={} :: {} :: {}",
                o.code, want, tagged, tool, payload
            );
        }
        let ok = o.code == want && (want == 0 || tagged);
        if !ok {
            bad.push(format!(
                "want {want} got {} (R-T tag {tagged}) :: {tool} :: {payload}   [{}]",
                o.code,
                o.text
                    .lines()
                    .next()
                    .unwrap_or("")
                    .chars()
                    .take(160)
                    .collect::<String>()
            ));
        }
    }
    assert!(
        bad.is_empty(),
        "{} row(s) wrong through the gate binary:\n{}",
        bad.len(),
        bad.join("\n")
    );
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
            bad.push(format!(
                "gate={g} pi={p} in-process={i} :: {tool} :: {payload}"
            ));
        }
    }
    assert!(
        bad.is_empty(),
        "the entry points diverge on {} row(s):\n{}",
        bad.len(),
        bad.join("\n")
    );
}

#[test]
fn the_floor_is_on_without_the_workstation_variable() {
    // R-T is not a workstation rule: with no TELOS_WORKSTATION and no display session the wrapper rows still refuse.
    let home = fixture();
    let (_, tool, payload) = rows()
        .into_iter()
        .find(|(w, _, _)| *w == 2)
        .expect("a refused row");
    let o = via_gate(&home, tool, &payload);
    assert_eq!(o.code, 2, "{}", o.text);
    assert!(o.text.contains(TAG), "{}", o.text);
}

#[test]
fn an_allowed_row_is_allowed_through_both_entry_points() {
    let home = fixture();
    for (want, tool, payload) in rows().into_iter().filter(|(w, _, _)| *w == 0).take(3) {
        let g = via_gate(&home, tool, &payload);
        let p = via_pi(&home, tool, &payload);
        assert_eq!(
            g.code, 0,
            "gate refused an allowed row ({want}): {tool} {payload} :: {}",
            g.text
        );
        assert_eq!(
            p.code, 0,
            "pi refused an allowed row ({want}): {tool} {payload} :: {}",
            p.text
        );
    }
}
