//! INTENT-THINK-W1-T2 — the decision-service double the inbound `intent_decide`
//! tests run against, `#[path]`-included by `tests/inbound_mcp_decide.rs` the way
//! `tests/host_snapshot_fixture/mod.rs` is included by the two `host_snapshot`
//! targets.
//!
//! **It is a double of the service's validator, not of its model.** It reproduces
//! the three properties the surface's contract rests on: `POST /decide` is the
//! only route and anything else is the service's `404` `not_found`; a duplicate
//! label is the service's own `400` `invalid_schema`, in its own wording; and a
//! `200` carries `results[i]` per input with `refused` true exactly when `matches`
//! is empty. The *score* is a parameter, because there is no model here — so no
//! assertion downstream is a claim about what the checkpoint scores.
//!
//! **`SERVICE_ROUTE` is a literal, not the client's constant.** A fake that shared
//! `decide::DECIDE_PATH` would follow a wrong endpoint straight into a 200, and the
//! control meant to catch a wrong endpoint would pass over it.
//!
//! **Every response carries a `Content-Length` and the connection is then held
//! open for [`HOLD`].** That is what the real service does
//! (`decide_service.py:445-452`, `protocol_version = "HTTP/1.1"`), so a client that
//! reads to end-of-stream pays `HOLD` on every call, and the timing assertions in
//! the test file are real.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::path::PathBuf;
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::{json, Value};

/// The route the real service serves, as a literal (`decide_service.py:465`: it
/// answers 404 on any path but this one). It is written out here rather than read
/// from the client under test, because a fake that shares the constant would
/// follow a wrong endpoint straight into a 200 and the control would pass over the
/// defect it exists to catch.
pub const SERVICE_ROUTE: &str = "/decide";

/// The fleet state `telos-runtime-mcp` requires to start. `intent_decide` reads no fleet
/// record, so the state only has to exist and stay valid; it is the harness's
/// start-up precondition, not a decide input.
const FIXTURE_STATE: &str = "\
[fleet]
target_active = 3
floor_active = 1
tick_ms = 15000
stale_after_secs = 900
refill = true

[[task]]
id = \"T-MINE\"
depends_on = []
owned_paths = [\"/tmp/intent-decide-fixture/owned/T-MINE\"]
base_revision = \"abc1234\"
approved = true
state = \"leased\"
lease = 7
";

/// A port nothing listens on, so the unreachable arm is a deterministic refusal
/// rather than a host-dependent one (`tcpmux`, as `tests/inbound_mcp.rs:68`).
pub const CLOSED_SERVER: &str = "127.0.0.1:1";

/// How long the fake holds a connection open after answering. The real service
/// keeps its connection alive too (`protocol_version = "HTTP/1.1"`), so a client
/// that read to end-of-stream would pay this on every call. Every timing
/// assertion in the test file is against it.
pub const HOLD: Duration = Duration::from_millis(1500);

/// What the fake does with a request. One enum rather than a closure so a test
/// names the misbehaviour instead of hiding it in a callback.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reply {
    /// The service's own rules: `/decide` only, the documented `400`s, and a
    /// `200` whose rows are `scripted` scored against the requested threshold.
    Service,
    /// A `200` whose single row carries `index: 7` for input 0 — a body that
    /// disagrees with the request about which input it answers.
    WrongIndex,
    /// A `200` whose rows are all `refused: false` with an empty `matches` — a
    /// body that breaks the documented `refused`/`matches` agreement.
    InconsistentRows,
    /// A `200` body that is not JSON at all.
    NotJson,
}

/// One request the fake served: the path and the parsed body, so a test can
/// assert what was sent rather than only what came back.
#[derive(Clone, Debug)]
pub struct Seen {
    pub path: String,
    pub body: Value,
}

/// A running fake decide service. The score every label is given is `scripted`;
/// there is no model in this process and no test here claims a score is right.
pub struct FakeDecide {
    address: String,
    stop: Arc<AtomicBool>,
    seen: Arc<Mutex<Vec<Seen>>>,
}

impl FakeDecide {
    pub fn start(scripted: f64, reply: Reply) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind the fake decide service");
        listener.set_nonblocking(true).expect("non-blocking accept");
        let address = listener.local_addr().expect("local addr").to_string();
        let stop = Arc::new(AtomicBool::new(false));
        let seen: Arc<Mutex<Vec<Seen>>> = Arc::new(Mutex::new(Vec::new()));
        let (thread_stop, thread_seen) = (Arc::clone(&stop), Arc::clone(&seen));
        std::thread::spawn(move || {
            let mut buf = [0u8; 65536];
            while !thread_stop.load(Ordering::Relaxed) {
                let mut stream = match listener.accept() {
                    Ok((stream, _)) => stream,
                    Err(ref error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                        std::thread::sleep(Duration::from_millis(2));
                        continue;
                    }
                    Err(_) => break,
                };
                let served_seen = Arc::clone(&thread_seen);
                // One thread per connection: the accept loop must never block on
                // a client that stops reading, which is exactly what `HOLD`
                // simulates.
                std::thread::spawn(move || {
                    let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
                    let mut raw = Vec::new();
                    loop {
                        match stream.read(&mut buf) {
                            Ok(0) => break,
                            Ok(read) => raw.extend_from_slice(&buf[..read]),
                            Err(_) => break,
                        }
                        if raw.len() >= 4 && raw.windows(4).any(|window| window == b"\r\n\r\n") {
                            let head = String::from_utf8_lossy(&raw).to_string();
                            let declared = head
                                .lines()
                                .find_map(|line| {
                                    let (name, value) = line.split_once(':')?;
                                    name.trim()
                                        .eq_ignore_ascii_case("content-length")
                                        .then(|| value.trim().parse::<usize>().unwrap_or(0))
                                })
                                .unwrap_or(0);
                            let body_at = raw
                                .windows(4)
                                .position(|window| window == b"\r\n\r\n")
                                .map(|at| at + 4)
                                .unwrap_or(raw.len());
                            if raw.len() >= body_at + declared {
                                break;
                            }
                        }
                    }
                    let text = String::from_utf8_lossy(&raw).to_string();
                    let mut lines = text.split("\r\n");
                    let request_line = lines.next().unwrap_or_default();
                    let path = request_line.split_whitespace().nth(1).unwrap_or("/");
                    let body_at = raw
                        .windows(4)
                        .position(|window| window == b"\r\n\r\n")
                        .map(|at| at + 4)
                        .unwrap_or(raw.len());
                    let body: Value =
                        serde_json::from_slice(&raw[body_at..]).unwrap_or(Value::Null);
                    served_seen.lock().expect("seen lock").push(Seen {
                        path: path.to_string(),
                        body: body.clone(),
                    });
                    let (status, payload) = answer(path, &body, scripted, reply);
                    let head = format!(
                        "HTTP/1.1 {status} X\r\nContent-Type: application/json\r\n\
                         Content-Length: {}\r\n\r\n",
                        payload.len()
                    );
                    let _ = stream.write_all(head.as_bytes());
                    let _ = stream.write_all(&payload);
                    let _ = stream.flush();
                    // Hold the connection open after answering, like the real
                    // service. A client that reads to end-of-stream waits here.
                    std::thread::sleep(HOLD);
                });
            }
        });
        Self {
            address,
            stop,
            seen,
        }
    }

    /// `--decide-server` for this fake.
    pub fn flag(&self) -> String {
        self.address.clone()
    }

    /// Every request the fake served, in order.
    pub fn seen(&self) -> Vec<Seen> {
        self.seen.lock().expect("seen lock").clone()
    }
}

impl Drop for FakeDecide {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

/// The fake's answer: a status and the bytes of the body. The three refusal paths
/// carry the real service's wording, because a control that asserts this tool
/// surfaces the *service's* named refusal is only meaningful if the refusal is
/// the service's own.
fn answer(path: &str, body: &Value, scripted: f64, reply: Reply) -> (u16, Vec<u8>) {
    let send = |status: u16, payload: Value| {
        (
            status,
            serde_json::to_vec(&payload).unwrap_or_else(|_| b"{}".to_vec()),
        )
    };
    if path != SERVICE_ROUTE {
        return send(404, json!({ "error": "not_found", "detail": path }));
    }
    let Some(entities) = body.get("entities").and_then(Value::as_array) else {
        return send(
            400,
            json!({ "error": "invalid_schema", "detail": "entities must be an array" }),
        );
    };
    if entities.is_empty() || entities.len() > 64 {
        return send(
            400,
            json!({
                "error": "invalid_schema",
                "detail": format!("entities must hold 1..64 items, got {}", entities.len())
            }),
        );
    }
    // The service's duplicate-label rule, in its own words
    // (`decide_service.py:170-172`).
    let mut seen_labels: Vec<&str> = Vec::new();
    for (index, entity) in entities.iter().enumerate() {
        let Some(label) = entity.get("label").and_then(Value::as_str) else {
            return send(
                400,
                json!({
                    "error": "invalid_schema",
                    "detail": format!("entities[{index}].label must be a string of 1..200 chars")
                }),
            );
        };
        if seen_labels.contains(&label) {
            return send(
                400,
                json!({
                    "error": "invalid_schema",
                    "detail": format!(
                        "entities[{index}].label '{label}' is a duplicate; a label selects one \
                         result"
                    )
                }),
            );
        }
        seen_labels.push(label);
    }
    let Some(inputs) = body.get("inputs").and_then(Value::as_array) else {
        return send(
            400,
            json!({ "error": "invalid_schema", "detail": "inputs must be an array" }),
        );
    };
    let threshold = body
        .get("threshold")
        .and_then(Value::as_f64)
        .unwrap_or(super::decide::DEFAULT_THRESHOLD);
    let mode = body
        .get("mode")
        .and_then(Value::as_str)
        .unwrap_or("extract");
    let labels: Vec<String> = entities
        .iter()
        .map(|entity| {
            entity
                .get("label")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string()
        })
        .collect();
    let mut rows = Vec::new();
    for (index, _text) in inputs.iter().enumerate() {
        let cleared = scripted >= threshold;
        let row = json!({
            "index": index,
            "best": cleared.then(|| json!({ "label": labels[0], "score": scripted, "span": null })),
            "matches": if cleared {
                vec![json!({ "label": labels[0], "score": scripted, "span": null })]
            } else {
                Vec::new()
            },
            "refused": !cleared,
        });
        rows.push(row);
    }
    match reply {
        Reply::WrongIndex => {
            let mut wrong = rows.clone();
            wrong[0]["index"] = json!(7);
            rows = wrong;
        }
        Reply::InconsistentRows => {
            for row in rows.iter_mut() {
                row["matches"] = json!([]);
            }
        }
        Reply::NotJson => return (200, b"this is not json".to_vec()),
        Reply::Service => {}
    }
    send(
        200,
        json!({
            "results": rows,
            "mode": mode,
            "threshold": threshold,
            "task": if mode == "classify" { json!("decide") } else { Value::Null },
            "instruction": Value::Null,
            "labels": labels,
            "timing_ms": { "decode": 10.6, "total": 13.2 },
            "model": {
                "name": "fastino/GLiNER2.5-Decide", "device": "cuda",
                "device_name": "NVIDIA GeForce RTX 5080", "compile": false,
                "quantized": true, "torch": "2.14.1+cu130"
            }
        }),
    )
}

/// A running `telos-runtime-mcp` child with its pipes taken. `HOME` and the OpenCode
/// variables are scrubbed so a fixture read never depends on the host's
/// `~/.config/opencode/service.json`, and `INTENT_DECIDE_SERVER` is removed so
/// `--decide-server` is the only thing that names the service — otherwise a
/// fixture that forgot the flag would silently dial the host's default.
pub struct Server {
    child: Child,
    stdin: ChildStdin,
    stdout: BufReader<ChildStdout>,
}

impl Server {
    pub fn start(args: &[&str]) -> Self {
        Self::start_with_env(args, &[])
    }

    pub fn start_with_env(args: &[&str], env: &[(&str, &str)]) -> Self {
        let mut command = Command::new(env!("CARGO_BIN_EXE_telos-runtime-mcp"));
        command
            .args(args)
            .env_remove("HOME")
            .env_remove("INTENT_OPENCODE_PASSWORD")
            .env_remove("INTENT_OPENCODE_SERVER")
            .env_remove("INTENT_DECIDE_SERVER")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        for (name, value) in env {
            command.env(name, value);
        }
        let mut child = command.spawn().expect("spawn telos-runtime-mcp");
        let stdin = child.stdin.take().expect("stdin");
        let stdout = BufReader::new(child.stdout.take().expect("stdout"));
        Self {
            child,
            stdin,
            stdout,
        }
    }

    pub fn call(&mut self, id: i64, method: &str, params: Value) -> Value {
        let request = json!({
            "jsonrpc": "2.0", "id": id, "method": method, "params": params,
        });
        writeln!(self.stdin, "{request}").expect("write request");
        self.stdin.flush().expect("flush request");
        loop {
            let mut line = String::new();
            let read = self.stdout.read_line(&mut line).expect("read reply");
            assert!(
                read > 0,
                "the server closed stdout before answering id {id}: a panic in a tool would \
                 land here, which is why the refusal cases assert the process is still \
                 answering afterwards"
            );
            let value: Value = serde_json::from_str(line.trim()).expect("reply is JSON");
            if value.get("id").and_then(Value::as_i64) == Some(id) {
                return value;
            }
        }
    }

    /// `tools/call`, split into the result envelope and the structured content.
    pub fn call_tool(&mut self, id: i64, name: &str, arguments: Value) -> (Value, Value) {
        let reply = self.call(
            id,
            "tools/call",
            json!({ "name": name, "arguments": arguments }),
        );
        let result = reply.get("result").cloned().expect("result");
        let structured = result
            .get("structuredContent")
            .cloned()
            .unwrap_or(Value::Null);
        (result, structured)
    }

    pub fn close(mut self) -> i32 {
        drop(self.stdin);
        let status = self.child.wait().expect("wait");
        status.code().unwrap_or(-1)
    }
}

/// A scratch directory holding the fixture state, removed when it drops.
pub struct Fixture {
    root: PathBuf,
    /// The absolute state path, as `--state` requires.
    pub state: String,
}

impl Fixture {
    pub fn new(tag: &str) -> Self {
        let root = std::env::temp_dir().join(format!("intent-decide-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).expect("fixture root");
        let state = root.join("fleet.toml");
        std::fs::write(&state, FIXTURE_STATE).expect("state");
        Self {
            root,
            state: state.display().to_string(),
        }
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}
