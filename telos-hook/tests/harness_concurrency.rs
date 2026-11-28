//! The DoD's concurrency proof: two simultaneous tasks in ONE repository keep
//! separate harnesses, never clobber each other, and leave zero `.harness/`
//! artifacts in the working tree.
//!
//! This runs the real `telos-hook` binary twice, concurrently, in one repository —
//! not two in-process stores, because the defect being retired was two *processes*
//! writing one repo-root file. Everything here is an assertion on the working
//! tree and on what each task can see, never on an internal field.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::{Arc, Barrier};

const BIN: &str = env!("CARGO_BIN_EXE_telos-hook");

struct Env {
    _root: tempfile::TempDir,
    repo: PathBuf,
    store: PathBuf,
    home: PathBuf,
}

/// A real git repository with two rule-bearing documents, an isolated store, and
/// an isolated `$HOME` (so the user-level documents on this host cannot make the
/// compiled constraint list depend on who runs the test).
fn env() -> Env {
    let root = tempfile::tempdir().unwrap();
    let repo = root.path().join("repo");
    let store = root.path().join("store");
    let home = root.path().join("home");
    for d in [&repo, &store, &home] {
        std::fs::create_dir_all(d).unwrap();
    }
    // A real git repository: the key's repo half comes from `remote.origin.url`, and
    // the "zero artifacts" assertion is made with `git status`, so the fixture has to
    // be a repository git itself accepts.
    let git = |args: &[&str]| {
        let out = Command::new("git")
            .args(args)
            .current_dir(&repo)
            .env("HOME", &home)
            .output()
            .expect("git runs");
        assert!(
            out.status.success(),
            "git {args:?}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    };
    git(&["init", "-q", "-b", "main"]);
    git(&[
        "remote",
        "add",
        "origin",
        "git@github.com:webfold-ai/telos.git",
    ]);
    std::fs::write(repo.join("AGENTS.md"), "# Rules\n\n- Never edit a file whose path contains `.env`.\n- You must always run the tests.\n")
        .unwrap();
    std::fs::write(
        repo.join("Cargo.toml"),
        "[package]\nname = \"fixture\"\nversion = \"0.1.0\"\n",
    )
    .unwrap();
    Env {
        _root: root,
        repo,
        store,
        home,
    }
}

fn hook(env: &Env, args: &[&str]) -> Command {
    let mut cmd = Command::new(BIN);
    cmd.args(args)
        .env("HOME", &env.home)
        .env("TELOS_HARNESS_DIR", &env.store)
        .current_dir(&env.repo)
        .env_remove("TELOS_TASK_ID")
        .env_remove("OPERATELY_TASK_ID")
        .env_remove("TELOS_SESSION_ID")
        .env_remove("PI_SESSION_ID")
        .env_remove("CLAUDE_SESSION_ID")
        .env_remove("CODEX_SESSION_ID");
    cmd
}

fn run(env: &Env, args: &[&str]) -> Output {
    hook(env, args)
        .output()
        .expect("the telos-hook binary runs")
}

fn stdout(o: &Output) -> String {
    String::from_utf8_lossy(&o.stdout).to_string()
}

fn stderr(o: &Output) -> String {
    String::from_utf8_lossy(&o.stderr).to_string()
}

fn state(env: &Env, task: &str) -> String {
    let repo = env.repo.display().to_string();
    let o = run(
        env,
        &[
            "harness",
            "state",
            "--repo",
            &repo,
            "--task-id",
            task,
            "--json",
        ],
    );
    stdout(&o)
}

#[test]
fn two_simultaneous_tasks_in_one_repo_are_isolated_and_leave_zero_harness_artifacts() {
    let env = env();
    let repo = env.repo.display().to_string();
    let barrier = Arc::new(Barrier::new(2));

    // Both processes start from the same barrier, so their `generate`s really do
    // overlap in one repository — which is exactly what used to overwrite the
    // single `.harness/harness.json` slot.
    let gen = |task_id: &'static str, task: &'static str| {
        let (repo, home, store, barrier) = (
            repo.clone(),
            env.home.clone(),
            env.store.clone(),
            Arc::clone(&barrier),
        );
        std::thread::spawn(move || {
            barrier.wait();
            Command::new(BIN)
                .args([
                    "harness",
                    "generate",
                    task,
                    "--repo",
                    &repo,
                    "--task-id",
                    task_id,
                ])
                .env("HOME", &home)
                .env("TELOS_HARNESS_DIR", &store)
                .env_remove("TELOS_TASK_ID")
                .output()
                .expect("the telos-hook binary runs")
        })
    };
    let a = gen("task-A", "task A: port the receipt schema");
    let b = gen("task-B", "task B: cut the wizard over");
    let (a, b) = (a.join().unwrap(), b.join().unwrap());
    assert!(a.status.success(), "task A generate failed: {}", stderr(&a));
    assert!(b.status.success(), "task B generate failed: {}", stderr(&b));

    // Neither task sees the other's harness. This is the clobber, asserted.
    let sa = state(&env, "task-A");
    let sb = state(&env, "task-B");
    assert!(sa.contains("task A: port the receipt schema"), "{sa}");
    assert!(!sa.contains("task B"), "task A sees task B's harness: {sa}");
    assert!(sb.contains("task B: cut the wizard over"), "{sb}");
    assert!(!sb.contains("task A"), "task B sees task A's harness: {sb}");

    // A phase move on one task is invisible to the other — the old slot could not
    // tell the two apart, so this is the assertion that would have failed there.
    let o = run(
        &env,
        &[
            "harness",
            "phase",
            "Build",
            "--repo",
            &repo,
            "--task-id",
            "task-A",
        ],
    );
    assert!(o.status.success(), "phase failed: {}", stderr(&o));
    let sa = state(&env, "task-A");
    let sb = state(&env, "task-B");
    assert!(sa.contains("\"phase\":\"Build\""), "{sa}");
    assert!(
        sb.contains("\"phase\":\"Harness\""),
        "task B's phase moved with task A's: {sb}"
    );

    // Two keys, two durable logs, both outside the repository.
    let repo_dirs: Vec<PathBuf> = std::fs::read_dir(&env.store)
        .unwrap()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.is_dir())
        .collect();
    assert_eq!(
        repo_dirs.len(),
        1,
        "one directory for the one repository: {repo_dirs:?}"
    );
    let logs: Vec<PathBuf> = std::fs::read_dir(&repo_dirs[0])
        .unwrap()
        .flatten()
        .map(|e| e.path())
        // iotadb-log keeps a `.checkpoint` sidecar beside each log: that is the
        // durable record of the last committed offset, not a second harness.
        .filter(|p| p.extension().and_then(|e| e.to_str()) == Some("log"))
        .collect();
    let log_text: Vec<String> = logs.iter().map(|p| p.display().to_string()).collect();
    assert_eq!(logs.len(), 2, "one durable log per key: {log_text:?}");
    assert!(
        logs.iter().any(|p| p.ends_with("task-A.log")),
        "{log_text:?}"
    );
    assert!(
        logs.iter().any(|p| p.ends_with("task-B.log")),
        "{log_text:?}"
    );
    for p in &logs {
        assert!(
            !p.starts_with(&env.repo),
            "a log inside the repository: {}",
            p.display()
        );
    }

    // THE DoD ASSERTION: zero `.harness/` artifacts in the working tree, and a
    // clean `git status` — no generated file, no `.harness.merged/`, nothing to
    // hide with skip-worktree.
    for artifact in [
        ".harness",
        ".harness.merged",
        ".harness/harness.json",
        ".harness/HARNESS.md",
    ] {
        assert!(
            !env.repo.join(artifact).exists(),
            "the harness wrote a repo artifact: {}",
            env.repo.join(artifact).display()
        );
    }
    let status = Command::new("git")
        .args(["-C", &repo, "status", "--porcelain"])
        .output()
        .expect("git runs");
    assert!(
        status.status.success(),
        "git status failed: {}",
        String::from_utf8_lossy(&status.stderr)
    );
    let porcelain = String::from_utf8_lossy(&status.stdout);
    assert!(
        !porcelain.contains(".harness"),
        "the working tree gained a .harness artifact after two concurrent generates:\n{porcelain}"
    );
    // Not just `.harness/`: nothing at all was generated. The only untracked paths
    // are the two documents the fixture shipped with.
    let mut untracked: Vec<&str> = porcelain
        .lines()
        .filter_map(|l| l.strip_prefix("?? "))
        .map(str::trim)
        .collect();
    untracked.sort_unstable();
    assert_eq!(
        untracked,
        vec!["AGENTS.md", "Cargo.toml"],
        "a generate wrote into the tree:\n{porcelain}"
    );
}

#[test]
fn a_third_task_does_not_reuse_another_tasks_key_and_a_missing_identity_is_refused() {
    let env = env();
    let repo = env.repo.display().to_string();
    // No identity at all: refusing is the point — an unkeyed harness is the
    // shared slot this replaces.
    let o = run(
        &env,
        &["harness", "generate", "an unkeyed task", "--repo", &repo],
    );
    assert!(!o.status.success(), "an unkeyed generate must be refused");
    assert!(
        stderr(&o).contains("no task id and no session id"),
        "{}",
        stderr(&o)
    );

    // A task keyed by a session id instead of a task id is still its own key.
    let o = hook(
        &env,
        &[
            "harness",
            "generate",
            "session-scoped task",
            "--repo",
            &repo,
        ],
    )
    .env("TELOS_SESSION_ID", "sess-1")
    .output()
    .unwrap();
    assert!(o.status.success(), "{}", stderr(&o));
    let o = run(
        &env,
        &[
            "harness",
            "state",
            "--repo",
            &repo,
            "--task-id",
            "sess-1",
            "--json",
        ],
    );
    assert!(stdout(&o).contains("session-scoped task"), "{}", stdout(&o));

    assert!(!env.repo.join(".harness").exists());
}

#[test]
fn the_gate_allows_reads_and_refuses_a_mutating_command_until_a_harness_is_fresh() {
    let env = env();
    let repo = env.repo.display().to_string();

    let gate = |payload: &str| {
        use std::io::Write;
        let mut child = hook(&env, &["gate"])
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .spawn()
            .expect("the gate starts");
        child
            .stdin
            .as_mut()
            .unwrap()
            .write_all(payload.as_bytes())
            .unwrap();
        child.wait_with_output().unwrap()
    };

    // A read is always allowed: the loop must be able to look before it describes.
    let o = gate(&format!(
        r#"{{"tool_name":"Bash","tool_input":{{"command":"ls -la"}},"cwd":"{repo}","session_id":"sess-1"}}"#
    ));
    assert!(o.status.success(), "a read must pass: {}", stderr(&o));

    // A mutation with no harness is refused, with the reason on stderr (exit 2 is
    // the Claude Code "block, and show the model" contract).
    let o = gate(&format!(
        r#"{{"tool_name":"Bash","tool_input":{{"command":"cargo build --release"}},"cwd":"{repo}","session_id":"sess-1"}}"#
    ));
    assert_eq!(
        o.status.code(),
        Some(2),
        "a mutation with no harness must block: {}",
        stdout(&o)
    );
    assert!(stderr(&o).contains("no-harness"), "{}", stderr(&o));

    // The floor is absolute, whatever the harness says.
    let o = hook(
        &env,
        &["harness", "generate", "the gate's task", "--repo", &repo],
    )
    .env("TELOS_SESSION_ID", "sess-1")
    .output()
    .unwrap();
    assert!(o.status.success(), "{}", stderr(&o));
    let o = gate(&format!(
        r#"{{"tool_name":"Edit","tool_input":{{"file_path":"{repo}/.env"}},"cwd":"{repo}","session_id":"sess-1"}}"#
    ));
    assert_eq!(
        o.status.code(),
        Some(2),
        "the machine floor must refuse .env"
    );
    assert!(stderr(&o).contains("machine-floor"), "{}", stderr(&o));

    // And with a fresh harness, the same mutation passes.
    let o = gate(&format!(
        r#"{{"tool_name":"Bash","tool_input":{{"command":"cargo build --release"}},"cwd":"{repo}","session_id":"sess-1"}}"#
    ));
    assert!(
        o.status.success(),
        "a fresh harness authorises the mutation: {}",
        stderr(&o)
    );

    // A source document edit stales it, and the gate closes again.
    std::fs::write(
        env.repo.join("AGENTS.md"),
        "# Rules\n\n- Never edit `.env`.\n- You must run the tests.\n- You must also run clippy.\n",
    )
    .unwrap();
    let o = gate(&format!(
        r#"{{"tool_name":"Bash","tool_input":{{"command":"cargo build --release"}},"cwd":"{repo}","session_id":"sess-1"}}"#
    ));
    assert_eq!(
        o.status.code(),
        Some(2),
        "an edited source must stale the harness"
    );
    assert!(stderr(&o).contains("stale-harness"), "{}", stderr(&o));
    assert!(!Path::new(&repo).join(".harness").exists());
}
