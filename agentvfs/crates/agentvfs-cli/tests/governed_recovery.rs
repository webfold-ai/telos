#![cfg(all(feature = "managed-history", unix))]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
use agentvfs::{
    history::{
        native::{
            recovery::{DiskRecoveryReceipt, DiskRecoveryRequest},
            DurableHistory,
        },
        CapturePolicy,
    },
    resources::DiskResource,
    VPath, Workspace,
};
use agentvfs_cli::governed_recovery::{
    execute, execute_observed, RecoveryHost, RecoveryMode, RecoveryProgress,
};
use std::{
    path::{Path, PathBuf},
    process::{Command, Output},
    sync::Arc,
};
use telos_harness::workspace::{Actor, Coordinator, Scope};

fn workspace(root: &Path) -> Workspace {
    Workspace::new().mount("/work", Arc::new(DiskResource::new(root.join("source"))))
}
fn scope() -> Scope {
    Scope {
        tenant: "fixture".into(),
        repo: "native/recovery".into(),
    }
}
fn actor() -> Actor {
    Actor {
        task: "item-139".into(),
        agent: "native-host".into(),
    }
}
fn host<'a>(root: &Path, ws: &'a Workspace) -> RecoveryHost<'a> {
    RecoveryHost {
        workspace: ws,
        mount: VPath::new("/work"),
        disk_root: root.join("source"),
        history_dir: root.join("lake"),
        coordination_dir: root.join("coordination"),
        scope: scope(),
        actor: actor(),
    }
}
fn coordinator(root: &Path) -> Coordinator {
    Coordinator::new(root.join("coordination"), scope()).unwrap()
}
fn now() -> i64 {
    telos_harness::store::now_unix()
}
fn fixture(label: &str) -> (PathBuf, DiskRecoveryRequest) {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../target/governed-recovery-fixtures")
        .join(format!("{}-{label}", std::process::id()));
    std::fs::create_dir_all(root.join("source")).unwrap();
    std::fs::create_dir_all(root.join("coordination")).unwrap();
    std::fs::write(root.join("source/a"), b"saved-a").unwrap();
    std::fs::write(root.join("source/b"), b"saved-b").unwrap();
    std::fs::write(root.join("source/lib.rs"), b"pub fn example() {}\n").unwrap();
    std::fs::write(root.join("source/unselected"), b"untouched").unwrap();
    let ws = workspace(&root);
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let saved = runtime
        .block_on(ws.seal(&VPath::new("/work"), &CapturePolicy::default()))
        .unwrap();
    let receipt = DurableHistory::open(&root.join("lake"))
        .unwrap()
        .commit("fixture/main", None, "target", &saved)
        .unwrap();
    std::fs::write(root.join("source/a"), b"current-a").unwrap();
    std::fs::write(root.join("source/b"), b"current-b").unwrap();
    let current = runtime
        .block_on(ws.seal(&VPath::new("/work"), &CapturePolicy::default()))
        .unwrap();
    let input = DiskRecoveryRequest {
        operation_id: format!("restore-{label}"),
        target_version: receipt.version,
        snapshot_id: receipt.snapshot_id,
        expected_current_id: current.id().into(),
        paths: vec![VPath::new("/a"), VPath::new("/b")],
    };
    std::fs::write(
        root.join("request.json"),
        serde_json::to_vec(&input).unwrap(),
    )
    .unwrap();
    coordinator(&root)
        .index_rust(&root.join("source"), "lib.rs", now())
        .unwrap();
    (root, input)
}
fn cli(root: &Path, input: &DiskRecoveryRequest, task: &str, receipt_only: bool) -> Output {
    cli_with_other(root, input, task, receipt_only, None)
}
fn cli_with_other(
    root: &Path,
    input: &DiskRecoveryRequest,
    task: &str,
    receipt_only: bool,
    other: Option<&Path>,
) -> Output {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_agentvfs"));
    cmd.args([
        "--mount",
        &format!("/work=disk:{}", root.join("source").display()),
    ]);
    if let Some(other) = other {
        cmd.args(["--mount", &format!("/other=disk:{}", other.display())]);
    }
    cmd.args(["history", "--store"])
        .arg(root.join("lake"))
        .arg("governed-recover")
        .arg("--coordination-dir")
        .arg(root.join("coordination"))
        .args([
            "--mount",
            "/work",
            "--tenant",
            "fixture",
            "--repo",
            "native/recovery",
            "--task",
            task,
            "--agent",
            "native-host",
            "--operation-id",
            &input.operation_id,
            "--version",
            &input.target_version,
            "--snapshot-id",
            &input.snapshot_id,
            "--expected-current-id",
            &input.expected_current_id,
        ])
        .env_remove("OTEL_EXPORTER_OTLP_ENDPOINT");
    for path in &input.paths {
        cmd.args(["--path", path.as_str()]);
    }
    if receipt_only {
        cmd.arg("--receipt-only");
    }
    cmd.output().unwrap()
}
fn success(output: Output) -> DiskRecoveryReceipt {
    assert!(
        output.status.success(),
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).unwrap()
}
fn unchanged(root: &Path, a: &[u8], b: &[u8]) {
    assert_eq!(std::fs::read(root.join("source/a")).unwrap(), a);
    assert_eq!(std::fs::read(root.join("source/b")).unwrap(), b);
    assert_eq!(
        std::fs::read(root.join("source/unselected")).unwrap(),
        b"untouched"
    );
}
fn kill_at_boundary(root: &Path, mode: &str) {
    use std::io::BufRead as _;
    use std::os::unix::process::ExitStatusExt as _;
    let mut child = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "governed_recovery_child", "--nocapture"])
        .env("GOVERNED_RECOVERY_ROOT", root)
        .env("GOVERNED_RECOVERY_MODE", mode)
        .stdout(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    let stdout = child.stdout.take().unwrap();
    let (tx, rx) = std::sync::mpsc::channel();
    let reader = std::thread::spawn(move || {
        for line in std::io::BufReader::new(stdout).lines() {
            if line.unwrap().ends_with("RECOVERY_READY") {
                let _ = tx.send(());
                break;
            }
        }
    });
    let ready = rx.recv_timeout(std::time::Duration::from_secs(60));
    let _ = child.kill();
    let status = child.wait().unwrap();
    reader.join().unwrap();
    ready.expect("child failed to reach durable boundary in 60 seconds");
    assert_eq!(status.signal(), Some(9));
}

#[test]
fn governed_partial_overlay_cold_resume_and_denied_inputs() {
    let (root, input) = fixture("partial");
    kill_at_boundary(&root, "partial");
    unchanged(&root, b"saved-a", b"current-b");
    let state = coordinator(&root).status(now()).unwrap();
    assert!(state.pending.is_some());
    assert!(state.completed.is_empty());
    // The durable Telos fence, not the dead process, excludes every new writer.
    assert!(coordinator(&root)
        .claim(actor(), &["lib.rs::example".into()], &[], 60, now())
        .is_err());
    let unknown = cli(&root, &input, "item-139", true);
    assert!(!unknown.status.success());
    assert!(String::from_utf8_lossy(&unknown.stderr).contains("intent remains fenced"));
    assert!(!cli(&root, &input, "different-task", false).status.success());
    let mut changed = input.clone();
    changed.paths.reverse();
    assert!(!cli(&root, &changed, "item-139", false).status.success());
    unchanged(&root, b"saved-a", b"current-b");
    let ws = workspace(&root);
    let mut wrong_mount = host(&root, &ws);
    wrong_mount.mount = VPath::new("/another-mount");
    assert!(execute(&wrong_mount, &input, RecoveryMode::Apply).is_err());
    unchanged(&root, b"saved-a", b"current-b");
    // A conflicting post-crash write must refuse before even rewriting a.
    std::fs::write(root.join("source/b"), b"third-party").unwrap();
    assert!(!cli(&root, &input, "item-139", false).status.success());
    unchanged(&root, b"saved-a", b"third-party");
    assert!(coordinator(&root).status(now()).unwrap().pending.is_some());
    std::fs::write(root.join("source/b"), b"current-b").unwrap();
    let outcome = success(cli(&root, &input, "item-139", false));
    assert_eq!(outcome.preimage_id, input.expected_current_id);
    unchanged(&root, b"saved-a", b"saved-b");
    let finished = coordinator(&root).status(now()).unwrap();
    assert!(finished.pending.is_none());
    assert_eq!(finished.completed.len(), 1);
    assert!(finished.files.is_empty()); // the previous index cannot authorize edits
    let ws = workspace(&root);
    let history = DurableHistory::open(&root.join("lake")).unwrap();
    let preimage = history
        .load(&outcome.preimage_version, &outcome.preimage_id)
        .unwrap();
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let fork = runtime.block_on(ws.fork_snapshot(&preimage)).unwrap();
    assert_eq!(
        &runtime.block_on(fork.read(&VPath::new("/work/a"))).unwrap()[..],
        b"current-a"
    );
    assert_eq!(
        &runtime.block_on(fork.read(&VPath::new("/work/b"))).unwrap()[..],
        b"current-b"
    );
    std::fs::write(root.join("source/a"), b"post-completion").unwrap();
    assert_eq!(success(cli(&root, &input, "item-139", false)), outcome);
    unchanged(&root, b"post-completion", b"saved-b");
}

#[test]
fn governed_native_outcome_cold_lookup_never_replays_bytes() {
    let (root, input) = fixture("outcome");
    kill_at_boundary(&root, "outcome");
    unchanged(&root, b"saved-a", b"saved-b");
    assert!(coordinator(&root).status(now()).unwrap().pending.is_some());
    std::fs::write(root.join("source/a"), b"newer-edit").unwrap();
    assert!(!cli(&root, &input, "different-task", true).status.success());
    unchanged(&root, b"newer-edit", b"saved-b");
    let outcome = success(cli(&root, &input, "item-139", true));
    assert_eq!(outcome.preimage_id, input.expected_current_id);
    unchanged(&root, b"newer-edit", b"saved-b");
    let finished = coordinator(&root).status(now()).unwrap();
    assert!(finished.pending.is_none());
    assert_eq!(finished.completed.len(), 1);
    assert_eq!(success(cli(&root, &input, "item-139", true)), outcome);
    let mut changed = input.clone();
    changed.expected_current_id = "different".into();
    assert!(!cli(&root, &changed, "item-139", true).status.success());
    unchanged(&root, b"newer-edit", b"saved-b");
}

#[test]
fn governed_live_claim_and_stale_preimage_refuse_without_writes() {
    let (root, mut input) = fixture("stale");
    let c = coordinator(&root);
    let ticket = c
        .claim(actor(), &["lib.rs::example".into()], &[], 60, now())
        .unwrap();
    let ws = workspace(&root);
    let denied = execute(&host(&root, &ws), &input, RecoveryMode::Apply).unwrap_err();
    assert!(denied.to_string().contains("release all claims"));
    unchanged(&root, b"current-a", b"current-b");
    assert!(c.status(now()).unwrap().pending.is_none());
    c.release(&actor(), ticket.id, now()).unwrap();
    input.expected_current_id = "stale-current-snapshot".into();
    assert!(execute(&host(&root, &ws), &input, RecoveryMode::Apply).is_err());
    unchanged(&root, b"current-a", b"current-b");
    assert!(c.status(now()).unwrap().pending.is_some());
    assert!(execute(&host(&root, &ws), &input, RecoveryMode::ReceiptOnly).is_err());
    assert!(c.status(now()).unwrap().pending.is_some());
    unchanged(&root, b"current-a", b"current-b");
}

#[test]
fn governed_fresh_multi_mount_target_mismatch_refuses_without_writes() {
    let (root, mut input) = fixture("multi-mount");
    let other = root.join("other");
    std::fs::create_dir(&other).unwrap();
    std::fs::write(other.join("a"), b"other-saved-a").unwrap();
    std::fs::write(other.join("b"), b"other-saved-b").unwrap();
    let ws = workspace(&root).mount("/other", Arc::new(DiskResource::new(&other)));
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let saved = runtime
        .block_on(ws.seal(&VPath::new("/other"), &CapturePolicy::default()))
        .unwrap();
    let receipt = DurableHistory::open(&root.join("lake"))
        .unwrap()
        .commit("fixture/other", None, "other-target", &saved)
        .unwrap();
    std::fs::write(other.join("a"), b"other-current-a").unwrap();
    std::fs::write(other.join("b"), b"other-current-b").unwrap();
    let current = runtime
        .block_on(ws.seal(&VPath::new("/other"), &CapturePolicy::default()))
        .unwrap();
    input.target_version = receipt.version;
    input.snapshot_id = receipt.snapshot_id;
    input.expected_current_id = current.id().into();
    // Fresh admission: BOTH mounts are configured but only /work is selected
    // and fenced. The target must not choose the other resource for this call.
    assert!(coordinator(&root).status(now()).unwrap().pending.is_none());
    let denied = cli_with_other(&root, &input, "item-139", false, Some(&other));
    assert!(!denied.status.success());
    assert!(String::from_utf8_lossy(&denied.stderr).contains("target snapshot mount differs"));
    unchanged(&root, b"current-a", b"current-b");
    assert_eq!(std::fs::read(other.join("a")).unwrap(), b"other-current-a");
    assert_eq!(std::fs::read(other.join("b")).unwrap(), b"other-current-b");
    let state = coordinator(&root).status(now()).unwrap();
    assert!(state.pending.is_some());
    assert!(state.completed.is_empty());
    // Lookup must not acknowledge the mismatched operation or clear the fence.
    assert!(
        !cli_with_other(&root, &input, "item-139", true, Some(&other))
            .status
            .success()
    );
    assert!(coordinator(&root).status(now()).unwrap().pending.is_some());
    unchanged(&root, b"current-a", b"current-b");
    assert_eq!(std::fs::read(other.join("a")).unwrap(), b"other-current-a");
    assert_eq!(std::fs::read(other.join("b")).unwrap(), b"other-current-b");
}

#[test]
fn governed_fresh_resource_root_mismatch_refuses_before_prepare() {
    let (root, input) = fixture("root-mismatch");
    let other = root.join("other");
    std::fs::create_dir(&other).unwrap();
    std::fs::write(other.join("a"), b"other-current").unwrap();
    let ws = workspace(&root);
    let mut selected = host(&root, &ws);
    selected.disk_root = other.clone();
    let mut events = 0;
    let denied = execute_observed(&selected, &input, RecoveryMode::Apply, |_| {
        events += 1;
        Ok(())
    })
    .unwrap_err();
    assert!(denied
        .to_string()
        .contains("selected disk root does not match"));
    assert_eq!(events, 0);
    assert!(coordinator(&root).status(now()).unwrap().pending.is_none());
    unchanged(&root, b"current-a", b"current-b");
    assert_eq!(std::fs::read(other.join("a")).unwrap(), b"other-current");
}

#[test]
fn governed_recovery_child() {
    let Some(root) = std::env::var_os("GOVERNED_RECOVERY_ROOT") else {
        return;
    };
    let root = PathBuf::from(root);
    let mode = std::env::var("GOVERNED_RECOVERY_MODE").unwrap();
    let input: DiskRecoveryRequest =
        serde_json::from_slice(&std::fs::read(root.join("request.json")).unwrap()).unwrap();
    let ws = workspace(&root);
    execute_observed(&host(&root, &ws), &input, RecoveryMode::Apply, |event| {
        if (mode == "partial" && event == RecoveryProgress::FileDurable(1))
            || (mode == "outcome" && event == RecoveryProgress::NativeOutcomeDurable)
        {
            use std::io::Write as _;
            let mut stdout = std::io::stdout().lock();
            writeln!(stdout, "RECOVERY_READY")?;
            stdout.flush()?;
            drop(stdout);
            loop {
                std::thread::park();
            }
        }
        Ok(())
    })
    .unwrap();
}
