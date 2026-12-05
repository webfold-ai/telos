//! `memory_record`, `memory_recall`, `memory_forget`: the memory tools as a thin client of a DEDICATED iotaDB instance
//! (Orca item 192). Nothing is loaded at start and nothing is cached: one request, one reply, at most 200 hits held.
//! The data lives in the `memory` table of that instance's durable posting face (`POST /memory/posting/ingest`,
//! `POST /memory/posting/delete`, `GET /memory/bm25`); recall is BM25 keyword search.
//!
//! Environment: `IOTADB_MEMORY_URL` (default `http://127.0.0.1:18081`, plain HTTP, meant for the loopback end of a tunnel)
//! and `IOTADB_MEMORY_KEY_FILE` (REQUIRED: the path of a 0600 file holding a kleis key; the file is read per call, the key is
//! sent as a bearer token and is never logged, echoed or stored in a reply).
//!
//! The id of a memory is the first 8 bytes of SHA-256(scope, NUL, text), big-endian, masked to 53 bits, so recording the same
//! text in the same scope twice is one document, and `iotadb`'s `memory-migrate` produces the same ids for migrated data.

use conduit_mcp::{Tool, ToolResult};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::io::{Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::time::Duration;

const TABLE: &str = "memory";
const MAX_TEXT: usize = 8 * 1024;
const MAX_QUERY: usize = 512;
const MAX_SOURCE: usize = 256;
const MAX_SCOPE: usize = 128;
const MAX_LIMIT: u64 = 20;
const FETCH_CAP: u64 = 200;
const HIT_TEXT: usize = 2 * 1024;
const REPLY_CAP: usize = 32 * 1024;
const RESPONSE_CAP: u64 = 4 * 1024 * 1024;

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
            "description": "Store one durable memory in the shared iotaDB memory instance. The same text in the same scope is one memory (an exact repeat changes nothing). The reply says durable only after the server has fsynced it; a failure is an error and nothing is stored.",
            "inputSchema": {"type": "object", "properties": {
                "text": {"type": "string", "maxLength": MAX_TEXT, "description": "The memory, self-contained, one fact."},
                "scope": {"type": "string", "maxLength": MAX_SCOPE, "description": "Project or repo it belongs to. Default global."},
                "source": {"type": "string", "maxLength": MAX_SOURCE, "description": "Where it came from: commit, PR URL, task id."}
            }, "required": ["text"]}
        }),
        json!({
            "name": "memory_recall",
            "description": "Recall memories by keyword (BM25 over the stored text). Returns at most `limit` hits, best first, each with id, score, scope, source and text (cut at 2 KiB); the whole reply is capped at 32 KiB.",
            "inputSchema": {"type": "object", "properties": {
                "query": {"type": "string", "maxLength": MAX_QUERY},
                "scope": {"type": "string", "maxLength": MAX_SCOPE, "description": "Only memories of this scope."},
                "limit": {"type": "integer", "minimum": 1, "maximum": MAX_LIMIT, "description": "Default 8."}
            }, "required": ["query"]}
        }),
        json!({
            "name": "memory_forget",
            "description": "Delete one memory by id (the id memory_record and memory_recall return). The delete is durable before the reply.",
            "inputSchema": {"type": "object", "properties": {"id": {"type": "integer", "minimum": 0}}, "required": ["id"]}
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

fn target() -> Result<Target, String> {
    let url =
        std::env::var("IOTADB_MEMORY_URL").unwrap_or_else(|_| "http://127.0.0.1:18081".into());
    let rest = url.strip_prefix("http://").ok_or("IOTADB_MEMORY_URL must be an http:// URL (this client speaks plain HTTP; use the loopback end of the tunnel)")?;
    let host = rest.trim_end_matches('/').to_string();
    if host.is_empty() || host.contains('/') {
        return Err("IOTADB_MEMORY_URL must be http://host:port".into());
    }
    let addr = if host.contains(':') {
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

/// One HTTP/1.1 request; `Connection: close`, so the body ends at EOF unless the server chunks it.
fn request(t: &Target, method: &str, path: &str, body: &str) -> Result<(u16, String), String> {
    let key = std::fs::read_to_string(&t.key_file)
        .map_err(|e| format!("cannot read the key file {}: {e}", t.key_file))?;
    let key = key.trim();
    if key.is_empty() {
        return Err(format!("the key file {} is empty", t.key_file));
    }
    let addr = t
        .addr
        .to_socket_addrs()
        .map_err(|e| format!("cannot resolve {}: {e}", t.addr))?
        .next()
        .ok_or("no address")?;
    let mut s = TcpStream::connect_timeout(&addr, Duration::from_secs(5))
        .map_err(|e| format!("cannot reach the memory instance at {}: {e}", t.addr))?;
    s.set_read_timeout(Some(Duration::from_secs(15))).ok();
    s.set_write_timeout(Some(Duration::from_secs(15))).ok();
    let head = format!(
        "{method} {path} HTTP/1.1\r\nHost: {}\r\nAuthorization: Bearer {key}\r\nContent-Type: application/x-ndjson\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        t.host,
        body.len()
    );
    s.write_all(head.as_bytes())
        .and_then(|()| s.write_all(body.as_bytes()))
        .map_err(|e| format!("write: {e}"))?;
    let mut raw = Vec::new();
    s.take(RESPONSE_CAP)
        .read_to_end(&mut raw)
        .map_err(|e| format!("read: {e}"))?;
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
    Ok((status, String::from_utf8_lossy(&bytes).into_owned()))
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
    let (status, body) = request(&t, "POST", &format!("/{TABLE}/posting/ingest"), &line)?;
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
    let k = (limit as u64 * 4).min(FETCH_CAP);
    let t = target()?;
    let (status, body) = request(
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
        if scope.is_some_and(|s| p["scope"].as_str() != Some(s)) {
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
            break;
        }
        used += size;
        hits.push(hit);
        if hits.len() >= limit {
            break;
        }
    }
    Ok(json!({"memories": hits, "truncated": truncated}))
}

fn forget(args: &Value) -> Result<Value, String> {
    let id = args
        .get("id")
        .and_then(Value::as_u64)
        .ok_or("`id` (a non-negative integer) is required")?;
    let t = target()?;
    let (status, body) = request(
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
            Ok(json!({"id": id, "forgotten": deleted > 0}))
        }
        404 => Ok(json!({"id": id, "forgotten": false})),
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

    fn key_file(tag: &str) -> std::path::PathBuf {
        let p = std::env::temp_dir().join(format!("telos-mem-test-{tag}-{}", std::process::id()));
        std::fs::write(&p, "SECRET-KEY-VALUE\n").unwrap();
        p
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

    #[test]
    fn recall_filters_by_scope_caps_the_reply_and_cuts_long_text() {
        let long = "x".repeat(5000);
        let mk = |id: u64, scope: &str, text: &str| {
            let payload =
                json!({"scope": scope, "source": null, "ts": 1, "text": text}).to_string();
            format!("{}\n", json!({"id": id, "score": 1.5, "payload": payload}))
        };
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
                &json!({"query": "fact & more", "scope": "a", "limit": 5}),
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
            out.contains("alpha fact") && !out.contains("beta fact"),
            "{out}"
        );
        assert!(
            out.matches('x').count() <= 2 * (HIT_TEXT + 64),
            "long text is cut (it appears in both content and structuredContent)"
        );
        let _ = std::fs::remove_file(key);
    }

    #[test]
    fn forget_reports_whether_anything_was_deleted() {
        let (url, h) = serve(vec![
            (
                200,
                "{\"table\":\"memory\",\"deleted\":1,\"docs\":0}\n".into(),
            ),
            (
                200,
                "{\"table\":\"memory\",\"deleted\":0,\"docs\":0}\n".into(),
            ),
        ]);
        let key = key_file("fgt");
        let (a, b) = with_env(&url, &key, || {
            (
                call("memory_forget", &json!({"id": 7})),
                call("memory_forget", &json!({"id": 8})),
            )
        });
        h.join().unwrap();
        assert!(text_of(&a).contains("true"), "{}", text_of(&a));
        assert!(text_of(&b).contains("false"), "{}", text_of(&b));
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
        let r = call("memory_forget", &json!({"id": 1}));
        assert!(
            text_of(&r).contains("IOTADB_MEMORY_KEY_FILE"),
            "{}",
            text_of(&r)
        );
    }

    #[test]
    fn the_three_specs_are_listed() {
        let names: Vec<String> = specs().iter().map(|t| t.name.clone()).collect();
        assert_eq!(names, ["memory_record", "memory_recall", "memory_forget"]);
    }
}
