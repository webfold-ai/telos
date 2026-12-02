use agentvfs::{
    history::{native::DurableHistory, CapturePolicy},
    resources::RamResource,
    Caller, VPath, Workspace,
};
use std::sync::Arc;
use telos_harness::workspace::{native_receipt::NativeReceiptBackend, *};
fn fixture() -> tempfile::TempDir {
    let base = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../.cache/workspace139/native-fixtures");
    std::fs::create_dir_all(&base).unwrap();
    tempfile::tempdir_in(base).unwrap()
}
fn scope() -> Scope {
    Scope {
        tenant: "synthetic".into(),
        repo: "fixture/repo".into(),
    }
}
fn actor() -> Actor {
    Actor {
        task: "fixture-task".into(),
        agent: "fixture-session".into(),
    }
}
fn workspace() -> Workspace {
    Workspace::new()
        .caller(Caller {
            tenant: Some("synthetic".into()),
            ..Caller::default()
        })
        .mount("/work", Arc::new(RamResource::new()))
}
struct LostResponse(NativeReceiptBackend);
impl SnapshotBackend for LostResponse {
    fn apply(&mut self, r: &SnapshotRequest) -> Result<String> {
        self.0.apply(r)?;
        Err(Error(
            "synthetic response loss after actual native durable commit".into(),
        ))
    }
    fn lookup(&mut self, r: &SnapshotRequest) -> Result<Option<String>> {
        self.0.lookup(r)
    }
}
#[tokio::test]
async fn real_agentvfs_rewind_commit_and_durable_receipt_recovery() {
    if let Some(root) = std::env::var_os("TELOS_NATIVE_RECOVERY_FIXTURE") {
        let root = std::path::PathBuf::from(root);
        let request: SnapshotRequest =
            serde_json::from_str(&std::env::var("TELOS_NATIVE_RECOVERY_REQUEST").unwrap()).unwrap();
        let c = Coordinator::new(root.join("coordination"), request.scope.clone()).unwrap();
        let mut backend = NativeReceiptBackend::resume(
            root.join("native-lake"),
            "fixture/main".into(),
            request.clone(),
        )
        .unwrap();
        assert!(backend.apply(&request).is_err());
        let version = c.recover_snapshot(&mut backend, 101).unwrap().unwrap();
        assert!(c.status(101).unwrap().pending.is_none());
        println!("RECOVERED_VERSION={version}");
        return;
    }
    let d = fixture();
    let parent = workspace();
    parent
        .write(
            &VPath::new("/work/dirty"),
            "original synthetic bytes".into(),
        )
        .await
        .unwrap();
    parent
        .write(&VPath::new("/work/.ignored"), "synthetic cache".into())
        .await
        .unwrap();
    let saved = parent
        .seal(&VPath::new("/work"), &CapturePolicy::default())
        .await
        .unwrap();
    let mut fork = parent.fork_snapshot(&saved).await.unwrap();
    fork.write(&VPath::new("/work/dirty"), "changed synthetic bytes".into())
        .await
        .unwrap();
    let current = fork
        .seal(&VPath::new("/work"), &CapturePolicy::default())
        .await
        .unwrap();
    let lake = d.path().join("native-lake");
    let seed = DurableHistory::open(&lake)
        .unwrap()
        .commit("fixture/main", None, "seed", &current)
        .unwrap();
    let c = Coordinator::new(d.path().join("coordination"), scope()).unwrap();
    let request = c
        .prepare_snapshot(
            actor(),
            "rewind-1".into(),
            seed.version.clone(),
            "/work".into(),
            SnapshotOperation::Rewind {
                target_ref: saved.id().into(),
            },
            100,
        )
        .unwrap();
    // Bytes are changed ONLY by AgentVFS, under the persisted Telos pending fence.
    let preimage = fork.rewind(&saved, current.id()).await.unwrap();
    assert_eq!(preimage.id(), current.id());
    let prepared = fork
        .seal(&VPath::new("/work"), &CapturePolicy::default())
        .await
        .unwrap();
    assert_eq!(prepared.id(), saved.id());
    let backend = NativeReceiptBackend::new(
        lake.clone(),
        "fixture/main".into(),
        request.clone(),
        prepared.clone(),
    )
    .unwrap();
    assert!(c
        .dispatch_snapshot(&request, &mut LostResponse(backend), 100)
        .is_err());
    assert!(c.status(100).unwrap().pending.is_some());
    drop(c);
    drop(prepared);
    // Cold recovery has no prepared snapshot. Read only the durable native
    // receipt and disk-backed image; never repeat the byte operation.
    let output = std::process::Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "real_agentvfs_rewind_commit_and_durable_receipt_recovery",
            "--nocapture",
        ])
        .env("TELOS_NATIVE_RECOVERY_FIXTURE", d.path())
        .env(
            "TELOS_NATIVE_RECOVERY_REQUEST",
            serde_json::to_string(&request).unwrap(),
        )
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{} {}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8(output.stdout).unwrap();
    let version = stdout
        .lines()
        .find_map(|line| line.strip_prefix("RECOVERED_VERSION="))
        .unwrap()
        .to_string();
    let c = Coordinator::new(d.path().join("coordination"), scope()).unwrap();
    let mut backend =
        NativeReceiptBackend::resume(lake.clone(), "fixture/main".into(), request.clone()).unwrap();
    assert_eq!(
        c.dispatch_snapshot(&request, &mut backend, 101).unwrap(),
        version
    );
    let history = DurableHistory::open(&lake).unwrap();
    let loaded = history.load(&version, saved.id()).unwrap();
    assert_eq!(loaded.id(), saved.id());
    assert_eq!(loaded.files(), 2);
    assert_eq!(
        &parent.read(&VPath::new("/work/dirty")).await.unwrap()[..],
        b"original synthetic bytes"
    );
    assert_eq!(
        &fork.read(&VPath::new("/work/dirty")).await.unwrap()[..],
        b"original synthetic bytes"
    );
    assert_eq!(
        &fork.read(&VPath::new("/work/.ignored")).await.unwrap()[..],
        b"synthetic cache"
    );
    assert!(c.status(101).unwrap().pending.is_none());
}
#[tokio::test]
async fn concrete_adapter_rejects_mount_actor_and_stale_native_ref() {
    let d = fixture();
    let ws = workspace();
    let snapshot = ws
        .seal(&VPath::new("/work"), &CapturePolicy::default())
        .await
        .unwrap();
    let lake = d.path().join("lake");
    let seed = DurableHistory::open(&lake)
        .unwrap()
        .commit("fixture/main", None, "seed", &snapshot)
        .unwrap();
    let c = Coordinator::new(d.path().join("coordination"), scope()).unwrap();
    let request = c
        .prepare_snapshot(
            actor(),
            "fork-1".into(),
            seed.version.clone(),
            "/work".into(),
            SnapshotOperation::Fork {
                name: "fixture/child".into(),
            },
            100,
        )
        .unwrap();
    let mut bad_mount = request.clone();
    bad_mount.mount_id = "/unowned".into();
    assert!(NativeReceiptBackend::new(
        lake.clone(),
        "fixture/main".into(),
        bad_mount,
        snapshot.clone()
    )
    .is_err());
    let mut backend = NativeReceiptBackend::new(
        lake.clone(),
        "fixture/main".into(),
        request.clone(),
        snapshot.clone(),
    )
    .unwrap();
    let mut bad_actor = request.clone();
    bad_actor.actor.agent = "other-session".into();
    assert!(backend.apply(&bad_actor).is_err());
    let mut bad_fence = request.clone();
    bad_fence.fencing_revision += 1;
    assert!(backend.apply(&bad_fence).is_err());
    let mut bad_scope = request.clone();
    bad_scope.scope.tenant = "other-tenant".into();
    assert!(backend.apply(&bad_scope).is_err());
    c.dispatch_snapshot(&request, &mut backend, 100).unwrap();
    let stale = c
        .prepare_snapshot(
            actor(),
            "fork-2".into(),
            seed.version,
            "/work".into(),
            SnapshotOperation::Fork {
                name: "fixture/child-2".into(),
            },
            101,
        )
        .unwrap();
    let mut backend =
        NativeReceiptBackend::new(lake, "fixture/main".into(), stale.clone(), snapshot).unwrap();
    assert!(c.dispatch_snapshot(&stale, &mut backend, 101).is_err());
    assert!(c.recover_snapshot(&mut backend, 101).is_err());
    assert_eq!(c.status(101).unwrap().pending, Some(stale));
}
