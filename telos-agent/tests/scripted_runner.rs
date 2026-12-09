//! Item 2 (pass 2): the scripted harness is not a second execution stack. It
//! reaches tools through `seam::dispatch`, so the approval boundary and the
//! `single_dispatch` gate hold on the suite path too.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use telos_agent::types::ApprovalMode;

static N: AtomicU64 = AtomicU64::new(0);

struct Dir(PathBuf);
impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn workdir(label: &str) -> Dir {
    let n = N.fetch_add(1, Ordering::Relaxed);
    let p = std::env::temp_dir().join(format!(
        "intent-scripted-{label}-{}-{n}",
        std::process::id()
    ));
    std::fs::create_dir_all(&p).unwrap();
    Dir(p)
}

fn write_script(dir: &Path, body: &str) -> PathBuf {
    let script = dir.join("script.json");
    std::fs::write(&script, body).unwrap();
    script
}

/// A mutating write under Guarded must be DENIED at the seam, not executed —
/// this is exactly what the deleted `ToolLoopHost` stack got wrong.
#[test]
fn scripted_runner_crosses_the_approval_boundary() {
    let dir = workdir("guarded");
    let events = dir.0.join("events.jsonl");
    let script = write_script(
        &dir.0,
        r#"{"actions":[{"action":"write","path":"secret.txt","content":"x"}]}"#,
    );
    let actions = telos_agent::policy::Policy::from_script(&script)
        .unwrap()
        .actions();
    let calls = telos_agent::run_scripted_with_mode(
        &dir.0,
        &events,
        "guard",
        0,
        actions,
        64,
        ApprovalMode::Guarded,
    )
    .expect("scripted run");
    assert_eq!(
        calls, 1,
        "the call was dispatched (and settled), not skipped"
    );
    assert!(
        !dir.0.join("secret.txt").exists(),
        "a guarded scripted write MUST NOT execute"
    );
    let replayed = telos_agent::eventlog::replay(&events).expect("replay");
    let tags: Vec<&str> = replayed.events.iter().map(|e| e.kind.tag()).collect();
    assert!(tags.contains(&"approval_denied"), "{tags:?}");
    assert!(tags.contains(&"tool_result_appended"), "{tags:?}");
    let transcript = telos_agent::transcript::Transcript::from_events(&replayed.events);
    assert!(transcript.orphan_violation().is_none(), "never-orphan");
}

/// Sovereign (the suite default) still executes, so the suite is unaffected.
#[test]
fn scripted_runner_still_executes_under_sovereign() {
    let dir = workdir("sovereign");
    let events = dir.0.join("events.jsonl");
    let script = write_script(
        &dir.0,
        r#"{"actions":[{"action":"write","path":"ok.txt","content":"hello\n"}]}"#,
    );
    let actions = telos_agent::policy::Policy::from_script(&script)
        .unwrap()
        .actions();
    // The script writes, so this case NAMES `sovereign`: an explicit,
    // per-invocation choice. Naming nothing resolves `Guarded` and the write is
    // asked, which is a different case (and one `approval_mode.rs` asserts).
    let named = telos_agent::approvals::NamedMode::new(Some(ApprovalMode::Sovereign));
    telos_agent::run_scripted(&dir.0, &events, "sov", 0, actions, 64, named).expect("run");
    assert!(dir.0.join("ok.txt").is_file());
    let replayed = telos_agent::eventlog::replay(&events).expect("replay");
    assert!(!replayed
        .events
        .iter()
        .any(|e| e.kind.tag() == "approval_denied"));
}

/// Item 3: the runner must never mutate the process cwd (the old harness
/// chdir'd into the work dir, leaving the shell there on an error path).
#[test]
fn run_scripted_does_not_change_the_process_cwd() {
    let before = std::env::current_dir().expect("cwd");
    let dir = workdir("cwd");
    let events = dir.0.join("events.jsonl");
    let script = write_script(
        &dir.0,
        r#"{"actions":[{"action":"write","path":"a.txt","content":"x"}]}"#,
    );
    let actions = telos_agent::policy::Policy::from_script(&script)
        .unwrap()
        .actions();
    let named = telos_agent::approvals::NamedMode::new(Some(ApprovalMode::Sovereign));
    telos_agent::run_scripted(&dir.0, &events, "cwd", 0, actions, 64, named).expect("run");
    assert_eq!(
        std::env::current_dir().expect("cwd"),
        before,
        "run_scripted must not chdir the process"
    );
}
