//! Host-provided immutable object at /object. Authorize every operation.
//! Bind the reader to one trusted CID and length. It must verify every
//! response, e.g. wirefold::content::fisl::retrieve_span with a pinned
//! Span and operator-approved endpoints. Never pass a raw HTTP reader.
use crate::{Caller, Caps, DirEntry, FileKind, Metadata, Resource, Result, VPath};
use async_trait::async_trait;
use bytes::Bytes;
use std::sync::Arc;

const LIMIT: usize = 1 << 20;
type Reader = dyn Fn(u64, u64) -> Result<Vec<u8>> + Send + Sync;
pub struct RemoteObject {
    total: u64,
    authorize: Box<dyn Fn(&Caller) -> Result<()> + Send + Sync>,
    reader: Arc<Reader>,
}
impl RemoteObject {
    pub fn new(
        total: u64,
        authorize: impl Fn(&Caller) -> Result<()> + Send + Sync + 'static,
        verified_reader: impl Fn(u64, u64) -> Result<Vec<u8>> + Send + Sync + 'static,
    ) -> Self {
        Self {
            total,
            authorize: Box::new(authorize),
            reader: Arc::new(verified_reader),
        }
    }
}
#[async_trait]
impl Resource for RemoteObject {
    fn id(&self) -> &'static str {
        "remote-object"
    }
    fn caps(&self) -> Caps {
        Caps::read_only()
    }
    async fn stat(&self, p: &VPath, c: &Caller) -> Result<Metadata> {
        (self.authorize)(c)?;
        let (kind, size) = match p.as_str() {
            "/" => (FileKind::Dir, None),
            "/object" => (FileKind::File, Some(self.total)),
            _ => anyhow::bail!("unknown path"),
        };
        Ok(Metadata {
            path: p.clone(),
            kind,
            size,
            modified: None,
            content_type: None,
        })
    }
    async fn list(&self, p: &VPath, c: &Caller) -> Result<Vec<DirEntry>> {
        (self.authorize)(c)?;
        anyhow::ensure!(p.as_str() == "/", "not a directory");
        Ok(vec![DirEntry {
            name: "object".into(),
            size: Some(self.total),
            kind: FileKind::File,
        }])
    }
    async fn read(&self, p: &VPath, c: &Caller) -> Result<Bytes> {
        (self.authorize)(c)?;
        anyhow::ensure!(self.total <= LIMIT as u64, "use read_page");
        self.read_page(p, c, 0, LIMIT).await
    }
    async fn read_page(&self, p: &VPath, c: &Caller, offset: u64, limit: usize) -> Result<Bytes> {
        (self.authorize)(c)?;
        anyhow::ensure!(p.as_str() == "/object" && limit <= LIMIT, "invalid page");
        let len = self.total.saturating_sub(offset).min(limit as u64);
        if len == 0 {
            return Ok(Bytes::new());
        }
        let reader = self.reader.clone();
        let data = tokio::task::spawn_blocking(move || reader(offset, len)).await??;
        anyhow::ensure!(data.len() as u64 == len, "wrong page length");
        (self.authorize)(c)?;
        Ok(Bytes::from(data))
    }
    async fn write(&self, _: &VPath, _: Bytes, _: &Caller) -> Result<()> {
        anyhow::bail!("read-only object")
    }
    async fn mkdir(&self, _: &VPath, _: &Caller) -> Result<()> {
        anyhow::bail!("read-only object")
    }
    async fn remove(&self, _: &VPath, _: bool, _: &Caller) -> Result<()> {
        anyhow::bail!("read-only object")
    }
    async fn rename(&self, _: &VPath, _: &VPath, _: &Caller) -> Result<()> {
        anyhow::bail!("read-only object")
    }
}
