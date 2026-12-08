//! R-P placement floor regression table through the REAL `telos-hook` binary (Orca item: owner floors in telos-hook).
//!
//! Why a binary test as well as the in-crate one: the in-crate tests of `owner_floor` call `check` with an INJECTED
//! `Host`, while the live gate builds its host from the environment and then goes on to other layers (the read floor,
//! the harness gate), which also exit 2. So here:
//!   * the environment is PINNED (env_clear, a fixture HOME, `TELOS_HARNESS_GATE=off`, no workstation or session-cap
//!     variables), so only the always-on floors can decide and R-C is inert;
//!   * a refusal must carry the `[owner-floor R-P]` tag, not just exit 2;
//!   * the same row goes through `gate` (the Claude Code hook), `harness check --runtime pi` and the in-process
//!     `owner_floor::check`, and the three must agree: a divergence test that fails if the entry points ever test
//!     different rules.
//!
//! R-P is on everywhere, so the rows are run with the workstation variable UNSET: a floor that only worked on the
//! owner's desktop would not be a floor.
//!
//! `TELOS_HOOK_UNDER_TEST=/path/to/telos-hook` runs the table against another build (used to prove the table is red on
//! main); `RP_REPORT=1` prints one line per row, and run with `--nocapture`.

use serde_json::{json, Value};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use telos_harness::owner_floor::{check, Host};

const TABLE: &str = include_str!("../../telos-harness/tests/r_p_table.tsv");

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
    let home = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("r-p-table-home");
    std::fs::create_dir_all(home.join("work/.git")).unwrap();
    std::fs::write(home.join("work/.git/config"), "[core]\n bare = false\n[remote \"origin\"]\n url = https://example.invalid/synthetic/r-p-table.git\n").unwrap();
    home
}

struct Out {
    code: i32,
    text: String,
}

fn run(home: &Path, args: &[&str], stdin: Option<&str>) -> Out {
    run_in(&home.join("work"), args, stdin)
}

fn run_in(dir: &Path, args: &[&str], stdin: Option<&str>) -> Out {
    let mut c = Command::new(bin());
    c.args(args)
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .env("HOME", dir)
        .env("TELOS_HARNESS_GATE", "off")
        .current_dir(dir)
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
    let body = json!({"tool_name": tool, "tool_input": input_of(tool, payload), "cwd": home.join("work"), "session_id": "r-p-table"}).to_string();
    run(home, &["gate"], Some(&body))
}

fn via_pi(home: &Path, tool: &str, payload: &str) -> Out {
    let mut input = input_of(tool, payload);
    if let Some(m) = input.as_object_mut() {
        m.insert("cwd".into(), json!(home.join("work")));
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

const TAG: &str = "[owner-floor R-P]";

#[test]
fn every_row_has_the_expected_exit_through_the_gate_binary_with_the_r_p_tag() {
    let home = fixture();
    let report = std::env::var_os("RP_REPORT").is_some();
    let mut bad = Vec::new();
    for (want, tool, payload) in rows() {
        let o = via_gate(&home, tool, &payload);
        let tagged = o.text.contains(TAG);
        if report {
            println!("gate exit={} want={} rp_tag={} :: {} :: {}", o.code, want, tagged, tool, payload.replace('\n', "\\n"));
        }
        let ok = o.code == want && (want == 0 || tagged);
        if !ok {
            bad.push(format!("want {want} got {} (R-P tag {tagged}) :: {tool} :: {}   [{}]", o.code, payload.replace('\n', "\\n"), o.text.lines().next().unwrap_or("").chars().take(120).collect::<String>()));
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
    // R-P is not a workstation rule: with no TELOS_WORKSTATION and no display session the placement rows still refuse.
    let home = fixture();
    let o = via_gate(&home, "Bash", "pct set 5465 --hostname webfold-api --net0 bridge=vmbr0");
    assert_eq!(o.code, 2, "{}", o.text);
    assert!(o.text.contains(TAG), "{}", o.text);
}

#[test]
fn an_allowed_row_is_allowed_through_both_entry_points() {
    let home = fixture();
    for (tool, payload) in [
        ("Bash", "pct config 5465"),
        ("Bash", "pct set 5465 --hostname webfold-api --net0 bridge=vmbr746,ip=10.7.46.26/24"),
        ("Write", r#"{"file_path":"/repo/deploy/net/guest.yml","content":"bridge=vmbr746\n"}"#),
    ] {
        let g = via_gate(&home, tool, payload);
        let p = via_pi(&home, tool, payload);
        assert_eq!(g.code, 0, "gate refused an allowed row: {tool} {payload} :: {}", g.text);
        assert_eq!(p.code, 0, "pi refused an allowed row: {tool} {payload} :: {}", p.text);
    }
}



// ---------------------------------------------------------------------------
// The exception mechanism: .telos/placement-allow, shrink-only
// ---------------------------------------------------------------------------

fn allow_repo(name: &str, entries: &str) -> PathBuf {
    let root = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(name);
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(root.join(".telos")).unwrap();
    std::fs::create_dir_all(root.join("deploy/net")).unwrap();
    std::fs::write(root.join(".git"), "gitdir: /nonexistent\n").unwrap();
    std::fs::write(root.join(".telos/placement-allow"), entries).unwrap();
    root
}

#[test]
fn the_allow_list_permits_the_one_forbidden_mention_and_nothing_else() {
    let root = allow_repo("r-p-allow", "deploy/README.md # says the address is forbidden\n");
    let readme = root.join("deploy/README.md");
    let guest = root.join("deploy/net/guest.yml");
    let readme_s = readme.display().to_string();
    let guest_s = guest.display().to_string();

    // a path entry covers the whole file
    let body = json!({"tool_name": "Write", "tool_input": {"file_path": readme_s, "content": "10.0.63.0/24 is forbidden\n"}, "cwd": root, "session_id": "r-p-allow"}).to_string();
    let o = run_in(&root, &["gate"], Some(&body));
    assert_eq!(o.code, 0, "the allow-list must cover the README: {}", o.text);

    // and nothing else
    let body = json!({"tool_name": "Write", "tool_input": {"file_path": guest_s, "content": "bridge=vmbr0\n"}, "cwd": root, "session_id": "r-p-allow"}).to_string();
    let o = run_in(&root, &["gate"], Some(&body));
    assert_eq!(o.code, 2, "{}", o.text);
    assert!(o.text.contains(TAG), "{}", o.text);
}

#[test]
fn a_line_matcher_covers_only_the_line_it_matches() {
    let root = allow_repo("r-p-allow-line", "10.0.63.0/24 is forbidden # the point of the README\n");
    let readme = root.join("deploy/README.md").display().to_string();
    let covered = json!({"tool_name": "Write", "tool_input": {"file_path": readme, "content": "10.0.63.0/24 is forbidden\n"}, "cwd": root, "session_id": "r-p-allow-line"}).to_string();
    assert_eq!(run_in(&root, &["gate"], Some(&covered)).code, 0);
    let uncovered = json!({"tool_name": "Write", "tool_input": {"file_path": readme, "content": "guest at 10.0.63.23\n"}, "cwd": root, "session_id": "r-p-allow-line"}).to_string();
    let o = run_in(&root, &["gate"], Some(&uncovered));
    assert_eq!(o.code, 2, "{}", o.text);
    assert!(o.text.contains(TAG), "{}", o.text);
}

#[test]
fn the_allow_list_is_shrink_only_through_the_gate() {
    let root = allow_repo("r-p-allow-shrink", "deploy/README.md # why\n");
    let allow = root.join(".telos/placement-allow").display().to_string();
    // adding an entry is refused
    let grow = json!({"tool_name": "Write", "tool_input": {"file_path": allow, "content": "deploy/README.md # why\ndeploy/net/guest.yml # why\n"}, "cwd": root, "session_id": "r-p-allow-shrink"}).to_string();
    let o = run_in(&root, &["gate"], Some(&grow));
    assert_eq!(o.code, 2, "{}", o.text);
    assert!(o.text.contains("shrink-only"), "{}", o.text);
    // removing one is allowed
    let shrink = json!({"tool_name": "Write", "tool_input": {"file_path": allow, "content": ""}, "cwd": root, "session_id": "r-p-allow-shrink"}).to_string();
    assert_eq!(run_in(&root, &["gate"], Some(&shrink)).code, 0);
    // and a shell write to it is refused outright: its new text cannot be read exactly
    let o = run_in(&root, &["gate"], Some(&json!({"tool_name": "Bash", "tool_input": {"command": format!("echo 'deploy/net/guest.yml # why' >> {allow}")}, "cwd": root, "session_id": "r-p-allow-shrink"}).to_string()));
    assert_eq!(o.code, 2, "{}", o.text);
    assert!(o.text.contains(TAG), "{}", o.text);
}

/// A row is one line; `\n` stands for a newline and `\t` for a tab.
fn unescape(cmd: &str) -> String {
    if cmd.contains("\\n") || cmd.contains("\\t") {
        cmd.replace("\\n", "\n").replace("\\t", "\t")
    } else {
        cmd.to_string()
    }
}
