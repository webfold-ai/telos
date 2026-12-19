//! The session's Operately task binding, in Rust.
//!
//! The Pi adapter kept this in TypeScript: a `bind_task` tool that verified the task
//! against the Operately MCP endpoint and a file-backed record keyed by Pi session id
//! (`index.ts:134-170`, `:280-299`). Here the record and the verification are the hook's:
//! the adapter registers the tool and execs `telos-hook harness bind`, and `harness check`
//! reads the same record to decide whether a mutating call is bound.
//!
//! The record is the one the TypeScript wrote - `$HOME/.pi/state/peregrine-governance/binding.json`,
//! a `BindingRecord` keyed by session - so a live binding survives the migration. It now
//! also carries the bound task's definition of done, read once at bind time, so the
//! completion-claim check does not have to fetch it again.

use crate::harness::pi_floors;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::path::PathBuf;
use std::time::Duration;

/// The persisted binding.
///
/// The keys are the ones the TypeScript adapter wrote (`taskId`, `sessionId`, `cwd`, `verified`,
/// `at`), and any key this struct does not know is carried through a rewrite unchanged: the
/// installed adapter and the hook both read and write this file during the migration, and a
/// conversion that dropped a field would lose a live binding (an unbound session where a bound
/// one exists, or the reverse).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BindingRecord {
    #[serde(alias = "task_id")]
    pub task_id: String,
    #[serde(default, alias = "session_id")]
    pub session_id: Option<String>,
    #[serde(default)]
    pub cwd: String,
    #[serde(default)]
    pub verified: bool,
    /// The bound task's definition of done, extracted from its description.
    #[serde(default)]
    pub dod: Option<String>,
    #[serde(default)]
    pub at: String,
    /// Every other key the record carried, kept as it was read.
    #[serde(flatten)]
    pub extra: serde_json::Map<String, Value>,
}

pub fn home() -> PathBuf {
    PathBuf::from(std::env::var_os("HOME").unwrap_or_default())
}

pub fn state_dir_in(home: &std::path::Path) -> PathBuf {
    home.join(".pi/state/peregrine-governance")
}

pub fn binding_path_in(home: &std::path::Path) -> PathBuf {
    state_dir_in(home).join("binding.json")
}

pub fn binding_path() -> PathBuf {
    binding_path_in(&home())
}

/// Read the record. A record for another session is not this session's binding: a
/// different session chooses its own task (the TypeScript's check, kept).
pub fn load_from(home: &std::path::Path, session: Option<&str>) -> Option<BindingRecord> {
    let bytes = std::fs::read(binding_path_in(home)).ok()?;
    let record: BindingRecord = serde_json::from_slice(&bytes).ok()?;
    if record.task_id.trim().is_empty() {
        return None;
    }
    if let (Some(record_session), Some(session)) = (record.session_id.as_deref(), session) {
        if !record_session.is_empty() && record_session != session {
            return None;
        }
    }
    Some(record)
}

pub fn load(session: Option<&str>) -> Option<BindingRecord> {
    #[cfg(test)]
    if let Some(record) = TEST_BINDING.with(|b| b.borrow().clone()) {
        return Some(record);
    }
    load_from(&home(), session)
}

// Unit tests in this crate set the record in-process (thread-local, so parallel tests do not
// race); the binary's tests write the file under a scratch HOME. Production never sets it.
#[cfg(test)]
thread_local! {
    static TEST_BINDING: std::cell::RefCell<Option<BindingRecord>> =
        const { std::cell::RefCell::new(None) };
}

#[cfg(test)]
pub fn with_test_binding<R>(record: Option<BindingRecord>, f: impl FnOnce() -> R) -> R {
    let old = TEST_BINDING.with(|b| b.replace(record));
    let out = f();
    TEST_BINDING.with(|b| b.replace(old));
    out
}

pub fn persist_to(home: &std::path::Path, record: &BindingRecord) -> std::io::Result<()> {
    std::fs::create_dir_all(state_dir_in(home))?;
    let text = serde_json::to_string_pretty(record).unwrap_or_else(|_| "{}".into());
    std::fs::write(binding_path_in(home), format!("{text}\n"))
}

pub fn persist(record: &BindingRecord) -> std::io::Result<()> {
    persist_to(&home(), record)
}

/// The bound task for this call: the hook's own record, never a tool argument.
///
/// A tool argument that CLAIMS a binding is a mismatch unless it equals the record, and a
/// mismatch is refused: the binding is the record of the `bind_task` call (the
/// session-id -> task-id map), not something the model can assert in a tool input.
pub fn bound_task(input: &Value, session: Option<&str>) -> Result<Option<String>, String> {
    claim_check(input, load(session).map(|r| r.task_id))
}

/// [`bound_task`] against an explicit home (the file-backed tests).
#[cfg(test)]
pub fn bound_task_from(
    home: &std::path::Path,
    input: &Value,
    session: Option<&str>,
) -> Result<Option<String>, String> {
    claim_check(input, load_from(home, session).map(|r| r.task_id))
}

fn claim_check(input: &Value, recorded: Option<String>) -> Result<Option<String>, String> {
    let claimed = input
        .get("bound_task")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty());
    match (claimed, recorded) {
        (Some(claimed), Some(recorded)) if claimed == recorded => Ok(Some(recorded)),
        (Some(claimed), other) => Err(format!(
            "the tool input claims binding `{claimed}` but the hook's record says `{}`; a tool argument never claims a binding.",
            other.as_deref().unwrap_or("none")
        )),
        (None, recorded) => Ok(recorded),
    }
}

/// The definition of done for a completion claim: the record's cached copy, or one fetch
/// from Operately persisted for this binding. A fetch that fails is an error the caller
/// refuses on - never an empty DoD that silently weakens the check.
pub fn dod_for_claim(task: &str, session: Option<&str>) -> Result<String, String> {
    if let Some(record) = load(session) {
        if record.task_id == task {
            if let Some(dod) = record.dod {
                return Ok(dod);
            }
        }
    }
    let dod = verify(task)?;
    if let Some(mut record) = load(session) {
        if record.task_id == task {
            record.dod = Some(dod.clone());
            let _ = persist(&record);
        }
    }
    Ok(dod)
}

fn now() -> String {
    chrono::Utc::now().to_rfc3339()
}

/// The binding a `bind` writes after Operately confirmed the task.
pub fn record(
    task: &str,
    session: Option<&str>,
    cwd: &str,
    verified: bool,
    dod: Option<String>,
) -> BindingRecord {
    BindingRecord {
        task_id: task.to_string(),
        session_id: session.map(str::to_string),
        cwd: cwd.to_string(),
        verified,
        dod,
        at: now(),
        extra: serde_json::Map::new(),
    }
}

// ---------------------------------------------------------------------------
// The Operately verification
// ---------------------------------------------------------------------------

/// The MCP endpoint the session was launched with. The TypeScript required it too; an
// absent URL is a refusal, never a skip (an unverified bind is not a bind).
fn endpoint() -> Result<String, String> {
    match std::env::var("OPERATELY_URL") {
        Ok(url) if !url.trim().is_empty() => Ok(url),
        _ => Err(
            "OPERATELY_URL is not set, so the task cannot be verified; start pi from a login shell."
                .to_string(),
        ),
    }
}

fn api_key() -> Result<String, String> {
    match std::env::var("OPERATELY_API_KEY") {
        Ok(key) if !key.trim().is_empty() => Ok(key),
        _ => Err(
            "OPERATELY_API_KEY is not set, so the task cannot be verified; start pi from a login shell."
                .to_string(),
        ),
    }
}

/// The answer body as JSON: an SSE stream is folded to its `data:` lines first, as the
/// TypeScript did.
fn json_body(raw: &str) -> Result<Value, String> {
    let text = if raw.starts_with("event:") || raw.starts_with("data:") {
        raw.lines()
            .filter_map(|line| line.strip_prefix("data:"))
            .map(str::trim)
            .collect::<Vec<_>>()
            .join("")
    } else {
        raw.to_string()
    };
    if text.trim().is_empty() {
        return Ok(Value::Null);
    }
    serde_json::from_str(&text)
        .map_err(|e| format!("Operately answered something that is not JSON: {e}"))
}

/// Read the task's description from an Operately MCP answer. `Err` is the TypeScript's
/// "Operately has no task <id> (or it is not accessible)".
fn description_of(body: &Value) -> Result<String, String> {
    if body.get("error").is_some_and(|e| !e.is_null())
        || body
            .pointer("/result/isError")
            .and_then(Value::as_bool)
            .unwrap_or(false)
    {
        return Err("OPERATELY_TASK_NOT_FOUND".to_string());
    }
    Ok(body
        .pointer("/result/structuredContent/task/description")
        .and_then(Value::as_str)
        .or_else(|| {
            body.pointer("/result/task/description")
                .and_then(Value::as_str)
        })
        .unwrap_or("")
        .to_string())
}

fn agent() -> ureq::Agent {
    ureq::AgentBuilder::new()
        .timeout(Duration::from_secs(10))
        .build()
}

/// Fetch one task's description through the Operately MCP endpoint: initialize, read the
/// session id, then `tools/call get_task`. The tool takes `task_id`; `id` is rejected by
/// the server with -32602 (the TypeScript's recorded defect).
pub fn fetch_task(url: &str, key: &str, task_id: &str) -> Result<String, String> {
    let unreachable = |e: &str| format!("Operately could not be reached to verify {task_id}: {e}");
    let http = agent();
    let init = http
        .post(url)
        .set("Authorization", &format!("Bearer {key}"))
        .set("Content-Type", "application/json")
        .set("Accept", "application/json, text/event-stream")
        .set("MCP-Protocol-Version", "2025-11-25")
        .send_json(json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "initialize",
            "params": {
                "protocolVersion": "2025-11-25",
                "capabilities": {},
                "clientInfo": {"name": "telos-hook", "version": "1"}
            }
        }));
    let init = match init {
        Ok(response) => response,
        Err(ureq::Error::Status(_, response)) => response,
        Err(e) => return Err(unreachable(&e.to_string())),
    };
    let session = init.header("mcp-session-id").map(str::to_string);
    let call = http
        .post(url)
        .set("Authorization", &format!("Bearer {key}"))
        .set("Content-Type", "application/json")
        .set("Accept", "application/json, text/event-stream")
        .set("MCP-Protocol-Version", "2025-11-25");
    let call = match &session {
        Some(session) => call.set("Mcp-Session-Id", session),
        None => call,
    };
    let response = call.send_json(json!({
        "jsonrpc": "2.0",
        "id": 2,
        "method": "tools/call",
        "params": {"name": "get_task", "arguments": {"task_id": task_id}}
    }));
    let raw = match response {
        Ok(response) => response
            .into_string()
            .map_err(|e| unreachable(&e.to_string()))?,
        Err(ureq::Error::Status(_, response)) => response.into_string().unwrap_or_default(),
        Err(e) => return Err(unreachable(&e.to_string())),
    };
    let body = json_body(&raw)?;
    match description_of(&body) {
        Ok(description) => Ok(description),
        Err(_) => Err(format!(
            "Operately has no task {task_id} (or it is not accessible)."
        )),
    }
}

/// Verify one task against Operately and return its extracted definition of done.
pub fn verify(task_id: &str) -> Result<String, String> {
    let url = endpoint()?;
    let key = api_key()?;
    let description = fetch_task(&url, &key, task_id)?;
    Ok(pi_floors::extract_dod(&description))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_typescript_record_keeps_its_keys_and_unknown_fields() {
        let dir = tempfile::tempdir().unwrap();
        let state = state_dir_in(dir.path());
        std::fs::create_dir_all(&state).unwrap();
        std::fs::write(
            state.join("binding.json"),
            r#"{"taskId":"orchestrate-active-pi-11-FJNEflstpE6xKp7tB2o4OR","sessionId":"s1","cwd":"/w","verified":true,"at":"2026-12-18T00:00:00+00:00","ownerHint":"keep me"}"#,
        )
        .unwrap();
        let record = load_from(dir.path(), Some("s1")).unwrap();
        assert_eq!(
            record.task_id,
            "orchestrate-active-pi-11-FJNEflstpE6xKp7tB2o4OR"
        );
        assert_eq!(record.session_id.as_deref(), Some("s1"));
        persist_to(dir.path(), &record).unwrap();
        let text = std::fs::read_to_string(binding_path_in(dir.path())).unwrap();
        for key in [
            "\"taskId\"",
            "\"sessionId\"",
            "\"cwd\"",
            "\"verified\"",
            "\"at\"",
            "\"ownerHint\"",
            "keep me",
        ] {
            assert!(text.contains(key), "lost {key}: {text}");
        }
        assert!(!text.contains("task_id"), "a key was converted: {text}");
        assert!(!text.contains("session_id"), "a key was converted: {text}");
    }

    #[test]
    fn a_claim_that_is_not_the_record_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let record = record(
            "orchestrate-active-pi-11-FJNEflstpE6xKp7tB2o4OR",
            Some("s1"),
            "/w",
            true,
            None,
        );
        persist_to(dir.path(), &record).unwrap();
        let claimed = json!({"bound_task": "orchestrate-active-pi-11-FJNEflstpE6xKp7tB2o4OR"});
        assert_eq!(
            bound_task_from(dir.path(), &claimed, Some("s1"))
                .unwrap()
                .as_deref(),
            Some("orchestrate-active-pi-11-FJNEflstpE6xKp7tB2o4OR")
        );
        let other = json!({"bound_task": "another-task-ABCDEFGHIJKLMNOPQRST"});
        assert!(bound_task_from(dir.path(), &other, Some("s1")).is_err());
        let none = json!({});
        assert_eq!(
            bound_task_from(dir.path(), &none, Some("s1"))
                .unwrap()
                .as_deref(),
            Some("orchestrate-active-pi-11-FJNEflstpE6xKp7tB2o4OR")
        );
    }

    #[test]
    fn an_sse_answer_is_folded_to_its_data_lines() {
        let body = json_body(
            "event: message\ndata: {\"result\":{\"task\":{\"description\":\"DoD: 2 tests\"}}}\n\n",
        )
        .unwrap();
        assert_eq!(description_of(&body).unwrap(), "DoD: 2 tests");
    }

    #[test]
    fn an_error_result_is_a_missing_task() {
        assert!(description_of(&json!({"error": {"code": -32602}})).is_err());
        assert!(description_of(&json!({"result": {"isError": true}})).is_err());
        assert_eq!(
            description_of(
                &json!({"result": {"structuredContent": {"task": {"description": "x"}}}})
            )
            .unwrap(),
            "x"
        );
    }

    #[test]
    fn a_session_only_sees_its_own_record() {
        let dir = tempfile::tempdir().unwrap();
        let record = record(
            "orchestrate-active-pi-11-FJNEflstpE6xKp7tB2o4OR",
            Some("s1"),
            "/w",
            true,
            Some("DoD: 1 test".into()),
        );
        persist_to(dir.path(), &record).unwrap();
        assert_eq!(
            load_from(dir.path(), Some("s1")).unwrap().task_id,
            record.task_id
        );
        assert!(load_from(dir.path(), Some("s2")).is_none());
        assert!(load_from(dir.path(), None).is_some());
        assert_eq!(
            load_from(dir.path(), Some("s1")).unwrap().dod.as_deref(),
            Some("DoD: 1 test")
        );
    }
}
