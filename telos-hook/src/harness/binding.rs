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
//!
//! Item 824 S4: the record is keyed to the Orca session (when the launcher exports one; the Pi
//! session is the fallback key) and signed. The signature is an HMAC-SHA256 over the record's
//! canonical JSON, with the key in the harness state directory beside the record. The owner
//! floor refuses a lane's write to either file (`telos_harness::scaffold`), so a plain rewrite
//! no longer parses as a binding; an unsigned record is accepted only while no key exists, the
//! migration state, and never once a signed record has been written. The key's secrecy is the
//! store-ownership slice's remaining work (C3): today the key sits in the same uid's state root,
//! and the floor - not the filesystem - is what refuses the lane's write.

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
    /// The Orca session the launcher dispatched, when it exported one (`ORCA_SESSION_ID`). The
    /// record is keyed by this first and by the Pi session second.
    #[serde(default, alias = "orca_session")]
    pub orca_session: Option<String>,
    /// The record's format: `telos/binding/v2` once it is signed.
    #[serde(default)]
    pub schema: Option<String>,
    /// HMAC-SHA256 of the canonical record without this field, as `hmac-sha256:<hex>`.
    #[serde(default)]
    pub mac: Option<String>,
    /// Every other key the record carried, kept as it was read.
    #[serde(flatten)]
    pub extra: serde_json::Map<String, Value>,
}

/// The schema a signed binding carries.
pub const BINDING_SCHEMA: &str = "telos/binding/v2";
/// The key file's name, beside the record in the harness state directory.
pub const BINDING_KEY_FILE: &str = "binding.key";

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

pub fn key_path_in(home: &std::path::Path) -> PathBuf {
    state_dir_in(home).join(BINDING_KEY_FILE)
}

pub fn key_path() -> PathBuf {
    key_path_in(&home())
}

/// The signing key, read from the state directory. `None` when there is no key (the migration
/// state) or it is not a 32-byte key at mode 0600. A key the caller cannot have is not a guess:
/// the bind refuses rather than writing an unsigned record.
pub fn read_key_from(home: &std::path::Path) -> Option<[u8; 32]> {
    let path = key_path_in(home);
    let meta = std::fs::symlink_metadata(&path).ok()?;
    if !meta.file_type().is_file() || meta.file_type().is_symlink() {
        return None;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if meta.permissions().mode() & 0o077 != 0 {
            return None;
        }
    }
    let text = std::fs::read_to_string(&path).ok()?;
    let hex = text.trim();
    if hex.len() != 64 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let mut key = [0u8; 32];
    for (i, chunk) in hex.as_bytes().chunks(2).enumerate() {
        key[i] = u8::from_str_radix(std::str::from_utf8(chunk).ok()?, 16).ok()?;
    }
    Some(key)
}

/// The key for a bind: the existing one, or a fresh 32 bytes from the kernel's CSPRNG at 0600.
/// Creating one is the first signed bind; after that the file is a protected surface and the
/// owner floor refuses a lane's write to it.
pub fn ensure_key_in(home: &std::path::Path) -> std::io::Result<[u8; 32]> {
    let path = key_path_in(home);
    if path.exists() {
        // Never rotate a key that is there: a loose or malformed key is the owner's to fix,
        // and rotating it would silently invalidate the signed record it protects.
        return read_key_from(home).ok_or_else(|| {
            std::io::Error::new(
                std::io::ErrorKind::PermissionDenied,
                format!(
                    "{} exists but is not a 32-byte key at mode 0600; refusing to rotate it",
                    path.display()
                ),
            )
        });
    }
    use std::io::Read;
    let mut key = [0u8; 32];
    std::fs::File::open("/dev/urandom")?.read_exact(&mut key)?;
    let dir = state_dir_in(home);
    std::fs::create_dir_all(&dir)?;
    let hex: String = key.iter().map(|b| format!("{b:02x}")).collect();
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    {
        use std::io::Write;
        let mut f = options.open(&path)?;
        f.write_all(hex.as_bytes())?;
        f.write_all(b"\n")?;
    }
    Ok(key)
}

/// Read the record. A record for another session is not this session's binding: a
/// different session chooses its own task (the TypeScript's check, kept).
///
/// A signed record (a key exists) must carry a valid `mac`; a record whose mac does not verify,
/// or that was re-pointed at another session or task, is not a binding at all. An unsigned
/// record is read only while no key exists - the migration state - so the first signed bind
/// closes the downgrade.
pub fn load_from(home: &std::path::Path, session: Option<&str>) -> Option<BindingRecord> {
    let bytes = std::fs::read(binding_path_in(home)).ok()?;
    let record: BindingRecord = serde_json::from_slice(&bytes).ok()?;
    if record.task_id.trim().is_empty() {
        return None;
    }
    match read_key_from(home) {
        Some(key) => {
            if record.schema.as_deref() != Some(BINDING_SCHEMA) || !verify_mac(&record, &key) {
                return None;
            }
        }
        // A key that exists but is not a readable 0600 key is not the migration state: the
        // store says a signed record is kept here, so reading nothing must not pass the
        // record as unsigned. Fail closed.
        None => {
            if std::fs::symlink_metadata(key_path_in(home)).is_ok() {
                return None;
            }
        }
    }
    if let Some(session) = session {
        if !session_matches(&record, session) {
            return None;
        }
    }
    Some(record)
}

/// Does this record belong to `session`? The Orca session is the key the design names; the Pi
/// session is the fallback for a launcher that exports no Orca id.
#[must_use]
pub fn session_matches(record: &BindingRecord, session: &str) -> bool {
    let same = |v: &Option<String>| v.as_deref().map(str::trim) == Some(session);
    same(&record.orca_session) || same(&record.session_id)
}

/// The record's canonical bytes for the mac: the JSON value without `mac`, object keys sorted.
pub fn canonical(record: &BindingRecord) -> String {
    let mut value = serde_json::to_value(record).unwrap_or(Value::Null);
    if let Value::Object(map) = &mut value {
        map.remove("mac");
    }
    canonical_json(&value)
}

fn canonical_json(value: &Value) -> String {
    match value {
        Value::Object(map) => {
            let mut keys: Vec<&String> = map.keys().collect();
            keys.sort();
            let body = keys
                .into_iter()
                .map(|k| {
                    let value = map.get(k).unwrap_or(&Value::Null);
                    format!(
                        "{}:{}",
                        serde_json::to_string(k).unwrap_or_default(),
                        canonical_json(value)
                    )
                })
                .collect::<Vec<_>>()
                .join(",");
            format!("{{{body}}}")
        }
        Value::Array(items) => format!(
            "[{}]",
            items
                .iter()
                .map(canonical_json)
                .collect::<Vec<_>>()
                .join(",")
        ),
        other => serde_json::to_string(other).unwrap_or_default(),
    }
}

/// The mac of a record under `key`, in the record's spelling.
#[must_use]
pub fn mac_for(record: &BindingRecord, key: &[u8; 32]) -> String {
    use sha2::{Digest, Sha256};
    const BLOCK: usize = 64;
    let mut k = [0u8; BLOCK];
    if key.len() > BLOCK {
        k[..32].copy_from_slice(&Sha256::digest(key));
    } else {
        k[..key.len()].copy_from_slice(key);
    }
    let mut ipad = [0x36u8; BLOCK];
    let mut opad = [0x5cu8; BLOCK];
    for i in 0..BLOCK {
        ipad[i] ^= k[i];
        opad[i] ^= k[i];
    }
    let mut inner = Sha256::new();
    inner.update(ipad);
    inner.update(canonical(record).as_bytes());
    let inner = inner.finalize();
    let mut outer = Sha256::new();
    outer.update(opad);
    outer.update(&inner[..]);
    let hex: String = outer
        .finalize()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    format!("hmac-sha256:{hex}")
}

/// Hex equality without an early exit on the first differing digit: the bytes are XOR-folded
/// so a wrong mac costs the same comparison whatever the first mismatch is. The length is
/// checked first; it is the format's (`hmac-sha256:` plus 64 hex), not the secret's.
fn mac_eq(a: &str, b: &str) -> bool {
    let (a, b) = (a.as_bytes(), b.as_bytes());
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (x, y) in a.iter().zip(b) {
        diff |= x ^ y;
    }
    diff == 0
}

/// Is the record's mac the one its content gives under `key`?
#[must_use]
pub fn verify_mac(record: &BindingRecord, key: &[u8; 32]) -> bool {
    record
        .mac
        .as_deref()
        .map(|mac| mac_eq(mac, &mac_for(record, key)))
        .unwrap_or(false)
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
    let key = ensure_key_in(home)?;
    let mut signed = record.clone();
    signed.schema = Some(BINDING_SCHEMA.to_string());
    signed.mac = None;
    signed.mac = Some(mac_for(&signed, &key));
    let text = serde_json::to_string_pretty(&signed).unwrap_or_else(|_| "{}".into());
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
        orca_session: None,
        schema: None,
        mac: None,
        extra: serde_json::Map::new(),
    }
}

/// The session a harness-side record identifies, for the refusal record's `lane` field: only
/// a SIGNED record - a mac that verifies under the store's own key - is an established
/// identity. An unsigned record, a mac string that verifies under no key the caller holds, or
/// a record re-pointed after signing establishes nothing.
#[must_use]
pub fn lane_identity(record: &BindingRecord, key: Option<&[u8; 32]>) -> Option<String> {
    let key = key?;
    if !verify_mac(record, key) {
        return None;
    }
    let session = record
        .orca_session
        .as_deref()
        .or(record.session_id.as_deref())?;
    Some(format!("session:{session}"))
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

    // ---- item 824 S4: the record is signed and keyed -------------------------

    fn signed(
        dir: &std::path::Path,
        task: &str,
        session: Option<&str>,
        orca: Option<&str>,
    ) -> BindingRecord {
        let mut record = record(task, session, "/w", true, None);
        record.orca_session = orca.map(str::to_string);
        persist_to(dir, &record).unwrap();
        load_from(dir, orca.or(session)).expect("the signed record reads back")
    }

    #[test]
    fn a_signed_record_round_trips_and_names_its_session() {
        let dir = tempfile::tempdir().unwrap();
        let record = signed(
            dir.path(),
            "task-A-ABCDEFGHIJKLMNOPQRST",
            Some("pi-1"),
            Some("orca-1"),
        );
        assert_eq!(record.schema.as_deref(), Some(BINDING_SCHEMA));
        assert!(record
            .mac
            .as_deref()
            .unwrap_or("")
            .starts_with("hmac-sha256:"));
        assert_eq!(lane_identity(&record, read_key_from(dir.path()).as_ref()).as_deref(), Some("session:orca-1"));
        // Keyed to the Orca session first, and the Pi session is still a key.
        assert!(load_from(dir.path(), Some("orca-1")).is_some());
        assert!(load_from(dir.path(), Some("pi-1")).is_some());
        assert!(load_from(dir.path(), Some("other")).is_none());
    }

    #[test]
    fn a_tampered_record_is_not_a_binding() {
        let dir = tempfile::tempdir().unwrap();
        signed(
            dir.path(),
            "task-A-ABCDEFGHIJKLMNOPQRST",
            Some("pi-1"),
            None,
        );
        let path = binding_path_in(dir.path());
        let text = std::fs::read_to_string(&path).unwrap();
        // Re-point the task without the key: the mac no longer matches the content.
        let forged = text.replace("task-A-ABCDEFGHIJKLMNOPQRST", "task-B-ABCDEFGHIJKLMNOPQRST");
        std::fs::write(&path, forged).unwrap();
        assert!(load_from(dir.path(), None).is_none());
    }

    #[test]
    fn the_first_signed_bind_closes_the_unsigned_downgrade() {
        let dir = tempfile::tempdir().unwrap();
        let state = state_dir_in(dir.path());
        std::fs::create_dir_all(&state).unwrap();
        // The migration state: an unsigned record, no key yet, is still read.
        std::fs::write(
            binding_path_in(dir.path()),
            json!({"taskId":"task-A-ABCDEFGHIJKLMNOPQRST","sessionId":"pi-1"}).to_string(),
        )
        .unwrap();
        assert!(load_from(dir.path(), Some("pi-1")).is_some());
        // One signed bind, and the same unsigned record is refused: no downgrade.
        signed(
            dir.path(),
            "task-B-ABCDEFGHIJKLMNOPQRST",
            Some("pi-2"),
            None,
        );
        std::fs::write(
            binding_path_in(dir.path()),
            json!({"taskId":"task-A-ABCDEFGHIJKLMNOPQRST","sessionId":"pi-1"}).to_string(),
        )
        .unwrap();
        assert!(load_from(dir.path(), Some("pi-1")).is_none());
    }

    #[test]
    fn a_key_that_exists_but_is_not_readable_fails_closed() {
        let dir = tempfile::tempdir().unwrap();
        let state = state_dir_in(dir.path());
        std::fs::create_dir_all(&state).unwrap();
        // No key: the migration state. An unsigned record is still read - even one carrying
        // a mac string, which nothing can check yet.
        std::fs::write(
            binding_path_in(dir.path()),
            json!({"taskId":"task-A-ABCDEFGHIJKLMNOPQRST","sessionId":"pi-1","mac":"hmac-sha256:deadbeef"})
                .to_string(),
        )
        .unwrap();
        assert!(load_from(dir.path(), Some("pi-1")).is_some());

        // A key at 0644 is not "no key": the store says a signed record is kept here, so the
        // unsigned record must stop loading. Fail closed.
        std::fs::write(key_path_in(dir.path()), "ab".repeat(32)).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(
                key_path_in(dir.path()),
                std::fs::Permissions::from_mode(0o644),
            )
            .unwrap();
        }
        assert_eq!(
            read_key_from(dir.path()),
            None,
            "a key another user can read is not a key"
        );
        assert!(
            load_from(dir.path(), Some("pi-1")).is_none(),
            "an existing but unreadable key is not the migration state"
        );

        // A malformed key is the same refusal: it exists, so nothing loads as unsigned.
        std::fs::write(key_path_in(dir.path()), "not-a-key").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(
                key_path_in(dir.path()),
                std::fs::Permissions::from_mode(0o600),
            )
            .unwrap();
        }
        assert!(load_from(dir.path(), Some("pi-1")).is_none());
    }

    #[test]
    fn an_identity_only_from_a_mac_that_verifies() {
        let dir = tempfile::tempdir().unwrap();
        let state = state_dir_in(dir.path());
        std::fs::create_dir_all(&state).unwrap();
        // The migration state: no key yet. A record carrying a mac string verifies under no
        // key, so it establishes nothing - not `session:attacker-chosen`.
        let mut forged = record(
            "task-A-ABCDEFGHIJKLMNOPQRST",
            Some("attacker-chosen"),
            "/w",
            true,
            None,
        );
        forged.mac = Some("hmac-sha256:deadbeef".to_string());
        assert_eq!(lane_identity(&forged, None), None);
        // Signed for real: the identity is the record's own session.
        let real = signed(
            dir.path(),
            "task-B-ABCDEFGHIJKLMNOPQRST",
            Some("pi-2"),
            Some("orca-9"),
        );
        let key = read_key_from(dir.path());
        assert_eq!(
            lane_identity(&real, key.as_ref()).as_deref(),
            Some("session:orca-9")
        );
        // Re-pointed after signing: the mac no longer verifies, no identity.
        let mut tampered = real;
        tampered.task_id = "task-C-ABCDEFGHIJKLMNOPQRST".to_string();
        assert_eq!(lane_identity(&tampered, key.as_ref()), None);
    }

    #[test]
    fn the_key_is_0600_and_a_loose_key_is_not_read() {
        let dir = tempfile::tempdir().unwrap();
        let key = ensure_key_in(dir.path()).unwrap();
        assert_eq!(read_key_from(dir.path()), Some(key));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(
                std::fs::metadata(key_path_in(dir.path()))
                    .unwrap()
                    .permissions()
                    .mode()
                    & 0o777,
                0o600
            );
            std::fs::set_permissions(
                key_path_in(dir.path()),
                std::fs::Permissions::from_mode(0o644),
            )
            .unwrap();
            assert_eq!(
                read_key_from(dir.path()),
                None,
                "a key another user can read is not a key"
            );
        }
    }
}
