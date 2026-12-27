#![cfg(all(feature = "native-history", feature = "disk", unix))]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
use agentvfs::{
    history::{
        native::{
            recovery::{DiskRecoveryReceipt, DiskRecoveryRequest},
            DurableHistory,
        },
        CapturePolicy,
    },
    resources::{DiskResource, RamResource},
    VPath, Workspace,
};
use std::{
    path::{Path, PathBuf},
    sync::Arc,
};

fn workspace(root: &Path) -> Workspace {
    Workspace::new()
        .mount("/work", Arc::new(DiskResource::new(root.join("source"))))
        .mount("/work/managed", Arc::new(RamResource::new()))
}
fn fixture() -> PathBuf {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../target/disk-recovery-fixtures")
        .join(std::process::id().to_string());
    std::fs::create_dir_all(root.join("source/managed")).unwrap();
    root
}
fn child(root: &Path, mode: &str) -> std::process::Output {
    std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "disk_recovery_child", "--nocapture"])
        .env("AGENTVFS_DISK_RECOVERY_CHILD", root)
        .env("AGENTVFS_DISK_RECOVERY_MODE", mode)
        .output()
        .unwrap()
}

#[tokio::test]
async fn disk_overlay_recovers_after_killed_process_and_preserves_other_paths() {
    let root = fixture();
    std::fs::write(root.join("source/a"), "before-a").unwrap();
    std::fs::write(root.join("source/ignored"), "synthetic ignored bytes").unwrap();
    std::fs::write(root.join("source/.gitignore"), "ignored\n").unwrap();
    std::fs::write(root.join("source/excluded"), "excluded-before").unwrap();
    std::fs::write(root.join("source/managed/secret"), "managed bytes").unwrap();
    std::fs::create_dir(root.join("source/empty")).unwrap();
    let ws = workspace(&root);
    let policy = CapturePolicy {
        exclude: vec![VPath::new("/excluded")],
        require_host_metadata: false,
    };
    let saved = ws.seal(&VPath::new("/work"), &policy).await.unwrap();
    let receipt = {
        let mut lake = DurableHistory::open(&root.join("lake")).unwrap();
        lake.commit("fixture/main", None, "seal-1", &saved).unwrap()
    };
    std::fs::write(root.join("source/a"), "later-a").unwrap();
    std::fs::write(root.join("source/ignored"), "later ignored").unwrap();
    std::fs::write(root.join("source/excluded"), "excluded-later").unwrap();
    std::fs::write(root.join("source/unrelated"), "must remain").unwrap();
    std::fs::remove_dir(root.join("source/empty")).unwrap();
    let current = ws.seal(&VPath::new("/work"), &policy).await.unwrap();
    let request = DiskRecoveryRequest {
        operation_id: "disk-restore-1".into(),
        target_version: receipt.version,
        snapshot_id: receipt.snapshot_id,
        expected_current_id: current.id().into(),
        paths: vec![
            VPath::new("/a"),
            VPath::new("/ignored"),
            VPath::new("/empty"),
        ],
    };
    std::fs::write(
        root.join("request.json"),
        serde_json::to_vec(&request).unwrap(),
    )
    .unwrap();
    {
        let mut history = DurableHistory::open(&root.join("lake")).unwrap();
        let mut stale = request.clone();
        stale.operation_id = "stale".into();
        stale.expected_current_id = "wrong".into();
        assert!(history.recover_disk(&ws, &stale).await.is_err());
        assert_eq!(std::fs::read(root.join("source/a")).unwrap(), b"later-a");
    }
    // Wait for an fsync+rename boundary over a pipe, then really SIGKILL the process.
    // No destructors, finally blocks or orderly lake shutdown can complete its journal.
    use std::io::BufRead as _;
    use std::os::unix::process::ExitStatusExt as _;
    let mut killed = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "disk_recovery_child", "--nocapture"])
        .env("AGENTVFS_DISK_RECOVERY_CHILD", &root)
        .env("AGENTVFS_DISK_RECOVERY_MODE", "kill")
        .stdout(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    let mut stdout = std::io::BufReader::new(killed.stdout.take().unwrap());
    loop {
        let mut line = String::new();
        assert_ne!(
            stdout.read_line(&mut line).unwrap(),
            0,
            "child exited before ready boundary"
        );
        if line.trim() == "RECOVERY_READY" {
            break;
        }
    }
    killed.kill().unwrap();
    assert_eq!(killed.wait().unwrap().signal(), Some(9));
    assert_eq!(std::fs::read(root.join("source/a")).unwrap(), b"before-a");
    assert_eq!(
        std::fs::read(root.join("source/ignored")).unwrap(),
        b"later ignored"
    );
    {
        let mut changed = request.clone();
        changed.paths = vec![VPath::new("/ignored")];
        let mut history = DurableHistory::open(&root.join("lake")).unwrap();
        let pending = history
            .disk_recovery_status(&ws, &VPath::new("/work"), &request.operation_id)
            .await
            .unwrap()
            .unwrap();
        assert!(!pending.complete);
        assert!(history.recover_disk(&ws, &changed).await.is_err());
        // Simulate another writer after process death. The retry must refuse
        // before rewriting even the first eligible path in the plan.
        std::fs::write(root.join("source/a"), b"later-a").unwrap();
        std::fs::write(root.join("source/ignored"), b"concurrent edit").unwrap();
        let error = history.recover_disk(&ws, &request).await.unwrap_err();
        assert!(error.to_string().contains("conflict at /ignored"));
        assert_eq!(std::fs::read(root.join("source/a")).unwrap(), b"later-a");
        assert_eq!(
            std::fs::read(root.join("source/ignored")).unwrap(),
            b"concurrent edit"
        );
        std::fs::write(root.join("source/ignored"), b"later ignored").unwrap();
    }
    let resumed = child(&root, "resume");
    assert!(
        resumed.status.success(),
        "{} {}",
        String::from_utf8_lossy(&resumed.stdout),
        String::from_utf8_lossy(&resumed.stderr)
    );
    let outcome: DiskRecoveryReceipt =
        serde_json::from_slice(&std::fs::read(root.join("result.json")).unwrap()).unwrap();
    assert_eq!(outcome.semantics, "disk-overlay-v1");
    assert_eq!(outcome.files, 2);
    assert_eq!(outcome.bytes, 31);
    assert!(root.join("source/empty").is_dir());
    assert_eq!(
        std::fs::read(root.join("source/ignored")).unwrap(),
        b"synthetic ignored bytes"
    );
    assert_eq!(
        std::fs::read(root.join("source/excluded")).unwrap(),
        b"excluded-later"
    );
    assert_eq!(
        std::fs::read(root.join("source/unrelated")).unwrap(),
        b"must remain"
    );
    assert_eq!(
        std::fs::read(root.join("source/managed/secret")).unwrap(),
        b"managed bytes"
    );
    let mut history = DurableHistory::open(&root.join("lake")).unwrap();
    assert!(
        history
            .disk_recovery_status(&ws, &VPath::new("/work"), &request.operation_id)
            .await
            .unwrap()
            .unwrap()
            .complete
    );
    let before = history
        .load(&outcome.preimage_version, &outcome.preimage_id)
        .unwrap();
    let fork = ws.fork_snapshot(&before).await.unwrap();
    assert_eq!(
        &fork.read(&VPath::new("/work/a")).await.unwrap()[..],
        b"later-a"
    );
    assert_eq!(
        &fork.read(&VPath::new("/work/ignored")).await.unwrap()[..],
        b"later ignored"
    );
    // Completed replay returns a receipt and must not overwrite a new independent edit.
    std::fs::write(root.join("source/a"), "post-completion").unwrap();
    assert_eq!(history.recover_disk(&ws, &request).await.unwrap(), outcome);
    assert_eq!(
        std::fs::read(root.join("source/a")).unwrap(),
        b"post-completion"
    );
}

#[tokio::test]
async fn disk_recovery_child() {
    let Ok(root) = std::env::var("AGENTVFS_DISK_RECOVERY_CHILD") else {
        return;
    };
    let root = Path::new(&root);
    let request: DiskRecoveryRequest =
        serde_json::from_slice(&std::fs::read(root.join("request.json")).unwrap()).unwrap();
    let mut history = DurableHistory::open(&root.join("lake")).unwrap();
    let ws = workspace(root);
    let kill = std::env::var("AGENTVFS_DISK_RECOVERY_MODE").unwrap() == "kill";
    let receipt = history
        .recover_disk_observed(&ws, &request, |files| {
            if kill && files == 1 {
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
        .await
        .unwrap();
    std::fs::write(
        root.join("result.json"),
        serde_json::to_vec(&receipt).unwrap(),
    )
    .unwrap();
}

#[tokio::test]
async fn selected_destination_rechecks_captured_root_generation_before_writes() {
    use agentvfs::history::native::recovery::DiskRecoveryDestination;
    use std::os::unix::fs::MetadataExt as _;
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../target/destination-fixtures")
        .join(std::process::id().to_string());
    std::fs::create_dir_all(root.join("source")).unwrap();
    std::fs::write(root.join("source/a"), b"saved").unwrap();
    let ws = Workspace::new().mount("/work", Arc::new(DiskResource::new(root.join("source"))));
    let mount = VPath::new("/work");
    let saved = ws.seal(&mount, &CapturePolicy::default()).await.unwrap();
    let mut history = DurableHistory::open(&root.join("lake")).unwrap();
    let receipt = history
        .commit("destination/main", None, "target", &saved)
        .unwrap();
    std::fs::write(root.join("source/a"), b"current").unwrap();
    let current = ws.seal(&mount, &CapturePolicy::default()).await.unwrap();
    let input = DiskRecoveryRequest {
        operation_id: "selected-destination".into(),
        target_version: receipt.version,
        snapshot_id: receipt.snapshot_id,
        expected_current_id: current.id().into(),
        paths: vec![VPath::new("/a")],
    };
    let destination = DiskRecoveryDestination::bind(&ws, &mount, &root.join("source")).unwrap();
    // Controlled fixture replacement after capture: same canonical path and
    // same logical preimage, but a DIFFERENT directory inode. No hostile race.
    std::fs::rename(root.join("source"), root.join("retired")).unwrap();
    std::fs::create_dir(root.join("source")).unwrap();
    std::fs::write(root.join("source/a"), b"current").unwrap();
    assert_ne!(
        destination.identity().3,
        std::fs::metadata(root.join("source")).unwrap().ino()
    );
    let mut writes = 0;
    let denied = history
        .recover_disk_at_observed(&ws, &destination, &input, |_| {
            writes += 1;
            Ok(())
        })
        .await
        .unwrap_err();
    assert!(denied.to_string().contains("destination identity changed"));
    assert_eq!(writes, 0);
    assert!(history
        .disk_recovery_status_at(&ws, &destination, &input.operation_id)
        .await
        .is_err());
    assert_eq!(std::fs::read(root.join("source/a")).unwrap(), b"current");
    assert_eq!(std::fs::read(root.join("retired/a")).unwrap(), b"current");
    // A fresh, explicitly authorized destination can still use the native API.
    let authorized = DiskRecoveryDestination::bind(&ws, &mount, &root.join("source")).unwrap();
    let outcome = history
        .recover_disk_at_observed(&ws, &authorized, &input, |_| Ok(()))
        .await
        .unwrap();
    assert_eq!(outcome.preimage_id, input.expected_current_id);
    assert_eq!(std::fs::read(root.join("source/a")).unwrap(), b"saved");
    assert_eq!(std::fs::read(root.join("retired/a")).unwrap(), b"current");
}
