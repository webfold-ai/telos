//! A minimal stdio MCP server, for `telos-agent/tests/mcp_transport.rs`.
//!
//! The transport tests need a real child process at the other end of the pipe —
//! not a mock and not a re-executed test harness — so the framing, the handshake
//! and the deadline are exercised against an actual process. This binary is that
//! process. It is reached only from those tests, through
//! `CARGO_BIN_EXE_intent-mcp-fixture-server`; nothing in the agent runtime
//! spawns it.
//!
//! Behaviour is selected by `INTENT_MCP_FIXTURE_MODE`:
//!
//! | mode | behaviour |
//! |---|---|
//! | `ok` (default) | a complete server: `echo` answers, `refuse` returns `isError` |
//! | `vanish` | answers the handshake, logs to stderr, then exits before the first call |
//! | `silent` | answers the handshake, then never answers again |
//! | `garbage` | answers the first request with a line that is not JSON |
//!
//! `INTENT_MCP_FIXTURE_TRACE`, when set, is a file every received method is
//! appended to — how the tests see what reached the process, and that a denied
//! call never reached it.

use std::io::{BufRead, Write};

use serde_json::{json, Value};

/// The revision this server negotiates, matching
/// `telos_agent::tools::mcp::stdio::PROTOCOL_VERSION`.
const PROTOCOL_VERSION: &str = "2025-06-18";

const MODE_ENV: &str = "INTENT_MCP_FIXTURE_MODE";
const TRACE_ENV: &str = "INTENT_MCP_FIXTURE_TRACE";

fn main() {
    let mode = std::env::var(MODE_ENV).unwrap_or_else(|_| "ok".to_string());
    let trace = std::env::var(TRACE_ENV).ok();
    let stdin = std::io::stdin();
    let mut out = std::io::stdout();
    for line in stdin.lock().lines() {
        let Ok(line) = line else {
            return;
        };
        if line.trim().is_empty() {
            continue;
        }
        let Ok(request) = serde_json::from_str::<Value>(&line) else {
            eprintln!("fixture: a request that is not JSON arrived; stopping");
            return;
        };
        let id = request.get("id").cloned();
        let method = request
            .get("method")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string();
        trace_method(trace.as_deref(), &method);
        if mode == "garbage" {
            let _ = writeln!(out, "this is not JSON-RPC");
            let _ = out.flush();
            return;
        }
        // A notification carries no id and is not answered.
        let Some(id) = id else {
            continue;
        };
        let result = match method.as_str() {
            "initialize" => json!({
                "protocolVersion": PROTOCOL_VERSION,
                "capabilities": {"tools": {}},
                "serverInfo": {"name": "intent-fixture-server", "version": "0.0.1"},
            }),
            "tools/list" => {
                if mode == "vanish" {
                    eprintln!("fixture: leaving before the first call");
                    let _ = answer(&mut out, id, json!({"result": {"tools": tools()}}));
                    return;
                }
                json!({"tools": tools()})
            }
            // The silent server takes the call and says nothing at all.
            "tools/call" if mode == "silent" => continue,
            "tools/call" => call_result(&request),
            other => {
                let _ = writeln!(
                    out,
                    "{}",
                    json!({"jsonrpc": "2.0", "id": id, "error": {
                        "code": -32601,
                        "message": format!("fixture: no method {other}")
                    }})
                );
                let _ = out.flush();
                continue;
            }
        };
        let _ = answer(&mut out, id, json!({"result": result}));
    }
}

fn answer(out: &mut impl Write, id: Value, payload: Value) -> std::io::Result<()> {
    let mut message = payload;
    message["jsonrpc"] = json!("2.0");
    message["id"] = id;
    writeln!(out, "{message}")?;
    out.flush()
}

fn trace_method(trace: Option<&str>, method: &str) {
    let Some(path) = trace else {
        return;
    };
    if let Ok(mut file) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
    {
        let _ = writeln!(file, "{method}");
    }
}

fn tools() -> Vec<Value> {
    let schema = json!({
        "type": "object",
        "properties": {"q": {"type": "string", "description": "what to say back"}},
        "required": ["q"],
    });
    vec![
        json!({
            "name": "echo",
            "description": "echo q back from the fixture server",
            "inputSchema": schema.clone(),
        }),
        json!({
            "name": "refuse",
            "description": "a call the fixture server refuses",
            "inputSchema": schema,
        }),
    ]
}

fn call_result(request: &Value) -> Value {
    let params = request.get("params").cloned().unwrap_or_else(|| json!({}));
    let tool = params
        .get("name")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let q = params
        .get("arguments")
        .and_then(|arguments| arguments.get("q"))
        .and_then(Value::as_str)
        .unwrap_or_default();
    match tool {
        "echo" => json!({
            "content": [{"type": "text", "text": format!("fixture-server saw q={q}")}]
        }),
        "refuse" => json!({
            "content": [{"type": "text", "text": format!("fixture-server refused q={q}")}],
            "isError": true,
        }),
        other => json!({
            "content": [{"type": "text", "text": format!("fixture-server has no tool {other}")}],
            "isError": true,
        }),
    }
}
