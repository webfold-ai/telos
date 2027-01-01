//! AgentVFS over a host-verified, already mounted Linux EROFS image.
//! The resource never mounts devices, captures the base, or participates
//! in recovery writes. Put writable logs on a distinct workspace mount.
mod mount;
use crate::{Caller, Caps, DirEntry, FileKind, Metadata, Resource, Result, VPath};
use async_trait::async_trait;
use bytes::Bytes;
use std::{path::Path, sync::Arc};

pub struct ErofsResource(Arc<mount::Mount>);
impl ErofsResource {
    pub fn open(root: &Path) -> Result<Self> {
        Ok(Self(Arc::new(mount::Mount::open(root)?)))
    }
    async fn bytes(&self, p: &VPath, offset: u64, limit: usize, whole: bool) -> Result<Bytes> {
        let root = self.0.clone();
        let p = p.clone();
        Ok(Bytes::from(
            tokio::task::spawn_blocking(move || root.page(p.as_str(), offset, limit, whole))
                .await??,
        ))
    }
}
fn kind(dir: bool) -> FileKind {
    if dir {
        FileKind::Dir
    } else {
        FileKind::File
    }
}
#[async_trait]
impl Resource for ErofsResource {
    fn id(&self) -> &'static str {
        "erofs"
    }
    fn caps(&self) -> Caps {
        Caps::read_only()
    }
    async fn stat(&self, p: &VPath, _: &Caller) -> Result<Metadata> {
        let root = self.0.clone();
        let path = p.clone();
        let m =
            tokio::task::spawn_blocking(move || root.resolve(path.as_str())?.metadata()).await??;
        Ok(Metadata {
            path: p.clone(),
            kind: kind(m.is_dir()),
            size: Some(m.len()),
            modified: None,
            content_type: None,
        })
    }
    async fn read(&self, p: &VPath, _: &Caller) -> Result<Bytes> {
        self.bytes(p, 0, 16 * 1024 * 1024, true).await
    }
    async fn read_page(&self, p: &VPath, _: &Caller, offset: u64, limit: usize) -> Result<Bytes> {
        self.bytes(p, offset, limit, false).await
    }
    async fn list(&self, p: &VPath, _: &Caller) -> Result<Vec<DirEntry>> {
        let root = self.0.clone();
        let path = p.clone();
        Ok(
            tokio::task::spawn_blocking(move || root.list(path.as_str()))
                .await??
                .into_iter()
                .map(|(name, dir, size)| DirEntry {
                    name,
                    kind: kind(dir),
                    size: Some(size),
                })
                .collect(),
        )
    }
    async fn write(&self, _: &VPath, _: Bytes, _: &Caller) -> Result<()> {
        anyhow::bail!("read-only EROFS")
    }
    async fn mkdir(&self, _: &VPath, _: &Caller) -> Result<()> {
        anyhow::bail!("read-only EROFS")
    }
    async fn remove(&self, _: &VPath, _: bool, _: &Caller) -> Result<()> {
        anyhow::bail!("read-only EROFS")
    }
    async fn rename(&self, _: &VPath, _: &VPath, _: &Caller) -> Result<()> {
        anyhow::bail!("read-only EROFS")
    }
}
