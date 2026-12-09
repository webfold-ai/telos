//! The append-only memory/skill store (`design/knowledge-design.md` §3, §6).
//!
//! One JSON object per line at `.intent/memory.jsonl` (project) or
//! `<config>/intent/memory.jsonl` (global). Records are **append-only**: an
//! edit, supersession or retraction appends a new record naming its target, so
//! the file is replayable and diffable and a memory's history is the set of
//! records that name it. There is **no hard delete**: a "delete" is a tombstone
//! (a `status=retracted` record) and is revertible by appending rather than by
//! rewriting. The files are authoritative and the derived index is rebuilt
//! ([`crate::memory::index`]).
//!
//! `class`/`origin` come from the [`WritePath`]; the public write API cannot
//! accept them, and a promotion is refused without an operator decision and a
//! receipt (the provenance gate).

use std::collections::{BTreeMap, BTreeSet};
use std::io::Write;
use std::path::{Path, PathBuf};

use super::record::{
    body_hash, new_memory_id, EvidenceKind, LabeledWall, MemoryKind, MemoryRecord, MemoryStatus,
    NewMemory, WritePath,
};

/// The default project-store path relative to a repository root.
pub const PROJECT_STORE: &str = ".intent/memory.jsonl";

/// The default global-store relative path under a config home.
pub const GLOBAL_STORE: &str = "intent/memory.jsonl";

/// The record fields an append may never change in place for a `memory_id` the
/// store already holds (`design/knowledge-design.md` §2.2, K3), in refusal
/// order: the provenance class, the origin write path, and the author that
/// write path derived ([`WritePath::author`]). Each is named in the refusal.
///
/// `crate::memory::hygiene` and the Knowledge module's `chain` module read the
/// same three fields; this list is the store's own copy, so the write path
/// does not depend on a presentation module to hold the invariant.
pub const IMMUTABLE_FIELDS: [&str; 3] = ["class", "origin", "author"];

/// The origin's session, turn and log position — the fields a write path sets
/// and an in-place write would rewrite — as one line for a refusal.
fn origin_digest(origin: &super::record::Origin) -> String {
    fn show(value: Option<u64>) -> String {
        value.map_or_else(|| "-".to_string(), |v| v.to_string())
    }
    format!(
        "session={} turn={} event={} provider={} model={}",
        origin.session,
        show(origin.turn),
        show(origin.event_seq),
        origin.provider.as_deref().unwrap_or("-"),
        origin.model.as_deref().unwrap_or("-")
    )
}

/// Errors from the memory store. A malformed line is an error, never a silent
/// drop: dropping evidence is the failure mode this store exists to prevent.
#[derive(Debug)]
pub enum MemoryStoreError {
    Io(String),
    Parse { line: usize, message: String },
    Refused(String),
}

impl std::fmt::Display for MemoryStoreError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Io(e) => write!(f, "memory store io: {e}"),
            Self::Parse { line, message } => write!(f, "memory store line {line}: {message}"),
            Self::Refused(why) => write!(f, "memory store refused: {why}"),
        }
    }
}

impl std::error::Error for MemoryStoreError {}

impl From<std::io::Error> for MemoryStoreError {
    fn from(e: std::io::Error) -> Self {
        Self::Io(e.to_string())
    }
}

/// An append-only memory store rooted at one file.
#[derive(Clone, Debug)]
pub struct MemoryStore {
    path: PathBuf,
}

/// The default project store path for a repository root.
pub fn project_path(root: &Path) -> PathBuf {
    root.join(PROJECT_STORE)
}

/// The global store path for a config home.
pub fn global_path(config_home: &Path) -> PathBuf {
    config_home.join(GLOBAL_STORE)
}

impl MemoryStore {
    pub fn new(path: impl Into<PathBuf>) -> Self {
        Self { path: path.into() }
    }

    pub fn project(root: &Path) -> Self {
        Self::new(project_path(root))
    }

    pub fn global(config_home: &Path) -> Self {
        Self::new(global_path(config_home))
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Read every record in order. A missing file is an empty store; a malformed
    /// line is an error naming the line.
    pub fn load(&self) -> Result<Vec<MemoryRecord>, MemoryStoreError> {
        let text = match std::fs::read_to_string(&self.path) {
            Ok(text) => text,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(e) => return Err(e.into()),
        };
        let mut out = Vec::new();
        for (index, line) in text.lines().enumerate() {
            if line.trim().is_empty() {
                continue;
            }
            let record: MemoryRecord =
                serde_json::from_str(line).map_err(|e| MemoryStoreError::Parse {
                    line: index + 1,
                    message: e.to_string(),
                })?;
            out.push(record);
        }
        Ok(out)
    }

    /// Append one validated record, refusing an in-place rewrite of a stored
    /// identity before a byte is written. The newline is written with the
    /// record so a torn tail is a torn line, never a silently merged record.
    ///
    /// [`MemoryRecord::validate`] sees one record: it cannot tell a new
    /// identity from a second line carrying a `memory_id` the store already
    /// holds. The store is append-only, so that second line **is** an in-place
    /// rewrite, and it may not change the provenance fields (K3,
    /// `design/knowledge-design.md` §2.2). Because every route — `add`,
    /// `add_skill`, `supersede`, `retract`, `promote`, and a caller's own
    /// `append` — reaches this check, the immutability is a property of the
    /// **write path** rather than of one module's boundary: no reachable append
    /// can reclassify a stored identity.
    pub fn append(&self, record: &MemoryRecord) -> Result<(), MemoryStoreError> {
        record.validate().map_err(MemoryStoreError::Refused)?;
        self.refuse_in_place_rewrite(record)?;
        if let Some(parent) = self.path.parent() {
            if !parent.as_os_str().is_empty() {
                std::fs::create_dir_all(parent)?;
            }
        }
        let mut line =
            serde_json::to_string(record).map_err(|e| MemoryStoreError::Io(e.to_string()))?;
        line.push('\n');
        let mut file = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.path)?;
        file.write_all(line.as_bytes())?;
        Ok(())
    }

    /// Refuse a second line for a stored `memory_id` that changes `class`,
    /// `origin` or `author` — the fields of [`IMMUTABLE_FIELDS`], in that
    /// refusal order. The refusal names the field, the identity and both
    /// values, so a writer learns which field it may not touch and what it
    /// tried to make it. A second line that changes none of them is a
    /// byte-identical replay and is admitted; the chain module's
    /// `append_guarded` refuses that too, because a replay is not a write
    /// either.
    fn refuse_in_place_rewrite(&self, record: &MemoryRecord) -> Result<(), MemoryStoreError> {
        let Some(before) = self
            .load()?
            .into_iter()
            .find(|row| row.memory_id == record.memory_id)
        else {
            return Ok(());
        };
        let (field, was, now) = if before.class != record.class {
            (
                IMMUTABLE_FIELDS[0],
                before.class.as_str().to_string(),
                record.class.as_str().to_string(),
            )
        } else if before.origin != record.origin {
            (
                IMMUTABLE_FIELDS[1],
                origin_digest(&before.origin),
                origin_digest(&record.origin),
            )
        } else if before.author != record.author {
            (
                IMMUTABLE_FIELDS[2],
                before.author.clone(),
                record.author.clone(),
            )
        } else {
            return Ok(());
        };
        Err(MemoryStoreError::Refused(format!(
            "{field} is immutable in place for {} ({was} -> {now})",
            record.memory_id
        )))
    }

    /// Author a new memory through an explicit write path. `class`, `author`,
    /// `origin` and `body_hash` are derived; the caller cannot pass them.
    pub fn add(
        &self,
        path: &WritePath,
        draft: NewMemory,
        wall: LabeledWall,
    ) -> Result<MemoryRecord, MemoryStoreError> {
        // The provenance gate is structural: an agent write without a receipt
        // cannot even build a valid record.
        if let WritePath::Agent { receipt_id, .. } = path {
            if receipt_id.is_empty() {
                return Err(MemoryStoreError::Refused(
                    "an agent write requires a receipt_id".into(),
                ));
            }
        }
        if draft.kind.is_skill() && draft.file_path.as_deref().unwrap_or("").is_empty() {
            return Err(MemoryStoreError::Refused(
                "a skill write requires file_path".into(),
            ));
        }
        let evidence = merge_evidence(path.path_evidence(), draft.evidence.clone());
        let count = self.load()?.len();
        let entropy = format!(
            "{}\u{1f}{}\u{1f}{}\u{1f}{}\u{1f}{count}",
            draft.kind.as_str(),
            draft.scope.as_wire(),
            draft.body,
            path.author()
        );
        let record = self.finish_record(
            new_memory_id(wall.wall_unix_ms, entropy.as_bytes()),
            path,
            draft,
            wall,
            None,
            MemoryStatus::Active,
            evidence,
        );
        self.append(&record)?;
        Ok(record)
    }

    /// Append a skill baseline after verifying its content hash against the file
    /// on disk (`docs/ARCHITECTURE.md` §6). A mismatch is a typed refusal.
    pub fn add_skill(
        &self,
        root: &Path,
        path: &WritePath,
        mut draft: NewMemory,
        wall: LabeledWall,
    ) -> Result<MemoryRecord, MemoryStoreError> {
        draft.kind = MemoryKind::Skill;
        let Some(rel) = draft.file_path.clone() else {
            return Err(MemoryStoreError::Refused(
                "a skill write requires file_path".into(),
            ));
        };
        let digest = verify_baseline(root, &rel, draft.content_hash.as_deref())?;
        draft.content_hash = Some(digest);
        self.add(path, draft, wall)
    }

    /// Supersede `target` with a new version. The original record is untouched;
    /// an agent MUST NOT supersede a human/imported record (§7).
    pub fn supersede(
        &self,
        target: &MemoryRecord,
        path: &WritePath,
        body: impl Into<String>,
        evidence: Vec<super::record::Evidence>,
        wall: LabeledWall,
    ) -> Result<MemoryRecord, MemoryStoreError> {
        self.refuse_agent_on_operator(target, path, "supersede")?;
        let body = body.into();
        let draft = NewMemory {
            kind: target.kind,
            scope: target.scope.clone(),
            body,
            evidence,
            tags: target.tags.clone(),
            file_path: target.file_path.clone(),
            content_hash: target.content_hash.clone(),
        };
        let evidence = merge_evidence(path.path_evidence(), draft.evidence.clone());
        let count = self.load()?.len();
        let entropy = format!(
            "supersede\u{1f}{}\u{1f}{}\u{1f}{count}",
            target.memory_id, draft.body
        );
        let mut record = self.finish_record(
            new_memory_id(wall.wall_unix_ms, entropy.as_bytes()),
            path,
            draft,
            wall.clone(),
            Some(target.memory_id.clone()),
            MemoryStatus::Active,
            evidence,
        );
        // The chain keeps the newest `updated_wall`.
        record.updated_wall = wall;
        self.append(&record)?;
        Ok(record)
    }

    /// The current live head of the chain that `memory_id` belongs to,
    /// from disk. `None` when `memory_id` names no stored record, and
    /// `None` when the chain was retracted: a retracted chain has no
    /// live head, and a `retracted_by` link is never followed.
    pub fn current_head(&self, memory_id: &str) -> Result<Option<MemoryRecord>, MemoryStoreError> {
        let folded = effective(&self.load()?);
        let mut current = match folded.iter().find(|e| e.record.memory_id == memory_id) {
            Some(entry) => entry,
            None => return Ok(None),
        };
        loop {
            // A retracted record, or a record a later record retracted,
            // is not a live head: the chain ends there.
            if current.retracted_by.is_some() || current.record.status != MemoryStatus::Active {
                return Ok(None);
            }
            match current.superseded_by.as_deref() {
                Some(next) => match folded.iter().find(|e| e.record.memory_id == next) {
                    Some(entry) => current = entry,
                    None => return Ok(None),
                },
                None => return Ok(Some(current.record.clone())),
            }
        }
    }

    /// Replace `reviewed` ONLY if it is still the live head of its chain.
    /// If another writer superseded the reviewed version (or its bytes
    /// changed), refuse with a diagnostic naming both the reviewed and the
    /// current version and the words "reread before applying"; the caller
    /// MUST reread rather than clobber.
    pub fn supersede_if_current(
        &self,
        reviewed: &MemoryRecord,
        path: &WritePath,
        body: impl Into<String>,
        evidence: Vec<super::record::Evidence>,
        wall: LabeledWall,
    ) -> Result<MemoryRecord, MemoryStoreError> {
        let Some(head) = self.current_head(&reviewed.memory_id)? else {
            return Err(MemoryStoreError::Refused(format!(
                "memory {} has no live head; reread before applying",
                reviewed.memory_id
            )));
        };
        if head.memory_id != reviewed.memory_id || head.body_hash != reviewed.body_hash {
            return Err(MemoryStoreError::Refused(format!(
                "memory {} is no longer the live head of its chain: the current head is {} \
                 (body hash {}), but this writer reviewed {} (body hash {}); \
                 reread before applying",
                reviewed.memory_id,
                head.memory_id,
                head.body_hash,
                reviewed.memory_id,
                reviewed.body_hash
            )));
        }
        self.supersede(reviewed, path, body, evidence, wall)
    }

    /// Retract `target` with a tombstone: a `status=retracted` record naming the
    /// target and a reason. This is the only "delete" and it is append-only.
    ///
    /// The tombstone is a new record; the target's bytes stay on disk, so the
    /// history is revertible and a hard delete is impossible here.
    pub fn retract(
        &self,
        target: &MemoryRecord,
        path: &WritePath,
        reason: impl Into<String>,
        wall: LabeledWall,
    ) -> Result<MemoryRecord, MemoryStoreError> {
        self.refuse_agent_on_operator(target, path, "retract")?;
        let reason = reason.into();
        let draft = NewMemory {
            kind: target.kind,
            scope: target.scope.clone(),
            body: reason,
            evidence: path.path_evidence(),
            tags: target.tags.clone(),
            file_path: target.file_path.clone(),
            content_hash: target.content_hash.clone(),
        };
        let count = self.load()?.len();
        let entropy = format!("retract\u{1f}{}\u{1f}{count}", target.memory_id);
        let record = self.finish_record(
            new_memory_id(wall.wall_unix_ms, entropy.as_bytes()),
            path,
            draft,
            wall.clone(),
            Some(target.memory_id.clone()),
            MemoryStatus::Retracted,
            path.path_evidence(),
        );
        self.append(&record)?;
        Ok(record)
    }

    /// Promote a record: record an operator endorser and receipt. `class` is
    /// **unchanged** (the origin is immutable, §2). Agent-authored records MUST
    /// NOT be promoted without an operator decision and a receipt.
    pub fn promote(
        &self,
        target: &MemoryRecord,
        operator: bool,
        receipt_id: Option<&str>,
        wall: LabeledWall,
    ) -> Result<MemoryRecord, MemoryStoreError> {
        if !operator {
            return Err(MemoryStoreError::Refused(
                "promotion is operator-only; an agent MUST NOT promote itself".into(),
            ));
        }
        let Some(receipt) = receipt_id.filter(|r| !r.is_empty()) else {
            return Err(MemoryStoreError::Refused(
                "a promotion requires an operator receipt".into(),
            ));
        };
        // The promotion record keeps the target's immutable class/author/origin
        // (§2): promotion records an endorser, never a new class.
        let count = self.load()?.len();
        let entropy = format!(
            "promote\u{1f}{}\u{1f}{receipt}\u{1f}{count}",
            target.memory_id
        );
        let record = MemoryRecord {
            memory_id: new_memory_id(wall.wall_unix_ms, entropy.as_bytes()),
            kind: target.kind,
            scope: target.scope.clone(),
            body: target.body.clone(),
            class: target.class,
            author: target.author.clone(),
            origin: target.origin.clone(),
            evidence: target.evidence.clone(),
            created_wall: target.created_wall.clone(),
            updated_wall: wall,
            supersedes: Some(target.memory_id.clone()),
            status: MemoryStatus::Active,
            promoted_by: Some("operator".to_string()),
            receipt_id: Some(receipt.to_string()),
            body_hash: target.body_hash.clone(),
            tags: target.tags.clone(),
            file_path: target.file_path.clone(),
            content_hash: target.content_hash.clone(),
        };
        self.append(&record)?;
        Ok(record)
    }

    /// Refuse an agent supersede/retract of a record it does not own: a
    /// human/imported record. The check is here, not only in the tool, so no
    /// caller can route around it. An agent MAY curate any `agent-authored`
    /// record (curation is cross-session), but never an operator's.
    fn refuse_agent_on_operator(
        &self,
        target: &MemoryRecord,
        path: &WritePath,
        verb: &str,
    ) -> Result<(), MemoryStoreError> {
        if !path.class().is_agent() {
            return Ok(());
        }
        if !target.class.is_agent() {
            return Err(MemoryStoreError::Refused(format!(
                "an agent MUST NOT {verb} a {} record ({})",
                target.class.as_str(),
                target.memory_id
            )));
        }
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    fn finish_record(
        &self,
        memory_id: String,
        path: &WritePath,
        draft: NewMemory,
        wall: LabeledWall,
        supersedes: Option<String>,
        status: MemoryStatus,
        evidence: Vec<super::record::Evidence>,
    ) -> MemoryRecord {
        let hash = body_hash(&draft.body);
        MemoryRecord {
            memory_id,
            kind: draft.kind,
            scope: draft.scope,
            body: draft.body,
            class: path.class(),
            author: path.author(),
            origin: path.origin(),
            evidence,
            created_wall: wall.clone(),
            updated_wall: wall,
            supersedes,
            status,
            promoted_by: None,
            receipt_id: path.receipt_id(),
            body_hash: hash,
            tags: draft.tags,
            file_path: draft.file_path,
            content_hash: draft.content_hash,
        }
    }
}

impl WritePath {
    /// The agent session id when this is an agent path.
    pub fn agent_session_id(&self) -> Option<&str> {
        match self {
            Self::Agent { session, .. } => Some(session),
            _ => None,
        }
    }
}

/// Concatenate the path's own evidence and the caller's.
fn merge_evidence(
    mut base: Vec<super::record::Evidence>,
    more: Vec<super::record::Evidence>,
) -> Vec<super::record::Evidence> {
    base.extend(more);
    base
}

/// Verify a skill baseline file exists in `root` and hashes to `expected`
/// (when supplied). Returns the verified digest.
pub fn verify_baseline(
    root: &Path,
    rel: &str,
    expected: Option<&str>,
) -> Result<String, MemoryStoreError> {
    let candidate = Path::new(rel);
    if candidate.is_absolute()
        || candidate
            .components()
            .any(|c| matches!(c, std::path::Component::ParentDir))
    {
        return Err(MemoryStoreError::Refused(format!(
            "skill path {rel:?} escapes the root"
        )));
    }
    let path = root.join(candidate);
    let bytes = std::fs::read(&path)
        .map_err(|e| MemoryStoreError::Refused(format!("skill baseline {rel:?}: {e}")))?;
    let digest = super::record::content_hash(&bytes);
    if let Some(expected) = expected {
        if expected != digest {
            return Err(MemoryStoreError::Refused(format!(
                "skill baseline {rel:?} hash {digest} does not match the recorded {expected}"
            )));
        }
    }
    Ok(digest)
}

/// One record's derived curation state. `is_live` is false for a record a later
/// record superseded or retracted; it is kept (never dropped) so a renderer can
/// say why it is not shown.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EffectiveMemory {
    pub record: MemoryRecord,
    pub superseded_by: Option<String>,
    pub retracted_by: Option<String>,
}

impl EffectiveMemory {
    pub fn is_live(&self) -> bool {
        self.record.status == MemoryStatus::Active
            && self.superseded_by.is_none()
            && self.retracted_by.is_none()
    }

    /// Whether an operator endorsed this record (promotion keeps `class`).
    pub fn promoted(&self) -> bool {
        self.record.promoted_by.is_some()
    }
}

/// Fold the append-only records into per-memory state. Pure; order is file
/// order and later records win.
pub fn effective(records: &[MemoryRecord]) -> Vec<EffectiveMemory> {
    let mut out: Vec<EffectiveMemory> = Vec::new();
    let mut index: BTreeMap<String, usize> = BTreeMap::new();
    for record in records {
        if let Some(target) = record.supersedes.as_deref() {
            if let Some(entry) = index.get(target).and_then(|i| out.get_mut(*i)) {
                match record.status {
                    MemoryStatus::Retracted => {
                        entry.retracted_by = Some(record.memory_id.clone());
                    }
                    _ => {
                        entry.superseded_by = Some(record.memory_id.clone());
                    }
                }
            }
        }
        index.insert(record.memory_id.clone(), out.len());
        out.push(EffectiveMemory {
            record: record.clone(),
            superseded_by: None,
            retracted_by: None,
        });
    }
    out
}

/// The set of ids a live record's evidence names as another memory.
pub fn evidence_memory_refs(record: &MemoryRecord) -> Vec<String> {
    record
        .evidence
        .iter()
        .filter(|e| e.kind == EvidenceKind::Memory)
        .map(|e| e.reference.clone())
        .collect()
}

/// Ids that are superseded or retracted in the fold.
pub fn dead_ids(effective: &[EffectiveMemory]) -> BTreeSet<String> {
    effective
        .iter()
        .filter(|e| !e.is_live())
        .map(|e| e.record.memory_id.clone())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::memory::record::{Evidence, MemoryClass, Scope};

    fn dir(label: &str) -> PathBuf {
        let n = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let dir = std::env::temp_dir().join(format!("intent-memory-{label}-{n}"));
        std::fs::create_dir_all(&dir).expect("dir");
        dir
    }

    fn wall(ms: i64) -> LabeledWall {
        LabeledWall::from_system(ms)
    }

    fn draft(body: &str) -> NewMemory {
        NewMemory::fact(Scope::Project("/p".into()), body)
    }

    #[test]
    fn append_only_store_replays_and_derives_curation() {
        let d = dir("replay");
        let store = MemoryStore::project(&d);
        let agent = WritePath::agent("ses_1", "rcpt_1");
        let first = store.add(&agent, draft("first"), wall(1)).expect("add");
        assert_eq!(first.class, MemoryClass::AgentAuthored);
        assert_eq!(first.author, "agent:ses_1");
        assert_eq!(first.body_hash, body_hash("first"));
        let second = store
            .supersede(&first, &agent, "second", vec![], wall(2))
            .expect("supersede");
        let records = store.load().expect("load");
        assert_eq!(records.len(), 2, "the original is still present");
        let folded = effective(&records);
        let original = folded
            .iter()
            .find(|e| e.record.memory_id == first.memory_id)
            .expect("original");
        assert_eq!(
            original.superseded_by.as_deref(),
            Some(second.memory_id.as_str())
        );
        assert!(!original.is_live());
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn agent_cannot_supersede_a_human_record() {
        let d = dir("human");
        let store = MemoryStore::project(&d);
        let human = store
            .add(
                &WritePath::operator("ses_op"),
                draft("operator fact"),
                wall(1),
            )
            .expect("add");
        let agent = WritePath::agent("ses_1", "rcpt_1");
        assert!(
            store
                .supersede(&human, &agent, "changed", vec![], wall(2))
                .is_err(),
            "an agent MUST NOT supersede an operator record"
        );
        assert!(
            store.retract(&human, &agent, "gone", wall(2)).is_err(),
            "an agent MUST NOT retract an operator record"
        );
        // The agent may retract its own record.
        let own = store.add(&agent, draft("mine"), wall(1)).expect("add");
        store
            .retract(&own, &agent, "no longer true", wall(2))
            .expect("an agent may retract its own record");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn retract_is_a_tombstone_that_never_drops_bytes() {
        let d = dir("tombstone");
        let store = MemoryStore::project(&d);
        let agent = WritePath::agent("ses_1", "rcpt_1");
        let target = store.add(&agent, draft("fact"), wall(1)).expect("add");
        store
            .retract(&target, &agent, "dead", wall(2))
            .expect("retract");
        let records = store.load().expect("load");
        assert_eq!(records.len(), 2, "a retract appends, it never removes");
        assert!(records
            .iter()
            .any(|r| r.memory_id == target.memory_id && r.body == "fact"));
        let folded = effective(&records);
        let entry = folded
            .iter()
            .find(|e| e.record.memory_id == target.memory_id)
            .expect("target kept");
        assert!(!entry.is_live());
        assert_eq!(
            entry.retracted_by.as_deref(),
            folded
                .iter()
                .find(|e| e.record.status == MemoryStatus::Retracted)
                .map(|e| e.record.memory_id.as_str())
        );
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn promotion_is_operator_only_and_receipted() {
        let d = dir("promote");
        let store = MemoryStore::project(&d);
        let agent = WritePath::agent("ses_1", "rcpt_1");
        let rec = store.add(&agent, draft("fact"), wall(1)).expect("add");
        assert!(
            store
                .promote(&rec, false, Some("rcpt_op"), wall(2))
                .is_err(),
            "an agent MUST NOT promote"
        );
        assert!(
            store.promote(&rec, true, None, wall(2)).is_err(),
            "a promotion requires a receipt"
        );
        let promoted = store
            .promote(&rec, true, Some("rcpt_op"), wall(2))
            .expect("operator promotion");
        assert_eq!(promoted.promoted_by.as_deref(), Some("operator"));
        assert_eq!(
            promoted.class, rec.class,
            "promotion NEVER rewrites the class"
        );
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn skill_baseline_is_hash_verified() {
        let d = dir("skill");
        std::fs::write(d.join("run.md"), "skill body\n").expect("write");
        let store = MemoryStore::project(&d);
        let agent = WritePath::agent("ses_1", "rcpt_1");
        let mut draft = draft("skill: run the tests");
        draft.kind = MemoryKind::Skill;
        draft.file_path = Some("run.md".into());
        draft.content_hash = Some("0".repeat(64));
        assert!(
            store.add_skill(&d, &agent, draft.clone(), wall(1)).is_err(),
            "a stale baseline hash is refused"
        );
        draft.content_hash = Some(crate::memory::record::content_hash(b"skill body\n"));
        let rec = store
            .add_skill(&d, &agent, draft, wall(1))
            .expect("verified baseline");
        assert_eq!(rec.kind, MemoryKind::Skill);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn malformed_lines_are_surfaced_never_dropped() {
        let d = dir("malformed");
        let store = MemoryStore::project(&d);
        std::fs::create_dir_all(d.join(".intent")).expect("dir");
        std::fs::write(store.path(), "not json\n").expect("write");
        assert!(matches!(
            store.load(),
            Err(MemoryStoreError::Parse { line: 1, .. })
        ));
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn evidence_links_are_carried() {
        let d = dir("evidence");
        let store = MemoryStore::project(&d);
        let agent = WritePath::agent("ses_1", "rcpt_1");
        let rec = store
            .add(
                &agent,
                draft("fact").with_evidence(vec![Evidence::new(
                    EvidenceKind::File,
                    "docs/DIRECTION.md",
                )
                .with_digest(crate::memory::record::content_hash(b"x"))]),
                wall(1),
            )
            .expect("add");
        assert_eq!(rec.evidence.len(), 1);
        assert_eq!(rec.evidence[0].reference, "docs/DIRECTION.md");
        let _ = std::fs::remove_dir_all(&d);
    }

    /// K3 on the write path itself: a second line for a stored `memory_id` that
    /// changes `class`, `origin` or `author` is refused **by name**, and the
    /// bytes on disk are unchanged. `MemoryRecord::validate` passes every one of
    /// these records on its own — the guard needs the store's earlier lines, so
    /// it belongs here and not in one caller's boundary.
    #[test]
    fn an_in_place_rewrite_of_a_stored_identity_is_refused_by_name() {
        let d = dir("in-place");
        let store = MemoryStore::project(&d);
        let agent = WritePath::agent("ses_1", "rcpt_1");
        let stored = store.add(&agent, draft("fact"), wall(1)).expect("add");
        let bytes = std::fs::read(store.path()).expect("read bytes");

        // class: agent-authored -> human. The rewrite is a valid record on its
        // own (`class human` only requires `author == "operator"`), so nothing
        // but the previous-record comparison can refuse it.
        let mut rewritten = stored.clone();
        rewritten.class = MemoryClass::Human;
        rewritten.author = "operator".to_string();
        rewritten
            .validate()
            .expect("the forged record is individually valid");
        let err = store
            .append(&rewritten)
            .expect_err("a class rewrite is refused");
        let why = err.to_string();
        assert!(why.contains(IMMUTABLE_FIELDS[0]), "{why}");
        assert!(why.contains(&stored.memory_id), "{why}");
        assert!(why.contains("agent-authored -> human"), "{why}");
        assert_eq!(
            std::fs::read(store.path()).expect("read bytes"),
            bytes,
            "a refused rewrite MUST NOT write a byte"
        );

        // origin: the same identity under a different write path.
        let mut reorigined = stored.clone();
        reorigined.origin.session = "ses_other".to_string();
        let err = store.append(&reorigined).expect_err("refused");
        let why = err.to_string();
        assert!(why.contains(IMMUTABLE_FIELDS[1]), "{why}");
        assert!(why.contains("ses_1"), "{why}");
        assert!(why.contains("ses_other"), "{why}");

        // author: the same identity attributed to another author.
        let mut reauthored = stored.clone();
        reauthored.author = "agent:ses_other".to_string();
        let err = store.append(&reauthored).expect_err("refused");
        let why = err.to_string();
        assert!(why.contains(IMMUTABLE_FIELDS[2]), "{why}");
        assert!(why.contains("agent:ses_1 -> agent:ses_other"), "{why}");

        assert_eq!(
            store.load().expect("load").len(),
            1,
            "every refusal left the store's line count alone"
        );
        // A new identity is admitted: a successor is not a rewrite.
        store
            .add(
                &WritePath::operator("ses_op"),
                draft("operator fact"),
                wall(2),
            )
            .expect("a new identity is admitted");
        assert_eq!(store.load().expect("load").len(), 2);
        let _ = std::fs::remove_dir_all(&d);
    }

    /// The concurrent-safe replacement: a writer that reviewed the live
    /// head applies, and the chain it leaves behind points at the new
    /// head.
    #[test]
    fn supersede_if_current_applies_when_the_reviewed_version_is_current() {
        let d = dir("if-current-ok");
        let store = MemoryStore::project(&d);
        let agent = WritePath::agent("ses_1", "rcpt_1");
        let rec = store.add(&agent, draft("fact"), wall(1)).expect("add");
        let head = store
            .current_head(&rec.memory_id)
            .expect("current_head")
            .expect("the new record is its own live head");
        assert_eq!(head.memory_id, rec.memory_id);
        assert_eq!(head.body_hash, rec.body_hash);
        let replaced = store
            .supersede_if_current(&rec, &agent, "second", vec![], wall(2))
            .expect("the reviewed version is current, so the write applies");
        assert_ne!(replaced.memory_id, rec.memory_id);
        let moved = store
            .current_head(&rec.memory_id)
            .expect("current_head")
            .expect("the chain still has a live head");
        assert_eq!(
            moved.memory_id, replaced.memory_id,
            "the head moved to the successor"
        );
        assert_eq!(store.load().expect("load").len(), 2);
        let _ = std::fs::remove_dir_all(&d);
    }

    /// Another agent superseded the reviewed version between the read and
    /// the write: the store refuses, the refusal names both versions and
    /// both body hashes, and no byte is written.
    #[test]
    fn supersede_if_current_refuses_when_another_agent_moved_the_head() {
        let d = dir("if-current-moved");
        let store = MemoryStore::project(&d);
        let agent = WritePath::agent("ses_1", "rcpt_1");
        let other = WritePath::agent("ses_2", "rcpt_2");
        let first = store.add(&agent, draft("fact"), wall(1)).expect("add");
        let second = store
            .supersede(&first, &other, "second", vec![], wall(2))
            .expect("another agent superseded first");
        let head = store
            .current_head(&first.memory_id)
            .expect("current_head")
            .expect("the chain has a live head");
        assert_eq!(head.memory_id, second.memory_id);
        let err = store
            .supersede_if_current(&first, &agent, "third", vec![], wall(3))
            .expect_err("the head moved under this writer");
        let why = err.to_string();
        assert!(why.contains("reread before applying"), "{why}");
        assert!(
            why.contains(&first.memory_id),
            "{why} names the reviewed id"
        );
        assert!(
            why.contains(&second.memory_id),
            "{why} names the current id"
        );
        assert!(
            why.contains(&first.body_hash),
            "{why} names the reviewed body hash"
        );
        assert!(
            why.contains(&second.body_hash),
            "{why} names the current body hash"
        );
        assert_eq!(
            store.load().expect("load").len(),
            2,
            "a refused replacement writes nothing"
        );
        let _ = std::fs::remove_dir_all(&d);
    }

    /// The reviewed record is still the head, but its bytes changed under
    /// the writer: the store refuses on the body hash and writes nothing.
    #[test]
    fn supersede_if_current_refuses_when_the_reviewed_body_hash_is_stale() {
        let d = dir("if-current-stale-hash");
        let store = MemoryStore::project(&d);
        let agent = WritePath::agent("ses_1", "rcpt_1");
        let rec = store.add(&agent, draft("fact"), wall(1)).expect("add");
        let mut stale = rec.clone();
        stale.body_hash = body_hash("different bytes");
        assert_ne!(stale.body_hash, rec.body_hash);
        let err = store
            .supersede_if_current(&stale, &agent, "second", vec![], wall(2))
            .expect_err("a stale body hash is refused");
        let why = err.to_string();
        assert!(why.contains("reread before applying"), "{why}");
        assert!(
            why.contains(&stale.body_hash),
            "{why} names the stale body hash"
        );
        assert!(
            why.contains(&rec.body_hash),
            "{why} names the current body hash"
        );
        assert_eq!(
            store.load().expect("load").len(),
            1,
            "a refused replacement writes nothing"
        );
        let _ = std::fs::remove_dir_all(&d);
    }
}
