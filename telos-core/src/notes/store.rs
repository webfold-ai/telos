//! The append-only note store (`design/documents-design.md` §6.1, §6.4).
//!
//! One JSON object per line at `.intent/notes.jsonl` (project) or
//! `<config>/intent/notes.jsonl` (global). Records are append-only: curation
//! writes a new `supersede`/`retract`/`relocate` record, never an in-place edit,
//! so the file is replayable and diffable and a note's history is the set of
//! records that name it. The only byte-removing operation is the operator-only,
//! receipted [`NoteStore::purge`].

use std::collections::BTreeMap;
use std::io::Write;
use std::path::{Path, PathBuf};

use super::anchor::Anchor;
use super::record::{new_note_id, Author, LabeledWall, NoteKind, NoteRecord};

/// The default project-store path relative to a repository root.
pub const PROJECT_STORE: &str = ".intent/notes.jsonl";

/// The `.gitignore` line that keeps the project store local by default.
pub fn default_ignore_line() -> &'static str {
    PROJECT_STORE
}

/// Errors from the note store. A malformed line is an error, never a silent
/// drop: dropping evidence is exactly the failure mode W31 exists to prevent.
#[derive(Debug)]
pub enum NoteStoreError {
    Io(String),
    /// The line at `line` (1-based) could not be parsed.
    Parse {
        line: usize,
        message: String,
    },
    /// The operation is refused by policy.
    Refused(String),
}

impl std::fmt::Display for NoteStoreError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            NoteStoreError::Io(e) => write!(f, "note store io: {e}"),
            NoteStoreError::Parse { line, message } => {
                write!(f, "note store line {line}: {message}")
            }
            NoteStoreError::Refused(why) => write!(f, "note store refused: {why}"),
        }
    }
}

impl std::error::Error for NoteStoreError {}

impl From<std::io::Error> for NoteStoreError {
    fn from(e: std::io::Error) -> Self {
        NoteStoreError::Io(e.to_string())
    }
}

/// An append-only note store rooted at one file.
#[derive(Clone, Debug)]
pub struct NoteStore {
    path: PathBuf,
}

/// The default project store path for a repository root.
pub fn project_path(root: &Path) -> PathBuf {
    root.join(PROJECT_STORE)
}

/// The global store path for documents outside a repository.
pub fn global_path(config_home: &Path) -> PathBuf {
    config_home.join("intent/notes.jsonl")
}

impl NoteStore {
    pub fn new(path: impl Into<PathBuf>) -> Self {
        Self { path: path.into() }
    }

    /// The project store at `<root>/.intent/notes.jsonl`.
    pub fn project(root: &Path) -> Self {
        Self::new(project_path(root))
    }

    /// The global store under a config home.
    pub fn global(config_home: &Path) -> Self {
        Self::new(global_path(config_home))
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Read every record in order. A missing file is an empty store; a malformed
    /// line is an error naming the line.
    pub fn load(&self) -> Result<Vec<NoteRecord>, NoteStoreError> {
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
            let record: NoteRecord =
                serde_json::from_str(line).map_err(|e| NoteStoreError::Parse {
                    line: index + 1,
                    message: e.to_string(),
                })?;
            out.push(record);
        }
        Ok(out)
    }

    /// Append one validated record, creating the parent directory. The newline
    /// is written with the record so a torn tail is a torn *line*, never a
    /// silently merged record.
    pub fn append(&self, record: &NoteRecord) -> Result<(), NoteStoreError> {
        record.validate().map_err(NoteStoreError::Refused)?;
        if let Some(parent) = self.path.parent() {
            if !parent.as_os_str().is_empty() {
                std::fs::create_dir_all(parent)?;
            }
        }
        let mut line =
            serde_json::to_string(record).map_err(|e| NoteStoreError::Io(e.to_string()))?;
        line.push('\n');
        let mut file = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.path)?;
        file.write_all(line.as_bytes())?;
        Ok(())
    }

    /// Append a fresh annotation (highlight/comment) or reply. `supersedes` is
    /// the parent for a reply and `None` for a standalone annotation.
    #[allow(clippy::too_many_arguments)]
    pub fn append_annotation(
        &self,
        doc: impl Into<String>,
        anchor: Anchor,
        body: impl Into<String>,
        kind: NoteKind,
        author: Author,
        session: impl Into<String>,
        wall: LabeledWall,
        supersedes: Option<String>,
        receipt_id: Option<String>,
    ) -> Result<NoteRecord, NoteStoreError> {
        if !kind.is_annotation() {
            return Err(NoteStoreError::Refused(format!(
                "{} is not an annotation kind",
                kind.as_str()
            )));
        }
        let doc = doc.into();
        let body = body.into();
        let session = session.into();
        let count = self.load()?.len();
        let entropy = format!(
            "{doc}\u{1f}{}\u{1f}{body}\u{1f}{session}\u{1f}{count}",
            kind.as_str()
        );
        let record = NoteRecord {
            note_id: new_note_id(wall.wall_unix_ms, entropy.as_bytes()),
            doc,
            anchor,
            body,
            kind,
            author,
            session,
            created_wall: wall,
            supersedes,
            receipt_id,
        };
        self.append(&record)?;
        Ok(record)
    }

    /// Append a `supersede` record that replaces `target`'s body/anchor. The
    /// original record is untouched.
    #[allow(clippy::too_many_arguments)]
    pub fn supersede(
        &self,
        target: &NoteRecord,
        body: impl Into<String>,
        anchor: Anchor,
        author: Author,
        session: impl Into<String>,
        wall: LabeledWall,
        receipt_id: Option<String>,
    ) -> Result<NoteRecord, NoteStoreError> {
        let record = self.curation(
            NoteKind::Supersede,
            target,
            body.into(),
            anchor,
            author,
            session.into(),
            wall,
            receipt_id,
        )?;
        Ok(record)
    }

    /// Append a `retract` record pointing at `target`. `reason` is the body.
    pub fn retract(
        &self,
        target: &NoteRecord,
        reason: impl Into<String>,
        author: Author,
        session: impl Into<String>,
        wall: LabeledWall,
        receipt_id: Option<String>,
    ) -> Result<NoteRecord, NoteStoreError> {
        let anchor = target.anchor.clone();
        self.curation(
            NoteKind::Retract,
            target,
            reason.into(),
            anchor,
            author,
            session.into(),
            wall,
            receipt_id,
        )
    }

    /// Append a `relocate` record naming the moved range. The new anchor carries
    /// the new hash/offset; the targeted record carries the old ones.
    pub fn relocate(
        &self,
        target: &NoteRecord,
        new_anchor: Anchor,
        author: Author,
        session: impl Into<String>,
        wall: LabeledWall,
        receipt_id: Option<String>,
    ) -> Result<NoteRecord, NoteStoreError> {
        self.curation(
            NoteKind::Relocate,
            target,
            String::new(),
            new_anchor,
            author,
            session.into(),
            wall,
            receipt_id,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn curation(
        &self,
        kind: NoteKind,
        target: &NoteRecord,
        body: String,
        anchor: Anchor,
        author: Author,
        session: String,
        wall: LabeledWall,
        receipt_id: Option<String>,
    ) -> Result<NoteRecord, NoteStoreError> {
        // `design/documents-design.md` §6.3: an agent MUST NOT retract or
        // supersede an operator record. This is enforced at the store, not only
        // at the tool, so no caller can route around it.
        if author.is_agent()
            && target.author == Author::Operator
            && matches!(kind, NoteKind::Retract | NoteKind::Supersede)
        {
            return Err(NoteStoreError::Refused(format!(
                "an agent MUST NOT {} an operator record ({})",
                kind.as_str(),
                target.note_id
            )));
        }
        let count = self.load()?.len();
        let entropy = format!(
            "{}\u{1f}{}\u{1f}{body}\u{1f}{session}\u{1f}{count}",
            kind.as_str(),
            target.note_id
        );
        let record = NoteRecord {
            note_id: new_note_id(wall.wall_unix_ms, entropy.as_bytes()),
            doc: target.doc.clone(),
            anchor,
            body,
            kind,
            author,
            session,
            created_wall: wall,
            supersedes: Some(target.note_id.clone()),
            receipt_id,
        };
        self.append(&record)?;
        Ok(record)
    }

    /// Remove the named records' bytes. Operator-only, receipted, and it names
    /// the count. This is the only byte-removing path; ordinary curation never
    /// calls it.
    pub fn purge(
        &self,
        ids: &[String],
        receipt_id: &str,
        operator: bool,
    ) -> Result<PurgeReceipt, NoteStoreError> {
        if !operator {
            return Err(NoteStoreError::Refused(
                "purge is operator-only; an agent MUST NOT purge notes".into(),
            ));
        }
        if receipt_id.is_empty() {
            return Err(NoteStoreError::Refused("purge requires a receipt".into()));
        }
        if ids.is_empty() {
            return Err(NoteStoreError::Refused("purge names no records".into()));
        }
        let records = self.load()?;
        let mut removed = Vec::new();
        let mut kept = Vec::new();
        for record in records {
            if ids.iter().any(|id| id == &record.note_id) {
                removed.push(record.note_id);
            } else {
                kept.push(record);
            }
        }
        if removed.is_empty() {
            return Err(NoteStoreError::Refused(
                "purge named no record in the store".into(),
            ));
        }
        let mut body = String::new();
        for record in &kept {
            body.push_str(
                &serde_json::to_string(record).map_err(|e| NoteStoreError::Io(e.to_string()))?,
            );
            body.push('\n');
        }
        atomic_write(&self.path, body.as_bytes())?;
        Ok(PurgeReceipt {
            removed,
            count: kept.len(),
            receipt_id: receipt_id.to_string(),
        })
    }
}

/// The receipt of a purge: what went and how many records remain.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PurgeReceipt {
    pub removed: Vec<String>,
    /// The number of records still in the store.
    pub count: usize,
    pub receipt_id: String,
}

/// One record's derived curation state. `visible` is false for a record that a
/// later `supersede`/`retract` replaced — it is kept in the result (never
/// dropped) so a renderer can say why it is not shown.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EffectiveNote {
    pub record: NoteRecord,
    /// The current anchor: the record's own, updated by any `relocate` naming it.
    pub anchor: Anchor,
    /// The `file_hash` the record was written against before a relocation.
    pub relocated_from: Option<String>,
    pub superseded_by: Option<String>,
    pub retracted_by: Option<String>,
}

impl EffectiveNote {
    /// Whether this record is the current, renderable version of a note. A
    /// `supersede` record is renderable: it *is* the edited note, and it names
    /// its target through `supersedes`.
    pub fn is_visible(&self) -> bool {
        let renderable =
            self.record.kind.is_annotation() || self.record.kind == NoteKind::Supersede;
        renderable && self.superseded_by.is_none() && self.retracted_by.is_none()
    }
}

/// Fold the append-only records into per-note state. Pure; order is file order
/// and later records win.
pub fn effective(records: &[NoteRecord]) -> Vec<EffectiveNote> {
    let mut out: Vec<EffectiveNote> = Vec::new();
    let mut index: BTreeMap<String, usize> = BTreeMap::new();
    for record in records {
        match record.kind {
            NoteKind::Relocate => {
                if let Some(id) = &record.supersedes {
                    if let Some(entry) = index.get(id).and_then(|i| out.get_mut(*i)) {
                        entry.relocated_from = Some(entry.anchor.file_hash.clone());
                        entry.anchor = record.anchor.clone();
                    }
                }
            }
            NoteKind::Retract => {
                if let Some(id) = &record.supersedes {
                    if let Some(entry) = index.get(id).and_then(|i| out.get_mut(*i)) {
                        entry.retracted_by = Some(record.note_id.clone());
                    }
                }
            }
            NoteKind::Supersede => {
                if let Some(id) = &record.supersedes {
                    if let Some(entry) = index.get(id).and_then(|i| out.get_mut(*i)) {
                        entry.superseded_by = Some(record.note_id.clone());
                    }
                }
                index.insert(record.note_id.clone(), out.len());
                out.push(EffectiveNote {
                    record: record.clone(),
                    anchor: record.anchor.clone(),
                    relocated_from: None,
                    superseded_by: None,
                    retracted_by: None,
                });
            }
            NoteKind::Highlight | NoteKind::Comment | NoteKind::Reply => {
                index.insert(record.note_id.clone(), out.len());
                out.push(EffectiveNote {
                    record: record.clone(),
                    anchor: record.anchor.clone(),
                    relocated_from: None,
                    superseded_by: None,
                    retracted_by: None,
                });
            }
        }
    }
    out
}

/// Write `bytes` to `path` through a sibling temp file and a rename, so a crash
/// cannot leave a torn file.
pub fn atomic_write(path: &Path, bytes: &[u8]) -> Result<(), NoteStoreError> {
    let parent = path.parent().unwrap_or_else(|| Path::new("."));
    std::fs::create_dir_all(parent)?;
    let file_name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("notes.jsonl");
    let tmp = parent.join(format!(".{file_name}.tmp"));
    {
        let mut file = std::fs::File::create(&tmp)?;
        file.write_all(bytes)?;
        file.sync_all()?;
    }
    std::fs::rename(&tmp, path)?;
    Ok(())
}

/// Keep the project store git-ignored by default (`design/documents-design.md`
/// §12.2). Appends the ignore line to `<root>/.gitignore` when absent.
pub fn ensure_default_ignored(repo_root: &Path) -> Result<(), NoteStoreError> {
    set_shared(repo_root, false)
}

/// `--share`: `share = true` removes the ignore line so the store is committed;
/// `share = false` restores the default ignore. Other `.gitignore` lines are
/// preserved verbatim.
pub fn set_shared(repo_root: &Path, share: bool) -> Result<(), NoteStoreError> {
    let gitignore = repo_root.join(".gitignore");
    let existing = match std::fs::read_to_string(&gitignore) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(e) => return Err(e.into()),
    };
    let line = default_ignore_line();
    let mut lines: Vec<String> = existing
        .lines()
        .filter(|l| l.trim() != line)
        .map(str::to_string)
        .collect();
    if !share {
        lines.push(line.to_string());
    }
    let mut body = lines.join("\n");
    if !body.is_empty() {
        body.push('\n');
    }
    atomic_write(&gitignore, body.as_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::notes::record::content_hash;

    fn temp_dir(label: &str) -> PathBuf {
        let n = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let dir = std::env::temp_dir().join(format!("intent-notes-{label}-{n}"));
        std::fs::create_dir_all(&dir).expect("temp dir");
        dir
    }

    fn anchor(doc: &str) -> Anchor {
        Anchor::from_range(doc.as_bytes(), 0, 5).expect("anchor")
    }

    fn operator() -> Author {
        Author::Operator
    }

    #[test]
    fn append_only_store_replays_and_derives_curation() {
        let dir = temp_dir("replay");
        let store = NoteStore::project(&dir);
        let doc = "hello world\n";
        let wall = LabeledWall::from_system(1);
        let first = store
            .append_annotation(
                "a.txt",
                anchor(doc),
                "first",
                NoteKind::Comment,
                operator(),
                "ses_1",
                wall.clone(),
                None,
                None,
            )
            .expect("append");
        let second = store
            .supersede(
                &first,
                "edited",
                anchor(doc),
                operator(),
                "ses_1",
                LabeledWall::from_system(2),
                None,
            )
            .expect("supersede");
        let records = store.load().expect("load");
        assert_eq!(records.len(), 2, "the original record is still there");
        let folded = effective(&records);
        let original = folded
            .iter()
            .find(|e| e.record.note_id == first.note_id)
            .expect("original present");
        assert_eq!(
            original.superseded_by.as_deref(),
            Some(second.note_id.as_str())
        );
        assert!(!original.is_visible(), "superseded records do not render");
        let replacement = folded
            .iter()
            .find(|e| e.record.note_id == second.note_id)
            .expect("replacement present");
        assert!(replacement.is_visible());
        assert_eq!(replacement.record.body, "edited");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn relocate_updates_the_anchor_without_rewriting_the_record() {
        let dir = temp_dir("relocate");
        let store = NoteStore::project(&dir);
        let doc = "hello world\n";
        let rec = store
            .append_annotation(
                "a.txt",
                anchor(doc),
                "",
                NoteKind::Highlight,
                operator(),
                "ses_1",
                LabeledWall::from_system(1),
                None,
                None,
            )
            .expect("append");
        let moved = Anchor::from_range(b"say hello world\n", 4, 9).expect("moved");
        store
            .relocate(
                &rec,
                moved.clone(),
                operator(),
                "ses_1",
                LabeledWall::from_system(2),
                None,
            )
            .expect("relocate");
        let records = store.load().expect("load");
        let folded = effective(&records);
        let entry = folded
            .iter()
            .find(|e| e.record.note_id == rec.note_id)
            .expect("entry");
        assert_eq!(entry.anchor.start_byte, 4);
        assert_eq!(
            entry.relocated_from.as_deref(),
            Some(content_hash(doc.as_bytes()).as_str())
        );
        assert_eq!(
            records[0].anchor.start_byte, 0,
            "the original record is never rewritten"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn retract_hides_but_never_drops_the_target() {
        let dir = temp_dir("retract");
        let store = NoteStore::project(&dir);
        let rec = store
            .append_annotation(
                "a.txt",
                anchor("hello world\n"),
                "note",
                NoteKind::Comment,
                operator(),
                "ses_1",
                LabeledWall::from_system(1),
                None,
                None,
            )
            .expect("append");
        store
            .retract(
                &rec,
                "not actionable",
                operator(),
                "ses_1",
                LabeledWall::from_system(2),
                None,
            )
            .expect("retract");
        let folded = effective(&store.load().expect("load"));
        assert!(folded.iter().any(|e| e.record.note_id == rec.note_id));
        assert!(!folded
            .iter()
            .find(|e| e.record.note_id == rec.note_id)
            .expect("present")
            .is_visible());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn purge_is_operator_only_receipted_and_names_the_count() {
        let dir = temp_dir("purge");
        let store = NoteStore::project(&dir);
        let rec = store
            .append_annotation(
                "a.txt",
                anchor("hello world\n"),
                "note",
                NoteKind::Comment,
                operator(),
                "ses_1",
                LabeledWall::from_system(1),
                None,
                None,
            )
            .expect("append");
        assert!(
            store
                .purge(std::slice::from_ref(&rec.note_id), "rcpt_1", false)
                .is_err(),
            "an agent MUST NOT purge"
        );
        assert!(
            store
                .purge(std::slice::from_ref(&rec.note_id), "", true)
                .is_err(),
            "purge requires a receipt"
        );
        let receipt = store
            .purge(std::slice::from_ref(&rec.note_id), "rcpt_1", true)
            .expect("purge");
        assert_eq!(receipt.removed, vec![rec.note_id.clone()]);
        assert_eq!(receipt.count, 0);
        assert!(store.load().expect("load").is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn malformed_lines_are_surfaced_never_dropped() {
        let dir = temp_dir("malformed");
        let store = NoteStore::project(&dir);
        std::fs::create_dir_all(dir.join(".intent")).expect("dir");
        std::fs::write(store.path(), "not json\n").expect("write");
        assert!(matches!(
            store.load(),
            Err(NoteStoreError::Parse { line: 1, .. })
        ));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn share_toggles_the_default_ignore_without_touching_other_lines() {
        let dir = temp_dir("share");
        std::fs::write(dir.join(".gitignore"), "/target/\n").expect("write");
        ensure_default_ignored(&dir).expect("ignore");
        let text = std::fs::read_to_string(dir.join(".gitignore")).expect("read");
        assert!(text.contains("/target/"), "other lines are preserved");
        assert!(text.lines().any(|l| l == default_ignore_line()));
        set_shared(&dir, true).expect("share");
        let shared = std::fs::read_to_string(dir.join(".gitignore")).expect("read");
        assert!(!shared.lines().any(|l| l == default_ignore_line()));
        assert!(shared.contains("/target/"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
