//! `telos-hook harness-mcp` — the harness as an MCP server.
//!
//! The protocol is `conduit-mcp`'s (framing, `initialize` with version
//! negotiation, `ping`, `tools/list`, `tools/call` validation, notifications,
//! JSON-RPC error codes) — the same core `telos-runtime-mcp` uses since telos#32. This
//! file supplies only the tools and their arguments, which is the whole point of
//! that crate: one correct implementation of the protocol, no per-server copies.
//!
//! `conduit` federates this server as the upstream `telos`, so a runtime sees
//! `telos_harness_state`, `telos_harness_generate`, `telos_harness_phase`,
//! `telos_harness_verify` and `telos_harness_authorize`. Every runtime therefore
//! reads and updates its *own* harness — keyed by the task or session id it
//! exports — instead of sharing the repo-root slot that is being retired.

use crate::harness::{
    ctx_for, do_authorize, do_generate, do_phase, do_state, do_verify, session_from_env,
    task_from_env,
};
use conduit_mcp::{serve_stdio, CallError, Describe, Handler, ServerInfo, Tool, ToolResult};
use serde_json::{json, Map, Value};

const INSTRUCTIONS: &str = "\
The per-task harness. It is keyed by (task id | session id, repository), so two tasks in one \
repository never see or overwrite each other's harness, and nothing is written inside a repository.

The loop: harness_generate once per task, plan against the numbered constraints (rank 0 is a \
refusal), harness_verify after each step, harness_phase as you move. harness_state answers \
FRESH | STALE | ABSENT; STALE means a source document or the task changed, so re-generate.";

/// The MCP server. Stateless: every call resolves its own key from the arguments
/// and the environment the runtime exported.
pub struct HarnessServer;

/// The key arguments every tool takes, plus the tool's own, as one JSON Schema.
fn schema(extra: Value, required: &[&str]) -> Value {
    let mut props = Map::new();
    for (name, description) in [
        ("repo", "A path inside the repository. Defaults to the server's working directory."),
        ("task_id", "The task this harness belongs to (the Operately task id). Defaults to $TELOS_TASK_ID, else the session id."),
        ("session_id", "The runtime's session id, used when there is no task id."),
        ("store", "Override the durable store directory (defaults to ~/.local/state/telos/harness)."),
    ] {
        props.insert(name.to_string(), json!({"type": "string", "description": description}));
    }
    if let Some(extra) = extra.as_object() {
        for (k, v) in extra {
            props.insert(k.clone(), v.clone());
        }
    }
    json!({"type": "object", "properties": props, "required": required})
}

impl Describe for HarnessServer {
    fn info(&self) -> ServerInfo {
        let mut info = ServerInfo::new("telos-harness", env!("CARGO_PKG_VERSION"));
        info.instructions = Some(INSTRUCTIONS.to_string());
        info
    }

    fn tools(&self) -> Vec<Tool> {
        vec![
            Tool::new(
                "harness_state",
                "The state of THIS task's harness in this repository: phase, counts, and FRESH | STALE | ABSENT.",
                schema(json!({}), &[]),
            ),
            Tool::new(
                "harness_generate",
                "Compile the constraint list for a task and file it under its key. Re-generate when the state says STALE.",
                schema(
                    json!({
                        "task": {"type": "string", "description": "What this task is, in one or two sentences."},
                        "phase": {"type": "string", "description": "The starting phase label (default: Harness)."}
                    }),
                    &["task"],
                ),
            ),
            Tool::new(
                "harness_phase",
                "Move this task's phase. A phase is recorded, not overwritten: the history keeps every phase.",
                schema(json!({"phase": {"type": "string", "description": "The new phase label."}}), &["phase"]),
            ),
            Tool::new(
                "harness_verify",
                "Run this task's verification steps and record a receipt for each. Reports what ran and what it returned.",
                schema(json!({}), &[]),
            ),
            Tool::new(
                "harness_authorize",
                "Ask the engine whether one action is authorised: kind `edit` with a file path, or `bash` with a command.",
                schema(
                    json!({
                        "kind": {"type": "string", "enum": ["edit", "bash"]},
                        "target": {"type": "string", "description": "The file path (edit) or the shell command (bash)."}
                    }),
                    &["kind", "target"],
                ),
            ),
        ]
    }
}

impl Handler for HarnessServer {
    fn call(&self, name: &str, arguments: Value) -> Result<ToolResult, CallError> {
        // The tool name is checked before anything else: an unknown tool is a
        // protocol error, not a failure of this server's identity or store.
        if !matches!(
            name,
            "harness_state"
                | "harness_generate"
                | "harness_phase"
                | "harness_verify"
                | "harness_authorize"
        ) {
            return Err(CallError::UnknownTool(name.to_string()));
        }
        // The policy in force is read at every call: this server is long-lived, and `harness_generate` delivers the
        // deployed rule texts and `harness_authorize` judges by the deployed tables, whatever the deployment holds
        // now (G2 of the item 637 review). `load` installs the tables it read for this thread.
        let _policy = crate::policy_reader::load();
        let mut argv: Vec<String> = Vec::new();
        for (key, flag) in [
            ("repo", "--repo"),
            ("task_id", "--task-id"),
            ("session_id", "--session-id"),
            ("store", "--store"),
        ] {
            if let Some(v) = arguments.get(key).and_then(Value::as_str) {
                if !v.trim().is_empty() {
                    argv.push(flag.to_string());
                    argv.push(v.to_string());
                }
            }
        }
        let ctx = ctx_for(&argv, None).map_err(CallError::Internal)?;
        let result = match name {
            "harness_state" => do_state(&ctx),
            "harness_generate" => {
                let task = arguments
                    .get("task")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .trim()
                    .to_string();
                if task.is_empty() {
                    return Err(CallError::InvalidArguments(
                        "harness_generate needs a `task`".into(),
                    ));
                }
                let phase = arguments.get("phase").and_then(Value::as_str);
                do_generate(&ctx, &task, phase)
            }
            "harness_phase" => {
                let phase = arguments
                    .get("phase")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .trim()
                    .to_string();
                if phase.is_empty() {
                    return Err(CallError::InvalidArguments(
                        "harness_phase needs a `phase`".into(),
                    ));
                }
                do_phase(&ctx, &phase)
            }
            "harness_verify" => do_verify(&ctx, true),
            "harness_authorize" => {
                let kind = arguments.get("kind").and_then(Value::as_str).unwrap_or("");
                let target = arguments
                    .get("target")
                    .and_then(Value::as_str)
                    .unwrap_or("");
                if kind.is_empty() || target.is_empty() {
                    return Err(CallError::InvalidArguments(
                        "harness_authorize needs `kind` and `target`".into(),
                    ));
                }
                do_authorize(&ctx, kind, target)
            }
            other => return Err(CallError::UnknownTool(other.to_string())),
        };
        match result {
            Ok(v) => {
                let text = render(&v);
                Ok(ToolResult::text(text).with_structured(v))
            }
            Err(_code) => Ok(ToolResult::error(format!(
                "{} failed for {}: the engine refused or could not read the store",
                name,
                ctx.key.uri()
            ))),
        }
    }
}

/// The text a caller (and, through conduit, a model) reads.
///
/// `harness_state` is always prose, whether or not a harness exists: the key and the
/// verdict on the first line, then the counts. The machine-readable copy is in
/// `structuredContent`, so a text consumer never has to tell JSON from prose.
fn render(v: &Value) -> String {
    if let (Some(key), Some(status)) = (
        v.get("key").and_then(Value::as_str),
        v.get("status").and_then(Value::as_str),
    ) {
        let mut out = format!("{key} — {status}\n");
        match v.get("state").and_then(|s| s.as_object()) {
            Some(s) => {
                out.push_str(&format!(
                    "task: {}\nphase: {}\n",
                    s.get("task").and_then(Value::as_str).unwrap_or(""),
                    s.get("phase").and_then(Value::as_str).unwrap_or(""),
                ));
                out.push_str(&format!(
                    "constraints: {} · steps: {} · receipts: {} · records: {}\n",
                    s.get("constraints").unwrap_or(&Value::Null),
                    s.get("steps").unwrap_or(&Value::Null),
                    s.get("receipts").unwrap_or(&Value::Null),
                    s.get("records").unwrap_or(&Value::Null),
                ));
                if let Some(reason) = s.get("stale_reason").and_then(Value::as_str) {
                    out.push_str(&format!("stale because: {reason}\n"));
                }
            }
            None => out.push_str("no harness has been generated for this key yet\n"),
        }
        return out;
    }
    serde_json::to_string_pretty(v).unwrap_or_else(|_| v.to_string())
}

/// Run the stdio server until stdin closes.
pub fn serve() -> Result<(), String> {
    let stdin = std::io::stdin();
    let mut out = std::io::stdout();
    serve_stdio(&HarnessServer, stdin.lock(), &mut out).map_err(|e| format!("stdio: {e}"))
}

/// The identity the server will key against, for the operator's stderr.
pub fn identity_hint() -> String {
    match task_from_env().or_else(session_from_env) {
        Some(id) => format!("identity: {id}"),
        None => {
            "identity: NONE — set TELOS_TASK_ID (or run inside a session that exports one)".into()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use conduit_mcp::{handle_line, LATEST_PROTOCOL};

    fn call(server: &HarnessServer, line: &str) -> Value {
        let reply = handle_line(server, line).expect("a reply");
        serde_json::from_str(&reply).unwrap()
    }

    #[test]
    fn initialize_answers_with_the_protocol_core_and_says_whose_harness_it_is() {
        let v = call(
            &HarnessServer,
            r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18"}}"#,
        );
        assert_eq!(v["result"]["protocolVersion"], LATEST_PROTOCOL);
        assert_eq!(v["result"]["serverInfo"]["name"], "telos-harness");
        assert!(v["result"]["instructions"]
            .as_str()
            .unwrap()
            .contains("keyed by"));
    }

    #[test]
    fn every_harness_tool_is_listed_with_a_schema() {
        let v = call(
            &HarnessServer,
            r#"{"jsonrpc":"2.0","id":2,"method":"tools/list"}"#,
        );
        let names: Vec<&str> = v["result"]["tools"]
            .as_array()
            .unwrap()
            .iter()
            .map(|t| t["name"].as_str().unwrap())
            .collect();
        assert_eq!(
            names,
            vec![
                "harness_state",
                "harness_generate",
                "harness_phase",
                "harness_verify",
                "harness_authorize"
            ]
        );
        for t in v["result"]["tools"].as_array().unwrap() {
            assert_eq!(t["inputSchema"]["type"], "object", "{t}");
            assert!(
                t["inputSchema"]["properties"]["repo"]["type"] == "string",
                "{t}"
            );
        }
        assert_eq!(
            v["result"]["tools"][1]["inputSchema"]["required"],
            json!(["task"])
        );
    }

    #[test]
    fn an_unknown_tool_is_a_protocol_error_not_a_tool_failure() {
        let v = call(
            &HarnessServer,
            r#"{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"nope","arguments":{}}}"#,
        );
        assert_eq!(v["error"]["code"], -32602);
    }

    #[test]
    fn a_notification_gets_no_reply() {
        assert!(handle_line(
            &HarnessServer,
            r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#
        )
        .is_none());
    }
}
