//! The session-transcript I/O floor: an agent never reads, watches or walks a chat transcript
//! from the filesystem, and every refusal names the route that replaces it.
//!
//! The transcripts are served read-only by agentvfs (`webfold-ai/agentvfs`), one mount per
//! family. This floor is what makes that mount the only way in.
//!
//! Integration tests are their own crate, so `lib.rs`'s `cfg_attr(test, allow(...))` doesn't
//! reach here — same rationale as elsewhere in this workspace: `.expect(...)` for setup is fine in
//! test code.
#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)]

use serde_json::json;
use std::path::Path;
use telos_harness::read_floor::{check, Floor, Refusal};

fn home() -> &'static Path {
    Path::new("/home/u")
}

fn bash(cmd: &str) -> Result<(), Refusal> {
    check(
        "Bash",
        &json!({"command": cmd}),
        Path::new("/home/u/work/repo"),
        home(),
    )
}

fn tool(name: &str, input: serde_json::Value) -> Result<(), Refusal> {
    check(name, &input, Path::new("/home/u/work/repo"), home())
}

fn refused(r: Result<(), Refusal>, what: &str) -> Refusal {
    match r {
        Ok(()) => panic!("expected a refusal for `{what}`"),
        Err(e) => e,
    }
}

// ---------------------------------------------------------------------------
// Class (a): a content reader handed a transcript
// ---------------------------------------------------------------------------

#[test]
fn a_content_reader_on_a_transcript_is_refused() {
    for cmd in [
        "cat ~/.pi/agent/sessions/proj/s.jsonl",
        "head -n 1 ~/.codex/sessions/2026/09/27/rollout-x.jsonl",
        "tail -f ~/.claude/projects/proj/s.jsonl",
        "jq . ~/.claude/projects/proj/s.jsonl",
        "less ~/.pi/agent/sessions/proj/s.jsonl",
        "sed -n 1p ~/.codex/sessions/2026/09/27/rollout-x.jsonl",
        "rg foo ~/.pi/agent/sessions",
        "grep -r foo ~/.claude/projects",
        "python3 -c 'print(open(\"/home/u/.pi/agent/sessions/proj/s.jsonl\").read())'",
    ] {
        let r = refused(bash(cmd), cmd);
        assert_eq!(r.floor, Floor::SessionTranscript, "{cmd}");
        assert_eq!(r.rule, "session-transcript", "{cmd}");
    }
}

// ---------------------------------------------------------------------------
// Class (b): a tree walk rooted in a transcript tree
// ---------------------------------------------------------------------------

#[test]
fn a_tree_walk_over_a_transcript_tree_is_refused() {
    for cmd in [
        "find ~/.pi/agent/sessions -name '*.jsonl'",
        "find /home/u/.codex/sessions -type f",
        "rg --files ~/.claude/projects",
        "fd jsonl ~/.pi/agent/sessions",
        "grep -r needle ~/.codex/sessions",
        "du -sh ~/.pi/agent/sessions",
        "ls ~/.pi/agent/sessions",
        "tree ~/.claude/projects",
    ] {
        let r = refused(bash(cmd), cmd);
        assert_eq!(r.floor, Floor::SessionTranscript, "{cmd}");
    }
}

// ---------------------------------------------------------------------------
// Class (c): a watcher or a poll loop over a transcript tree
// ---------------------------------------------------------------------------

#[test]
fn a_watcher_over_a_transcript_tree_is_refused() {
    for cmd in [
        "inotifywait -m ~/.pi/agent/sessions",
        "fswatch -r ~/.codex/sessions",
        "entr ~/.claude/projects",
        "tail -F ~/.pi/agent/sessions/proj/s.jsonl",
        "while true; do cat ~/.pi/agent/sessions/proj/s.jsonl; sleep 2; done",
    ] {
        let r = refused(bash(cmd), cmd);
        assert_eq!(r.floor, Floor::SessionTranscript, "{cmd}");
    }
}

// ---------------------------------------------------------------------------
// The tools, not just the shell
// ---------------------------------------------------------------------------

#[test]
fn the_read_grep_and_glob_tools_are_floored() {
    let r = refused(
        tool(
            "Read",
            json!({"file_path": "/home/u/.pi/agent/sessions/proj/s.jsonl"}),
        ),
        "Read",
    );
    assert_eq!(r.floor, Floor::SessionTranscript);

    let r = refused(
        tool(
            "Grep",
            json!({"pattern": "needle", "path": "/home/u/.codex/sessions"}),
        ),
        "Grep",
    );
    assert_eq!(r.floor, Floor::SessionTranscript);

    let r = refused(
        tool(
            "Glob",
            json!({"pattern": "**/*.jsonl", "path": "/home/u/.claude/projects"}),
        ),
        "Glob",
    );
    assert_eq!(r.floor, Floor::SessionTranscript);
}

#[test]
fn the_pi_spellings_are_floored() {
    let r = refused(
        tool(
            "bash",
            json!({"command": "cat ~/.pi/agent/sessions/proj/s.jsonl"}),
        ),
        "bash",
    );
    assert_eq!(r.floor, Floor::SessionTranscript);

    let r = refused(
        tool(
            "read",
            json!({"path": "/home/u/.codex/sessions/2026/09/27/rollout-x.jsonl"}),
        ),
        "read",
    );
    assert_eq!(r.floor, Floor::SessionTranscript);

    let r = refused(
        tool(
            "grep",
            json!({"pattern": "x", "path": "/home/u/.claude/projects"}),
        ),
        "grep",
    );
    assert_eq!(r.floor, Floor::SessionTranscript);
}

// ---------------------------------------------------------------------------
// The refusal must never dead-end the agent
// ---------------------------------------------------------------------------

#[test]
fn every_refusal_names_the_route_to_the_same_information() {
    let r = refused(
        bash("cat ~/.pi/agent/sessions/proj/s.jsonl"),
        "refusal route",
    );
    let m = r.message();
    assert!(m.contains("agentvfs"), "{m}");
    assert!(m.contains("`pi`"), "{m}");
    assert!(m.contains("/home/u/.pi/agent/sessions"), "{m}");
    assert!(m.contains("session-io-floor"), "{m}");
    // OUR stack is named first; Orca is the compatibility fallback only.
    let ours = m.find("memoryfold.session_search").expect("names our stack");
    let orca = m.find("orca-ide").expect("keeps the Orca fallback");
    assert!(ours < orca, "Orca is named before our stack: {m}");
    assert!(m.contains("memoryfold.doc_search"), "{m}");
    assert!(m.contains("conduit.sessions_list"), "{m}");
    assert!(m.contains("ptyktos.tree_search"), "{m}");
    assert!(m.contains("webfold_index_file_search"), "{m}");

    // The Orca store has no agentvfs mount, so it names the command instead.
    let r = refused(
        bash("cat ~/.config/orca/agent-session-domain.db"),
        "orca store",
    );
    let m = r.message();
    assert!(m.contains("orca-ide agent read"), "{m}");
}

// ---------------------------------------------------------------------------
// Positive control: ordinary work is untouched
// ---------------------------------------------------------------------------

/// A real git repository, so the positive control exercises the *harness* path too and not
/// only the "no repository, nothing to authorise against" abstention.
fn git_repo() -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("session-io-floor-repo-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("mkdir");
    std::fs::write(dir.join("main.rs"), "fn main() {}\n").expect("write");
    std::process::Command::new("git")
        .args(["init", "-q"])
        .current_dir(&dir)
        .status()
        .expect("git init");
    std::process::Command::new("git")
        .args(["add", "-A"])
        .current_dir(&dir)
        .status()
        .expect("git add");
    dir
}

#[test]
fn ordinary_work_still_passes() {
    for cmd in [
        "cat src/main.rs",
        "ls ~/.claude",
        "grep -rn needle src/",
        "find . -name '*.rs'",
        "cat ~/.claude/CLAUDE.md",
        "git log --oneline -5",
    ] {
        assert!(bash(cmd).is_ok(), "{cmd}");
    }
    assert!(tool("Read", json!({"file_path": "/home/u/work/repo/src/lib.rs"})).is_ok());
    assert!(tool(
        "Grep",
        json!({"pattern": "x", "path": "/home/u/work/repo/src"})
    )
    .is_ok());
    assert!(tool(
        "Glob",
        json!({"pattern": "**/*.rs", "path": "/home/u/work/repo"})
    )
    .is_ok());
}

#[test]
fn ordinary_work_in_a_real_repository_still_passes() {
    // The same commands, but in a repository that has a git entry: the harness path is live
    // there, so this proves the session floor does not interfere with it.
    let repo = git_repo();
    let read = check(
        "Bash",
        &json!({"command": "cat main.rs"}),
        &repo,
        home(),
    );
    assert!(read.is_ok(), "ordinary read in a repository: {read:?}");
    let list = check("Bash", &json!({"command": "ls"}), &repo, home());
    assert!(list.is_ok(), "ordinary listing in a repository: {list:?}");
    // ... and the floor still fires there.
    let refused_here = check(
        "Bash",
        &json!({"command": "cat ~/.pi/agent/sessions/proj/s.jsonl"}),
        &repo,
        home(),
    );
    assert_eq!(
        refused_here.unwrap_err().floor,
        Floor::SessionTranscript,
        "the floor applies in a repository too"
    );
    std::fs::remove_dir_all(&repo).ok();
}

// ---------------------------------------------------------------------------
// Negative control: a path that merely looks like a transcript tree
// ---------------------------------------------------------------------------

#[test]
fn a_similarly_named_path_is_not_a_transcript_tree() {
    for cmd in [
        "cat ~/projects/sessions/s.jsonl",
        "find ~/work/repo/src/sessions -name '*.rs'",
        "cat ~/.claude/projects-backup/p/s.jsonl",
        "cat ~/.codex/sessions-old/r.jsonl",
        "cat ~/.claude/settings.json",
    ] {
        assert!(bash(cmd).is_ok(), "{cmd}");
    }
}

// ---------------------------------------------------------------------------
// Fail-closed still holds
// ---------------------------------------------------------------------------

#[test]
fn an_unparseable_command_is_still_refused() {
    let r = refused(bash("echo 'unterminated"), "unparseable");
    assert_eq!(r.floor, Floor::Secrets);
    assert_eq!(r.rule, "unparseable");
}

// ---------------------------------------------------------------------------
// The secrets floor is unchanged
// ---------------------------------------------------------------------------

#[test]
fn the_secrets_floor_still_applies() {
    let r = refused(bash("cat ~/.ssh/id_rsa"), "secret");
    assert_eq!(r.floor, Floor::Secrets);
    assert!(r.message().contains("secrets-floor"));
}

// ---------------------------------------------------------------------------
// The memory floor: a harness's own scattered memory location is not a store
// ---------------------------------------------------------------------------

#[test]
fn a_write_into_a_harnesss_own_memory_directory_is_refused() {
    // The point of the floor: the harnesses stop scattering. A write into the Antigravity
    // "brain", the Gemini CLI history or OpenCode's storage is refused, and the refusal names
    // the import tool that works.
    for cmd in [
        "echo notes > ~/.gemini/antigravity/brain/plan.md",
        "tee ~/.gemini/antigravity/brain/plan.md",
        "cp notes.md ~/.gemini/antigravity/brain/plan.md",
        "echo x >> ~/.gemini/antigravity-cli/history.jsonl",
        "echo x > ~/.local/share/opencode/storage/session/x.json",
        "echo x > ~/.local/state/opencode/prompt-history.jsonl",
    ] {
        let r = refused(bash(cmd), cmd);
        assert_eq!(r.floor, Floor::MemoryScatter, "{cmd}");
        assert_eq!(r.rule, "memory-scatter", "{cmd}");
        let m = r.message();
        assert!(m.contains("memoryfold.session_import"), "{cmd}: {m}");
        assert!(m.contains("memoryfold.session_search"), "{cmd}: {m}");
        assert!(m.contains("memoryfold.doc_search"), "{cmd}: {m}");
        assert!(m.contains("memory-floor"), "{cmd}: {m}");
    }
}

#[test]
fn a_read_of_a_harnesss_own_memory_directory_is_refused() {
    for cmd in [
        "cat ~/.gemini/antigravity/brain/plan.md",
        "ls ~/.local/share/opencode/storage",
        "grep -r notes ~/.gemini/antigravity/brain",
        "cat ~/.local/state/opencode/prompt-history.jsonl",
    ] {
        let r = refused(bash(cmd), cmd);
        assert_eq!(r.floor, Floor::MemoryScatter, "{cmd}");
        assert!(r.message().contains("memoryfold.session_import"), "{cmd}");
    }
}

#[test]
fn a_path_that_merely_looks_like_a_memory_directory_still_passes() {
    // The floor is about the real directory, not about the words: an ordinary project file with
    // "brain" in its name is still ordinary work.
    for cmd in [
        "cat ./brain.md",
        "cat ~/projects/brainstorm/notes.md",
        "echo hi > ./brain/notes.txt",
    ] {
        assert!(bash(cmd).is_ok(), "{cmd} must still be allowed");
    }
}

#[test]
fn the_transcript_floor_still_applies_to_a_transcript() {
    let r = refused(bash("cat ~/.pi/agent/sessions/proj/s.jsonl"), "transcript");
    assert_eq!(r.floor, Floor::SessionTranscript);
}
