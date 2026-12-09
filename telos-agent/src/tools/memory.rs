//! `memory` — a thin tool over the append-only memory/skill store
//! (`design/knowledge-design.md` §3, §6–§7.1, W10 T3).
//!
//! Operations: `search`, `add`, `supersede`, `retract`. There is deliberately
//! no `promote` and no `delete`: promotion is operator-only and a delete is a
//! tombstone ([`MemoryStore::retract`]).
//!
//! `class`/`origin`/`author`/`body_hash` are **never** accepted as tool
//! arguments: they are derived from the write path ([`WritePath`]), so an agent
//! cannot claim `human`. A mutating op requires a `receipt_id`; the default
//! [`MemoryPolicy`] refuses an operator record at this seam with a reason (the
//! store refuses too, so no caller routes around it).
//!
//! Recall (`search`) emits `memory_use` naming the memories used and prices the
//! memory prefix block through the existing W20b `prompt_block` vocabulary
//! (`block_id`/`tokens`); it does not open a second pricing path. The host
//! attaches the block's break price through the same rate-registry path a model
//! switch prices (`RegistryPricer::price_recall_block`); a model with no rate
//! table stays unpriced (`None`), never zero.

use std::path::Path;

use agent_loop::action::ActionResult;
use telos_core::cache::BlockKind;
use telos_core::memory::store::effective;
use telos_core::memory::{
    Evidence, EvidenceKind, LabeledWall, MemoryClass, MemoryKind, MemoryRecord, MemoryStore,
    NewMemory, Scope, WritePath,
};
use serde_json::Value;

use crate::memory::events::{MemoryEvent, MemoryUseEvent};
use crate::types::EventKind;

/// The operations the tool exposes. There is deliberately no `promote` or
/// `delete`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MemoryOp {
    Search,
    Add,
    Supersede,
    Retract,
}

impl MemoryOp {
    fn parse(s: &str) -> Result<Self, String> {
        match s {
            "search" => Ok(Self::Search),
            "add" => Ok(Self::Add),
            "supersede" => Ok(Self::Supersede),
            "retract" => Ok(Self::Retract),
            other => Err(format!(
                "invalid memory op {other:?}: expected search|add|supersede|retract \
                 (promote is operator-only; a delete is a retract)"
            )),
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Search => "search",
            Self::Add => "add",
            Self::Supersede => "supersede",
            Self::Retract => "retract",
        }
    }

    fn is_write(self) -> bool {
        !matches!(self, Self::Search)
    }
}

/// Validated `memory` arguments. No `class`/`origin`/`author`/`body_hash` field
/// exists: provenance is derived, not supplied.
#[derive(Clone, Debug)]
pub struct MemoryRequest {
    pub op: MemoryOp,
    pub session: String,
    pub receipt_id: Option<String>,
    pub query: String,
    pub memory_id: Option<String>,
    pub kind: MemoryKind,
    pub scope: Scope,
    pub body: String,
    pub reason: String,
    pub tags: Vec<String>,
    pub evidence: Vec<Evidence>,
    pub file_path: Option<String>,
    pub content_hash: Option<String>,
}

/// Forbidden writer-supplied provenance fields. A call naming one is refused
/// (an agent MUST NOT set its own provenance).
const FORBIDDEN: &[&str] = &["class", "origin", "author", "body_hash", "promoted_by"];

impl MemoryRequest {
    pub fn parse(args: &Value) -> Result<Self, String> {
        for field in FORBIDDEN {
            if args.get(field).is_some() {
                return Err(format!(
                    "invalid arguments for memory: {field:?} is derived from the write path \
                     and MUST NOT be supplied"
                ));
            }
        }
        let op = MemoryOp::parse(args.get("op").and_then(Value::as_str).ok_or_else(|| {
            "invalid arguments for memory: missing string field \"op\"".to_string()
        })?)?;
        let session = required_str(args, "session")?;
        let receipt_id = args
            .get("receipt_id")
            .and_then(Value::as_str)
            .map(str::to_string);
        if op.is_write() && receipt_id.as_deref().unwrap_or("").is_empty() {
            return Err("invalid arguments for memory: a write requires receipt_id".into());
        }
        let memory_id = args
            .get("memory_id")
            .and_then(Value::as_str)
            .map(str::to_string);
        if matches!(op, MemoryOp::Supersede | MemoryOp::Retract) && memory_id.is_none() {
            return Err(format!(
                "invalid arguments for memory {}: memory_id is required",
                op.as_str()
            ));
        }
        let kind = parse_kind(args.get("kind").and_then(Value::as_str).unwrap_or("fact"))?;
        let scope = args
            .get("scope")
            .and_then(Value::as_str)
            .and_then(Scope::parse)
            .unwrap_or(Scope::Session(session.clone()));
        // A session-scoped write defaults to the caller's session.
        let scope = match scope {
            Scope::Session(id) if id.is_empty() => Scope::Session(session.clone()),
            other => other,
        };
        let body = args
            .get("body")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string();
        let reason = args
            .get("reason")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string();
        if op == MemoryOp::Add && body.trim().is_empty() {
            return Err("invalid arguments for memory add: body is required".into());
        }
        if op == MemoryOp::Retract && reason.trim().is_empty() {
            return Err("invalid arguments for memory retract: reason is required".into());
        }
        let tags = string_array(args, "tags");
        let evidence = evidence_array(args)?;
        let file_path = args
            .get("file_path")
            .and_then(Value::as_str)
            .map(str::to_string);
        let content_hash = args
            .get("content_hash")
            .and_then(Value::as_str)
            .map(str::to_string);
        Ok(Self {
            op,
            session,
            receipt_id,
            query: args
                .get("query")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string(),
            memory_id,
            kind,
            scope,
            body,
            reason,
            tags,
            evidence,
            file_path,
            content_hash,
        })
    }
}

fn parse_kind(s: &str) -> Result<MemoryKind, String> {
    match s {
        "fact" => Ok(MemoryKind::Fact),
        "preference" => Ok(MemoryKind::Preference),
        "procedure" => Ok(MemoryKind::Procedure),
        "skill" => Ok(MemoryKind::Skill),
        other => Err(format!(
            "invalid memory kind {other:?}: expected fact|preference|procedure|skill"
        )),
    }
}

fn required_str(args: &Value, key: &str) -> Result<String, String> {
    args.get(key)
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .ok_or_else(|| format!("invalid arguments for memory: missing string field {key:?}"))
}

fn string_array(args: &Value, key: &str) -> Vec<String> {
    args.get(key)
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(Value::as_str)
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default()
}

fn evidence_array(args: &Value) -> Result<Vec<Evidence>, String> {
    let Some(items) = args.get("evidence").and_then(Value::as_array) else {
        return Ok(Vec::new());
    };
    let mut out = Vec::new();
    for item in items {
        let kind = item
            .get("kind")
            .and_then(Value::as_str)
            .ok_or_else(|| "memory evidence requires a kind".to_string())?;
        let kind = match kind {
            "tool_result" => EvidenceKind::ToolResult,
            "file" => EvidenceKind::File,
            "user_message" => EvidenceKind::UserMessage,
            "receipt" => EvidenceKind::Receipt,
            "memory" => EvidenceKind::Memory,
            other => return Err(format!("unknown evidence kind {other:?}")),
        };
        let reference = item
            .get("ref")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| "memory evidence requires a non-empty ref".to_string())?;
        let mut evidence = Evidence::new(kind, reference);
        if let Some(digest) = item.get("digest").and_then(Value::as_str) {
            evidence = evidence.with_digest(digest);
        }
        out.push(evidence);
    }
    Ok(out)
}

/// The policy gate for memory writes. The defaults are refusal-first: an agent
/// may not touch an operator record, promote, or widen scope.
pub trait MemoryPolicy {
    /// May the agent supersede an operator/imported record?
    fn may_supersede_human(&self) -> bool {
        false
    }
    /// May the agent retract an operator/imported record?
    fn may_retract_human(&self) -> bool {
        false
    }
    /// May the agent promote to human? Always false for an agent; the method
    /// exists so a caller cannot smuggle a `true` through the tool.
    fn may_promote(&self) -> bool {
        false
    }
}

/// The default policy: an agent may not touch an operator record.
#[derive(Clone, Copy, Debug, Default)]
pub struct DenyOperatorMemory;

impl MemoryPolicy for DenyOperatorMemory {}

/// Run `memory` with the default (refusal-first) policy.
pub fn run(req: &MemoryRequest, work_dir: &Path) -> (ActionResult, Option<EventKind>) {
    run_with_policy(req, work_dir, &DenyOperatorMemory)
}

/// Run `memory` under an explicit policy. Returns the tool result and the
/// additive event to append.
pub fn run_with_policy<P: MemoryPolicy>(
    req: &MemoryRequest,
    work_dir: &Path,
    policy: &P,
) -> (ActionResult, Option<EventKind>) {
    let store = MemoryStore::project(work_dir);
    let wall = LabeledWall::from_system(wall_ms());
    match req.op {
        MemoryOp::Search => search(req, &store),
        MemoryOp::Add => add(req, &store, work_dir, wall),
        MemoryOp::Supersede => {
            let Some(target_id) = req.memory_id.as_deref() else {
                return (failed("memory supersede requires memory_id".into()), None);
            };
            let target = match find(&store, target_id) {
                Ok(record) => record,
                Err(e) => return (failed(e), None),
            };
            match target.class {
                MemoryClass::AgentAuthored | MemoryClass::AgentProposed => {}
                MemoryClass::Human if policy.may_supersede_human() => {}
                MemoryClass::Human => {
                    return (
                        failed(format!(
                            "policy gate: an agent MUST NOT supersede an operator record {}",
                            target.memory_id
                        )),
                        None,
                    )
                }
                MemoryClass::Imported => {
                    return (
                        failed(format!(
                            "policy gate: an agent MUST NOT supersede an imported record {}",
                            target.memory_id
                        )),
                        None,
                    )
                }
            }
            let path = agent_path(req);
            match store.supersede(&target, &path, &req.body, req.evidence.clone(), wall) {
                Ok(record) => (
                    ok(format!(
                        "superseded {} -> {}",
                        target.memory_id, record.memory_id
                    )),
                    Some(memory_event(req, Some(&record))),
                ),
                Err(e) => (failed(e.to_string()), None),
            }
        }
        MemoryOp::Retract => {
            let Some(target_id) = req.memory_id.as_deref() else {
                return (failed("memory retract requires memory_id".into()), None);
            };
            let target = match find(&store, target_id) {
                Ok(record) => record,
                Err(e) => return (failed(e), None),
            };
            match target.class {
                MemoryClass::AgentAuthored | MemoryClass::AgentProposed => {}
                MemoryClass::Human if policy.may_retract_human() => {}
                MemoryClass::Human => {
                    return (
                        failed(format!(
                            "policy gate: an agent MUST NOT retract an operator record {}",
                            target.memory_id
                        )),
                        None,
                    )
                }
                MemoryClass::Imported => {
                    return (
                        failed(format!(
                            "policy gate: an agent MUST NOT retract an imported record {}",
                            target.memory_id
                        )),
                        None,
                    )
                }
            }
            let path = agent_path(req);
            match store.retract(&target, &path, &req.reason, wall) {
                Ok(record) => (
                    ok(format!(
                        "tombstoned {} as {} (no hard delete)",
                        target.memory_id, record.memory_id
                    )),
                    Some(memory_event(req, Some(&record))),
                ),
                Err(e) => (failed(e.to_string()), None),
            }
        }
    }
}

fn add(
    req: &MemoryRequest,
    store: &MemoryStore,
    work_dir: &Path,
    wall: LabeledWall,
) -> (ActionResult, Option<EventKind>) {
    let proposed = is_wider_scope(&req.scope, &req.session);
    let mut path = WritePath::agent(
        req.session.clone(),
        req.receipt_id.clone().unwrap_or_default(),
    );
    if proposed {
        path = path.proposed();
    }
    let mut draft = NewMemory {
        kind: req.kind,
        scope: req.scope.clone(),
        body: req.body.clone(),
        evidence: req.evidence.clone(),
        tags: req.tags.clone(),
        file_path: req.file_path.clone(),
        content_hash: req.content_hash.clone(),
    };
    let result = if req.kind == MemoryKind::Skill {
        draft.content_hash = req.content_hash.clone();
        store.add_skill(work_dir, &path, draft, wall)
    } else {
        store.add(&path, draft, wall)
    };
    match result {
        Ok(record) => (
            ok(format!(
                "added {} {} (class {})",
                record.kind.as_str(),
                record.memory_id,
                record.class.as_str()
            )),
            Some(memory_event(req, Some(&record))),
        ),
        Err(e) => (failed(e.to_string()), None),
    }
}

fn search(req: &MemoryRequest, store: &MemoryStore) -> (ActionResult, Option<EventKind>) {
    let records = match store.load() {
        Ok(records) => records,
        Err(e) => return (failed(e.to_string()), None),
    };
    let needle = req.query.to_ascii_lowercase();
    let folded = effective(&records);
    let mut matched: Vec<MemoryRecord> = Vec::new();
    let mut out = String::new();
    for entry in &folded {
        if !entry.is_live() {
            continue;
        }
        let record = &entry.record;
        let haystack = format!(
            "{} {} {} {} {} {}",
            record.body,
            record.author,
            record.class.as_str(),
            record.scope.as_wire(),
            record.origin.session,
            record.kind.as_str()
        )
        .to_ascii_lowercase();
        if !needle.is_empty() && !haystack.contains(&needle) {
            continue;
        }
        matched.push(record.clone());
        // Every rendered row carries provenance or says so.
        let provenance = if record.has_provenance() {
            format!(
                "{} · {} · {}",
                record.class.as_str(),
                record.author,
                record.origin.session
            )
        } else {
            "no provenance".to_string()
        };
        out.push_str(&format!(
            "{} · {} · {} · {} · {}\n",
            record.memory_id,
            record.kind.as_str(),
            provenance,
            record.scope.as_wire(),
            record.body
        ));
    }
    if out.is_empty() {
        out.push_str("(no memories)\n");
    }
    let memory_ids: Vec<String> = matched.iter().map(|r| r.memory_id.clone()).collect();
    // The recall names the memories it used; the block it prices is the SAME
    // canonical live block the `prompt_block` path emits — never the matched
    // subset, which is not a prefix block.
    let live = crate::memory::live_memory_records(&records);
    let (tokens, block_id) = if live.is_empty() {
        (None, None)
    } else {
        let bytes = crate::memory::memory_block_bytes(&records);
        (
            crate::emission::tokenizer::count_bytes(&bytes),
            Some(telos_core::cache::block_id(BlockKind::Memory, &bytes)),
        )
    };
    // The host attaches the price through the same rate-registry break path a
    // model switch prices; an unknown model stays `None` (never zero).
    let event = EventKind::MemoryUse(Box::new(MemoryUseEvent {
        session: req.session.clone(),
        query: req.query.clone(),
        memory_ids,
        tokens,
        block_id,
        price: None,
    }));
    (ok(out), Some(event))
}

fn find(store: &MemoryStore, id: &str) -> Result<MemoryRecord, String> {
    store
        .load()
        .map_err(|e| e.to_string())?
        .into_iter()
        .find(|record| record.memory_id == id)
        .ok_or_else(|| format!("no memory {id:?} in the store"))
}

fn agent_path(req: &MemoryRequest) -> WritePath {
    WritePath::agent(
        req.session.clone(),
        req.receipt_id.clone().unwrap_or_default(),
    )
}

fn is_wider_scope(scope: &Scope, session: &str) -> bool {
    match scope {
        Scope::Global | Scope::Project(_) => true,
        Scope::Session(id) => id != session,
    }
}

fn memory_event(req: &MemoryRequest, record: Option<&MemoryRecord>) -> EventKind {
    let class = record
        .map(|r| r.class.as_str().to_string())
        .unwrap_or_else(|| "agent-authored".to_string());
    let scope = record
        .map(|r| r.scope.as_wire())
        .unwrap_or_else(|| req.scope.as_wire());
    EventKind::Memory(Box::new(MemoryEvent {
        op: req.op.as_str().to_string(),
        memory_id: record.map(|r| r.memory_id.clone()),
        class,
        author: format!("agent:{}", req.session),
        session: req.session.clone(),
        receipt_id: req.receipt_id.clone(),
        scope,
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
        name: "memory".into(),
        description: "Search, add, supersede or retract provenance-stamped memories and skills. \
                      Agent writes are labelled agent:<session>, receipted and gated: promotion \
                      and hard deletes are operator-only."
            .into(),
        params: serde_json::json!({
            "type": "object",
            "properties": {
                "op": {"type": "string", "enum": ["search", "add", "supersede", "retract"]},
                "session": {"type": "string", "description": "The agent session id (author label)"},
                "receipt_id": {"type": "string", "description": "Required receipt for a write"},
                "query": {"type": "string", "description": "Search text (search)"},
                "memory_id": {"type": "string", "description": "Target record (supersede/retract)"},
                "kind": {"type": "string", "enum": ["fact", "preference", "procedure", "skill"]},
                "scope": {"type": "string", "description": "global | project:<path> | session:<id>"},
                "body": {"type": "string", "description": "The memory text"},
                "reason": {"type": "string", "description": "Why a record is retracted"},
                "tags": {"type": "array", "items": {"type": "string"}},
                "evidence": {"type": "array", "items": {
                    "type": "object",
                    "properties": {
                        "kind": {"type": "string", "enum": ["tool_result", "file", "user_message", "receipt", "memory"]},
                        "ref": {"type": "string"},
                        "digest": {"type": "string"}
                    },
                    "required": ["kind", "ref"]
                }},
                "file_path": {"type": "string", "description": "Skill baseline path (kind=skill)"},
                "content_hash": {"type": "string", "description": "Skill baseline hash (kind=skill)"}
            },
            "required": ["op", "session"]
        }),
        toolset,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dir(label: &str) -> std::path::PathBuf {
        let n = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let dir = std::env::temp_dir().join(format!("intent-memory-tool-{label}-{n}"));
        std::fs::create_dir_all(&dir).expect("dir");
        dir
    }

    fn req(op: &str, extra: Value) -> MemoryRequest {
        let mut base = serde_json::json!({
            "op": op,
            "session": "ses_agent",
            "receipt_id": "rcpt_1"
        });
        for (k, v) in extra.as_object().cloned().unwrap_or_default() {
            base[k] = v;
        }
        MemoryRequest::parse(&base).expect("parse")
    }

    #[test]
    fn add_and_cross_session_search_carry_provenance() {
        let d = dir("recall");
        let (added, event) = run(
            &req("add", serde_json::json!({"body": "the build uses cargo"})),
            &d,
        );
        assert!(added.ok, "{:?}", added.error);
        assert!(matches!(event, Some(EventKind::Memory(_))));
        // A later session recalls it from the same store.
        let (found, use_event) = run(&req("search", serde_json::json!({"query": "cargo"})), &d);
        assert!(found.ok, "{:?}", found.error);
        assert!(found.data.contains("agent-authored"), "{}", found.data);
        assert!(found.data.contains("ses_agent"), "{}", found.data);
        let Some(EventKind::MemoryUse(use_payload)) = use_event else {
            panic!("search MUST emit memory_use");
        };
        assert_eq!(use_payload.memory_ids.len(), 1);
        assert!(use_payload.block_id.is_some(), "recall is priced");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn provenance_fields_are_never_writer_supplied() {
        for field in FORBIDDEN {
            let mut args = serde_json::json!({
                "op": "add", "session": "s", "receipt_id": "r", "body": "x"
            });
            args[field] = serde_json::json!("human");
            assert!(
                MemoryRequest::parse(&args).is_err(),
                "{field} MUST be refused as a writer argument"
            );
        }
    }

    #[test]
    fn promote_and_delete_are_not_ops() {
        assert!(MemoryRequest::parse(&serde_json::json!({
            "op": "promote", "session": "s", "receipt_id": "r", "body": "x"
        }))
        .is_err());
        assert!(MemoryRequest::parse(&serde_json::json!({
            "op": "delete", "session": "s", "receipt_id": "r", "memory_id": "m"
        }))
        .is_err());
        assert!(MemoryRequest::parse(&serde_json::json!({
            "op": "purge", "session": "s", "receipt_id": "r", "memory_id": "m"
        }))
        .is_err());
    }

    #[test]
    fn operator_record_supersede_is_gated() {
        let d = dir("gate");
        let store = MemoryStore::project(&d);
        let human = store
            .add(
                &WritePath::operator("ses_op"),
                NewMemory::fact(Scope::Global, "operator fact"),
                LabeledWall::from_system(1),
            )
            .expect("operator record");
        let request = req(
            "supersede",
            serde_json::json!({"memory_id": human.memory_id, "body": "changed"}),
        );
        let (denied, event) = run(&request, &d);
        assert!(!denied.ok);
        assert!(event.is_none());
        assert!(
            denied.error.unwrap_or_default().contains("policy gate"),
            "refused at the seam with a reason"
        );
        // Promotion is not exposed at all.
        assert!(MemoryRequest::parse(&serde_json::json!({
            "op": "promote", "session": "s", "receipt_id": "r", "memory_id": human.memory_id
        }))
        .is_err());
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn spec_is_offered_and_has_a_schema() {
        let spec = spec(crate::types::Toolset::Coding);
        assert_eq!(spec.name, "memory");
        assert_eq!(spec.params["type"], "object");
        assert!(!spec.params["properties"]
            .as_object()
            .map(|o| o.contains_key("class"))
            .unwrap_or(false));
    }
}
