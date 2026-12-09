//! Concrete AgentVFS/iotaDB receipt adapter, deliberately not a second byte
//! implementation. The trusted host prepares the result with AgentVFS while
//! Coordinator's durable pending intent fences writers, then supplies that
//! sealed result here. Fork/merge/rewind semantics remain AgentVFS-owned.

use super::{err, Result, SnapshotBackend, SnapshotRequest};
use agentvfs::history::{native::DurableHistory, SealedSnapshot};
use sha2::{Digest, Sha256};
use std::path::PathBuf;

/// One immutable host-authorized request/result binding. Construction does not
/// authenticate a tenant: the host must already have checked caller, task and
/// mount eligibility and prepared the snapshot through its owning AgentVFS.
/// The selected mount identity in this adapter is its canonical VFS path.
pub struct NativeReceiptBackend {
    dir: PathBuf,
    ref_name: String,
    request: SnapshotRequest,
    snapshot: Option<SealedSnapshot>,
}
impl NativeReceiptBackend {
    pub fn new(
        dir: impl Into<PathBuf>,
        ref_name: String,
        request: SnapshotRequest,
        snapshot: SealedSnapshot,
    ) -> Result<Self> {
        if ref_name.is_empty() || request.mount_id != snapshot.mount().as_str() {
            return Err(err("authorized native ref/mount binding mismatch"));
        }
        Ok(Self {
            dir: dir.into(),
            ref_name,
            request,
            snapshot: Some(snapshot),
        })
    }
    /// Cold recovery needs only the authenticated pending request and native
    /// ref mapping, not an in-memory prepared snapshot from the lost process.
    /// This handle can query a durable result but cannot blindly re-apply it.
    pub fn resume(
        dir: impl Into<PathBuf>,
        ref_name: String,
        request: SnapshotRequest,
    ) -> Result<Self> {
        if ref_name.is_empty() || request.mount_id.is_empty() {
            return Err(err("native ref/mount identity required"));
        }
        Ok(Self {
            dir: dir.into(),
            ref_name,
            request,
            snapshot: None,
        })
    }
    fn validate(&self, request: &SnapshotRequest) -> Result<()> {
        if *request != self.request {
            return Err(err("native receipt request/scope/actor/fence mismatch"));
        }
        Ok(())
    }
    fn operation_key(&self) -> Result<String> {
        // Native operation identity binds ALL Telos authority and operation
        // inputs, not merely an agent-chosen short operation_id.
        let bytes = serde_json::to_vec(&self.request).map_err(err)?;
        Ok(format!("telos/{:x}", Sha256::digest(bytes)))
    }
}
impl SnapshotBackend for NativeReceiptBackend {
    fn apply(&mut self, request: &SnapshotRequest) -> Result<String> {
        self.validate(request)?;
        let snapshot = self
            .snapshot
            .as_ref()
            .ok_or_else(|| err("recovery handle cannot re-apply; query durable result"))?;
        let mut history = DurableHistory::open(&self.dir).map_err(err)?;
        let receipt = history
            .commit(
                &self.ref_name,
                Some(&request.expected_ref),
                &self.operation_key()?,
                snapshot,
            )
            .map_err(err)?;
        Ok(receipt.version)
    }
    fn lookup(&mut self, request: &SnapshotRequest) -> Result<Option<String>> {
        self.validate(request)?;
        let history = DurableHistory::open(&self.dir).map_err(err)?;
        let Some(receipt) = history
            .operation(&self.ref_name, &self.operation_key()?)
            .map_err(err)?
        else {
            return Ok(None);
        };
        if receipt.parent.as_deref() != Some(&request.expected_ref)
            || self
                .snapshot
                .as_ref()
                .is_some_and(|snapshot| receipt.snapshot_id != snapshot.id())
        {
            return Err(err("native durable receipt input mismatch"));
        }
        // Real disk-backed reload verifies the immutable snapshot identity even
        // when no prepared bytes survived in the recovering Telos process.
        let snapshot = history
            .load(&receipt.version, &receipt.snapshot_id)
            .map_err(err)?;
        if snapshot.mount().as_str() != request.mount_id {
            return Err(err("durable result mount mismatch"));
        }
        Ok(Some(receipt.version))
    }
}
