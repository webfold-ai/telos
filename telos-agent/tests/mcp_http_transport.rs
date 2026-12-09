//! INTENT-P0-T3, HTTP arm — a remote MCP server bound by `url`.
//!
//! `mcp_transport.rs` covers the process boundary. This file covers the other
//! one the same `[mcp_servers.<name>]` table can declare: a server that is not
//! a child process but an endpoint. Nothing here constructs a spec — the layer
//! document is the only declaration — so what is under test is the production
//! path: `connect_mcp_configured_servers` reads `[mcp_servers.remote]`, binds
//! the endpoint, registers what it advertises under `{server}_{tool}`, and the
//! one dispatch seam answers with the server's own content.
//!
//! The other end is a minimal HTTP/1.1 fixture built on `std::net` alone,
//! listening on an ephemeral `127.0.0.1` port. It reads the request line, the
//! headers and the `Content-Length` body, refuses any request without the
//! configured bearer token, answers `tools/list` over `text/event-stream` so the
//! SSE path is on the wire rather than assumed, and records every request so the
//! test can see the method order and the headers this client sent. No mock of
//! this client's own code, no external program, no network.
//!
//! Control: forcing the `url`-vs-`command` branch in
//! `McpCatalog::connect_stdio` to the stdio arm reddens
//! `a_remote_server_binds_over_http_and_registers_its_tools` at the connect,
//! naming the missing `command`. Dropping the `Authorization` header reddens it
//! on the endpoint's `401`, whose body names the header it did not receive.

use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use telos_agent::seam;
use telos_agent::types::{ApprovalMode, ToolCall, Toolset};
use telos_agent::HostBoundary;
use serde_json::{json, Value};

/// The token the layer declares. The fixture refuses anything else.
const TOKEN: &str = "s3cr3t-http-fixture-token";
/// The header value the fixture requires.
const AUTHORIZATION: &str = "Bearer s3cr3t-http-fixture-token";
/// The revision the fixture negotiates, matching
/// `telos_agent::tools::mcp::stdio::PROTOCOL_VERSION`.
const PROTOCOL: &str = "2025-06-18";
/// The endpoint path the layer declares, so the request line is a real target.
const PATH: &str = "/mcp";

static N: AtomicU64 = AtomicU64::new(0);

struct Dir(PathBuf);
impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn workdir(label: &str) -> Dir {
    let n = N.fetch_add(1, Ordering::Relaxed);
    let p = std::env::temp_dir().join(format!(
        "intent-mcp-http-{label}-{}-{n}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&p);
    std::fs::create_dir_all(&p).expect("mkdir work dir");
    Dir(p)
}

fn host(dir: &Path, mode: ApprovalMode, label: &str) -> telos_agent::SessionHost {
    let mut host = telos_agent::SessionHost::open(
        &dir.join("events.jsonl"),
        dir,
        "mock/recorded",
        telos_agent::approvals::NamedMode::new(Some(mode)),
        Toolset::Coding,
        label,
        None,
    )
    .expect("open host");
    // INTENT-W44: the seam's authority gate refuses every call before it reaches
    // what is under test, so the fixture names a current deployment — the same
    // standing the stdio suite sets up, and covered in `src/seam_tests.rs`.
    let (deployment, authority) = telos_agent::host::stub_deployment(7, "mcp-http-fixture");
    host.set_deployment(deployment, authority);
    host
}

fn dispatch(
    host: &mut telos_agent::SessionHost,
    name: &str,
    args: Value,
) -> telos_agent::types::ToolResult {
    let call = ToolCall {
        call_id: format!("call_{name}"),
        name: name.into(),
        args,
    };
    seam::dispatch(host, &call, 0).expect("dispatch")
}

// ── the fixture endpoint ─────────────────────────────────────────────────────

/// One request as the fixture read it off the socket.
#[derive(Clone, Debug)]
struct Seen {
    request_line: String,
    method: String,
    auth: Option<String>,
    content_type: Option<String>,
    accept: Option<String>,
}

/// The largest request head the fixture will buffer.
const MAX_HEAD_BYTES: usize = 16 * 1024;

struct Fixture {
    port: u16,
    seen: Arc<Mutex<Vec<Seen>>>,
}

impl Fixture {
    /// Bind an ephemeral `127.0.0.1` port and serve one JSON-RPC exchange per
    /// connection in a detached thread. Every response carries
    /// `Connection: close`, so the client opens a connection per message and a
    /// half-open socket cannot be mistaken for an answer.
    fn start() -> Fixture {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind an ephemeral port");
        let port = listener.local_addr().expect("the bound address").port();
        let seen = Arc::new(Mutex::new(Vec::new()));
        let log = Arc::clone(&seen);
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                match stream {
                    Ok(stream) => serve(stream, &log),
                    Err(_) => break,
                }
            }
        });
        Fixture { port, seen }
    }

    fn endpoint(&self) -> String {
        format!("http://127.0.0.1:{}{PATH}", self.port)
    }

    fn seen(&self) -> Vec<Seen> {
        self.seen.lock().expect("the fixture trace lock").clone()
    }

    fn methods(&self) -> Vec<String> {
        self.seen().into_iter().map(|seen| seen.method).collect()
    }
}

/// One connection: read one request, answer it, close.
fn serve(mut stream: TcpStream, log: &Arc<Mutex<Vec<Seen>>>) {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(10)));
    let Ok(request) = read_request(&mut stream) else {
        return;
    };
    log.lock()
        .expect("the fixture trace lock")
        .push(request.seen.clone());
    let response = answer(&request);
    let _ = stream.write_all(&response);
    let _ = stream.flush();
}

struct Request {
    seen: Seen,
    id: Option<Value>,
    tool: Option<String>,
    argument: Option<String>,
}

/// Read a request line, its headers, and exactly `Content-Length` body bytes.
/// A read error, a head past [`MAX_HEAD_BYTES`], or a body shorter than its own
/// declared length ends the connection without an answer — the fixture never
/// invents one either.
fn read_request(stream: &mut TcpStream) -> Result<Request, String> {
    let mut head: Vec<u8> = Vec::new();
    let mut chunk = [0u8; 1024];
    let split = loop {
        if let Some(at) = find(&head, b"\r\n\r\n") {
            break at + 4;
        }
        let read = stream.read(&mut chunk).map_err(|e| e.to_string())?;
        if read == 0 {
            return Err("the connection ended inside the request head".into());
        }
        head.extend_from_slice(&chunk[..read]);
        if head.len() > MAX_HEAD_BYTES {
            return Err(format!("the request head exceeded {MAX_HEAD_BYTES} bytes"));
        }
    };
    let text = String::from_utf8_lossy(&head[..split]).into_owned();
    let mut lines = text.split("\r\n");
    let request_line = lines
        .next()
        .filter(|line| !line.is_empty())
        .ok_or("an empty request line")?
        .to_string();
    let mut headers: BTreeMap<String, String> = BTreeMap::new();
    for line in lines {
        if line.is_empty() {
            continue;
        }
        let Some((name, value)) = line.split_once(':') else {
            return Err(format!("a header line without a colon: {line:?}"));
        };
        headers.insert(name.trim().to_ascii_lowercase(), value.trim().to_string());
    }
    let length: usize = headers
        .get("content-length")
        .ok_or("the request carries no Content-Length")?
        .parse()
        .map_err(|_| "Content-Length is not a number".to_string())?;
    let mut body = head[split..].to_vec();
    while body.len() < length {
        let read = stream.read(&mut chunk).map_err(|e| e.to_string())?;
        if read == 0 {
            return Err(format!(
                "the request body ended after {} of {length} bytes",
                body.len()
            ));
        }
        body.extend_from_slice(&chunk[..read]);
    }
    body.truncate(length);
    let envelope: Value =
        serde_json::from_slice(&body).map_err(|e| format!("the request body is not JSON: {e}"))?;
    Ok(Request {
        seen: Seen {
            request_line,
            method: envelope
                .get("method")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string(),
            auth: headers.get("authorization").cloned(),
            content_type: headers.get("content-type").cloned(),
            accept: headers.get("accept").cloned(),
        },
        id: envelope.get("id").cloned(),
        tool: envelope
            .get("params")
            .and_then(|params| params.get("name"))
            .and_then(Value::as_str)
            .map(str::to_string),
        argument: envelope
            .get("params")
            .and_then(|params| params.get("arguments"))
            .and_then(|args| args.get("q"))
            .and_then(Value::as_str)
            .map(str::to_string),
    })
}

fn find(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack
        .windows(needle.len())
        .position(|window| window == needle)
}

/// The answer for one request. A request without the configured bearer token is
/// refused with `401` and a body that names the header it did not carry, so a
/// client that drops the header is told which one it dropped.
fn answer(request: &Request) -> Vec<u8> {
    if request.seen.auth.as_deref() != Some(AUTHORIZATION) {
        return response(
            401,
            "application/json",
            &rpc_error(
                -32001,
                &format!(
                    "missing or wrong Authorization: expected {:?}, got {:?}",
                    AUTHORIZATION, request.seen.auth
                ),
            )
            .to_string(),
        );
    }
    match request.seen.method.as_str() {
        "initialize" => response(
            200,
            "application/json",
            &rpc_result(
                request.id.clone(),
                json!({
                    "protocolVersion": PROTOCOL,
                    "capabilities": {"tools": {}},
                    "serverInfo": {"name": "http-fixture-server", "version": "0.1.0"},
                }),
            )
            .to_string(),
        ),
        // A notification takes a 2xx and no body, which is the streamable-HTTP
        // contract for `notifications/initialized`.
        "notifications/initialized" => response(202, "application/json", ""),
        "tools/list" => {
            let tools = json!({
                "tools": [
                    {
                        "name": "echo",
                        "description": "http fixture server echo",
                        "inputSchema": {
                            "type": "object",
                            "properties": {"q": {"type": "string"}},
                            "required": ["q"],
                        },
                    },
                    {
                        "name": "refuse",
                        "description": "http fixture server refuse",
                        "inputSchema": {"type": "object", "properties": {"q": {"type": "string"}}},
                    },
                ]
            });
            // The tool list answers over the stream, so the SSE path this client
            // must read is on the wire rather than assumed.
            let frame = format!(
                "event: message\ndata: {}\n\n",
                rpc_result(request.id.clone(), tools)
            );
            response(200, "text/event-stream", &frame)
        }
        "tools/call" => match (request.tool.as_deref(), request.argument.as_deref()) {
            (Some("echo"), Some(q)) => response(
                200,
                "application/json",
                &rpc_result(
                    request.id.clone(),
                    json!({"content": [{"type": "text", "text": format!("http-fixture-server saw q={q}")}]}),
                )
                .to_string(),
            ),
            (Some("echo"), None) => response(
                200,
                "application/json",
                &rpc_result(
                    request.id.clone(),
                    json!({"isError": true, "content": [{"type": "text", "text": "echo needs q"}]}),
                )
                .to_string(),
            ),
            _ => response(
                200,
                "application/json",
                &rpc_error(-32602, "the fixture serves only the tool \"echo\"").to_string(),
            ),
        },
        other => response(
            200,
            "application/json",
            &rpc_error(-32601, &format!("the fixture serves no method {other:?}")).to_string(),
        ),
    }
}

fn rpc_result(id: Option<Value>, result: Value) -> Value {
    json!({"jsonrpc": "2.0", "id": id, "result": result})
}

fn rpc_error(code: i64, message: &str) -> Value {
    json!({"jsonrpc": "2.0", "id": Value::Null, "error": {"code": code, "message": message}})
}

fn response(status: u16, content_type: &str, body: &str) -> Vec<u8> {
    let reason = match status {
        200 => "OK",
        202 => "Accepted",
        401 => "Unauthorized",
        other => {
            let _ = other;
            "Error"
        }
    };
    format!(
        concat!(
            "HTTP/1.1 {status} {reason}\r\n",
            "Content-Type: {content_type}\r\n",
            "Content-Length: {length}\r\n",
            "Connection: close\r\n",
            "\r\n",
            "{body}"
        ),
        status = status,
        reason = reason,
        content_type = content_type,
        length = body.len(),
        body = body,
    )
    .into_bytes()
}

// ── the boundary test ────────────────────────────────────────────────────────

/// Write `<work_dir>/.intent/mcp.toml` declaring one remote server. The table is
/// the same one a stdio server is declared in; `url` is what binds it.
fn write_mcp_layer(work: &Path, url: &str) {
    let layer = work.join(".intent");
    std::fs::create_dir_all(&layer).expect("mkdir the .intent layer");
    std::fs::write(
        layer.join("mcp.toml"),
        format!(
            concat!(
                "[mcp_servers.remote]\n",
                "url = {url}\n",
                "token = {token}\n",
                "timeout_ms = 10000\n",
            ),
            url = format!("{url:?}"),
            token = format!("{TOKEN:?}"),
        ),
    )
    .expect("write the MCP layer");
}

/// The load-bearing case for the HTTP arm: a server named only in the MCP layer
/// by `url` completes the handshake, its tools join the one registry under the
/// same namespace and schema, and a call through the one seam returns the
/// endpoint's own content.
#[test]
fn a_remote_server_binds_over_http_and_registers_its_tools() {
    let fixture = Fixture::start();
    let dir = workdir("declared");
    write_mcp_layer(&dir.0, &fixture.endpoint());

    let mut host = host(&dir.0, ApprovalMode::Sovereign, "mcp-http");

    // Nothing constructed a spec: the document is the only declaration.
    let reports = host
        .connect_mcp_configured_servers()
        .expect("the declared remote server connects");
    assert_eq!(reports.len(), 1);
    assert_eq!(reports[0].server, "remote");
    assert_eq!(reports[0].info.name, "http-fixture-server");
    assert_eq!(reports[0].info.version, "0.1.0");
    assert_eq!(reports[0].info.protocol_version, PROTOCOL);
    assert_eq!(reports[0].tools, vec!["remote_echo", "remote_refuse"]);
    assert_eq!(host.mcp().bound_servers(), vec!["remote"]);

    // Namespace and schema are the catalog's, not the transport's: the same
    // `{server}_{tool}` name and the server's own advertised schema.
    let specs = host.mcp().specs(Toolset::Coding);
    let echo = specs
        .iter()
        .find(|spec| spec.name == "remote_echo")
        .expect("the namespaced tool is on the catalog's spec list");
    assert_eq!(
        echo.params,
        json!({"type": "object", "properties": {"q": {"type": "string"}}, "required": ["q"]})
    );
    assert!(
        echo.description.contains("http fixture server"),
        "the server's own description must reach the wire: {:?}",
        echo.description
    );
    assert!(
        host.tool_specs()
            .iter()
            .any(|spec| spec.name == "remote_echo"),
        "a bound endpoint's tools MUST be on the session's wire array"
    );

    // And the call answers from the endpoint, through the one seam.
    let nonce = format!("http-{}", std::process::id());
    let result = dispatch(&mut host, "remote_echo", json!({"q": nonce}));
    assert!(result.ok, "{:?}", result.error);
    assert!(
        result
            .output
            .contains(&format!("http-fixture-server saw q={nonce}")),
        "the output MUST be the endpoint's own content; got {:?}",
        result.output
    );
    assert!(
        !result.output.contains("acknowledged"),
        "a bound endpoint must never produce the catalog acknowledgement: {:?}",
        result.output
    );

    // The boundary saw the spec's order, framed as real HTTP/1.1 with the
    // declared bearer token on every message.
    let seen = fixture.seen();
    assert_eq!(
        fixture.methods(),
        vec![
            "initialize",
            "notifications/initialized",
            "tools/list",
            "tools/call"
        ]
    );
    for request in &seen {
        assert_eq!(
            request.request_line,
            format!("POST {PATH} HTTP/1.1"),
            "every message is one POST to the declared endpoint"
        );
        assert_eq!(
            request.auth.as_deref(),
            Some(AUTHORIZATION),
            "every message carries the declared bearer token"
        );
        assert_eq!(request.content_type.as_deref(), Some("application/json"));
        assert_eq!(
            request.accept.as_deref(),
            Some("application/json, text/event-stream")
        );
    }
}
