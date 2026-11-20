//! INTENT-MCP-W1-T1 — the *inbound* MCP surface: an external harness reads the
//! fleet through this process.
//!
//! This is the server half of MCP in this workspace, and it is a different
//! artefact from the client half (`telos_agent::tools::mcp`, which dials out to
//! a configured server). Nothing here opens a session, a provider or a socket
//! that writes: the process reads the fleet's two durable records and answers.
//!
//! **The framing is a port, not an invention.** The five methods a stdio tool
//! server needs (`initialize`, `ping`, `tools/list`, `tools/call`, and the
//! `initialized` notification), the newline-delimited JSON-RPC loop, the error
//! codes and the `{content, structuredContent, isError}` result shape are taken
//! from `zeron`'s hand-rolled server (`ptyktos-coding-agent` @ `4ce06310`,
//! `crates/zeron/crates/mcp/src/jsonrpc.rs`, sha256 `822eb84c…`). Three
//! deliberate differences, each because this crate has no async runtime:
//!
//! - the loop is blocking [`BufRead`], not `tokio` — `tokio` is not in this
//!   workspace and must not be added for a stdio loop;
//! - requests are answered in arrival order, so one slow read cannot reorder the
//!   client's correlation ids the way a spawned task queue would;
//! - `serve_stdio` there proxies into an engine's IPC. Here the records are
//!   files, and the read discipline is the same in substance: this process is a
//!   reader, never a second authority.
//!
//! **The tool catalog is `intent_state`, `intent_return` and `intent_decide`.**
//! `intent_run` and `intent_integrate` are later waves, and their absence is the
//! property `telos-runtime/tests/inbound_mcp.rs` asserts: a harness that
//! discovers a name here must find that name wired to
//! [`telos_runtime::fleet::BudgetedLaunch::call`] and the ledger, never to a
//! provider or a `SessionHost` this file could construct. There is no
//! `SessionHost`, no `ChatProvider` and no `LaunchRoute` in this crate's
//! dependency graph for this binary to reach.
//!
//! **`intent_decide` is the one tool here that dials outward, and it opens no
//! fleet record.** It `POST`s a caller-supplied label schema to the local
//! decision service (`/home/socol/Workspace/gliner-local/`, contract in its
//! `SCHEMA.md`) and answers with what the service said. It reaches no provider,
//! spends no budget, writes no file and takes no fleet lock; its only effect is
//! the inference the service performs. That is a different shape from the two
//! tools above it — a *read* of local records — and it is stated here because the
//! header's "nothing here opens a socket that writes" no longer covers the whole
//! catalog. The transport, the two call-site defaults (`threshold` 0.5, `mode`
//! `classify`) and the closed refusal set are [`decide`]'s, in
//! `telos-runtime/src/decide.rs`.
//!
//! **`intent_return` is the first write on this surface, and it appends one
//! row.** It is the only tool that writes, so the two halves of this file's
//! write discipline are worth stating together.
//!
//! **The ledger is [`EventLog::open`]ed, never `EventLog::create`d, by both
//! tools.** `create` truncates and resets the chain head
//! (`eventlog.rs:111-140`), so a read that used it would erase the record it was
//! reading, and a write that used it would erase every decision before it. An
//! absent ledger is *reported* `present: false` by `intent_state` and is
//! *refused* by `intent_return`: a return that created the record it appends to
//! would be the first and only fleet row in a file no supervisor ever wrote.
//!
//! **A read still writes nothing.** The state file is [`FleetState::load`]ed and
//! never `save`d, which is also why `settle_receipts` — the only path that
//! collects a scratch — never runs here.
//!
//! **No lock is taken on the ledger, because none is taken elsewhere.**
//! `fleet::tick` takes `ReserveLock` on `<state>.lock` for the reserve step
//! only, explicitly "not across the launch" (`tick.rs:67-69`), and it appends
//! to `events.jsonl` with no lock of its own; the type is private to that
//! module. A lock file only this binary took would exclude nothing that
//! matters. Concurrent appends are therefore detected, not prevented:
//! `EventLog::open` re-verifies the digest chain and refuses a lost or diverged
//! tail (`eventlog.rs:230-233`), so a lost row surfaces on the next open.

//!
//! **Usage.** `intent-mcp --state <absolute> [--events <absolute>]
//! [--decide-server <host:port>] [--no-sessions]`. `--state` MUST be absolute: a
//! state path resolved against a supervisor's working directory is a different
//! fleet per directory (`fleet.rs:13-15`). `--events` defaults to `events.jsonl`
//! beside `--state` (`intent fleet tick`'s rule, `fleet_cmd.rs:669-683`).
//! `--decide-server` defaults to `$INTENT_DECIDE_SERVER`, then
//! `127.0.0.1:8765`, and names the decision service `intent_decide` dials.
//! `--no-sessions` skips the one network read; the answer then carries
//! `sessions.requested: false`, so a caller cannot mistake "not asked" for "none
//! running".
//!
//! Trust boundary: a tested transport, not a proved one — `opencode.rs:38`'s
//! own grade. This process inherits its parent's uid and authenticates nothing;
//! over stdio that is the harness that spawned it, and over any socket it would
//! be an unstated boundary. There is no operator, no `Verdict` and no approval
//! answer here: inbound cannot approve, and nothing in this file can.
//!
//! **The layout is one bin, seven files.** This directory form is the reason:
//! a `mod x;` sibling of a top-level `src/bin/foo.rs` is picked up by Cargo as
//! a bin target of its own, so the binary is `main.rs` beside private modules
//! and nothing here is a target. The seam is the tool each module owns:
//! `catalog` (what a harness discovers), `state`, `return_tool`, `decide_tool`
//! and `launch` (one per tool), `options` (the flags), and `main` itself (the
//! framing, the dispatch and the result envelope). The wire is unchanged by the
//! move: same methods, same tool names, same schemas, same error text.

mod catalog;
mod decide_tool;
mod launch;
mod options;
mod return_tool;
mod session_tools;
mod state;

/// The decision client. `#[path]`-included rather than declared in
/// `telos-runtime`'s `lib.rs` because it has exactly one caller in this
/// workspace — this binary — and a lib module would publish it as crate API the
/// moment a second surface wanted it (`telos-runtime/src/budget.rs:71`
/// includes `toml_io.rs` the same way). A follow-up `intent decide` CLI
/// subcommand includes the same file rather than copying the transport, which is
/// the route `crates/intent-cli/build.rs:3` already takes for `telos-core`'s.
#[path = "../../decide.rs"]
mod decide;

/// Protocol revisions this server knows. The client's requested revision is
/// echoed when it is one of these; otherwise the newest is offered and the
/// client decides whether to continue (`zeron/crates/mcp/src/jsonrpc.rs:20`).
const PROTOCOL_VERSIONS: [&str; 3] = ["2025-06-18", "2025-03-26", "2024-11-05"];
const LATEST_PROTOCOL: &str = "2025-06-18";

const PARSE_ERROR: i64 = -32700;
const INVALID_REQUEST: i64 = -32600;
const METHOD_NOT_FOUND: i64 = -32601;
const INVALID_PARAMS: i64 = -32602;

use std::io::{BufRead, Write};

use telos_agent::types::exit;
use serde_json::{json, Value};

use crate::catalog::{catalog, INSTRUCTIONS};
use crate::decide_tool::intent_decide;
use crate::launch::intent_launch;
use crate::options::{parse_args, Options, USAGE};
use crate::return_tool::intent_return;
use crate::session_tools::{
    session_answer, session_events, session_open, session_send, session_status,
};
use crate::state::intent_state;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let options = match parse_args(&args) {
        Ok(options) => options,
        Err(message) => {
            eprintln!("intent-mcp: {message}");
            eprintln!("{USAGE}");
            std::process::exit(exit::USAGE);
        }
    };
    match serve(&options) {
        Ok(()) => std::process::exit(exit::OK),
        Err(problem) => {
            eprintln!("intent-mcp: {problem}");
            std::process::exit(exit::FAILURE);
        }
    }
}

/// Serve MCP on this process's stdin/stdout until stdin closes.
///
/// Cost: O(bytes read + bytes written) over the whole session. One line is held
/// at a time, so the resident cost is O(longest request line) plus
/// O(state) + O(ledger rows) for the record `intent_state` folds; nothing is
/// queued and no frame is buffered beyond the line being answered.
fn serve(options: &Options) -> Result<(), String> {
    let stdin = std::io::stdin();
    let mut out = std::io::stdout();
    for line in stdin.lock().lines() {
        let line = line.map_err(|error| format!("read stdin: {error}"))?;
        if line.trim().is_empty() {
            continue;
        }
        let message: Value = match serde_json::from_str(&line) {
            Ok(value) => value,
            Err(error) => {
                write_line(
                    &mut out,
                    &error_response(Value::Null, PARSE_ERROR, &format!("parse error: {error}")),
                )?;
                continue;
            }
        };
        // A notification carries no id and is not answered; a response to a
        // server-initiated request is dropped, because this server sends none.
        let Some(response) = answer(options, message) else {
            continue;
        };
        write_line(&mut out, &response)?;
    }
    Ok(())
}

fn write_line(out: &mut impl Write, value: &Value) -> Result<(), String> {
    let line = serde_json::to_string(value).map_err(|error| format!("serialize reply: {error}"))?;
    writeln!(out, "{line}").map_err(|error| format!("write stdout: {error}"))?;
    out.flush()
        .map_err(|error| format!("flush stdout: {error}"))
}

/// Classify one inbound message. `None` is a notification or a client response:
/// neither is answered.
fn answer(options: &Options, message: Value) -> Option<Value> {
    let Some(object) = message.as_object() else {
        return Some(error_response(
            Value::Null,
            INVALID_REQUEST,
            "expected a JSON-RPC object",
        ));
    };
    let method = object.get("method").and_then(Value::as_str)?;
    let id = object.get("id").cloned()?;
    let params = object.get("params").cloned().unwrap_or(Value::Null);
    Some(handle(options, id, method, params))
}

fn handle(options: &Options, id: Value, method: &str, params: Value) -> Value {
    match method {
        "initialize" => {
            let requested = params
                .get("protocolVersion")
                .and_then(Value::as_str)
                .unwrap_or(LATEST_PROTOCOL);
            let version = if PROTOCOL_VERSIONS.contains(&requested) {
                requested
            } else {
                LATEST_PROTOCOL
            };
            ok_response(
                id,
                json!({
                    "protocolVersion": version,
                    "capabilities": { "tools": { "listChanged": false } },
                    "serverInfo": {
                        "name": "intent-mcp",
                        "version": env!("CARGO_PKG_VERSION"),
                    },
                    "instructions": INSTRUCTIONS,
                }),
            )
        }
        "ping" => ok_response(id, json!({})),
        "tools/list" => ok_response(id, json!({ "tools": catalog() })),
        "tools/call" => {
            let Some(name) = params.get("name").and_then(Value::as_str) else {
                return error_response(id, INVALID_PARAMS, "tools/call needs a tool name");
            };
            let arguments = params
                .get("arguments")
                .cloned()
                .unwrap_or_else(|| json!({}));
            match name {
                "intent_state" => match intent_state(options, &arguments) {
                    Ok(value) => tool_ok(id, value),
                    Err(message) => tool_error(id, message),
                },
                "intent_return" => match intent_return(options, &arguments) {
                    Ok(value) => tool_ok(id, value),
                    Err(message) => tool_error(id, message),
                },
                "intent_decide" => match intent_decide(options, &arguments) {
                    Ok((value, text)) => tool_ok_text(id, value, text),
                    Err(message) => tool_error(id, message),
                },
                "intent_launch" => match intent_launch(options, &arguments) {
                    Ok((value, text)) => tool_ok_text(id, value, text),
                    Err(message) => tool_error(id, message),
                },
                // W47/T2: the conversation surface. Every one renders its own
                // text, so the named state, the cursor and the refusal read the
                // same through `content` and `structuredContent`.
                "session_open" => match session_open(options, &arguments) {
                    Ok((value, text)) => tool_ok_text(id, value, text),
                    Err(message) => tool_error(id, message),
                },
                "session_send" => match session_send(options, &arguments) {
                    Ok((value, text)) => tool_ok_text(id, value, text),
                    Err(message) => tool_error(id, message),
                },
                "session_events" => match session_events(options, &arguments) {
                    Ok((value, text)) => tool_ok_text(id, value, text),
                    Err(message) => tool_error(id, message),
                },
                "session_answer" => match session_answer(options, &arguments) {
                    Ok((value, text)) => tool_ok_text(id, value, text),
                    Err(message) => tool_error(id, message),
                },
                "session_status" => match session_status(options, &arguments) {
                    Ok((value, text)) => tool_ok_text(id, value, text),
                    Err(message) => tool_error(id, message),
                },
                // An orchestration tool that is not in this wave is a refusal,
                // never a stub: the harness is told the name does not exist here
                // rather than answered with an empty success.
                other => error_response(id, INVALID_PARAMS, &format!("unknown tool: {other}")),
            }
        }
        // Optional capabilities this server does not advertise; answered empty
        // rather than errored, so a permissive client logs no noise.
        "resources/list" => ok_response(id, json!({ "resources": [] })),
        "prompts/list" => ok_response(id, json!({ "prompts": [] })),
        other => error_response(id, METHOD_NOT_FOUND, &format!("unknown method: {other}")),
    }
}

fn wrap_structured(value: Value) -> Value {
    if value.is_object() {
        value
    } else {
        json!({ "result": value })
    }
}

fn pretty(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        other => serde_json::to_string_pretty(other).unwrap_or_default(),
    }
}

fn tool_ok(id: Value, value: Value) -> Value {
    ok_response(
        id,
        json!({
            "content": [{ "type": "text", "text": pretty(&value) }],
            "structuredContent": wrap_structured(value),
            "isError": false,
        }),
    )
}

/// `tool_ok` with a text rendering the tool chose itself. `intent_decide` needs
/// it because its answer is a per-input table whose refusal line and threshold
/// matter more than its JSON, and rendering that table through [`pretty`] would
/// bury both under the answer's own fields.
fn tool_ok_text(id: Value, value: Value, text: String) -> Value {
    ok_response(
        id,
        json!({
            "content": [{ "type": "text", "text": text }],
            "structuredContent": wrap_structured(value),
            "isError": false,
        }),
    )
}

fn tool_error(id: Value, message: String) -> Value {
    ok_response(
        id,
        json!({
            "content": [{ "type": "text", "text": message }],
            "isError": true,
        }),
    )
}

fn ok_response(id: Value, result: Value) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "result": result })
}

fn error_response(id: Value, code: i64, message: &str) -> Value {
    json!({
        "jsonrpc": "2.0",
        "id": id,
        "error": { "code": code, "message": message },
    })
}
