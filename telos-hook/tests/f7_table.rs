//! F7 floor through the REAL `telos-hook` binary: the same rows as `telos-harness/tests/f7_table.rs`
//! go through the `gate` subcommand and the in-process check, and the two must agree — that is the
//! divergence test: the floor is active in the live gate binary, not only in process.
//!
//! `TELOS_HOOK_UNDER_TEST=/path/to/telos-hook` runs the table against another build; `F7_REPORT=1`
//! prints one line per row, run with `--nocapture`.

use serde_json::{json, Value};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use telos_harness::owner_floor::{check, Host};

const TABLE: &str = include_str!("../../telos-harness/tests/f7_table.tsv");

fn rows() -> Vec<(i32, String, String, String)> {
    TABLE
        .lines()
        .filter(|l| !l.trim().is_empty() && !l.starts_with('#'))
        .map(|l| {
            let mut it = l.splitn(4, '\t');
            let code = it.next().unwrap().trim().parse().unwrap();
            let tool = it.next().unwrap().trim().to_string();
            let rule = it.next().unwrap().trim().to_string();
            let payload = it.next().unwrap().to_string();
            let payload = if tool == "Bash" { payload.replace("\\n", "\n") } else { payload };
            (code, tool, rule, payload)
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
    let home = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("f7-table-home");
    std::fs::create_dir_all(home.join("work/.git")).unwrap();
    std::fs::write(home.join("work/.git/config"), "[core]\n bare = false\n[remote \"origin\"]\n url = https://example.invalid/synthetic/f7-table.git\n").unwrap();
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
    let body = json!({"tool_name": tool, "tool_input": input_of(tool, payload), "cwd": home.join("work"), "session_id": "f7-table"}).to_string();
    run(home, &["gate"], Some(&body))
}

fn in_process(tool: &str, payload: &str) -> i32 {
    match check(tool, &input_of(tool, payload), &Host::default()) {
        Ok(()) => 0,
        Err(_) => 2,
    }
}

#[test]
fn gate_and_in_process_agree_on_every_row_with_the_right_tag() {
    let home = fixture();
    let report = std::env::var_os("F7_REPORT").is_some();
    let mut bad = Vec::new();
    for (want, tool, rule, payload) in rows() {
        let o = via_gate(&home, &tool, &payload);
        let ip = in_process(&tool, &payload);
        let tag_ok = want == 0 || o.text.contains(&format!("[owner-floor {rule}]"));
        if report {
            println!("gate exit={} in-process={ip} want={want} tag_ok={tag_ok} :: {tool} :: {}", o.code, payload.replace('\n', "\\n"));
        }
        let ok = o.code == want && ip == want && tag_ok;
        if !ok {
            bad.push(format!(
                "want {want} got gate {} in-process {ip} (tag {tag_ok}) :: {tool} :: {}   [{}]",
                o.code,
                payload.replace('\n', "\\n"),
                o.text.lines().next().unwrap_or("").chars().take(160).collect::<String>()
            ));
        }
    }
    assert!(bad.is_empty(), "{} row(s) wrong:\n{}", bad.len(), bad.join("\n"));
}
