//! Run with an operator-owned private session directory. Only one writer
//! (including the agent) may own events.jsonl and memory.index at a time.
use anyhow::{ensure, Result};
use std::{
    collections::BTreeSet,
    fs::{self, File},
    io::{BufRead, BufReader, Read, Write},
    net::SocketAddr,
    path::Path,
};
use telos_agent::{
    eventlog::{MemoryDependencies, ProjectionCodec},
    AgentError, EventLog,
};
use telos_core::{
    memory::{MemoryIndex, MemoryRecord, MemoryStore},
    store::{canonical_json, sha256_hex},
};
mod native;
use native::Native;

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Grant {
    workspace: String,
    session: String,
    address: SocketAddr,
    recalls: BTreeSet<u64>,
    scopes: BTreeSet<String>,
}
fn next_record(reader: &mut impl BufRead, grant: &Grant) -> Result<MemoryRecord> {
    let mut line = String::new();
    loop {
        line.clear();
        let n = reader.by_ref().take(4_194_305).read_line(&mut line)?;
        ensure!(
            n <= 4_194_304 && line.ends_with('\n'),
            "missing, oversized or torn source row"
        );
        if line.trim().is_empty() {
            continue;
        }
        let row: MemoryRecord = serde_json::from_str(&line)?;
        row.validate().map_err(anyhow::Error::msg)?;
        let scope = row.scope.as_wire();
        ensure!(
            grant.scopes.contains(&scope),
            "outside granted memory scopes"
        );
        if let telos_core::memory::Scope::Session(s) = &row.scope {
            ensure!(s == &grant.session, "foreign session")
        }
        return Ok(row);
    }
}
fn grant(dir: &Path) -> Result<Grant> {
    let mut bytes = Vec::new();
    File::open(dir.join("grant.json"))?
        .take(65537)
        .read_to_end(&mut bytes)?;
    ensure!(bytes.len() <= 65536);
    let g: Grant = serde_json::from_slice(&bytes)?;
    ensure!(!g.scopes.is_empty());
    ensure!(g.address.ip().is_loopback() && g.recalls.len() <= 4096);
    Ok(g)
}
fn fail() -> AgentError {
    AgentError::Log("private memory subscription failed".into())
}
fn extend(pin: &str, row: &MemoryRecord) -> String {
    sha256_hex(canonical_json(&serde_json::json!(["telos.memory.prefix.v1", pin, row])).as_bytes())
}
fn save(dir: &Path, dep: &MemoryDependencies, pin: &str) -> Result<()> {
    let (root, block) = dep
        .checkpoint(&Native, pin)
        .map_err(|_| anyhow::anyhow!("projection rejected"))?;
    let mut file = tempfile::NamedTempFile::new_in(dir)?;
    file.write_all(&dep.cursor().to_le_bytes())?;
    file.write_all(root.as_bytes())?;
    file.write_all(&block)?;
    file.as_file().sync_all()?;
    file.persist(dir.join("dependencies.drisl"))?;
    File::open(dir)?.sync_all()?;
    Ok(())
}
#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<()> {
    let dir = fs::canonicalize(
        std::env::args_os()
            .nth(1)
            .ok_or_else(|| anyhow::anyhow!("session directory required"))?,
    )?;
    let lock = File::options()
        .write(true)
        .create(true)
        .truncate(false)
        .open(dir.join("subscription.lock"))?;
    lock.try_lock()?;
    let g = grant(&dir)?;
    let store = MemoryStore::new(dir.join("memory.jsonl"));
    let mut reader = BufReader::new(File::open(store.path())?);
    let mut pin = sha256_hex(b"");
    let path = dir.join("dependencies.drisl");
    let mut dep = if path.try_exists()? {
        let mut bytes = Vec::new();
        File::open(&path)?.take(4_000_068).read_to_end(&mut bytes)?;
        ensure!((68..=4_000_067).contains(&bytes.len()));
        let cursor = u64::from_le_bytes(bytes[..8].try_into()?);
        for _ in 0..cursor {
            pin = extend(&pin, &next_record(&mut reader, &g)?);
        }
        MemoryDependencies::restore_checkpoint(
            &Native,
            &g.workspace,
            &g.session,
            &pin,
            cursor,
            std::str::from_utf8(&bytes[8..67])?,
            &bytes[67..],
        )
        .map_err(|_| anyhow::anyhow!("checkpoint rejected"))?
    } else {
        MemoryDependencies::new(&g.workspace, &g.session)
            .map_err(|_| anyhow::anyhow!("invalid scope"))?
    };
    let index = MemoryIndex::open(&dir.join("memory.index"))?;
    let mut log = EventLog::open(&dir.join("events.jsonl"))
        .map_err(|_| anyhow::anyhow!("event log rejected"))?;
    // The private source is append-only. Recheck authority after each long poll.
    loop {
        let mut pending = None;
        let delivered = dep
            .poll_iotadb(
                g.address,
                dep.delivery_revision(),
                &mut log,
                &index,
                |_, _, _pos, id| {
                    let row = next_record(&mut reader, &g).map_err(|_| fail())?;
                    if row.memory_id != id {
                        return Err(fail());
                    }
                    pending = Some(extend(&pin, &row));
                    Ok(row)
                },
                |w, s, _| {
                    let now = grant(&dir).map_err(|_| fail())?;
                    if now.workspace != w
                        || now.session != s
                        || now.address != g.address
                        || now.scopes != g.scopes
                    {
                        return Err(fail());
                    }
                    Ok(now.recalls)
                },
            )
            .await
            .map_err(|_| anyhow::anyhow!("delivery rejected, reopen from committed state"))?;
        if delivered.is_some() {
            pin = pending
                .take()
                .ok_or_else(|| anyhow::anyhow!("missing source row"))?;
            save(&dir, &dep, &pin)?;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn fail_closed_on_wrong_scope_or_torn_input() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("grant.json");
        fs::write(&path,br#"{"workspace":"w","session":"s","scopes":["session:s"],"address":"127.0.0.1:7890","recalls":[]}"#).unwrap();
        let g = grant(dir.path()).unwrap();
        use telos_core::memory::{LabeledWall, NewMemory, Scope, WritePath};
        let store = MemoryStore::new(dir.path().join("memory.jsonl"));
        store
            .add(
                &WritePath::agent("s", "rcpt"),
                NewMemory::fact(Scope::Global, "one"),
                LabeledWall::from_system(1),
            )
            .unwrap();
        let mut reader = BufReader::new(File::open(store.path()).unwrap());
        assert!(next_record(&mut reader, &g).is_err());
        assert!(next_record(&mut &b"{"[..], &g).is_err());
        fs::write(path, vec![b' '; 65537]).unwrap();
        assert!(grant(dir.path()).is_err());
    }
}
