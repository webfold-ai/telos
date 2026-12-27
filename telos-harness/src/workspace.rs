//! Native coordination, not a snapshot store. One trusted service owns this directory.
//!
//! A fresh OS file lock encloses replay, decision, fsync and guarded side effects.
//! iotadb-log alone is NOT a multi-writer transaction manager. This local backend
//! requires a single host/filesystem lock domain; remote clients must use the
//! owning service, never independent replicated directories. Tenant/repo/actor
//! are supplied by that service AFTER authenticating task and mount authority.
//! They are identifiers, not bearer credentials.

use iotadb_log::{FileWriter, FsyncPolicy, Log};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs::{File, OpenOptions};
use std::path::{Component, Path, PathBuf};

pub mod index;
#[cfg(feature = "plan-graph")]
pub mod plan_graph;

pub type Result<T> = std::result::Result<T, Error>;
#[derive(Debug)]
pub struct Error(pub String);
impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}
impl std::error::Error for Error {}
fn err(e: impl std::fmt::Display) -> Error {
    Error(e.to_string())
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Scope {
    pub tenant: String,
    pub repo: String,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Actor {
    pub task: String,
    pub agent: String,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Mode {
    Read,
    Write,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Claim {
    pub symbol: String,
    pub mode: Mode,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum Admission {
    Active,
    Queued { position: usize },
    Released,
    Expired,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Ticket {
    pub id: u64,
    pub actor: Actor,
    pub claims: Vec<Claim>,
    pub admission: Admission,
    pub expires: i64,
    pub ttl: i64,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Snapshot {
    pub schema: u32,
    pub scope: Scope,
    pub revision: u64,
    pub clock: i64,
    pub next_id: u64,
    pub files: BTreeMap<String, index::FileIndex>,
    pub tickets: Vec<Ticket>,
    pub pending: Option<SnapshotRequest>,
    pub pending_edit: Option<EditIntent>,
    pub completed: BTreeMap<String, SnapshotResult>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub claim_requests: Vec<ClaimRequest>,
}
/// Durable input binding for an actor's idempotent claim request. A replay
/// returns the ticket's current state, never a new lease or a second ticket.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClaimRequest {
    pub actor: Actor,
    pub request_id: String,
    pub writes: Vec<String>,
    pub reads: Vec<String>,
    pub ttl: i64,
    pub ticket: u64,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct EditIntent {
    pub actor: Actor,
    pub ticket: u64,
    pub path: String,
    pub before_digest: String,
    pub after: index::FileIndex,
}
/// AgentVFS owns the bytes and must compare expected_ref atomically, deduplicate
/// operation_id and record a durable result. Recovery queries that result; it
/// must NOT blindly repeat a non-idempotent merge.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SnapshotRequest {
    pub scope: Scope,
    pub actor: Actor,
    pub operation_id: String,
    pub fencing_revision: u64,
    pub expected_ref: String,
    /// Host-authorized logical AgentVFS mount identity, not an arbitrary path.
    pub mount_id: String,
    pub operation: SnapshotOperation,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SnapshotResult {
    pub request: SnapshotRequest,
    /// Opaque durable backend outcome: a version/ref, or the native receipt
    /// envelope for RecoverPaths. Coordinator never interprets workspace bytes.
    pub committed_ref: String,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum SnapshotOperation {
    Fork {
        name: String,
    },
    Merge {
        source_ref: String,
    },
    Rewind {
        target_ref: String,
    },
    /// Selected-path AgentVFS disk overlay, not a full-tree logical rewind.
    /// expected_ref is the expected current snapshot ID for this operation.
    RecoverPaths {
        target_version: String,
        snapshot_id: String,
        paths: Vec<String>,
    },
}

/// Trusted adapter: enforce tenant/task/mount eligibility and expected_ref CAS
/// inside AgentVFS, deduplicate operation_id durably, never restore a host
/// checkout merely because a logical VFS rewind was requested.
pub trait SnapshotBackend {
    fn apply(&mut self, request: &SnapshotRequest) -> Result<String>;
    fn lookup(&mut self, request: &SnapshotRequest) -> Result<Option<String>>;
}

#[derive(Clone, Debug)]
pub struct Coordinator {
    dir: PathBuf,
    scope: Scope,
}
struct Transaction {
    _lock: File,
    log: Log<FileWriter>,
    state: Snapshot,
}
impl Transaction {
    fn save(&mut self) -> Result<()> {
        self.state.revision = self
            .state
            .revision
            .checked_add(1)
            .ok_or_else(|| err("revision overflow"))?;
        let bytes = serde_json::to_vec(&self.state).map_err(err)?;
        self.log.append(&bytes).map_err(err)?;
        self.log.sync().map_err(err)
    }
}
impl Coordinator {
    pub fn new(dir: impl Into<PathBuf>, scope: Scope) -> Result<Self> {
        if scope.tenant.trim().is_empty() || scope.repo.trim().is_empty() {
            return Err(err("empty tenant/repo"));
        }
        Ok(Self {
            dir: dir.into(),
            scope,
        })
    }
    fn scope_directory(&self) -> Result<PathBuf> {
        let identity = serde_json::to_vec(&self.scope).map_err(err)?;
        Ok(self.dir.join(telos_pure_core::hash::sha256_hex(&identity)))
    }

    fn open_scoped_log(&self, name: &str) -> Result<(File, Log<FileWriter>)> {
        let dir = self.scope_directory()?;
        std::fs::create_dir_all(&dir).map_err(err)?;
        // Never remove/replace this lock inode, including during GC.
        let lock = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(dir.join("writer.lock"))
            .map_err(err)?;
        lock.lock().map_err(err)?;
        let path = dir.join(name);
        let writer = FileWriter::open_append(&path).map_err(err)?;
        let (log, recovery) = Log::open(writer, path, FsyncPolicy::EveryRecord).map_err(err)?;
        if recovery.bytes_dropped > 0 {
            eprintln!(
                "telos workspace: recovered torn tail ({} bytes)",
                recovery.bytes_dropped
            );
        }
        // Persist newly-created directory entries before acknowledging any state.
        File::open(&dir).and_then(|f| f.sync_all()).map_err(err)?;
        File::open(&self.dir)
            .and_then(|f| f.sync_all())
            .map_err(err)?;
        if let Some(parent) = self.dir.parent() {
            let parent = if parent.as_os_str().is_empty() {
                Path::new(".")
            } else {
                parent
            };
            File::open(parent).and_then(|f| f.sync_all()).map_err(err)?;
        }
        Ok((lock, log))
    }

    fn transaction(&self, now: i64) -> Result<Transaction> {
        let (lock, log) = self.open_scoped_log("coordination.log")?;
        let mut state = Snapshot {
            schema: 1,
            scope: self.scope.clone(),
            revision: 0,
            clock: now,
            next_id: 1,
            files: BTreeMap::new(),
            tickets: vec![],
            pending: None,
            pending_edit: None,
            completed: BTreeMap::new(),
            claim_requests: vec![],
        };
        for record in log.read_from(0) {
            let record = record.map_err(|e| err(format!("corrupt coordination log: {e:?}")))?;
            let next: Snapshot = serde_json::from_slice(&record.payload).map_err(err)?;
            if !(1..=2).contains(&next.schema)
                || next.scope != self.scope
                || next.revision != state.revision + 1
            {
                return Err(err("coordination scope/revision mismatch"));
            }
            state = next;
        }
        state.clock = state.clock.max(now); // backwards wall clock never revives a lease
        let mut tx = Transaction {
            _lock: lock,
            log,
            state,
        };
        let before = tx.state.tickets.clone();
        schedule(&mut tx.state);
        if before != tx.state.tickets {
            tx.save()?;
        }
        Ok(tx)
    }
    /// Poll/watch cursor: revision changes only when durable state changes.
    pub fn status(&self, now: i64) -> Result<Snapshot> {
        Ok(self.transaction(now)?.state)
    }
    pub fn watch(&self, after: u64, now: i64) -> Result<Option<Snapshot>> {
        let s = self.status(now)?;
        Ok((s.revision > after).then_some(s))
    }
    /// Index an explicitly authorized file. No recursive capture, no credentials,
    /// no symlink traversal. Reindex only with no live/queued claims: adding a
    /// file can change even another file's syntactic dependency resolution.
    pub fn index_rust(&self, root: &Path, path: &str, now: i64) -> Result<index::FileIndex> {
        let mut tx = self.transaction(now)?;
        if tx.state.pending.is_some() {
            return Err(err("snapshot operation pending"));
        }
        if tx.state.pending_edit.is_some() {
            return Err(err("edit requires recovery"));
        }
        if tx.state.tickets.iter().any(live) {
            return Err(err("index mutation requires release of all live claims"));
        }
        let source = std::fs::read_to_string(confined(root, path)?).map_err(err)?;
        let indexed = index::rust(path, &source)?;
        tx.state.files.insert(path.into(), indexed.clone());
        tx.save()?;
        Ok(indexed)
    }
    /// Expands transitive known call dependencies as shared reads. Ambiguous names
    /// conservatively include all indexed matches; this is not compiler resolution.
    pub fn plan(&self, writes: &[String], reads: &[String], now: i64) -> Result<Vec<Claim>> {
        let tx = self.transaction(now)?;
        plan(&tx.state, writes, reads)
    }
    /// Atomic all-or-nothing claims. Queues and refusals survive restart. Requests
    /// from the SAME actor still conflict: a second ticket cannot bypass FIFO.
    pub fn claim(
        &self,
        actor: Actor,
        writes: &[String],
        reads: &[String],
        ttl: i64,
        now: i64,
    ) -> Result<Ticket> {
        self.claim_with_request(actor, writes, reads, ttl, None, now)
    }
    /// A nonempty request ID binds the exact ordered input lists and TTL within
    /// this scope/actor. Retries survive restart, promotion, expiry and release;
    /// they do not renew the lease. Use heartbeat to renew, or a NEW request ID
    /// to request new work. Omitting the ID preserves independent-ticket behavior.
    pub fn claim_with_request(
        &self,
        actor: Actor,
        writes: &[String],
        reads: &[String],
        ttl: i64,
        request_id: Option<&str>,
        now: i64,
    ) -> Result<Ticket> {
        validate_actor(&actor)?;
        validate_ttl(ttl)?;
        if request_id.is_some_and(|id| id.trim().is_empty()) {
            return Err(err("empty claim request id"));
        }
        let mut tx = self.transaction(now)?;
        if let Some(request) = request_id.and_then(|id| {
            tx.state
                .claim_requests
                .iter()
                .find(|r| r.actor == actor && r.request_id == id)
        }) {
            if request.writes != writes || request.reads != reads || request.ttl != ttl {
                return Err(err("claim request id reused with different input"));
            }
            return tx
                .state
                .tickets
                .iter()
                .find(|t| t.id == request.ticket && t.actor == actor)
                .cloned()
                .ok_or_else(|| err("claim request ticket missing"));
        }
        if tx.state.pending.is_some() {
            return Err(err("snapshot operation pending"));
        }
        if tx.state.pending_edit.is_some() {
            return Err(err("edit requires recovery"));
        }
        let claims = plan(&tx.state, writes, reads)?;
        if claims.is_empty() {
            return Err(err("empty claim set"));
        }
        let id = tx.state.next_id;
        tx.state.next_id = id.checked_add(1).ok_or_else(|| err("ticket overflow"))?;
        let expires = tx
            .state
            .clock
            .checked_add(ttl)
            .ok_or_else(|| err("lease overflow"))?;
        tx.state.tickets.push(Ticket {
            id,
            actor,
            claims,
            admission: Admission::Queued { position: 0 },
            expires,
            ttl,
        });
        if let Some(request_id) = request_id {
            let actor = tx.state.tickets.last().unwrap().actor.clone();
            tx.state.claim_requests.push(ClaimRequest {
                actor,
                request_id: request_id.into(),
                writes: writes.to_vec(),
                reads: reads.to_vec(),
                ttl,
                ticket: id,
            });
            // Older readers must refuse rather than silently discard replay bindings.
            tx.state.schema = 2;
        }
        schedule(&mut tx.state);
        tx.save()?;
        Ok(tx.state.tickets.last().unwrap().clone())
    }
    pub fn heartbeat(&self, actor: &Actor, id: u64, ttl: i64, now: i64) -> Result<Ticket> {
        validate_ttl(ttl)?;
        let mut tx = self.transaction(now)?;
        let expires = tx
            .state
            .clock
            .checked_add(ttl)
            .ok_or_else(|| err("lease overflow"))?;
        let t = owned(&mut tx.state, actor, id)?;
        if !live(t) {
            return Err(err("lease is no longer live"));
        }
        t.expires = expires;
        t.ttl = ttl;
        let result = t.clone();
        tx.save()?;
        Ok(result)
    }
    pub fn release(&self, actor: &Actor, id: u64, now: i64) -> Result<()> {
        let mut tx = self.transaction(now)?;
        let t = owned(&mut tx.state, actor, id)?;
        if live(t) {
            t.admission = Admission::Released;
            schedule(&mut tx.state);
            tx.save()?;
        }
        Ok(())
    }
    /// GC is expiry plus queue promotion, never deletion of history/lock inodes.
    pub fn gc(&self, now: i64) -> Result<Snapshot> {
        self.status(now)
    }
    /// Guarded read returns bytes only under a live shared/exclusive claim.
    pub fn read(
        &self,
        actor: &Actor,
        id: u64,
        root: &Path,
        symbol: &str,
        now: i64,
    ) -> Result<String> {
        let tx = self.transaction(now)?;
        if tx.state.pending.is_some() {
            return Err(err("snapshot operation pending"));
        }
        if tx.state.pending_edit.is_some() {
            return Err(err("edit requires recovery"));
        }
        let ticket = tx
            .state
            .tickets
            .iter()
            .find(|t| t.id == id && t.actor == *actor && t.admission == Admission::Active)
            .ok_or_else(|| err("no active read lease"))?;
        let path = symbol_file(symbol);
        if !ticket
            .claims
            .iter()
            .any(|c| c.symbol == symbol || c.symbol == format!("{path}::*"))
        {
            return Err(err("read falls outside claims"));
        }
        let indexed = tx
            .state
            .files
            .get(path)
            .ok_or_else(|| err("unindexed file"))?;
        let source = std::fs::read_to_string(confined(root, path)?).map_err(err)?;
        if index::digest(&source) != indexed.digest {
            return Err(err("stale read index"));
        }
        if symbol.ends_with("::*") {
            return Ok(source);
        }
        let sym = indexed
            .symbols
            .iter()
            .find(|s| s.id == symbol)
            .ok_or_else(|| err("unknown symbol"))?;
        Ok(source[sym.start..sym.end].to_string())
    }
    /// Checked replacement is the ordinary native editing interface: hold the
    /// authority lock through validation and atomic rename. Whole-file writes
    /// are allowed only with a file-wide claim; symbol edits must stay inside
    /// one indexed range. File digests fence stale indexes and external changes.
    #[allow(clippy::too_many_arguments)] // Published one-operation consumer ABI: identity + exact replacement.
    pub fn edit(
        &self,
        actor: &Actor,
        id: u64,
        root: &Path,
        path: &str,
        old: &str,
        new: &str,
        now: i64,
    ) -> Result<String> {
        let mut tx = self.transaction(now)?;
        if tx.state.pending.is_some() {
            return Err(err("snapshot operation pending"));
        }
        if tx.state.pending_edit.is_some() {
            return Err(err("edit requires recovery"));
        }
        let file = confined(root, path)?;
        let source = std::fs::read_to_string(&file).map_err(err)?;
        let indexed = tx
            .state
            .files
            .get(path)
            .ok_or_else(|| err("file is not indexed"))?;
        if index::digest(&source) != indexed.digest {
            return Err(err("stale file index; reindex required"));
        }
        if old.is_empty() {
            return Err(err("empty replacement target"));
        }
        let mut matches = source.match_indices(old);
        let start = matches
            .next()
            .ok_or_else(|| err("replacement target not found"))?
            .0;
        if matches.next().is_some() {
            return Err(err("replacement target is ambiguous"));
        }
        check_edit(&tx.state, actor, id, path, start, start + old.len())?;
        let updated = source.replacen(old, new, 1);
        let next_index = index::rust(path, &updated)?;
        let ticket = tx.state.tickets.iter().find(|t| t.id == id).unwrap();
        let whole_file = ticket
            .claims
            .iter()
            .any(|c| c.symbol == format!("{path}::*") && c.mode == Mode::Write);
        if !whole_file
            && indexed.symbols.iter().map(|s| &s.id).collect::<Vec<_>>()
                != next_index.symbols.iter().map(|s| &s.id).collect::<Vec<_>>()
        {
            return Err(err(
                "symbol structure changed; release and obtain file-wide authority",
            ));
        }
        // File-wide writers also need shared claims on dependencies in OTHER
        // files; the wildcard is not a bypass of dependency arbitration.
        let mut proposed = tx.state.clone();
        proposed.files.insert(path.into(), next_index.clone());
        let writes: Vec<_> = ticket
            .claims
            .iter()
            .filter(|c| c.mode == Mode::Write)
            .map(|c| c.symbol.clone())
            .collect();
        for needed in plan(&proposed, &writes, &[])? {
            if !ticket.claims.iter().any(|c| {
                c.symbol == needed.symbol
                    || c.symbol == format!("{}::*", symbol_file(&needed.symbol))
            }) {
                return Err(err("new dependency requires a claim; release and replan"));
            }
        }
        if whole_file
            && indexed.symbols.iter().map(|s| &s.id).collect::<Vec<_>>()
                != next_index.symbols.iter().map(|s| &s.id).collect::<Vec<_>>()
            && tx.state.tickets.iter().any(|t| t.id != id && live(t))
        {
            return Err(err("structural edit requires exclusive index authority"));
        }
        // No source bytes in the journal. Recovery compares the two digests.
        tx.state.pending_edit = Some(EditIntent {
            actor: actor.clone(),
            ticket: id,
            path: path.into(),
            before_digest: indexed.digest.clone(),
            after: next_index.clone(),
        });
        tx.save()?;
        let temp = file.with_extension(format!("telos-edit-{}", tx.state.revision));
        let mut output = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temp)
            .map_err(err)?;
        use std::io::Write;
        output
            .set_permissions(std::fs::metadata(&file).map_err(err)?.permissions())
            .map_err(err)?;
        output.write_all(updated.as_bytes()).map_err(err)?;
        output.sync_all().map_err(err)?;
        std::fs::rename(&temp, &file).map_err(err)?;
        File::open(file.parent().unwrap())
            .and_then(|f| f.sync_all())
            .map_err(err)?;
        let digest = next_index.digest.clone();
        tx.state.files.insert(path.into(), next_index);
        tx.state.pending_edit = None;
        tx.save()?;
        Ok(digest)
    }
    /// Recover an interrupted local guarded edit. The trusted owner passes the
    /// SAME authorized root. Unknown content remains fenced for explicit repair.
    pub fn recover_edit(&self, root: &Path, now: i64) -> Result<()> {
        let mut tx = self.transaction(now)?;
        let Some(intent) = tx.state.pending_edit.clone() else {
            return Ok(());
        };
        let source = std::fs::read_to_string(confined(root, &intent.path)?).map_err(err)?;
        let digest = index::digest(&source);
        if digest == intent.after.digest {
            tx.state.files.insert(intent.path, intent.after);
        } else if digest != intent.before_digest {
            return Err(err(
                "interrupted edit has unknown bytes; explicit repair required",
            ));
        }
        tx.state.pending_edit = None;
        tx.save()
    }
    /// Coarse PreToolUse gate. Unknown whole-file writes cannot bypass a symbol
    /// lease. This is a refusal check, NOT a substitute for `edit`'s atomic guard.
    pub fn authorize_file(&self, actor: &Actor, path: &str, now: i64) -> Result<()> {
        let tx = self.transaction(now)?;
        if tx.state.pending.is_some() || tx.state.pending_edit.is_some() {
            return Err(err("pending operation requires recovery"));
        }
        let candidate = tx.state.tickets.iter().find(|t| {
            t.actor == *actor
                && t.admission == Admission::Active
                && t.claims
                    .iter()
                    .any(|c| c.symbol == format!("{path}::*") && c.mode == Mode::Write)
        });
        let t = candidate.ok_or_else(|| {
            err("whole-file edit requires an active file-wide write claim; use guarded symbol edit")
        })?;
        check_edit(&tx.state, actor, t.id, path, 0, usize::MAX)
    }
    /// Persist serialized checked finish/fork/rewind intent BEFORE AgentVFS is
    /// called. No active/queued claims may remain (including other tasks).
    pub fn prepare_snapshot(
        &self,
        actor: Actor,
        operation_id: String,
        expected_ref: String,
        mount_id: String,
        operation: SnapshotOperation,
        now: i64,
    ) -> Result<SnapshotRequest> {
        validate_actor(&actor)?;
        if operation_id.is_empty() || expected_ref.is_empty() || mount_id.is_empty() {
            return Err(err("operation/ref/mount identity required"));
        }
        let mut tx = self.transaction(now)?;
        if tx.state.pending_edit.is_some() {
            return Err(err("edit requires recovery"));
        }
        if tx.state.completed.contains_key(&operation_id) {
            return Err(err("operation already completed; query durable result"));
        }
        if let Some(p) = &tx.state.pending {
            if p.actor == actor
                && p.operation_id == operation_id
                && p.expected_ref == expected_ref
                && p.mount_id == mount_id
                && p.operation == operation
            {
                return Ok(p.clone());
            }
            return Err(err("another snapshot operation requires recovery"));
        }
        if tx.state.tickets.iter().any(live) {
            return Err(err("release all claims before snapshot mutation"));
        }
        let request = SnapshotRequest {
            scope: self.scope.clone(),
            actor,
            operation_id,
            fencing_revision: tx.state.revision + 1,
            expected_ref,
            mount_id,
            operation,
        };
        tx.state.pending = Some(request.clone());
        tx.save()?;
        Ok(request)
    }
    /// Serialized dispatch through an adapter, never a wt/grit subprocess. The
    /// pending intent stays set on any uncertain error. Adapter atomicity and
    /// idempotence are mandatory even though the local decision lock is held.
    pub fn dispatch_snapshot(
        &self,
        request: &SnapshotRequest,
        backend: &mut dyn SnapshotBackend,
        now: i64,
    ) -> Result<String> {
        let mut tx = self.transaction(now)?;
        if let Some(done) = tx.state.completed.get(&request.operation_id) {
            if done.request == *request {
                return Ok(done.committed_ref.clone());
            }
            return Err(err("completed request mismatch"));
        }
        if tx.state.pending.as_ref() != Some(request) {
            return Err(err("snapshot fence/request mismatch"));
        }
        let version = backend.apply(request)?;
        finish_snapshot(&mut tx, request, &version)?;
        Ok(version)
    }
    /// Recovery only queries; it never blindly re-executes an unknown merge.
    pub fn recover_snapshot(
        &self,
        backend: &mut dyn SnapshotBackend,
        now: i64,
    ) -> Result<Option<String>> {
        let mut tx = self.transaction(now)?;
        let Some(request) = tx.state.pending.clone() else {
            return Ok(None);
        };
        let Some(version) = backend.lookup(&request)? else {
            return Err(err("snapshot result unknown; intent remains fenced"));
        };
        finish_snapshot(&mut tx, &request, &version)?;
        Ok(Some(version))
    }
    /// Only the trusted AgentVFS adapter may acknowledge a durable checked result.
    /// Error/uncertain outcomes leave pending set, so new writers cannot enter.
    pub fn complete_snapshot(
        &self,
        request: &SnapshotRequest,
        committed_ref: &str,
        now: i64,
    ) -> Result<()> {
        if committed_ref.is_empty() {
            return Err(err("durable AgentVFS result required"));
        }
        let mut tx = self.transaction(now)?;
        if let Some(done) = tx.state.completed.get(&request.operation_id) {
            return if done.request == *request && done.committed_ref == committed_ref {
                Ok(())
            } else {
                Err(err("completed operation/result mismatch"))
            };
        }
        if tx.state.pending.as_ref() != Some(request) {
            return Err(err("snapshot fence/request mismatch"));
        }
        finish_snapshot(&mut tx, request, committed_ref)
    }
}
fn finish_snapshot(
    tx: &mut Transaction,
    request: &SnapshotRequest,
    committed_ref: &str,
) -> Result<()> {
    if committed_ref.is_empty() {
        return Err(err("durable AgentVFS result required"));
    }
    tx.state.completed.insert(
        request.operation_id.clone(),
        SnapshotResult {
            request: request.clone(),
            committed_ref: committed_ref.into(),
        },
    );
    tx.state.pending = None;
    // Offsets and digests from the prior snapshot are no longer authority.
    tx.state.files.clear();
    tx.save()
}
fn validate_actor(a: &Actor) -> Result<()> {
    if a.task.trim().is_empty() || a.agent.trim().is_empty() {
        Err(err("task/agent identity required"))
    } else {
        Ok(())
    }
}
fn validate_ttl(ttl: i64) -> Result<()> {
    if !(1..=86400).contains(&ttl) {
        Err(err("lease TTL must be 1..86400 seconds"))
    } else {
        Ok(())
    }
}
fn owned<'a>(s: &'a mut Snapshot, actor: &Actor, id: u64) -> Result<&'a mut Ticket> {
    let t = s
        .tickets
        .iter_mut()
        .find(|t| t.id == id)
        .ok_or_else(|| err("unknown ticket"))?;
    if t.actor != *actor {
        return Err(err("ticket task/agent mismatch"));
    }
    Ok(t)
}
fn live(t: &Ticket) -> bool {
    matches!(t.admission, Admission::Active | Admission::Queued { .. })
}
fn symbol_file(s: &str) -> &str {
    s.split_once("::").map(|x| x.0).unwrap_or(s)
}
fn conflict(a: &Claim, b: &Claim) -> bool {
    symbol_file(&a.symbol) == symbol_file(&b.symbol)
        && (a.symbol == b.symbol || a.symbol.ends_with("::*") || b.symbol.ends_with("::*"))
        && (a.mode == Mode::Write || b.mode == Mode::Write)
}
fn schedule(s: &mut Snapshot) {
    for t in &mut s.tickets {
        if live(t) && t.expires <= s.clock {
            t.admission = Admission::Expired;
        }
    }
    let mut prior: Vec<Vec<Claim>> = vec![];
    let mut position = 0;
    for t in &mut s.tickets {
        if !live(t) {
            continue;
        }
        if matches!(t.admission, Admission::Queued { .. }) {
            let blocked = prior
                .iter()
                .flatten()
                .any(|a| t.claims.iter().any(|b| conflict(a, b)));
            if blocked {
                position += 1;
                t.admission = Admission::Queued { position };
            } else {
                t.admission = Admission::Active;
                t.expires = s.clock.saturating_add(t.ttl);
            }
        }
        prior.push(t.claims.clone());
    }
}
fn plan(s: &Snapshot, writes: &[String], reads: &[String]) -> Result<Vec<Claim>> {
    let mut claims: BTreeMap<String, Mode> = BTreeMap::new();
    let mut todo = reads.to_vec();
    for id in writes {
        claims.insert(id.clone(), Mode::Write);
        todo.push(id.clone());
    }
    let mut visited = std::collections::BTreeSet::new();
    while let Some(id) = todo.pop() {
        if !visited.insert(id.clone()) {
            continue;
        }
        let file = s
            .files
            .get(symbol_file(&id))
            .ok_or_else(|| err(format!("unindexed symbol: {id}")))?;
        claims.entry(id.clone()).or_insert(Mode::Read);
        if id.ends_with("::*") {
            todo.extend(file.symbols.iter().map(|symbol| symbol.id.clone()));
            continue;
        }
        let sym = file
            .symbols
            .iter()
            .find(|x| x.id == id)
            .ok_or_else(|| err(format!("unknown symbol: {id}")))?;
        for call in &sym.calls {
            for target in s
                .files
                .values()
                .flat_map(|f| &f.symbols)
                .filter(|x| x.name == *call)
            {
                todo.push(target.id.clone());
            }
        }
    }
    Ok(claims
        .into_iter()
        .map(|(symbol, mode)| Claim { symbol, mode })
        .collect())
}
fn check_edit(
    s: &Snapshot,
    actor: &Actor,
    id: u64,
    path: &str,
    start: usize,
    end: usize,
) -> Result<()> {
    let t = s
        .tickets
        .iter()
        .find(|t| t.id == id && t.actor == *actor && t.admission == Admission::Active)
        .ok_or_else(|| err("no active lease for task/agent/ticket"))?;
    let file = s.files.get(path).ok_or_else(|| err("unindexed file"))?;
    let permitted = t.claims.iter().filter(|c| c.mode == Mode::Write).any(|c| {
        c.symbol == format!("{path}::*")
            || file
                .symbols
                .iter()
                .any(|sym| sym.id == c.symbol && sym.start <= start && end <= sym.end)
    });
    if permitted {
        Ok(())
    } else {
        Err(err("edit falls outside write claims"))
    }
}
fn is_relative_path(path: &str) -> bool {
    !path.is_empty()
        && Path::new(path)
            .components()
            .all(|c| matches!(c, Component::Normal(_)))
}

fn confined(root: &Path, path: &str) -> Result<PathBuf> {
    if !is_relative_path(path) {
        return Err(err("expected a normalized relative path"));
    }
    let root = root.canonicalize().map_err(err)?;
    if let Some((_, why)) = crate::auth::floor_trip(&root.join(path).to_string_lossy()) {
        return Err(err(format!("machine floor: {why}")));
    }
    let mut current = root.clone();
    for part in Path::new(path).components() {
        current.push(part);
        if std::fs::symlink_metadata(&current)
            .map_err(err)?
            .file_type()
            .is_symlink()
        {
            return Err(err("symlink path refused"));
        }
    }
    if !current.is_file() {
        return Err(err("not a regular file"));
    }
    Ok(current)
}
