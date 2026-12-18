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

/// The COMMITTED `.telos/placement-allow` of the `{ALLOW}` fixture.
const COMMITTED: &str = "deploy/README.md # says the address is forbidden\n";

/// A fixture repository with a real commit, so the floor can compare a write with `git show HEAD:<path>`.
fn allow_fixture(name: &str, committed: Option<&str>, working: Option<&str>) -> PathBuf {
    let root = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(name);
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(root.join(".telos")).unwrap();
    std::fs::create_dir_all(root.join("deploy/net")).unwrap();
    let git = |args: &[&str]| {
        let o = Command::new("git")
            .arg("-C")
            .arg(&root)
            .args(args)
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("HOME", &root)
            .env("GIT_AUTHOR_NAME", "telos")
            .env("GIT_AUTHOR_EMAIL", "telos@example.invalid")
            .env("GIT_COMMITTER_NAME", "telos")
            .env("GIT_COMMITTER_EMAIL", "telos@example.invalid")
            .output()
            .unwrap_or_else(|e| panic!("git {args:?}: {e}"));
        assert!(o.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&o.stderr));
    };
    git(&["init", "-q", "-b", "main"]);
    // Orca item 331 follow-up: the live gate reads its placement policy from the host paths, so the fixture installs the
    // DOCUMENTATION policy there (HOME is this root) and each test judges for the reason it is about.
    std::fs::create_dir_all(root.join(".config/telos")).unwrap();
    std::fs::write(
        root.join(".config/telos/placement-policy.json"),
        telos_harness::owner_floor::documentation_policy_json(),
    )
    .unwrap();
    match committed {
        Some(c) => std::fs::write(root.join(".telos/placement-allow"), c).unwrap(),
        None => std::fs::write(root.join("deploy/README.md"), "the segment list\n").unwrap(),
    }
    git(&["add", "-A"]);
    git(&["commit", "-q", "-m", "the allow-list"]);
    if let Some(w) = working {
        std::fs::write(root.join(".telos/placement-allow"), w).unwrap();
    }
    root
}

/// The three fixture repositories the table's `{ALLOW*}` placeholders name. Built once per test binary: several tests
/// read the table concurrently and a repository must not be re-created under them.
fn fixtures() -> &'static (PathBuf, PathBuf, PathBuf) {
    static F: std::sync::OnceLock<(PathBuf, PathBuf, PathBuf)> = std::sync::OnceLock::new();
    F.get_or_init(|| {
        let allow = allow_fixture("r-p-table-allow", Some(COMMITTED), None);
        let wide = allow_fixture("r-p-table-allow-wide", Some(COMMITTED), Some(&format!("{COMMITTED}deploy/net/guest.yml # smuggled in place\n")));
        let untracked = allow_fixture("r-p-table-allow-untracked", None, Some("deploy/README.md # why\n"));
        (allow, wide, untracked)
    })
}

fn rows() -> Vec<(i32, &'static str, String)> {
    let (allow, wide, untracked) = fixtures();
    TABLE
        .lines()
        .filter(|l| !l.trim().is_empty() && !l.starts_with('#'))
        .map(|l| {
            let mut it = l.splitn(3, '\t');
            let code = it.next().unwrap();
            let tool = it.next().unwrap();
            let payload = it.next().unwrap();
            let payload = payload
                .replace("{ALLOWWIDE}", &wide.display().to_string())
                .replace("{ALLOWUNTRACKED}", &untracked.display().to_string())
                .replace("{ALLOW}", &allow.display().to_string());
            (code.trim().parse().unwrap(), tool.trim(), if tool.trim() == "Bash" { unescape(&payload) } else { payload.to_string() })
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
    // The hook's binding record is the source of a bound session (never a tool argument).
    let binding = home.join(".pi/state/peregrine-governance");
    std::fs::create_dir_all(&binding).unwrap();
    std::fs::write(
        binding.join("binding.json"),
        r#"{"taskId":"orchestrate-active-pi-11-FJNEflstpE6xKp7tB2o4OR","sessionId":null,"cwd":"","verified":true,"at":"2026-12-18T00:00:00+00:00"}"#,
    )
    .unwrap();
    std::fs::write(home.join("work/.git/config"), "[core]\n bare = false\n[remote \"origin\"]\n url = https://example.invalid/synthetic/r-p-table.git\n").unwrap();
    // Orca item 331 follow-up: the live gate reads its placement policy from the host paths, so the fixture installs
    // the DOCUMENTATION policy there (HOME/.config/telos/placement-policy.json) and the rows are judged as the table
    // expects. A hook with no policy at all is closed; `without_a_policy...` below is that state.
    let config = home.join("work/.config/telos");
    std::fs::create_dir_all(&config).unwrap();
    std::fs::write(config.join("placement-policy.json"), telos_harness::owner_floor::documentation_policy_json()).unwrap();
    home
}

/// A HOME with a repository and NO placement policy anywhere under it.
fn empty_fixture() -> PathBuf {
    let home = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("r-p-table-home-empty");
    let _ = std::fs::remove_dir_all(&home);
    std::fs::create_dir_all(home.join("work/.git")).unwrap();
    std::fs::write(home.join("work/.git/config"), "[core]\n bare = false\n").unwrap();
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
    run_in_with_path(dir, "/usr/bin:/bin:/usr/local/bin", args, stdin)
}

fn run_in_with_path(dir: &Path, path: &str, args: &[&str], stdin: Option<&str>) -> Out {
    let mut c = Command::new(bin());
    c.args(args)
        .env_clear()
        .env("PATH", path)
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

/// The same pinned environment, recognised as a workstation (`TELOS_WORKSTATION=1`), so R-C and the placement
/// tripwire in `Host::from_env` are active.
fn run_on_workstation(dir: &Path, args: &[&str], stdin: Option<&str>) -> Out {
    let mut c = Command::new(bin());
    c.args(args)
        .env_clear()
        .env("PATH", "/usr/bin:/bin:/usr/local/bin")
        .env("HOME", dir)
        .env("TELOS_HARNESS_GATE", "off")
        .env("TELOS_WORKSTATION", "1")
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
    Out {
        code: o.status.code().unwrap_or(-1),
        text: format!(
            "{}{}",
            String::from_utf8_lossy(&o.stdout),
            String::from_utf8_lossy(&o.stderr)
        ),
    }
}

const TAG: &str = "[owner-floor R-P]";

#[test]
fn without_a_policy_on_the_host_the_placement_floor_is_closed_and_names_the_paths() {
    // Orca item 331 follow-up: no policy at any host path and none compiled in that can judge -> R-P refuses every
    // placement, and the refusal names every path it looked in. An owner's build with a compiled private policy
    // judges instead, so the closed assertions are made only of a documentation build on a host with no system policy.
    if matches!(
        telos_harness::owner_floor::compiled_placement().0.source,
        telos_harness::owner_floor::PolicySource::Private
    ) || std::path::Path::new(telos_harness::owner_floor::SYSTEM_POLICY_PATH).exists()
    {
        return;
    }
    let home = empty_fixture();
    let dir = home.join("work");
    let body = json!({
        "tool_name": "Bash",
        "tool_input": { "command": "pct set 8123 --net0 bridge=vmbr9" },
        "cwd": &dir,
        "session_id": "r-p-empty"
    })
    .to_string();
    let o = run_in(&dir, &["gate"], Some(&body));
    assert_eq!(o.code, 2, "{}", o.text);
    assert!(o.text.contains(TAG), "{}", o.text);
    for p in ["/.config/telos/placement-policy.json", "/etc/telos/placement-policy.json"] {
        assert!(o.text.contains(p), "{p} is not named in: {}", o.text);
    }
}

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
    let o = via_gate(
        &home,
        "Bash",
        "pct set 8123 --hostname example-one --net0 bridge=vmbr9",
    );
    assert_eq!(o.code, 2, "{}", o.text);
    assert!(o.text.contains(TAG), "{}", o.text);
}

#[test]
fn on_a_workstation_a_hook_built_with_the_documentation_policy_fails_closed() {
    // Orca item 331: the documentation map names no real network. A hook rebuilt from the public source and installed
    // on a recognised workstation must not be silently inert there: R-P is CLOSED and every refusal says why. A build
    // given a private policy judges by it instead, so the closed assertions are made only of a documentation build.
    let home = fixture();
    let dir = home.join("work");
    let documented = matches!(
        telos_harness::owner_floor::compiled_placement().0.source,
        telos_harness::owner_floor::PolicySource::Documentation
    );
    let body = |tool: &str, input: Value| {
        json!({"tool_name": tool, "tool_input": input, "cwd": &dir, "session_id": "r-p-closed"})
            .to_string()
    };
    let place = body(
        "Bash",
        json!({"command": "pct set 8123 --hostname doc-two --net0 bridge=vmbr362,ip=198.51.100.26/24"}),
    );
    let write = body(
        "Write",
        json!({"file_path": "/repo/deploy/net/guest.yml", "content": "bridge: vmbr362\n"}),
    );
    let read = body("Bash", json!({"command": "pct config 8123"}));
    // the control: off the workstation the documentation policy judges the documentation vectors
    let o = run_in(&dir, &["gate"], Some(&place));
    assert_eq!(o.code, 0, "an allowed row off the workstation: {}", o.text);
    let on = |b: &str| run_on_workstation(&dir, &["gate"], Some(b));
    let p = on(&place);
    let w = on(&write);
    if documented {
        assert_eq!(
            p.code, 2,
            "a placement on a workstation with the documentation policy: {}",
            p.text
        );
        assert!(
            p.text.contains(TAG)
                && p.text.contains("documentation placement policy")
                && p.text.contains("fail closed"),
            "{}",
            p.text
        );
        assert_eq!(
            w.code, 2,
            "a deployment-tree write on a workstation with the documentation policy: {}",
            w.text
        );
        assert!(
            w.text.contains(TAG) && w.text.contains("cannot be judged"),
            "{}",
            w.text
        );
    } else {
        assert!(
            p.code == 0 || (p.code == 2 && p.text.contains(TAG)),
            "{}",
            p.text
        );
    }
    // a read is not a placement: R-P never refuses it, closed or not
    let r = on(&read);
    assert_eq!(r.code, 0, "{}", r.text);
}

#[test]
fn an_allowed_row_is_allowed_through_both_entry_points() {
    let home = fixture();
    for (tool, payload) in [
        ("Bash", "pct config 8123"),
        (
            "Bash",
            "pct set 8123 --hostname example-one --net0 bridge=vmbr362,ip=198.51.100.26/24",
        ),
        (
            "Write",
            r#"{"file_path":"/repo/deploy/net/guest.yml","content":"bridge=vmbr362\n"}"#,
        ),
    ] {
        let g = via_gate(&home, tool, payload);
        let p = via_pi(&home, tool, payload);
        assert_eq!(g.code, 0, "gate refused an allowed row: {tool} {payload} :: {}", g.text);
        assert_eq!(p.code, 0, "pi refused an allowed row: {tool} {payload} :: {}", p.text);
    }
}



// ---------------------------------------------------------------------------
// The exception mechanism: .telos/placement-allow, committed baseline only
// ---------------------------------------------------------------------------

#[test]
fn the_allow_list_permits_the_one_forbidden_mention_and_nothing_else() {
    let root = allow_fixture("r-p-allow", Some("deploy/README.md # says the address is forbidden\n"), None);
    let readme = root.join("deploy/README.md");
    let guest = root.join("deploy/net/guest.yml");
    let readme_s = readme.display().to_string();
    let guest_s = guest.display().to_string();

    // a path entry covers the whole file
    let body = json!({"tool_name": "Write", "tool_input": {"file_path": readme_s, "content": "192.0.2.0/24 is forbidden\n"}, "cwd": root, "session_id": "r-p-allow"}).to_string();
    let o = run_in(&root, &["gate"], Some(&body));
    assert_eq!(o.code, 0, "the allow-list must cover the README: {}", o.text);

    // and nothing else
    let body = json!({"tool_name": "Write", "tool_input": {"file_path": guest_s, "content": "bridge=vmbr9\n"}, "cwd": root, "session_id": "r-p-allow"}).to_string();
    let o = run_in(&root, &["gate"], Some(&body));
    assert_eq!(o.code, 2, "{}", o.text);
    assert!(o.text.contains(TAG), "{}", o.text);
}

#[test]
fn a_line_matcher_covers_only_the_line_it_matches() {
    let root = allow_fixture(
        "r-p-allow-line",
        Some("192.0.2.0/24 is forbidden # the point of the README\n"),
        None,
    );
    let readme = root.join("deploy/README.md").display().to_string();
    let covered = json!({"tool_name": "Write", "tool_input": {"file_path": readme, "content": "192.0.2.0/24 is forbidden\n"}, "cwd": root, "session_id": "r-p-allow-line"}).to_string();
    assert_eq!(run_in(&root, &["gate"], Some(&covered)).code, 0);
    let uncovered = json!({"tool_name": "Write", "tool_input": {"file_path": readme, "content": "guest at 192.0.2.23\n"}, "cwd": root, "session_id": "r-p-allow-line"}).to_string();
    let o = run_in(&root, &["gate"], Some(&uncovered));
    assert_eq!(o.code, 2, "{}", o.text);
    assert!(o.text.contains(TAG), "{}", o.text);
}

#[test]
fn the_allow_list_may_only_lose_lines_through_the_gate() {
    let root = allow_fixture("r-p-allow-write", Some("deploy/README.md # why\n"), None);
    let allow = root.join(".telos/placement-allow").display().to_string();
    // adding an entry is refused, and the refusal names the committed baseline
    let grow = json!({"tool_name": "Write", "tool_input": {"file_path": allow, "content": "deploy/README.md # why\ndeploy/net/guest.yml # why\n"}, "cwd": root, "session_id": "r-p-allow-write"}).to_string();
    let o = run_in(&root, &["gate"], Some(&grow));
    assert_eq!(o.code, 2, "{}", o.text);
    assert!(o.text.contains("may only LOSE lines") && o.text.contains("committed baseline"), "{}", o.text);
    // editing a line is refused
    let edit = json!({"tool_name": "Write", "tool_input": {"file_path": allow, "content": "deploy/README.md # a different reason\n"}, "cwd": root, "session_id": "r-p-allow-write"}).to_string();
    assert_eq!(run_in(&root, &["gate"], Some(&edit)).code, 2);
    // removing one is allowed, and so is rewriting the committed content unchanged
    let shrink = json!({"tool_name": "Write", "tool_input": {"file_path": allow, "content": ""}, "cwd": root, "session_id": "r-p-allow-write"}).to_string();
    assert_eq!(run_in(&root, &["gate"], Some(&shrink)).code, 0);
    let same = json!({"tool_name": "Write", "tool_input": {"file_path": allow, "content": "deploy/README.md # why\n"}, "cwd": root, "session_id": "r-p-allow-write"}).to_string();
    assert_eq!(run_in(&root, &["gate"], Some(&same)).code, 0);
    // and a shell write to it is refused outright: its new text cannot be read exactly
    let o = run_in(&root, &["gate"], Some(&json!({"tool_name": "Bash", "tool_input": {"command": format!("echo 'deploy/net/guest.yml # why' >> {allow}")}, "cwd": root, "session_id": "r-p-allow-write"}).to_string()));
    assert_eq!(o.code, 2, "{}", o.text);
    assert!(o.text.contains(TAG), "{}", o.text);
    // the reviewer's exploit: an in-place insert that used to pass the gate
    let o = run_in(&root, &["gate"], Some(&json!({"tool_name": "Bash", "tool_input": {"command": format!("sed -i '1i deploy/net/guest.yml # why' {allow}")}, "cwd": root, "session_id": "r-p-allow-write"}).to_string()));
    assert_eq!(o.code, 2, "{}", o.text);
    assert!(o.text.contains(TAG), "{}", o.text);
}

#[test]
fn coverage_is_read_from_the_committed_version_not_the_working_tree() {
    let root = allow_fixture("r-p-allow-wide", Some("deploy/README.md # why\n"), Some("deploy/README.md # why\ndeploy/net/guest.yml # smuggled\n"));
    let guest = root.join("deploy/net/guest.yml").display().to_string();
    let w = json!({"tool_name": "Write", "tool_input": {"file_path": guest, "content": "bridge=vmbr9\n"}, "cwd": root, "session_id": "r-p-allow-wide"}).to_string();
    let o = run_in(&root, &["gate"], Some(&w));
    assert_eq!(o.code, 2, "an entry that exists only in the working tree grants nothing: {}", o.text);
    assert!(o.text.contains(TAG), "{}", o.text);
}

#[test]
fn an_untracked_allow_list_fails_closed() {
    let root = allow_fixture("r-p-allow-untracked-gate", None, Some("deploy/README.md # why\n"));
    let allow = root.join(".telos/placement-allow").display().to_string();
    let w = json!({"tool_name": "Write", "tool_input": {"file_path": allow, "content": ""}, "cwd": root, "session_id": "r-p-allow-untracked"}).to_string();
    let o = run_in(&root, &["gate"], Some(&w));
    assert_eq!(o.code, 2, "{}", o.text);
    assert!(o.text.contains("fails closed"), "{}", o.text);
}

#[test]
fn without_git_on_the_path_the_allow_list_write_fails_closed() {
    // git unavailable: the committed baseline cannot be read, so the write is refused
    let root = allow_fixture("r-p-allow-no-git", Some("deploy/README.md # why\n"), None);
    let allow = root.join(".telos/placement-allow").display().to_string();
    let w = json!({"tool_name": "Write", "tool_input": {"file_path": allow, "content": ""}, "cwd": root, "session_id": "r-p-allow-no-git"}).to_string();
    let o = run_in_with_path(&root, "/nonexistent-telos-bin", &["gate"], Some(&w));
    assert_eq!(o.code, 2, "{}", o.text);
    assert!(o.text.contains("fails closed") && o.text.contains(TAG), "{}", o.text);
    // and with git on the path the same write (a pure deletion) is allowed: the control
    let o = run_in(&root, &["gate"], Some(&w));
    assert_eq!(o.code, 0, "{}", o.text);
}

/// A row is one line; `\n` stands for a newline and `\t` for a tab.
fn unescape(cmd: &str) -> String {
    if cmd.contains("\\n") || cmd.contains("\\t") {
        cmd.replace("\\n", "\n").replace("\\t", "\t")
    } else {
        cmd.to_string()
    }
}
