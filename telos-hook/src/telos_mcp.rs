//! `telos-mcp` — the one MCP surface per agent session (Orca item 187).
//!
//! One front process, no async runtime, nothing loaded at start. It serves:
//!
//! * the telos harness tools in-process (`harness_state|generate|phase|verify|authorize`), the same `HarnessServer`
//!   that `telos-hook harness-mcp` serves;
//! * the conduit session tools (`sessions_list`, `sessions_timeline`, `session_get`, `usage_summary`,
//!   `events_summary`), forwarded to `conduit-sessions serve`, which opens its store per call;
//! * the webfold search tools (`webfold_folder_search`, `webfold_index_file_search`, `webfold_index_stats`,
//!   `webfold_index_update`), forwarded to `webfold-mcp`.
//!
//! A forwarded server is spawned on the first call that needs it, never at `initialize` or `tools/list` (the tool
//! schemas below are static), so an idle session costs only this process. This replaces `memoryfold-mcp`, which replayed
//! its whole kvlog into RAM per session.
//!
//! Environment: `TELOS_MCP_SESSIONS_BIN` (default `conduit-sessions`) and `TELOS_MCP_WEBFOLD_BIN` (default
//! `webfold-mcp`) name the child programs; both are resolved through `PATH`.

use std::collections::BTreeMap;
use std::sync::Mutex;

use conduit_mcp::client::{McpTransport, StdioSession, StdioSpec};
use conduit_mcp::{serve_stdio, CallError, Describe, Handler, ServerInfo, Tool, ToolResult};
use serde_json::{json, Map, Value};
use telos_hook::harness::mcp::HarnessServer;

/// Which child owns a forwarded tool.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Child {
    Sessions,
    Webfold,
}

/// The static tool table for the forwarded tools: (child, name, description, JSON Schema properties, required).
fn forwarded() -> Vec<(Child, Tool)> {
    let filters = json!({
        "project": {"type": "string", "description": "Working-directory prefix, or the project tag."},
        "source": {"type": "string", "description": "pi | claude-code | opencode | codex"},
        "since": {"type": "string", "description": "RFC 3339 time or YYYY-MM-DD; keep records active at or after it."},
        "org": {"type": "string"}, "fleet": {"type": "string"}, "device": {"type": "string"},
        "key_id": {"type": "string", "description": "An API key IDENTIFIER, never the key."},
    });
    let with = |extra: Value| {
        let mut p = filters.as_object().cloned().unwrap_or_default();
        p.extend(extra.as_object().cloned().unwrap_or_default());
        Value::Object(p)
    };
    let limit = json!({"limit": {"type": "integer", "minimum": 1, "maximum": 500, "default": 50}});
    let top = |d: u64| json!({"type": "integer", "minimum": 1, "maximum": 1000, "default": d});
    vec![
        (Child::Sessions, Tool::new("sessions_list", "List recorded agent sessions, newest activity first: source, project, branch, model, token usage, estimated cost, checkpoints and +/- lines.",
            json!({"type": "object", "properties": with(limit.clone()), "additionalProperties": false}))),
        (Child::Sessions, Tool::new("sessions_timeline", "The Timeline: sessions grouped by UTC day, newest day first, each day with token and cost totals.",
            json!({"type": "object", "properties": with(limit), "additionalProperties": false}))),
        (Child::Sessions, Tool::new("session_get", "One recorded session in full (models, files touched, usage by model/day, cost) with its checkpoints.",
            json!({"type": "object", "properties": {"id": {"type": "string", "description": "`{source}:{session}` from sessions_list"}}, "required": ["id"], "additionalProperties": false}))),
        (Child::Sessions, Tool::new("usage_summary", "Token usage and ESTIMATED cost, grouped by day, model, source, project, org, fleet, device or key_id.",
            json!({"type": "object", "properties": with(json!({"group_by": {"type": "string", "enum": ["day", "model", "source", "project", "org", "fleet", "device", "key_id"], "default": "day"}})), "additionalProperties": false}))),
        (Child::Sessions, Tool::new("events_summary", "Roll up OTel-shaped events by key_id, org, fleet, device, project, agent, name, tool, model or day: count, errors, duration p50/p95, usage, cost.",
            json!({"type": "object", "properties": with(json!({"group_by": {"type": "string", "default": "day"}})), "additionalProperties": false}))),
        (Child::Webfold, Tool::new("webfold_folder_search", "Ranked passage search (BM25) over a local folder: returns path:first-last line ranges with a snippet, a bounded read (skips .git, target, node_modules and symlinks; files over 1 MiB are not read). Point it at agent transcript roots to answer 'what did we decide about X'; it returns matching passages, not turn objects.",
            json!({"type": "object", "properties": {
                "dir": {"type": "string"}, "query": {"type": "string"},
                "limit": {"type": "integer", "minimum": 1, "maximum": 100, "default": 10},
                "semantic": {"type": "boolean", "default": false},
                "regex": {"type": "boolean", "default": false}}, "required": ["dir", "query"]}))),
        (Child::Webfold, Tool::new("webfold_index_file_search", "Search a serialized Webfold index JSONL artifact without recrawling.",
            json!({"type": "object", "properties": {"path": {"type": "string"}, "query": {"type": "string"}, "top": top(10)}, "required": ["path", "query"]}))),
        (Child::Webfold, Tool::new("webfold_index_stats", "Inspect a persistent Webfold index JSONL artifact.",
            json!({"type": "object", "properties": {"path": {"type": "string"}}, "required": ["path"]}))),
        (Child::Webfold, Tool::new("webfold_index_update", "Crawl and merge extracted pages into a deduped persistent Webfold index JSONL artifact.",
            json!({"type": "object", "properties": {"path": {"type": "string"}, "seed_url": {"type": "string"},
                "max_pages": {"type": "integer", "minimum": 1, "maximum": 10000, "default": 50},
                "depth": {"type": "integer", "minimum": 0, "maximum": 20, "default": 2},
                "timeout_seconds": {"type": "integer", "minimum": 1, "maximum": 1800, "default": 300}}, "required": ["path", "seed_url"]}))),
    ]
}

/// A child server spawned on first use and kept for the life of this process.
struct Lazy {
    env_var: &'static str,
    default_bin: &'static str,
    args: &'static [&'static str],
    session: Mutex<Option<StdioSession>>,
}

impl Lazy {
    const fn new(env_var: &'static str, default_bin: &'static str, args: &'static [&'static str]) -> Self {
        Self { env_var, default_bin, args, session: Mutex::new(None) }
    }

    fn spec(&self) -> StdioSpec {
        let command = std::env::var(self.env_var)
            .ok()
            .filter(|v| !v.trim().is_empty())
            .unwrap_or_else(|| self.default_bin.to_string());
        StdioSpec {
            name: self.default_bin.to_string(),
            command: Some(command),
            args: self.args.iter().map(|a| a.to_string()).collect(),
            env: BTreeMap::new(),
            cwd: None,
            url: None,
            token: None,
            headers: BTreeMap::new(),
            timeout_ms: 120_000,
        }
    }

    fn call(&self, tool: &str, arguments: &Value) -> ToolResult {
        let mut guard = match self.session.lock() {
            Ok(g) => g,
            Err(p) => p.into_inner(),
        };
        if guard.is_none() {
            let cwd = std::env::current_dir().unwrap_or_else(|_| std::path::PathBuf::from("/"));
            match StdioSession::spawn(&self.spec(), &cwd) {
                Ok(mut s) => match s.initialize() {
                    Ok(_) => *guard = Some(s),
                    Err(e) => return ToolResult::error(format!("{}: initialize failed: {e}", self.default_bin)),
                },
                Err(e) => return ToolResult::error(format!("{}: cannot start: {e}", self.default_bin)),
            }
        }
        let Some(session) = guard.as_mut() else {
            return ToolResult::error(format!("{}: no session", self.default_bin));
        };
        match session.call_tool(tool, arguments) {
            Ok(outcome) if outcome.is_error => ToolResult::error(outcome.render()),
            Ok(outcome) => ToolResult::text(outcome.render()),
            Err(e) => {
                // A dead or wedged child is dropped so the next call starts a fresh one.
                *guard = None;
                ToolResult::error(format!("{}: {e}", self.default_bin))
            }
        }
    }
}

pub struct TelosMcp {
    harness: HarnessServer,
    sessions: Lazy,
    webfold: Lazy,
}

impl TelosMcp {
    pub fn new() -> Self {
        Self {
            harness: HarnessServer,
            sessions: Lazy::new("TELOS_MCP_SESSIONS_BIN", "conduit-sessions", &["serve"]),
            webfold: Lazy::new("TELOS_MCP_WEBFOLD_BIN", "webfold-mcp", &[]),
        }
    }
}

impl Describe for TelosMcp {
    fn info(&self) -> ServerInfo {
        let mut info = ServerInfo::new("telos-mcp", env!("CARGO_PKG_VERSION"));
        info.instructions = self.harness.info().instructions;
        info
    }

    fn tools(&self) -> Vec<Tool> {
        let mut tools = self.harness.tools();
        tools.extend(forwarded().into_iter().map(|(_, t)| t));
        tools
    }
}

impl Handler for TelosMcp {
    fn call(&self, name: &str, arguments: Value) -> Result<ToolResult, CallError> {
        if let Some((child, _)) = forwarded().into_iter().find(|(_, t)| t.name == name) {
            let args: Value = Value::Object(arguments.as_object().cloned().unwrap_or_else(Map::new));
            return Ok(match child {
                Child::Sessions => self.sessions.call(name, &args),
                Child::Webfold => self.webfold.call(name, &args),
            });
        }
        self.harness.call(name, arguments)
    }
}

fn main() -> std::process::ExitCode {
    let stdin = std::io::stdin();
    let mut out = std::io::stdout();
    match serve_stdio(&TelosMcp::new(), stdin.lock(), &mut out) {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("telos-mcp: stdio: {e}");
            std::process::ExitCode::from(1)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use conduit_mcp::{handle_line, LATEST_PROTOCOL};

    fn rpc(server: &TelosMcp, req: Value) -> Value {
        serde_json::from_str(&handle_line(server, &req.to_string()).expect("a response")).expect("json")
    }

    fn names(server: &TelosMcp) -> Vec<String> {
        let init = json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":LATEST_PROTOCOL,"capabilities":{},"clientInfo":{"name":"t","version":"0"}}});
        let _ = rpc(server, init);
        let r = rpc(server, json!({"jsonrpc":"2.0","id":2,"method":"tools/list"}));
        r["result"]["tools"].as_array().unwrap().iter().map(|t| t["name"].as_str().unwrap().to_string()).collect()
    }

    #[test]
    fn lists_harness_session_and_search_tools_without_spawning_a_child() {
        // A child that cannot exist: listing must not touch it.
        let server = TelosMcp::new();
        let n = names(&server);
        for want in [
            "harness_state", "harness_generate", "harness_phase", "harness_verify", "harness_authorize",
            "sessions_list", "sessions_timeline", "session_get", "usage_summary", "events_summary",
            "webfold_folder_search", "webfold_index_file_search", "webfold_index_stats", "webfold_index_update",
        ] {
            assert!(n.iter().any(|x| x == want), "missing {want}: {n:?}");
        }
        assert!(server.sessions.session.lock().unwrap().is_none());
        assert!(server.webfold.session.lock().unwrap().is_none());
    }

    #[test]
    fn a_forwarded_tool_whose_child_is_missing_is_a_tool_error_not_a_crash() {
        std::env::set_var("TELOS_MCP_SESSIONS_BIN", "/nonexistent/telos-mcp-test-child");
        let server = TelosMcp::new();
        let r = rpc(&server, json!({"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"sessions_list","arguments":{}}}));
        assert_eq!(r["result"]["isError"], json!(true), "{r}");
        assert!(r["result"]["content"][0]["text"].as_str().unwrap().contains("cannot start"));
    }

    #[test]
    fn an_unknown_tool_is_a_protocol_error() {
        let server = TelosMcp::new();
        let r = rpc(&server, json!({"jsonrpc":"2.0","id":4,"method":"tools/call","params":{"name":"claim_add","arguments":{}}}));
        assert!(r.get("error").is_some(), "{r}");
    }
}
