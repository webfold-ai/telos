#![cfg(unix)]
use std::{os::unix::fs::PermissionsExt, path::Path, process::Command};
use telos_harness::{HarnessKey, KeyedLogStore};

fn call(root: &Path, store: &Path, bin: &Path, args: &[&str]) -> serde_json::Value {
    let o = Command::new(env!("CARGO_BIN_EXE_telos-hook"))
        .arg("harness")
        .args(args)
        .arg("--repo")
        .arg(root)
        .arg("--store")
        .arg(store)
        .args(["--task-id", "task-70"])
        .env("TELOS_COMPLETION_BIN", bin)
        .output()
        .unwrap();
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    serde_json::from_str(String::from_utf8_lossy(&o.stdout).lines().last().unwrap()).unwrap()
}

#[test]
fn normal_phase_and_successful_verify_reconcile_the_bound_key() {
    let t = tempfile::tempdir().unwrap();
    let root = t.path().join("repo");
    std::fs::create_dir(&root).unwrap();
    // Make repository identity fixture-local even when TMPDIR lives under a
    // home-directory Git checkout. No network/git subprocess is needed here.
    std::fs::create_dir(root.join(".git")).unwrap();
    std::fs::write(root.join(".git/config"), "[core]\n bare = false\n[remote \"origin\"]\n url = https://example.invalid/synthetic/completion.git\n").unwrap();
    let store = t.path().join("store");
    let bin = t.path().join("adapter");
    let invocations = t.path().join("invocations");
    // Fixed test adapter, no secret-bearing network clients or user-controlled executable text.
    std::fs::write(
        &bin,
        format!(
            "#!/bin/sh\nprintf '%s\\n' \"$*\" >> '{}'\nprintf '{{\"state\":\"observed\"}}\\n'\n",
            invocations.display()
        ),
    )
    .unwrap();
    std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755)).unwrap();
    let generated = Command::new(env!("CARGO_BIN_EXE_telos-hook"))
        .args(["harness", "generate", "deliver fix", "--task-id", "task-70"])
        .arg("--repo")
        .arg(&root)
        .arg("--store")
        .arg(&store)
        .output()
        .unwrap();
    assert!(generated.status.success());
    let key = HarnessKey::new(telos_harness::repo_identity(&root), "task-70");
    let log = key
        .log_path(KeyedLogStore::new(&store).dir())
        .with_extension("completion.log");
    std::fs::create_dir_all(log.parent().unwrap()).unwrap();
    std::fs::write(&log, b"test binding exists").unwrap();
    assert_eq!(
        call(&root, &store, &bin, &["phase", "done", "--json"])["completion"]["state"],
        "observed"
    );
    assert_eq!(
        call(&root, &store, &bin, &["verify", "--json"])["completion"]["state"],
        "observed"
    );
    assert_eq!(
        call(&root, &store, &bin, &["completion", "reconcile"])["state"],
        "observed"
    );
    let lines = std::fs::read_to_string(&invocations).unwrap();
    assert_eq!(lines.lines().count(), 3);
    assert!(lines
        .lines()
        .all(|line| line.starts_with("reconcile --log ")
            && line.contains("--task-id task-70 --repo ")));
}
