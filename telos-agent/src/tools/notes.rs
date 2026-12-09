//! `notes` — a thin tool over the same append-only store the TUI writes
//! (`design/documents-design.md` §6.3, W31 T7).
//!
//! Operations: `list`, `add`, `reply`, `relocate`. Every mutating op is
//! agent-authored and labelled `author=agent:<session>` with a required
//! `receipt_id`; every op emits a `note` event (additive on schema v1) so an
//! agent read or write of the store is auditable.
//!
//! # Policy gate
//!
//! The agent **MAY** reply and add annotations; it **MUST NOT** retract or
//! supersede an operator record (enforced at the store, so no caller can route
//! around it). Relocating an operator record is a change of meaning, so it is
//! gated behind [`NotePolicy`]: the default refuses, and W10 implements the
//! real gate. This trait is the interface W10 fills in; it is not the gate.

use std::path::Path;

use agent_loop::action::ActionResult;
use telos_core::notes::{Anchor, Author, LabeledWall, NoteKind, NoteRecord, NoteStore};
use serde_json::Value;

use crate::types::{EventKind, NoteEvent};

use super::path_jail;

/// The operations the tool exposes. There is deliberately no `retract` or
/// `supersede`: an agent cannot curate away an operator's record through this
/// surface.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NoteOp {
    List,
    Add,
    Reply,
    Relocate,
}

impl NoteOp {
    fn parse(s: &str) -> Result<Self, String> {
        match s {
            "list" => Ok(Self::List),
            "add" => Ok(Self::Add),
            "reply" => Ok(Self::Reply),
            "relocate" => Ok(Self::Relocate),
            other => Err(format!(
                "invalid notes op {other:?}: expected list|add|reply|relocate"
            )),
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::List => "list",
            Self::Add => "add",
            Self::Reply => "reply",
            Self::Relocate => "relocate",
        }
    }
}

/// Validated `notes` arguments.
#[derive(Clone, Debug)]
pub struct NotesRequest {
    pub op: NoteOp,
    pub doc: String,
    pub start_byte: Option<usize>,
    pub end_byte: Option<usize>,
    pub body: String,
    pub supersedes: Option<String>,
    pub receipt_id: Option<String>,
    pub session: String,
}

impl NotesRequest {
    pub fn parse(args: &Value) -> Result<Self, String> {
        let op = NoteOp::parse(args.get("op").and_then(Value::as_str).ok_or_else(|| {
            "invalid arguments for notes: missing string field \"op\"".to_string()
        })?)?;
        let doc = required_str(args, "doc")?;
        let session = required_str(args, "session")?;
        let receipt_id = args
            .get("receipt_id")
            .and_then(Value::as_str)
            .map(str::to_string);
        if receipt_id.as_deref().unwrap_or("").is_empty() {
            return Err("invalid arguments for notes: an agent record requires receipt_id".into());
        }
        let body = args
            .get("body")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string();
        let start_byte = usize_field(args, "start_byte")?;
        let end_byte = usize_field(args, "end_byte")?;
        let supersedes = args
            .get("supersedes")
            .and_then(Value::as_str)
            .map(str::to_string);
        match op {
            NoteOp::List => {}
            NoteOp::Add => {
                if start_byte.is_none() || end_byte.is_none() {
                    return Err(
                        "invalid arguments for notes add: start_byte and end_byte are required"
                            .into(),
                    );
                }
            }
            NoteOp::Reply => {
                if supersedes.is_none() {
                    return Err("invalid arguments for notes reply: supersedes is required".into());
                }
                if body.is_empty() {
                    return Err("invalid arguments for notes reply: body is required".into());
                }
            }
            NoteOp::Relocate => {
                if supersedes.is_none() {
                    return Err(
                        "invalid arguments for notes relocate: supersedes is required".into(),
                    );
                }
                if start_byte.is_none() || end_byte.is_none() {
                    return Err(
                        "invalid arguments for notes relocate: the new start_byte and end_byte are required"
                            .into(),
                    );
                }
            }
        }
        Ok(Self {
            op,
            doc,
            start_byte,
            end_byte,
            body,
            supersedes,
            receipt_id,
            session,
        })
    }
}

fn required_str(args: &Value, key: &str) -> Result<String, String> {
    args.get(key)
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .ok_or_else(|| format!("invalid arguments for notes: missing string field {key:?}"))
}

fn usize_field(args: &Value, key: &str) -> Result<Option<usize>, String> {
    match args.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(v) => v.as_u64().map(|n| Some(n as usize)).ok_or_else(|| {
            format!("invalid arguments for notes: {key} must be a non-negative integer")
        }),
    }
}

/// The W10 seam: may the agent change an operator record's anchoring/meaning?
/// The default is refusal; a policy gate implements the real rule.
pub trait NotePolicy {
    /// May the agent relocate an operator-authored record?
    fn may_relocate_operator(&self) -> bool {
        false
    }
}

/// The default policy: an agent may not touch an operator record.
#[derive(Clone, Copy, Debug, Default)]
pub struct DenyOperatorNotes;

impl NotePolicy for DenyOperatorNotes {}

/// Run `notes` with the default (refusal-first) policy.
pub fn run(req: &NotesRequest, work_dir: &Path) -> (ActionResult, Option<EventKind>) {
    run_with_policy(req, work_dir, &DenyOperatorNotes)
}

/// Run `notes` under an explicit policy. Returns the tool result and the
/// `note` event to append.
pub fn run_with_policy<P: NotePolicy>(
    req: &NotesRequest,
    work_dir: &Path,
    policy: &P,
) -> (ActionResult, Option<EventKind>) {
    let store = NoteStore::project(work_dir);
    let wall = LabeledWall::from_system(wall_ms());
    let author = Author::Agent {
        session: req.session.clone(),
    };
    match req.op {
        NoteOp::List => match list(&store, &req.doc) {
            Ok(rows) => (ok(rows), Some(event(req, None, None))),
            Err(e) => (failed(e), None),
        },
        NoteOp::Add => {
            let bytes = match read_doc(work_dir, &req.doc) {
                Ok(bytes) => bytes,
                Err(e) => return (failed(e), None),
            };
            let anchor = match anchor_from(&bytes, req.start_byte, req.end_byte) {
                Ok(anchor) => anchor,
                Err(e) => return (failed(e), None),
            };
            let kind = if req.body.is_empty() {
                NoteKind::Highlight
            } else {
                NoteKind::Comment
            };
            match store.append_annotation(
                &req.doc,
                anchor,
                &req.body,
                kind,
                author,
                &req.session,
                wall,
                None,
                req.receipt_id.clone(),
            ) {
                Ok(record) => (
                    ok(format!(
                        "added {} {} on {}:{}-{}",
                        kind.as_str(),
                        record.note_id,
                        req.doc,
                        record.anchor.start_byte,
                        record.anchor.end_byte
                    )),
                    Some(event(req, Some(record), Some(kind))),
                ),
                Err(e) => (failed(e.to_string()), None),
            }
        }
        NoteOp::Reply => {
            let Some(parent_id) = req.supersedes.as_deref() else {
                return (failed("reply requires supersedes".into()), None);
            };
            let target = match find(&store, parent_id) {
                Ok(record) => record,
                Err(e) => return (failed(e), None),
            };
            let anchor = target.anchor.clone();
            match store.append_annotation(
                &req.doc,
                anchor,
                &req.body,
                NoteKind::Reply,
                author,
                &req.session,
                wall,
                Some(target.note_id.clone()),
                req.receipt_id.clone(),
            ) {
                Ok(record) => (
                    ok(format!("replied {} → {}", record.note_id, target.note_id)),
                    Some(event(req, Some(record), Some(NoteKind::Reply))),
                ),
                Err(e) => (failed(e.to_string()), None),
            }
        }
        NoteOp::Relocate => {
            let Some(target_id) = req.supersedes.as_deref() else {
                return (failed("relocate requires supersedes".into()), None);
            };
            let target = match find(&store, target_id) {
                Ok(record) => record,
                Err(e) => return (failed(e), None),
            };
            if target.author == Author::Operator && !policy.may_relocate_operator() {
                return (
                    failed(format!(
                        "policy gate: an agent MUST NOT relocate operator record {}",
                        target.note_id
                    )),
                    None,
                );
            }
            let bytes = match read_doc(work_dir, &req.doc) {
                Ok(bytes) => bytes,
                Err(e) => return (failed(e), None),
            };
            let anchor = match anchor_from(&bytes, req.start_byte, req.end_byte) {
                Ok(anchor) => anchor,
                Err(e) => return (failed(e), None),
            };
            match store.relocate(
                &target,
                anchor,
                author,
                &req.session,
                wall,
                req.receipt_id.clone(),
            ) {
                Ok(record) => (
                    ok(format!(
                        "relocated {} → {} ({} → {})",
                        target.note_id,
                        record.note_id,
                        target.anchor.file_hash,
                        record.anchor.file_hash
                    )),
                    Some(event(req, Some(record), Some(NoteKind::Relocate))),
                ),
                Err(e) => (failed(e.to_string()), None),
            }
        }
    }
}

fn list(store: &NoteStore, doc: &str) -> Result<String, String> {
    let records = store.load().map_err(|e| e.to_string())?;
    let effective = telos_core::notes::effective(&records);
    let mut out = String::new();
    for entry in effective.iter().filter(|e| e.record.doc == doc) {
        // D5: every rendered row carries author+session+time, or says so.
        let provenance = if entry.record.has_provenance() {
            format!(
                "{} · {} · {}",
                entry.record.author.as_wire(),
                entry.record.session,
                entry.record.created_wall.wall_unix_ms
            )
        } else {
            "no provenance".to_string()
        };
        out.push_str(&format!(
            "{} · {} · {} · {}:{}-{} · {}{}\n",
            entry.record.note_id,
            entry.record.kind.as_str(),
            provenance,
            entry.record.doc,
            entry.anchor.start_byte,
            entry.anchor.end_byte,
            if entry.record.body.is_empty() {
                "(bare highlight)"
            } else {
                &entry.record.body
            },
            if entry.is_visible() {
                ""
            } else {
                " [not current]"
            }
        ));
    }
    if out.is_empty() {
        out.push_str("(no notes)\n");
    }
    Ok(out)
}

fn find(store: &NoteStore, id: &str) -> Result<NoteRecord, String> {
    store
        .load()
        .map_err(|e| e.to_string())?
        .into_iter()
        .find(|record| record.note_id == id)
        .ok_or_else(|| format!("no note {id:?} in the store"))
}

fn read_doc(work_dir: &Path, doc: &str) -> Result<Vec<u8>, String> {
    let path = path_jail::resolve_within(work_dir, doc)?;
    std::fs::read(&path).map_err(|e| format!("notes: cannot read {doc}: {e}"))
}

fn anchor_from(bytes: &[u8], start: Option<usize>, end: Option<usize>) -> Result<Anchor, String> {
    let (Some(start), Some(end)) = (start, end) else {
        return Err("notes: a byte range is required".into());
    };
    Anchor::from_range(bytes, start, end)
        .ok_or_else(|| format!("notes: invalid byte range {start}..{end}"))
}

fn event(req: &NotesRequest, record: Option<NoteRecord>, kind: Option<NoteKind>) -> EventKind {
    EventKind::Note(Box::new(NoteEvent {
        op: req.op.as_str().to_string(),
        note_id: record.as_ref().map(|r| r.note_id.clone()),
        doc: req.doc.clone(),
        author: Author::Agent {
            session: req.session.clone(),
        }
        .as_wire(),
        session: req.session.clone(),
        kind: kind.map(|k| k.as_str().to_string()),
        receipt_id: req.receipt_id.clone(),
    }))
}

fn ok(data: String) -> ActionResult {
    ActionResult {
        ok: true,
        data,
        error: None,
    }
}

fn failed(reason: String) -> ActionResult {
    ActionResult {
        ok: false,
        data: String::new(),
        error: Some(reason),
    }
}

fn wall_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

/// The tool spec offered to the model (additive registration).
pub(crate) fn spec(toolset: crate::types::Toolset) -> crate::types::ToolSpec {
    crate::types::ToolSpec {
        name: "notes".into(),
        description: "List, add, reply to or relocate notes anchored to a document's content \
                      hash. Agent records are labelled agent:<session> and receipted."
            .into(),
        params: serde_json::json!({
            "type": "object",
            "properties": {
                "op": {"type": "string", "enum": ["list", "add", "reply", "relocate"]},
                "doc": {"type": "string", "description": "Repo-relative document path"},
                "session": {"type": "string", "description": "The agent session id (author label)"},
                "receipt_id": {"type": "string", "description": "Required receipt for an agent record"},
                "start_byte": {"type": "integer", "description": "Anchor range start"},
                "end_byte": {"type": "integer", "description": "Anchor range end"},
                "body": {"type": "string", "description": "Comment/reply text; empty means a highlight"},
                "supersedes": {"type": "string", "description": "Parent (reply) or target (relocate) note id"}
            },
            "required": ["op", "doc", "session", "receipt_id"],
        }),
        toolset,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A policy that permits the gate (the W10 gate would decide per-receipt).
    struct Allow;

    impl NotePolicy for Allow {
        fn may_relocate_operator(&self) -> bool {
            true
        }
    }

    fn dir(label: &str) -> std::path::PathBuf {
        let n = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let dir = std::env::temp_dir().join(format!("intent-notes-tool-{label}-{n}"));
        std::fs::create_dir_all(&dir).expect("dir");
        std::fs::write(dir.join("doc.txt"), "hello world\n").expect("doc");
        dir
    }

    fn request(op: &str, extra: Value) -> NotesRequest {
        let mut base = serde_json::json!({
            "op": op,
            "doc": "doc.txt",
            "session": "ses_agent",
            "receipt_id": "rcpt_1"
        });
        for (k, v) in extra.as_object().cloned().unwrap_or_default() {
            base[k] = v;
        }
        NotesRequest::parse(&base).expect("parse")
    }

    #[test]
    fn add_reply_and_list_emit_notes_events_with_provenance() {
        let d = dir("add");
        let (result, event) = run(
            &request(
                "add",
                serde_json::json!({"start_byte": 0, "end_byte": 5, "body": "look"}),
            ),
            &d,
        );
        assert!(result.ok, "{:?}", result.error);
        let Some(EventKind::Note(payload)) = event else {
            panic!("add MUST emit a note event");
        };
        assert_eq!(payload.op, "add");
        assert_eq!(payload.author, "agent:ses_agent");
        let id = payload.note_id.expect("note id");
        let (listed, _) = run(&request("list", Value::Null), &d);
        assert!(listed.data.contains(&id));
        assert!(
            listed.data.contains("agent:ses_agent") && listed.data.contains("ses_agent"),
            "every row carries author+session: {}",
            listed.data
        );
        let (reply, event) = run(
            &request(
                "reply",
                serde_json::json!({"supersedes": id, "body": "agreed"}),
            ),
            &d,
        );
        assert!(reply.ok, "{:?}", reply.error);
        assert!(matches!(event, Some(EventKind::Note(_))));
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn retract_and_supersede_are_not_exposed_and_operator_relocate_is_gated() {
        let d = dir("gate");
        assert!(NotesRequest::parse(&serde_json::json!({
            "op": "retract", "doc": "doc.txt", "session": "s", "receipt_id": "r"
        }))
        .is_err());
        assert!(NotesRequest::parse(&serde_json::json!({
            "op": "supersede", "doc": "doc.txt", "session": "s", "receipt_id": "r"
        }))
        .is_err());

        // An operator record written directly to the store.
        let store = NoteStore::project(&d);
        let bytes = std::fs::read(d.join("doc.txt")).expect("read");
        let anchor = Anchor::from_range(&bytes, 0, 5).expect("anchor");
        let operator = store
            .append_annotation(
                "doc.txt",
                anchor,
                "operator note",
                NoteKind::Comment,
                Author::Operator,
                "ses_op",
                LabeledWall::from_system(1),
                None,
                None,
            )
            .expect("append");

        let req = request(
            "relocate",
            serde_json::json!({"supersedes": operator.note_id, "start_byte": 6, "end_byte": 11}),
        );
        let (denied, event) = run(&req, &d);
        assert!(!denied.ok, "the default policy MUST refuse");
        assert!(event.is_none());
        assert!(denied.error.unwrap_or_default().contains("policy gate"));

        let (allowed, event) = run_with_policy(&req, &d, &Allow);
        assert!(allowed.ok, "{:?}", allowed.error);
        assert!(matches!(event, Some(EventKind::Note(_))));
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn unknown_op_and_missing_receipt_are_typed_errors() {
        assert!(NotesRequest::parse(&serde_json::json!({
            "op": "purge", "doc": "d", "session": "s", "receipt_id": "r"
        }))
        .is_err());
        assert!(NotesRequest::parse(&serde_json::json!({
            "op": "list", "doc": "d", "session": "s"
        }))
        .is_err());
    }

    #[test]
    fn spec_is_offered_and_has_a_schema() {
        let spec = spec(crate::types::Toolset::Coding);
        assert_eq!(spec.name, "notes");
        assert_eq!(spec.params["type"], "object");
    }
}
