//! Host-only bridge to the operator-installed Wirefold codec. The checkpoint
//! and source pins come from an authorized manifest, never from discovery.
use super::*;
use std::{
    io::Write,
    path::Path,
    process::{Command, Stdio},
};

const LIMIT: usize = 4_000_000;
fn codec(
    path: &(impl ProjectionCodec + ?Sized),
    workspace: &str,
    session: &str,
    source: &str,
    count: u64,
    root: Option<&str>,
    bytes: &[u8],
) -> Result<Vec<u8>, AgentError> {
    if bytes.len() > LIMIT || source.len() != 64 || root.is_some_and(|x| x.len() != 59) {
        return Err(invalid());
    }
    let scope = sha256_hex(
        canonical_json(&serde_json::json!([
            "telos.memory.dependencies.v1",
            workspace,
            session
        ]))
        .as_bytes(),
    );
    let recipe = sha256_hex(
        concat!(
            "telos.memory.links.v2:",
            include_str!("subscriptions.rs"),
            include_str!("../memory_wake.rs"),
            include_str!("projection.rs")
        )
        .as_bytes(),
    );
    let out = path
        .transform(&scope, source, &recipe, count, root, bytes)
        .ok_or_else(invalid)?;
    if out.len() > LIMIT + if root.is_some() { 0 } else { 60 } {
        return Err(invalid());
    }
    Ok(out)
}
pub trait ProjectionCodec {
    fn transform(
        &self,
        scope: &str,
        source: &str,
        recipe: &str,
        count: u64,
        root: Option<&str>,
        bytes: &[u8],
    ) -> Option<Vec<u8>>;
}
impl ProjectionCodec for std::path::PathBuf {
    fn transform(
        &self,
        s: &str,
        p: &str,
        r: &str,
        c: u64,
        id: Option<&str>,
        b: &[u8],
    ) -> Option<Vec<u8>> {
        self.as_path().transform(s, p, r, c, id, b)
    }
}
impl ProjectionCodec for Path {
    fn transform(
        &self,
        scope: &str,
        source: &str,
        recipe: &str,
        count: u64,
        root: Option<&str>,
        bytes: &[u8],
    ) -> Option<Vec<u8>> {
        if !self.is_absolute() {
            return None;
        }
        let mut cmd = Command::new(self);
        cmd.env_clear()
            .arg(if root.is_some() { "open" } else { "pack" })
            .args([scope, source, recipe, &count.to_string()]);
        if let Some(r) = root {
            cmd.arg(r);
        }
        let mut child = cmd
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .ok()?;
        let written = child.stdin.take()?.write_all(bytes);
        let result = child.wait_with_output().ok()?;
        if written.is_err() || !result.status.success() || result.stdout.len() > LIMIT + 60 {
            return None;
        }
        Some(result.stdout)
    }
}
impl MemoryDependencies {
    /// Persist the returned block by CID. Commit the pin with the authorized
    /// prefix digest and cursor only after all corresponding claims are durable.
    pub fn checkpoint(
        &self,
        wirefold: &(impl ProjectionCodec + ?Sized),
        prefix_sha256: &str,
    ) -> Result<(String, Vec<u8>), AgentError> {
        // Common active leaves only cost one ID. Other rows keep their full links.
        let ids: Vec<_> = self.links.keys().collect();
        let special: Vec<_> = self
            .links
            .values()
            .enumerate()
            .filter(|(_, l)| !l.active || l.removed || l.next.is_some() || !l.evidence.is_empty())
            .collect();
        let routes = self.subscriptions.snapshot(&ids)?;
        let json = serde_json::to_vec(&(ids, special, routes, self.subscriptions.revision))
            .map_err(|_| invalid())?;
        let block = codec(
            wirefold,
            &self.workspace,
            &self.session,
            prefix_sha256,
            self.cursor(),
            None,
            &json,
        )?;
        if block.len() <= 60 || block[59] != b'\n' {
            return Err(invalid());
        }
        Ok((
            String::from_utf8(block[..59].to_vec()).map_err(|_| invalid())?,
            block[60..].to_vec(),
        ))
    }
    /// Number of records applied without gaps.
    pub fn cursor(&self) -> u64 {
        self.links.len() as u64
    }
    /// Reauthorize scope, cursor and both hashes before invoking. On failure
    /// discard this block and replay from the authoritative log.
    pub fn restore_checkpoint(
        wirefold: &(impl ProjectionCodec + ?Sized),
        workspace: &str,
        session: &str,
        prefix_sha256: &str,
        cursor: u64,
        root: &str,
        block: &[u8],
    ) -> Result<Self, AgentError> {
        let mut index = Self::new(workspace, session)?;
        let json = codec(
            wirefold,
            workspace,
            session,
            prefix_sha256,
            cursor,
            Some(root),
            block,
        )?;
        let (ids, special, routes, revision): (
            Vec<String>,
            Vec<(usize, Link)>,
            Vec<subscriptions::Route>,
            u64,
        ) = serde_json::from_slice(&json).map_err(|_| invalid())?;
        if ids.len() as u64 != cursor || ids.windows(2).any(|pair| pair[0] >= pair[1]) {
            return Err(invalid());
        }
        index.subscriptions = subscriptions::Routing::restore(&ids, routes)?;
        index.subscriptions.revision = revision;
        let mut overrides = special.into_iter().peekable();
        for (i, id) in ids.into_iter().enumerate() {
            let link = if overrides.peek().is_some_and(|x| x.0 == i) {
                overrides.next().ok_or_else(invalid)?.1
            } else {
                Link {
                    active: true,
                    removed: false,
                    next: None,
                    evidence: Vec::new(),
                }
            };
            index.links.insert(id, link);
        }
        if overrides.next().is_some() {
            return Err(invalid());
        }
        if index.cursor() != cursor
            || index.links.iter().any(|(id, l)| {
                id.is_empty()
                    || l.evidence.len() > 4096
                    || l.next
                        .as_ref()
                        .is_some_and(|n| !index.links.contains_key(n))
            })
        {
            return Err(invalid());
        }
        Ok(index)
    }
    /// Consume one contiguous, authorized suffix and dispatch subscriptions.
    /// On an error discard this in-memory projection and retry from the last
    /// durable checkpoint. Existing claims are idempotent on replay.
    pub fn dispatch_suffix(
        &mut self,
        log: &mut EventLog,
        expected_cursor: u64,
        rows: &[MemoryRecord],
        authorized_recalls: &BTreeSet<u64>,
    ) -> Result<BTreeMap<u64, (MemoryChanges, ClaimOutcome)>, AgentError> {
        if self.cursor() != expected_cursor || authorized_recalls.len() > 4096 {
            return Err(invalid());
        }
        for row in rows {
            self.append(row)?;
        }
        let mut claims = BTreeMap::new();
        for &seq in authorized_recalls {
            if let Some(change) =
                log.claim_indexed_memory_update(&self.workspace, &self.session, seq, self)?
            {
                claims.insert(seq, change);
            }
        }
        Ok(claims)
    }
}
