//! `memory_record`, `memory_recall`, `memory_forget`: the memory tools as a thin client of a DEDICATED iotaDB instance
//! (Orca item 192). Nothing is loaded at start and nothing is cached: one request, one reply, at most 1,000 hits held.
//! The data lives in the `memory` table of that instance's durable posting face (`POST /memory/posting/ingest`,
//! `POST /memory/posting/delete`, `GET /memory/bm25`); recall is BM25 keyword search.
//!
//! Environment: `IOTADB_MEMORY_URL` (default `http://127.0.0.1:18081`) and `IOTADB_MEMORY_KEY_FILE` (REQUIRED: the path of a
//! 0600 file holding a kleis key).
//!
//! * **The key never crosses a network in cleartext.** The client speaks plain HTTP only and refuses any host that is not
//!   loopback (and `https://`, which it cannot speak): the URL is the loopback end of a tunnel. The key file is read per call,
//!   refused if group or other can read it (`mode & 0o077 != 0`; the error names the path and nothing else), sent as a bearer
//!   token and never logged, echoed or stored in a reply.
//! * **One 20 s wall-clock deadline per call** covers connect, write and read together; a server that dribbles bytes cannot
//!   hold a session.
//! * **Scope is a namespace, NOT an access boundary.** The memory key reaches every scope of the instance; `scope` only
//!   labels a memory and filters recall. Do not put a memory in a scope to hide it from another caller of the same key.
//! * **Forget is final**: it deletes the document, there is no tombstone and no undo.
//! * **An exact repeat of `memory_record`** (same scope, same text) overwrites the stored source and timestamp of that
//!   memory, and, for a migrated memory, its legacy payload (legacy id, metadata); it does not create a second memory.
//!
//! The id of a memory is the first 8 bytes of SHA-256(scope, NUL, text), big-endian, masked to 53 bits, so `iotadb`'s
//! `memory-migrate` produces the same ids for migrated data.

use conduit_mcp::{Tool, ToolResult};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::io::{Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::os::unix::fs::PermissionsExt;
use std::time::{Duration, Instant};

const TABLE: &str = "memory";
const MAX_TEXT: usize = 8 * 1024;
const MAX_QUERY: usize = 512;
const MAX_SOURCE: usize = 256;
const MAX_SCOPE: usize = 128;
const MAX_LIMIT: u64 = 20;
/// The most hits the face returns for one query (its own cap, `GET /:table/bm25` accepts `k` in 1..=1000).
const FACE_MAX_K: u64 = 1000;
const HIT_TEXT: usize = 2 * 1024;
const REPLY_CAP: usize = 32 * 1024;
const RESPONSE_CAP: usize = 4 * 1024 * 1024;
/// One wall-clock budget for a whole call: connect, write and read together.
const TOTAL_DEADLINE: Duration = Duration::from_secs(20);

/// The posting id of a memory.
#[must_use]
pub fn memory_id(scope: &str, text: &str) -> u64 {
    let mut h = Sha256::new();
    h.update(scope.as_bytes());
    h.update([0u8]);
    h.update(text.as_bytes());
    let d = h.finalize();
    u64::from_be_bytes([d[0], d[1], d[2], d[3], d[4], d[5], d[6], d[7]]) & ((1u64 << 53) - 1)
}

#[must_use]
pub fn is_memory_tool(name: &str) -> bool {
    matches!(name, "memory_record" | "memory_recall" | "memory_forget")
}

/// The three tool schemas (static: listing them touches nothing).
#[must_use]
pub fn specs() -> Vec<Tool> {
    [
        json!({
            "name": "memory_record",
            "description": "Store one durable memory in the shared iotaDB memory instance. The same text in the same scope is one memory: an exact repeat overwrites that memory's stored source and timestamp (and a migrated memory's legacy payload), it does not add a second one. The reply says durable only after the server has fsynced it; a failure is an error and nothing is stored. `scope` is a namespace label, not an access boundary: the memory key reaches every scope.",
            "inputSchema": {"type": "object", "properties": {
                "text": {"type": "string", "maxLength": MAX_TEXT, "description": "The memory, self-contained, one fact."},
                "scope": {"type": "string", "maxLength": MAX_SCOPE, "description": "Namespace label (project or repo). Default global. Not an access boundary."},
                "source": {"type": "string", "maxLength": MAX_SOURCE, "description": "Where it came from: commit, PR URL, task id."}
            }, "required": ["text"]}
        }),
        json!({
            "name": "memory_recall",
            "description": "Recall memories by keyword (BM25 over the stored text). Returns at most `limit` hits, best first, each with id, score, scope, source and text (cut at 2 KiB); the whole reply is capped at 32 KiB. `scope` filters the top 1,000 matches of the query (a post-filter, not an access boundary); when it leaves fewer than `limit` hits the reply says how many of the matches were in scope.",
            "inputSchema": {"type": "object", "properties": {
                "query": {"type": "string", "maxLength": MAX_QUERY},
                "scope": {"type": "string", "maxLength": MAX_SCOPE, "description": "Only memories labelled with this scope (namespace filter, not isolation)."},
                "limit": {"type": "integer", "minimum": 1, "maximum": MAX_LIMIT, "description": "Default 8."}
            }, "required": ["query"]}
        }),
        json!({
            "name": "memory_forget",
            "description": "FINAL delete of one memory: there is no tombstone and no undo. Give {text, scope?} (the id is recomputed from them, so a forget cannot reach a memory of another scope than the one named) or {id, scope} (scope required and echoed). `scope` is a namespace label, not an access boundary: the memory key reaches every scope, and an {id} delete is not checked against the scope you give.",
            "inputSchema": {"type": "object", "properties": {
                "text": {"type": "string", "maxLength": MAX_TEXT, "description": "The exact text that was recorded."},
                "scope": {"type": "string", "maxLength": MAX_SCOPE, "description": "Scope of the memory (default global with text; required with id)."},
                "id": {"type": "integer", "minimum": 0, "description": "The id memory_record or memory_recall returned; needs scope."}
            }}
        }),
    ]
    .iter()
    .filter_map(Tool::from_json)
    .collect()
}

struct Target {
    addr: String,
    host: String,
    key_file: String,
}

fn is_loopback_host(host: &str) -> bool {
    let name = host
        .rsplit_once(':')
        .map_or(host, |(h, _)| h)
        .trim_matches(|c| c == '[' || c == ']');
    // A bare IPv6 literal without a port (`::1`) splits oddly; accept it whole as well.
    name.eq_ignore_ascii_case("localhost")
        || name
            .parse::<std::net::IpAddr>()
            .is_ok_and(|ip| ip.is_loopback())
        || host
            .trim_matches(|c| c == '[' || c == ']')
            .parse::<std::net::IpAddr>()
            .is_ok_and(|ip| ip.is_loopback())
}

fn target() -> Result<Target, String> {
    let url =
        std::env::var("IOTADB_MEMORY_URL").unwrap_or_else(|_| "http://127.0.0.1:18081".into());
    if url.starts_with("https://") {
        return Err("IOTADB_MEMORY_URL is https://: this client speaks plain HTTP only, so it must point at the loopback end of a tunnel (http://127.0.0.1:PORT)".into());
    }
    let rest = url.strip_prefix("http://").ok_or(
        "IOTADB_MEMORY_URL must be an http://127.0.0.1:PORT URL (the loopback end of a tunnel)",
    )?;
    let host = rest.trim_end_matches('/').to_string();
    if host.is_empty() || host.contains('/') {
        return Err("IOTADB_MEMORY_URL must be http://host:port".into());
    }
    if !is_loopback_host(&host) {
        return Err(format!(
            "IOTADB_MEMORY_URL host `{host}` is not loopback: the bearer key would cross the network in cleartext; point it at the loopback end of a tunnel"
        ));
    }
    let addr = if host
        .rsplit_once(':')
        .is_some_and(|(_, p)| p.parse::<u16>().is_ok())
    {
        host.clone()
    } else {
        format!("{host}:80")
    };
    let key_file = std::env::var("IOTADB_MEMORY_KEY_FILE")
        .ok()
        .filter(|p| !p.is_empty())
        .ok_or("IOTADB_MEMORY_KEY_FILE is not set: it must name a 0600 file holding the memory instance's key")?;
    Ok(Target {
        addr,
        host,
        key_file,
    })
}

fn decode_chunked(mut body: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    while let Some(nl) = body.windows(2).position(|w| w == b"\r\n") {
        let size = usize::from_str_radix(
            String::from_utf8_lossy(&body[..nl])
                .split(';')
                .next()
                .unwrap_or("")
                .trim(),
            16,
        )
        .unwrap_or(0);
        if size == 0 || body.len() < nl + 2 + size {
            break;
        }
        out.extend_from_slice(&body[nl + 2..nl + 2 + size]);
        body = &body[(nl + 2 + size + 2).min(body.len())..];
    }
    out
}

/// The key, from a file that group and other cannot read. The errors name the path and never the contents.
fn read_key(path: &str) -> Result<String, String> {
    let meta =
        std::fs::metadata(path).map_err(|e| format!("cannot read the key file {path}: {e}"))?;
    if !meta.is_file() {
        return Err(format!("the key file {path} is not a regular file"));
    }
    if meta.permissions().mode() & 0o077 != 0 {
        return Err(format!(
            "the key file {path} is readable by group or other: chmod 600 it before use"
        ));
    }
    let key = std::fs::read_to_string(path)
        .map_err(|e| format!("cannot read the key file {path}: {e}"))?;
    let key = key.trim();
    if key.is_empty() {
        return Err(format!("the key file {path} is empty"));
    }
    Ok(key.to_string())
}

/// One HTTP/1.1 request under one wall-clock deadline (`total`), `Connection: close`: the body ends at EOF unless chunked.
/// Returns the status, the body and whether the response hit [`RESPONSE_CAP`].
fn request_within(
    t: &Target,
    method: &str,
    path: &str,
    body: &str,
    total: Duration,
) -> Result<(u16, String, bool), String> {
    let started = Instant::now();
    let left = || {
        total
            .checked_sub(started.elapsed())
            .filter(|d| !d.is_zero())
            .ok_or_else(|| format!("timed out after {} s", total.as_secs_f32()))
    };
    let key = read_key(&t.key_file)?;
    let addr = t
        .addr
        .to_socket_addrs()
        .map_err(|e| format!("cannot resolve {}: {e}", t.addr))?
        .next()
        .ok_or("no address")?;
    if !addr.ip().is_loopback() {
        return Err(format!(
            "{} resolves to a non-loopback address: refusing to send the key in cleartext",
            t.addr
        ));
    }
    let mut s = TcpStream::connect_timeout(&addr, left()?.min(Duration::from_secs(5)))
        .map_err(|e| format!("cannot reach the memory instance at {}: {e}", t.addr))?;
    s.set_write_timeout(Some(left()?)).ok();
    let head = format!(
        "{method} {path} HTTP/1.1\r\nHost: {}\r\nAuthorization: Bearer {key}\r\nContent-Type: application/x-ndjson\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        t.host,
        body.len()
    );
    s.write_all(head.as_bytes())
        .and_then(|()| s.write_all(body.as_bytes()))
        .map_err(|e| format!("write: {e}"))?;
    let mut raw: Vec<u8> = Vec::new();
    let mut buf = [0u8; 8192];
    let mut capped = false;
    loop {
        s.set_read_timeout(Some(left()?)).ok();
        match s.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => {
                raw.extend_from_slice(&buf[..n]);
                if raw.len() >= RESPONSE_CAP {
                    capped = true;
                    break;
                }
            }
            Err(e)
                if matches!(
                    e.kind(),
                    std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                ) =>
            {
                return Err(format!("timed out after {} s", total.as_secs_f32()))
            }
            Err(e) => return Err(format!("read: {e}")),
        }
    }
    let split = raw
        .windows(4)
        .position(|w| w == b"\r\n\r\n")
        .ok_or("malformed HTTP reply")?;
    let head = String::from_utf8_lossy(&raw[..split]).to_ascii_lowercase();
    let status: u16 = head
        .split_whitespace()
        .nth(1)
        .and_then(|c| c.parse().ok())
        .ok_or("malformed status line")?;
    let payload = &raw[split + 4..];
    let bytes = if head.contains("transfer-encoding: chunked") {
        decode_chunked(payload)
    } else {
        payload.to_vec()
    };
    Ok((status, String::from_utf8_lossy(&bytes).into_owned(), capped))
}

fn request(
    t: &Target,
    method: &str,
    path: &str,
    body: &str,
) -> Result<(u16, String, bool), String> {
    request_within(t, method, path, body, TOTAL_DEADLINE)
}

fn refused(status: u16, body: &str) -> String {
    match status {
        401 | 403 => format!("the memory instance refused the key ({status}); the key file must hold a current key of that instance"),
        _ => format!("the memory instance answered {status}: {}", body.lines().next().unwrap_or("").chars().take(200).collect::<String>()),
    }
}

fn pct(s: &str) -> String {
    s.bytes()
        .map(|b| {
            if b.is_ascii_alphanumeric() || b"-._~".contains(&b) {
                (b as char).to_string()
            } else {
                format!("%{b:02X}")
            }
        })
        .collect()
}

fn text_arg<'a>(args: &'a Value, key: &str, max: usize) -> Result<Option<&'a str>, String> {
    match args.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(s)) if s.len() <= max => Ok(Some(s)),
        Some(Value::String(_)) => Err(format!("`{key}` is longer than {max} bytes")),
        Some(_) => Err(format!("`{key}` must be a string")),
    }
}

fn record(args: &Value) -> Result<Value, String> {
    let text = text_arg(args, "text", MAX_TEXT)?
        .filter(|t| !t.trim().is_empty())
        .ok_or("`text` is required")?;
    let scope = text_arg(args, "scope", MAX_SCOPE)?
        .filter(|s| !s.is_empty())
        .unwrap_or("global");
    let source = text_arg(args, "source", MAX_SOURCE)?;
    let ts = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let id = memory_id(scope, text);
    let payload = json!({"scope": scope, "source": source, "ts": ts, "text": text}).to_string();
    let line = format!("{}\n", json!({"id": id, "text": text, "payload": payload}));
    let t = target()?;
    let (status, body, _) = request(&t, "POST", &format!("/{TABLE}/posting/ingest"), &line)?;
    if status != 200 {
        return Err(refused(status, &body));
    }
    Ok(json!({"id": id, "scope": scope, "durable": true}))
}

fn recall(args: &Value) -> Result<Value, String> {
    let query = text_arg(args, "query", MAX_QUERY)?
        .filter(|q| !q.trim().is_empty())
        .ok_or("`query` is required")?;
    let scope = text_arg(args, "scope", MAX_SCOPE)?;
    let limit = args
        .get("limit")
        .and_then(Value::as_u64)
        .unwrap_or(8)
        .clamp(1, MAX_LIMIT) as usize;
    // Scope is a post-filter on the face's answer, so a scoped recall asks for everything the face will give (its cap) and an
    // unscoped one needs no more than a few candidates per wanted hit.
    let k = if scope.is_some() {
        FACE_MAX_K
    } else {
        limit as u64 * 4
    };
    let t = target()?;
    let (status, body, capped) = request(
        &t,
        "GET",
        &format!("/{TABLE}/bm25?q={}&k={k}&mode=or", pct(query)),
        "",
    )?;
    if status == 404 {
        return Ok(json!({"memories": [], "truncated": false}));
    }
    if status != 200 {
        return Err(refused(status, &body));
    }
    let (mut hits, mut used, mut truncated) = (Vec::new(), 0usize, false);
    let (mut scanned, mut matched) = (0usize, 0usize);
    for line in body.lines().filter(|l| !l.trim().is_empty()) {
        let Ok(row) = serde_json::from_str::<Value>(line) else {
            continue;
        };
        let Some(p) = row["payload"]
            .as_str()
            .and_then(|p| serde_json::from_str::<Value>(p).ok())
        else {
            continue;
        };
        scanned += 1;
        if scope.is_some_and(|s| p["scope"].as_str() != Some(s)) {
            continue;
        }
        matched += 1;
        if hits.len() >= limit || truncated {
            continue;
        }
        let text: String = p["text"]
            .as_str()
            .unwrap_or("")
            .chars()
            .take(HIT_TEXT)
            .collect();
        let hit = json!({"id": row["id"], "score": row["score"], "scope": p["scope"], "source": p["source"], "ts": p["ts"], "text": text});
        let size = hit.to_string().len();
        if used + size > REPLY_CAP {
            truncated = true;
            continue;
        }
        used += size;
        hits.push(hit);
    }
    let mut reply = json!({"memories": hits, "truncated": truncated});
    if let Some(s) = scope {
        if matched < limit {
            let seen = if scanned as u64 >= FACE_MAX_K || capped {
                format!("{matched} of the top {scanned} matches of this query were in scope `{s}`; scope filters only the top {FACE_MAX_K}, so a lower-ranked match in this scope is not shown")
            } else {
                format!("all {scanned} matches of this query were seen and {matched} were in scope `{s}`")
            };
            reply["note"] = json!(seen);
        }
    }
    Ok(reply)
}

fn forget(args: &Value) -> Result<Value, String> {
    let text = text_arg(args, "text", MAX_TEXT)?.filter(|t| !t.trim().is_empty());
    let scope = text_arg(args, "scope", MAX_SCOPE)?.filter(|s| !s.is_empty());
    let id_arg = args
        .get("id")
        .map(|v| v.as_u64().ok_or("`id` must be a non-negative integer"))
        .transpose()?;
    let (id, scope) = match (text, id_arg) {
        (Some(text), None) => {
            let scope = scope.unwrap_or("global");
            (memory_id(scope, text), scope)
        }
        (None, Some(id)) => (id, scope.ok_or("forgetting by `id` needs `scope` (it is echoed in the reply); prefer {text, scope}")?),
        (Some(_), Some(_)) => return Err("give either `text` (with `scope`) or `id` (with `scope`), not both".into()),
        (None, None) => return Err("`text` (with optional `scope`) or `id` (with `scope`) is required".into()),
    };
    let t = target()?;
    let (status, body, _) = request(
        &t,
        "POST",
        &format!("/{TABLE}/posting/delete"),
        &format!("{}\n", json!({"id": id})),
    )?;
    match status {
        200 => {
            let deleted = serde_json::from_str::<Value>(body.trim())
                .ok()
                .and_then(|v| v["deleted"].as_u64())
                .unwrap_or(0);
            Ok(json!({"id": id, "scope": scope, "forgotten": deleted > 0, "final": true}))
        }
        404 => Ok(json!({"id": id, "scope": scope, "forgotten": false, "final": true})),
        _ => Err(refused(status, &body)),
    }
}

/// Run one memory tool. `Err` is a tool that ran and refused: a message the model should read.
#[must_use]
pub fn call(name: &str, args: &Value) -> ToolResult {
    let out = match name {
        "memory_record" => record(args),
        "memory_recall" => recall(args),
        "memory_forget" => forget(args),
        other => Err(format!("unknown memory tool `{other}`")),
    };
    match out {
        Ok(v) => ToolResult::text(serde_json::to_string_pretty(&v).unwrap_or_default())
            .with_structured(v),
        Err(e) => ToolResult::error(e),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufRead, BufReader};
    use std::net::TcpListener;
    use std::sync::Mutex;

    /// The tests set process environment; serialise them.
    static ENV: Mutex<()> = Mutex::new(());

    /// A scripted HTTP server: answers each connection with the next reply and returns what every request looked like.
    fn serve(replies: Vec<(u16, String)>) -> (String, std::thread::JoinHandle<Vec<String>>) {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", l.local_addr().unwrap());
        let h = std::thread::spawn(move || {
            let mut seen = Vec::new();
            for (status, body) in replies {
                let (s, _) = l.accept().unwrap();
                let mut r = BufReader::new(s.try_clone().unwrap());
                let mut head = String::new();
                let mut len = 0usize;
                loop {
                    let mut line = String::new();
                    r.read_line(&mut line).unwrap();
                    if line == "\r\n" || line.is_empty() {
                        break;
                    }
                    if let Some(v) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                        len = v.trim().parse().unwrap_or(0);
                    }
                    head.push_str(&line);
                }
                let mut b = vec![0u8; len];
                r.read_exact(&mut b).unwrap();
                head.push_str(&String::from_utf8_lossy(&b));
                seen.push(head);
                let mut w = s;
                write!(
                    w,
                    "HTTP/1.1 {status} X\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                )
                .unwrap();
            }
            seen
        });
        (url, h)
    }

    fn with_env<R>(url: &str, key: &std::path::Path, f: impl FnOnce() -> R) -> R {
        let _g = ENV.lock().unwrap_or_else(|e| e.into_inner());
        std::env::set_var("IOTADB_MEMORY_URL", url);
        std::env::set_var("IOTADB_MEMORY_KEY_FILE", key);
        f()
    }

    fn key_file_mode(tag: &str, mode: u32) -> std::path::PathBuf {
        let p = std::env::temp_dir().join(format!("telos-mem-test-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_file(&p);
        std::fs::write(&p, "SECRET-KEY-VALUE\n").unwrap();
        std::fs::set_permissions(&p, std::fs::Permissions::from_mode(mode)).unwrap();
        p
    }

    fn key_file(tag: &str) -> std::path::PathBuf {
        key_file_mode(tag, 0o600)
    }

    fn text_of(r: &ToolResult) -> String {
        format!(
            "{{\"isError\":{},\"content\":{},\"structured\":{}}}",
            r.is_error,
            Value::Array(r.content.clone()),
            r.structured.clone().unwrap_or(Value::Null)
        )
    }

    #[test]
    fn ids_are_stable_scoped_and_json_safe() {
        assert_eq!(memory_id("global", "a fact"), memory_id("global", "a fact"));
        assert_ne!(memory_id("global", "a fact"), memory_id("repo", "a fact"));
        assert!(memory_id("global", "a fact") < (1u64 << 53));
        // Pinned against `iotadb`'s memory-migrate (the same function over the same bytes), so migrated and live ids agree.
        assert_eq!(memory_id("global", "a fact"), 5_360_928_627_262_043);
        assert_eq!(memory_id("repo", "a fact"), 502_882_347_107_593);
    }

    #[test]
    fn record_sends_the_key_as_a_bearer_and_never_echoes_it() {
        let (url, h) = serve(vec![(
            200,
            "{\"table\":\"memory\",\"docs\":1,\"upserted\":1}\n".into(),
        )]);
        let key = key_file("rec");
        let r = with_env(&url, &key, || {
            call(
                "memory_record",
                &json!({"text": "billing uses OpenMeter", "source": "pr-1"}),
            )
        });
        let seen = h.join().unwrap();
        assert!(
            seen[0].starts_with("POST /memory/posting/ingest HTTP/1.1"),
            "{}",
            seen[0]
        );
        assert!(seen[0].contains("Authorization: Bearer SECRET-KEY-VALUE"));
        assert!(seen[0].contains(&format!(
            "\"id\":{}",
            memory_id("global", "billing uses OpenMeter")
        )));
        let out = text_of(&r);
        assert!(out.contains("durable"), "{out}");
        assert!(
            !out.contains("SECRET-KEY-VALUE"),
            "the key must not appear in a reply"
        );
        let _ = std::fs::remove_file(key);
    }

    fn mk(id: u64, scope: &str, text: &str) -> String {
        let payload = json!({"scope": scope, "source": null, "ts": 1, "text": text}).to_string();
        format!("{}\n", json!({"id": id, "score": 1.5, "payload": payload}))
    }

    #[test]
    fn recall_without_a_scope_asks_for_four_per_hit_caps_the_reply_and_cuts_long_text() {
        let long = "x".repeat(5000);
        let body = format!(
            "{}{}{}",
            mk(1, "a", "alpha fact"),
            mk(2, "b", "beta fact"),
            mk(3, "a", &long)
        );
        let (url, h) = serve(vec![(200, body)]);
        let key = key_file("rcl");
        let r = with_env(&url, &key, || {
            call(
                "memory_recall",
                &json!({"query": "fact & more", "limit": 5}),
            )
        });
        let seen = h.join().unwrap();
        assert!(
            seen[0].starts_with("GET /memory/bm25?q=fact%20%26%20more&k=20&mode=or"),
            "{}",
            seen[0]
        );
        let out = text_of(&r);
        assert!(
            out.contains("alpha fact") && out.contains("beta fact"),
            "{out}"
        );
        assert!(
            out.matches('x').count() <= 2 * (HIT_TEXT + 64),
            "long text is cut (it appears in both content and structuredContent)"
        );
        assert!(
            !out.contains("\"note\""),
            "an unscoped recall has no scope note"
        );
        let _ = std::fs::remove_file(key);
    }

    #[test]
    fn a_scoped_recall_asks_for_the_faces_maximum_and_finds_scope_a_below_200_of_scope_b() {
        // 200 scope-B hits outrank 12 scope-A hits: the old 4*limit window (80) would have returned nothing for A.
        let mut body = String::new();
        for i in 0..200u64 {
            body.push_str(&mk(i, "B", &format!("topic b{i}")));
        }
        for i in 0..12u64 {
            body.push_str(&mk(1000 + i, "A", &format!("topic a{i}")));
        }
        let (url, h) = serve(vec![(200, body)]);
        let key = key_file("scoped");
        let r = with_env(&url, &key, || {
            call(
                "memory_recall",
                &json!({"query": "topic", "scope": "A", "limit": 20}),
            )
        });
        let seen = h.join().unwrap();
        assert!(
            seen[0].starts_with("GET /memory/bm25?q=topic&k=1000&mode=or"),
            "{}",
            seen[0]
        );
        let v = r.structured.clone().unwrap();
        assert_eq!(v["memories"].as_array().unwrap().len(), 12, "{v}");
        assert!(v["memories"]
            .as_array()
            .unwrap()
            .iter()
            .all(|m| m["scope"] == "A"));
        let note = v["note"]
            .as_str()
            .expect("fewer than `limit` hits because of the filter: the reply says so");
        assert!(
            note.contains("212") && note.contains("12") && note.contains("`A`"),
            "{note}"
        );
        let _ = std::fs::remove_file(key);
    }

    #[test]
    fn a_full_window_note_names_the_top_1000() {
        let mut body = String::new();
        for i in 0..1000u64 {
            body.push_str(&mk(i, "B", &format!("t{i}")));
        }
        let (url, h) = serve(vec![(200, body)]);
        let key = key_file("scoped1000");
        let r = with_env(&url, &key, || {
            call("memory_recall", &json!({"query": "t", "scope": "A"}))
        });
        h.join().unwrap();
        let v = r.structured.clone().unwrap();
        assert!(v["memories"].as_array().unwrap().is_empty());
        assert!(
            v["note"].as_str().unwrap().contains("0 of the top 1000"),
            "{v}"
        );
        let _ = std::fs::remove_file(key);
    }

    #[test]
    fn forget_by_text_recomputes_the_id_in_the_named_scope() {
        let (url, h) = serve(vec![(
            200,
            "{\"table\":\"memory\",\"deleted\":1,\"docs\":0}\n".into(),
        )]);
        let key = key_file("fgt-text");
        let r = with_env(&url, &key, || {
            call("memory_forget", &json!({"text": "a fact", "scope": "repo"}))
        });
        let seen = h.join().unwrap();
        assert!(
            seen[0].contains(&format!("{{\"id\":{}}}", memory_id("repo", "a fact"))),
            "{}",
            seen[0]
        );
        let v = r.structured.clone().unwrap();
        assert_eq!(
            (
                v["forgotten"].as_bool(),
                v["scope"].as_str(),
                v["final"].as_bool()
            ),
            (Some(true), Some("repo"), Some(true))
        );
        let _ = std::fs::remove_file(key);
    }

    #[test]
    fn forget_by_id_needs_a_scope_and_echoes_it_and_the_two_forms_do_not_mix() {
        let key = key_file("fgt-id");
        let r = with_env("http://127.0.0.1:1", &key, || {
            call("memory_forget", &json!({"id": 7}))
        });
        assert!(text_of(&r).contains("needs `scope`"), "{}", text_of(&r));
        let r = with_env("http://127.0.0.1:1", &key, || {
            call("memory_forget", &json!({"id": 7, "text": "x"}))
        });
        assert!(text_of(&r).contains("not both"));
        let r = with_env("http://127.0.0.1:1", &key, || {
            call("memory_forget", &json!({}))
        });
        assert!(text_of(&r).contains("is required"));
        let (url, h) = serve(vec![(
            200,
            "{\"table\":\"memory\",\"deleted\":0,\"docs\":0}\n".into(),
        )]);
        let r = with_env(&url, &key, || {
            call("memory_forget", &json!({"id": 8, "scope": "s"}))
        });
        h.join().unwrap();
        let v = r.structured.clone().unwrap();
        assert_eq!(
            (
                v["forgotten"].as_bool(),
                v["scope"].as_str(),
                v["id"].as_u64()
            ),
            (Some(false), Some("s"), Some(8))
        );
        let _ = std::fs::remove_file(key);
    }

    #[test]
    fn a_refused_key_and_oversize_arguments_are_tool_errors() {
        let (url, h) = serve(vec![(401, "{\"error\":\"unauthorized\"}".into())]);
        let key = key_file("ref");
        let r = with_env(&url, &key, || call("memory_recall", &json!({"query": "x"})));
        h.join().unwrap();
        let out = text_of(&r);
        assert!(
            out.contains("isError") && out.contains("refused the key"),
            "{out}"
        );
        // Oversize arguments are refused before any connection is attempted (the URL points nowhere).
        let big = "y".repeat(MAX_TEXT + 1);
        let r = with_env("http://127.0.0.1:1", &key, || {
            call("memory_record", &json!({"text": big}))
        });
        assert!(text_of(&r).contains("longer than"), "{}", text_of(&r));
        let r = with_env("http://127.0.0.1:1", &key, || {
            call(
                "memory_recall",
                &json!({"query": "q".repeat(MAX_QUERY + 1)}),
            )
        });
        assert!(text_of(&r).contains("longer than"));
        let _ = std::fs::remove_file(key);
    }

    #[test]
    fn a_missing_key_file_variable_is_named() {
        let _g = ENV.lock().unwrap_or_else(|e| e.into_inner());
        std::env::remove_var("IOTADB_MEMORY_KEY_FILE");
        std::env::set_var("IOTADB_MEMORY_URL", "http://127.0.0.1:1");
        let r = call("memory_forget", &json!({"text": "x"}));
        assert!(
            text_of(&r).contains("IOTADB_MEMORY_KEY_FILE"),
            "{}",
            text_of(&r)
        );
    }

    #[test]
    fn the_three_specs_state_the_limits() {
        let specs = specs();
        let names: Vec<String> = specs.iter().map(|t| t.name.clone()).collect();
        assert_eq!(names, ["memory_record", "memory_recall", "memory_forget"]);
        let all: String = specs.iter().map(|t| format!("{t:?}")).collect();
        assert!(
            all.contains("not an access boundary")
                && all.contains("FINAL")
                && all.contains("overwrites"),
            "the descriptions state the limits"
        );
    }

    #[test]
    fn a_non_loopback_host_and_https_are_refused_before_any_connection_or_key_read() {
        let key = key_file("loop");
        for url in [
            "http://198.18.0.18:18081",
            "http://example.com:18081",
            "http://198.18.3.5",
            "http://0.0.0.0:18081",
        ] {
            let r = with_env(url, &key, || call("memory_recall", &json!({"query": "x"})));
            let out = text_of(&r);
            assert!(
                out.contains("isError") && out.contains("not loopback"),
                "{url}: {out}"
            );
            assert!(!out.contains("SECRET-KEY-VALUE"));
        }
        let r = with_env("https://127.0.0.1:18081", &key, || {
            call("memory_recall", &json!({"query": "x"}))
        });
        assert!(text_of(&r).contains("plain HTTP only"), "{}", text_of(&r));
        for ok in [
            "127.0.0.1:18081",
            "localhost:18081",
            "[::1]:18081",
            "127.1.2.3:18081",
        ] {
            assert!(is_loopback_host(ok), "{ok}");
        }
        for bad in [
            "198.18.4.1:1",
            "example.com",
            "0.0.0.0:80",
            "[2001:db8::1]:80",
        ] {
            assert!(!is_loopback_host(bad), "{bad}");
        }
        let _ = std::fs::remove_file(key);
    }

    #[test]
    fn a_key_file_readable_by_group_or_other_is_refused_naming_only_the_path() {
        for mode in [0o640, 0o604, 0o644, 0o660, 0o666] {
            let key = key_file_mode(&format!("mode{mode:o}"), mode);
            let r = with_env("http://127.0.0.1:1", &key, || {
                call("memory_recall", &json!({"query": "x"}))
            });
            let out = text_of(&r);
            assert!(
                out.contains("readable by group or other") && out.contains(key.to_str().unwrap()),
                "{mode:o}: {out}"
            );
            assert!(
                !out.contains("SECRET-KEY-VALUE"),
                "{mode:o}: the contents must not leak"
            );
            let _ = std::fs::remove_file(key);
        }
        let ok = key_file_mode("mode600", 0o600);
        assert_eq!(read_key(ok.to_str().unwrap()).unwrap(), "SECRET-KEY-VALUE");
        let ok400 = key_file_mode("mode400", 0o400);
        assert!(read_key(ok400.to_str().unwrap()).is_ok());
        let _ = std::fs::remove_file(ok);
        let _ = std::fs::remove_file(ok400);
    }

    #[test]
    fn one_total_deadline_covers_a_server_that_dribbles_bytes() {
        // The server sends a valid status line, then one body byte every 150 ms for far longer than the budget: a per-read
        // timeout would never fire; the total deadline must.
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = l.local_addr().unwrap();
        let h = std::thread::spawn(move || {
            let (mut s, _) = l.accept().unwrap();
            let mut buf = [0u8; 4096];
            let _ = s.read(&mut buf);
            let _ = s.write_all(b"HTTP/1.1 200 OK\r\nConnection: close\r\n\r\n");
            for _ in 0..200 {
                if s.write_all(b"x").is_err() {
                    break;
                }
                std::thread::sleep(Duration::from_millis(150));
            }
        });
        let key = key_file("dribble");
        let t = Target {
            addr: addr.to_string(),
            host: addr.to_string(),
            key_file: key.to_string_lossy().into_owned(),
        };
        let started = Instant::now();
        let r = request_within(
            &t,
            "GET",
            "/memory/bm25?q=x&k=1",
            "",
            Duration::from_millis(900),
        );
        let took = started.elapsed();
        assert!(r.as_ref().is_err_and(|e| e.contains("timed out")), "{r:?}");
        assert!(
            took < Duration::from_millis(2500),
            "gave up after {took:?}, not after the budget"
        );
        drop(h);
        let _ = std::fs::remove_file(key);
    }
}
