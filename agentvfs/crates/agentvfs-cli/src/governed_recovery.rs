//! Telos owns admission, durable pending intent and the recovery decision;
//! current AgentVFS owns the selected-path disk overlay and native receipt.
//!
//! This is a synchronous trusted-host adapter. Invoke outside an async runtime
//! (the CLI uses spawn_blocking). Scope/actor/path strings are NOT credentials:
//! the host must authorize them and supply the matching configured disk mount.
//! State/lake directories must already exist outside the quiescent disk root.

use agentvfs::{
    history::native::{
        recovery::{DiskRecoveryDestination, DiskRecoveryReceipt, DiskRecoveryRequest},
        DurableHistory,
    },
    VPath, Workspace,
};
use anyhow::{ensure, Context, Result};
use std::path::PathBuf;
use telos_harness::workspace::{
    index::digest, Actor, Coordinator, Scope, SnapshotBackend, SnapshotOperation, SnapshotRequest,
};

const RECEIPT_PREFIX: &str = "agentvfs-disk-overlay-v1:";

/// Already-authorized host bindings. The local CLI derives disk_root from the
/// same mount specification used to construct workspace, not from recovery JSON.
pub struct RecoveryHost<'a> {
    pub workspace: &'a Workspace,
    pub mount: VPath,
    pub disk_root: PathBuf,
    pub history_dir: PathBuf,
    pub coordination_dir: PathBuf,
    pub scope: Scope,
    pub actor: Actor,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RecoveryProgress {
    FileDurable(usize),
    /// AgentVFS persisted its completed outcome; Telos has not acknowledged it.
    NativeOutcomeDurable,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum RecoveryMode {
    /// Explicitly admit/resume the exact idempotent selected-path overlay.
    Apply,
    /// Resolve a completed native outcome only; never replay workspace writes.
    ReceiptOnly,
}

fn binding(host: &RecoveryHost<'_>) -> Result<(String, DiskRecoveryDestination)> {
    let destination = DiskRecoveryDestination::bind(host.workspace, &host.mount, &host.disk_root)?;
    let (mount, root, device, inode) = destination.identity();
    let lake = host
        .history_dir
        .canonicalize()
        .context("existing history directory")?;
    let state = host
        .coordination_dir
        .canonicalize()
        .context("existing coordination directory")?;
    for (a, b) in [
        (root, lake.as_path()),
        (root, state.as_path()),
        (lake.as_path(), state.as_path()),
    ] {
        ensure!(
            !a.starts_with(b) && !b.starts_with(a),
            "disk, history and coordination directories must be disjoint"
        );
    }
    // Hash the SAME captured root identity native apply/lookup will validate,
    // not independently restatted metadata or merely a caller-selected name.
    let bytes = serde_json::to_string(&(mount.as_str(), root, device, inode, lake, state))?;
    Ok((format!("agentvfs-disk/{}", digest(&bytes)), destination))
}

fn validate_binding(
    request: &SnapshotRequest,
    host: &RecoveryHost<'_>,
    mount_id: &str,
    input: &DiskRecoveryRequest,
    operation: &SnapshotOperation,
) -> Result<()> {
    ensure!(
        request.scope == host.scope
            && request.actor == host.actor
            && request.operation_id == input.operation_id
            && request.expected_ref == input.expected_current_id
            && request.mount_id == mount_id
            && &request.operation == operation,
        "Telos recovery request/actor/scope/mount/input mismatch"
    );
    Ok(())
}

fn native_request(
    request: &SnapshotRequest,
    input: &DiskRecoveryRequest,
) -> Result<DiskRecoveryRequest> {
    let mut native = input.clone();
    // Includes scope, actor, fence, expected preimage, selected paths, target,
    // mount/root, lake and coordinator identity. No agent-chosen key alone.
    native.operation_id = format!("telos-disk/{}", digest(&serde_json::to_string(request)?));
    Ok(native)
}

fn check_receipt(receipt: &DiskRecoveryReceipt, input: &DiskRecoveryRequest) -> Result<()> {
    ensure!(
        receipt.semantics == "disk-overlay-v1"
            && receipt.operation_id == input.operation_id
            && receipt.target_version == input.target_version
            && receipt.snapshot_id == input.snapshot_id
            && receipt.preimage_id == input.expected_current_id
            && !receipt.preimage_version.is_empty()
            && receipt.selected_paths == input.paths,
        "native disk receipt input/preimage mismatch"
    );
    Ok(())
}

fn decode(outcome: &str, input: &DiskRecoveryRequest) -> Result<DiskRecoveryReceipt> {
    let receipt = serde_json::from_str(
        outcome
            .strip_prefix(RECEIPT_PREFIX)
            .context("not an AgentVFS disk outcome")?,
    )?;
    check_receipt(&receipt, input)?;
    Ok(receipt)
}

/// Apply an authorized operation or query its durable result. Completed retries
/// return the historical receipt, never overwrite subsequent independent edits.
pub fn execute(
    host: &RecoveryHost<'_>,
    input: &DiskRecoveryRequest,
    mode: RecoveryMode,
) -> Result<DiskRecoveryReceipt> {
    execute_observed(host, input, mode, |_| Ok(()))
}

/// Trusted progress observer, forwarded to the owning AgentVFS fsync/rename
/// boundary. Failure/death leaves Telos pending; no finally block drops a fence.
pub fn execute_observed(
    host: &RecoveryHost<'_>,
    input: &DiskRecoveryRequest,
    mode: RecoveryMode,
    observer: impl FnMut(RecoveryProgress) -> Result<()>,
) -> Result<DiskRecoveryReceipt> {
    let (mount_id, destination) = binding(host)?;
    let coordinator = Coordinator::new(&host.coordination_dir, host.scope.clone())?;
    let now = telos_harness::store::now_unix();
    let operation = SnapshotOperation::RecoverPaths {
        target_version: input.target_version.clone(),
        snapshot_id: input.snapshot_id.clone(),
        paths: input.paths.iter().map(|p| p.as_str().to_owned()).collect(),
    };
    let state = coordinator.status(now)?;
    if let Some(done) = state.completed.get(&input.operation_id) {
        validate_binding(&done.request, host, &mount_id, input, &operation)?;
        return decode(&done.committed_ref, &native_request(&done.request, input)?);
    }
    let request = if mode == RecoveryMode::ReceiptOnly {
        let request = state.pending.context("no pending Telos recovery")?;
        validate_binding(&request, host, &mount_id, input, &operation)?;
        request
    } else {
        coordinator.prepare_snapshot(
            host.actor.clone(),
            input.operation_id.clone(),
            input.expected_current_id.clone(),
            mount_id,
            operation,
            now,
        )?
    };
    let native = native_request(&request, input)?;
    let mut backend = DiskBackend {
        host,
        destination,
        request: &request,
        input: &native,
        observer,
        runtime: tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?,
    };
    let outcome = if mode == RecoveryMode::ReceiptOnly {
        coordinator
            .recover_snapshot(&mut backend, now)?
            .context("no pending Telos recovery")?
    } else {
        coordinator.dispatch_snapshot(&request, &mut backend, now)?
    };
    decode(&outcome, &native)
}

struct DiskBackend<'a, 'b, F> {
    host: &'a RecoveryHost<'b>,
    destination: DiskRecoveryDestination,
    request: &'a SnapshotRequest,
    input: &'a DiskRecoveryRequest,
    observer: F,
    runtime: tokio::runtime::Runtime,
}

impl<F: FnMut(RecoveryProgress) -> Result<()>> DiskBackend<'_, '_, F> {
    fn validate(&self, request: &SnapshotRequest) -> telos_harness::workspace::Result<()> {
        if request != self.request {
            return Err(telos_harness::workspace::Error(
                "native recovery fence/request mismatch".into(),
            ));
        }
        Ok(())
    }
    fn encode(&self, receipt: &DiskRecoveryReceipt) -> Result<String> {
        check_receipt(receipt, self.input)?;
        // committed_ref is opaque to Coordinator. This operation stores the
        // native durable receipt, NOT a fictitious head for the changed bytes.
        Ok(format!(
            "{RECEIPT_PREFIX}{}",
            serde_json::to_string(receipt)?
        ))
    }
}

impl<F: FnMut(RecoveryProgress) -> Result<()>> SnapshotBackend for DiskBackend<'_, '_, F> {
    fn apply(&mut self, request: &SnapshotRequest) -> telos_harness::workspace::Result<String> {
        self.validate(request)?;
        let outcome = (|| -> Result<String> {
            // Coordinator holds its writer lock across this call. All adapter
            // paths acquire the AgentVFS lock AFTER the Telos lock, never before.
            let mut history = DurableHistory::open(&self.host.history_dir)?;
            let receipt = self.runtime.block_on(history.recover_disk_at_observed(
                self.host.workspace,
                &self.destination,
                self.input,
                |files| (self.observer)(RecoveryProgress::FileDurable(files)),
            ))?;
            let encoded = self.encode(&receipt)?;
            (self.observer)(RecoveryProgress::NativeOutcomeDurable)?;
            Ok(encoded)
        })();
        outcome.map_err(|e| telos_harness::workspace::Error(e.to_string()))
    }
    fn lookup(
        &mut self,
        request: &SnapshotRequest,
    ) -> telos_harness::workspace::Result<Option<String>> {
        self.validate(request)?;
        let outcome = (|| -> Result<Option<String>> {
            let history = DurableHistory::open(&self.host.history_dir)?;
            let status = self.runtime.block_on(history.disk_recovery_status_at(
                self.host.workspace,
                &self.destination,
                &self.input.operation_id,
            ))?;
            match status {
                Some(status) if status.complete => Ok(Some(self.encode(&status.receipt)?)),
                _ => Ok(None), // Unknown/partial remains fenced; lookup cannot apply.
            }
        })();
        outcome.map_err(|e| telos_harness::workspace::Error(e.to_string()))
    }
}
