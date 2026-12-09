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
//! from `zeron`'s hand-rolled server (`webfold-coding-agent` @ `4ce06310`,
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
//! **Usage.** `telos-runtime-mcp --state <absolute> [--events <absolute>]
//! [--decide-server <host:port>] [--no-sessions]`. `--state` MUST be absolute: a
//! state path resolved against a supervisor's working directory is a different
//! fleet per directory (`fleet.rs:13-15`). `--events` defaults to `events.jsonl`
//! beside `--state` (`telos-runtime fleet tick`'s rule, `fleet_cmd.rs:669-683`).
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
/// includes `toml_io.rs` the same way). A follow-up `telos-runtime decide` CLI
/// subcommand includes the same file rather than copying the transport, which is
/// the route `crates/intent-cli/build.rs:3` already takes for `telos-core`'s.
#[path = "../../decide.rs"]
mod decide;

// The protocol itself (framing, the initialize handshake and version negotiation, ping, tools/list, tools/call
// validation, notifications, the JSON-RPC error codes) is `conduit-mcp`, the one copy this server, zeron's and
// webfold's used to hand-roll. This file supplies the tool catalogue and runs the tools.

use std::io::Write;

use conduit_mcp::{handle_line, CallError, Describe, Handler, ServerInfo, Tool, ToolResult};
use serde_json::{json, Value};
use telos_agent::types::exit;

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
            eprintln!("telos-runtime-mcp: {message}");
            eprintln!("{USAGE}");
            std::process::exit(exit::USAGE);
        }
    };
    match serve(&options) {
        Ok(()) => std::process::exit(exit::OK),
        Err(problem) => {
            eprintln!("telos-runtime-mcp: {problem}");
            std::process::exit(exit::FAILURE);
        }
    }
}

/// What `initialize` and `tools/list` report, and the tools `tools/call` runs.
struct Intent<'a> {
    options: &'a Options,
}

impl Describe for Intent<'_> {
    fn info(&self) -> ServerInfo {
        let mut info = ServerInfo::new("intent-mcp", env!("CARGO_PKG_VERSION"));
        info.instructions = Some(INSTRUCTIONS.to_string());
        info
    }

    fn tools(&self) -> Vec<Tool> {
        catalog().iter().filter_map(Tool::from_json).collect()
    }
}

impl Handler for Intent<'_> {
    fn call(&self, name: &str, arguments: Value) -> Result<ToolResult, CallError> {
        let options = self.options;
        let arguments = &arguments;
        // A tool answers `(value, text)` when it renders its own text, or a bare value that is pretty-printed. An
        // `Err(message)` is a tool that ran and refused: a result with `isError`, a message the model should read.
        let outcome: Result<(Value, Option<String>), String> = match name {
            "intent_state" => intent_state(options, arguments).map(|v| (v, None)),
            "intent_return" => intent_return(options, arguments).map(|v| (v, None)),
            "intent_decide" => intent_decide(options, arguments).map(|(v, t)| (v, Some(t))),
            "intent_launch" => intent_launch(options, arguments).map(|(v, t)| (v, Some(t))),
            // W47/T2: the conversation surface. Every one renders its own text, so the named state, the cursor and
            // the refusal read the same through `content` and `structuredContent`.
            "session_open" => session_open(options, arguments).map(|(v, t)| (v, Some(t))),
            "session_send" => session_send(options, arguments).map(|(v, t)| (v, Some(t))),
            "session_events" => session_events(options, arguments).map(|(v, t)| (v, Some(t))),
            "session_answer" => session_answer(options, arguments).map(|(v, t)| (v, Some(t))),
            "session_status" => session_status(options, arguments).map(|(v, t)| (v, Some(t))),
            // An orchestration tool that is not in this wave is a refusal, never a stub: the harness is told the name
            // does not exist here rather than answered with an empty success.
            other => return Err(CallError::UnknownTool(other.to_string())),
        };
        Ok(match outcome {
            Ok((value, text)) => {
                let text = text.unwrap_or_else(|| pretty(&value));
                ToolResult::text(text).with_structured(wrap_structured(value))
            }
            Err(message) => ToolResult::error(message),
        })
    }
}

/// Serve MCP on this process's stdin/stdout until stdin closes.
///
/// Cost: O(bytes read + bytes written) over the whole session. One line is held
/// at a time, so the resident cost is O(longest request line) plus
/// O(state) + O(ledger rows) for the record `intent_state` folds; nothing is
/// queued and no frame is buffered beyond the line being answered.
fn serve(options: &Options) -> Result<(), String> {
    let server = Intent { options };
    let stdin = std::io::stdin();
    let mut out = std::io::stdout();
    conduit_mcp::serve_stdio(&server, stdin.lock(), &mut out).map_err(|error| format!("stdio: {error}"))?;
    out.flush().map_err(|error| format!("flush stdout: {error}"))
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

#[cfg(test)]
mod protocol_tests {
    use super::*;

    /// Nothing exists behind these paths and no budget is granted, so a tool called here can only refuse.
    fn options() -> Options {
        Options {
            state: std::path::PathBuf::from("/nonexistent/fleet.toml"),
            events: std::path::PathBuf::from("/nonexistent/events.jsonl"),
            sessions: false,
            decide_server: "127.0.0.1:1".into(),
            account: None,
            allowance: telos_runtime::budget::MicroUsd::new(0),
            launch_root: std::path::PathBuf::from("/"),
        }
    }

    fn reply(server: &Intent<'_>, line: &str) -> Value {
        serde_json::from_str(&handle_line(server, line).expect("a reply")).unwrap()
    }

    #[test]
    fn the_catalogue_is_adopted_whole_and_every_listed_tool_is_one_this_server_can_call() {
        let options = options();
        let server = Intent { options: &options };
        let listed = server.tools();
        let raw = catalog();
        assert_eq!(listed.len(), raw.len(), "a descriptor that does not convert would vanish");
        for tool in &listed {
            // Calling with no arguments may refuse (isError) but must never be an unknown tool.
            let r = server.call(&tool.name, json!({}));
            assert!(!matches!(r, Err(CallError::UnknownTool(_))), "{} is listed but not callable", tool.name);
        }
        assert_eq!(server.call("not_a_tool", json!({})), Err(CallError::UnknownTool("not_a_tool".into())));
    }

    #[test]
    fn initialize_names_this_server_and_carries_the_usage_text() {
        let options = options();
        let server = Intent { options: &options };
        let r = reply(&server, r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-03-26"}}"#);
        assert_eq!(r["result"]["serverInfo"]["name"], "intent-mcp");
        assert_eq!(r["result"]["protocolVersion"], "2025-03-26");
        assert_eq!(r["result"]["instructions"], INSTRUCTIONS);
    }
}
