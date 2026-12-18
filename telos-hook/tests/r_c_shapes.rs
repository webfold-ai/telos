//! R-C payload shapes through the REAL `telos-hook` binary (Orca item 220 disposition 3): the same rows as
//! `telos-harness/tests/r_c_shapes.rs`, fed to `gate` on stdin exactly as written, with a pinned environment. A refusal must
//! carry the `[owner-floor R-C]` tag and, for the unknown-shape rows, the shape note. A row with `tool_name` and `tool_input`
//! also goes through `harness check --runtime pi`. No row is a real codex or opencode capture (item 223).

use serde_json::Value;
use std::io::Write;
use std::path::PathBuf;
use std::process::{Command, Stdio};

const TABLE: &str = include_str!("../../telos-harness/tests/r_c_shapes.tsv");

/// The ssh shape rows reach a builder the owner policy names; neutral examples, never a fleet host.
const STRICT_POLICY: &str = r#"{"policy":"remote-build","owner":"test","mode":"strict","remote_builders":["build-host-a","build-host-b"]}"#;

fn bin() -> PathBuf {
    std::env::var_os("TELOS_HOOK_UNDER_TEST").map(PathBuf::from).unwrap_or_else(|| PathBuf::from(env!("CARGO_BIN_EXE_telos-hook")))
}

const BOUND_TASK: &str = "orchestrate-active-pi-11-FJNEflstpE6xKp7tB2o4OR";

fn run(home: &std::path::Path, args: &[&str], stdin: &str, workstation: bool) -> (i32, String) {
    let mut c = Command::new(bin());
    c.args(args).env_clear().env("PATH", "/usr/bin:/bin").env("HOME", home).env("TELOS_HARNESS_GATE", "off").current_dir(home.join("work")).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
    if workstation {
        c.env("TELOS_WORKSTATION", "1");
        c.env("TELOS_REMOTE_BUILD_POLICY_JSON", STRICT_POLICY);
    }
    let mut child = c.spawn().unwrap();
    let _ = child.stdin.take().unwrap().write_all(stdin.as_bytes());
    let o = child.wait_with_output().unwrap();
    (o.status.code().unwrap_or(-1), format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr)))
}

#[test]
fn every_shape_row_through_the_gate_binary_and_the_pi_seam() {
    let home = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("r-c-shapes-home");
    std::fs::create_dir_all(home.join("work")).unwrap();
    // The hook's binding record is the source of a bound session (never a tool argument).
    let binding = home.join(".pi/state/peregrine-governance");
    std::fs::create_dir_all(&binding).unwrap();
    std::fs::write(
        binding.join("binding.json"),
        r#"{"taskId":"orchestrate-active-pi-11-FJNEflstpE6xKp7tB2o4OR","sessionId":null,"cwd":"","verified":true,"at":"2026-12-18T00:00:00+00:00"}"#,
    )
    .unwrap();
    let mut bad = Vec::new();
    for l in TABLE.lines().filter(|l| !l.trim().is_empty() && !l.starts_with('#')) {
        let c: Vec<&str> = l.split('\t').collect();
        let (want, name, payload, why) = (c[0].parse::<i32>().unwrap(), c[1], c[2], c[3]);
        let (code, text) = run(&home, &["gate"], payload, true);
        let floor = why.strip_prefix("floor:");
        let tagged = match floor {
            Some(x) => text.contains(x),
            None => text.contains("[owner-floor R-C]") && (if why == "-" { !text.contains("unrecognised payload shape") } else { text.contains(why) }),
        };
        if code != want || (want == 2 && !tagged) {
            bad.push(format!("gate: want {want} got {code} (tag+note {tagged}) :: {name}   [{}]", text.lines().next().unwrap_or("").chars().take(100).collect::<String>()));
        }
        let v: Value = serde_json::from_str(payload).unwrap();
        if let (Some(tool), Some(input)) = (v.get("tool_name").and_then(Value::as_str), v.get("tool_input")) {
            let mut input = input.clone();
            if let Some(m) = input.as_object_mut() {
                m.insert("bound_task".into(), Value::String(BOUND_TASK.into()));
            }
            let input = input.to_string();
            let (pcode, ptext) = run(&home, &["harness", "check", "--runtime", "pi", "--tool", tool, "--input", &input], "", true);
            if pcode != want {
                bad.push(format!("pi seam: want {want} got {pcode} :: {name}   [{}]", ptext.chars().take(100).collect::<String>()));
            }
        }
        let (ocode, otext) = run(&home, &["gate"], payload, false);
        if ocode != if floor.is_some() { 2 } else { 0 } {
            bad.push(format!("off the workstation: got {ocode} :: {name}   [{}]", otext.lines().next().unwrap_or("")));
        }
    }
    assert!(bad.is_empty(), "{} shape check(s) wrong through the binary:\n{}", bad.len(), bad.join("\n"));
}
