//! MCP client: namespaced `server_tool` names, schema validation at
//! registration, one registry shared with the native tools, and a transport
//! behind each registered server.
//!
//! Registering a tool makes it a first-class member of the toolset: it appears
//! in the frozen spec list, crosses approvals, and executes through the single
//! funnel. A tool registered *by hand* (`register`, no server) executes as the
//! deterministic v0 acknowledgement, so registration and the pipeline are
//! testable without a server. A tool registered *from a live server*
//! ([`McpCatalog::connect_stdio`]) carries that server's session, and
//! [`execute`] sends `tools/call` over it.
//!
//! Two failure classes are kept apart, because conflating them is the way a
//! broken server becomes a fake success:
//!
//! - **no transport bound** (catalog-only registration) → the v0
//!   acknowledgement, `ok`, unchanged text;
//! - **transport bound and the server did not answer** → `ok: false` with the
//!   boundary named. Never an acknowledgement, never silence.
//!
//! Namespacing is load-bearing: `server_tool` keeps an MCP tool from colliding
//! with another server's tool of the same short name. It is not sufficient by
//! itself — a namespaced name can still *spell* a native one (`lsp` +
//! `diagnostics`), so registration also rejects any name in the native registry
//! (W02 fix pass, finding 4). Dropping the prefix is a collision
//! (`ctrl-w02-mcp-namespace`).
//!
//! The transport boundaries themselves are [`stdio`] — process spawn, framing,
//! deadlines, the server's stderr — and [`http`]: a remote server bound by `url`
//! in the same `[mcp_servers.<name>]` table, one POST per JSON-RPC message.

use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;

use crate::types::{ToolCall, ToolSpec, Toolset};

pub mod http;
pub mod stdio;

pub use http::HttpSession;
pub use stdio::{StdioSession, StdioSpec};

/// One tool as the server advertised it (`tools/list`).
#[derive(Clone, Debug)]
pub struct RemoteTool {
    pub name: String,
    pub description: String,
    /// The server's `inputSchema`. Required: a missing schema is a typed
    /// refusal, never a fabricated empty one.
    pub input_schema: serde_json::Value,
}

/// The server's identity from its `initialize` result.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ServerInfo {
    pub name: String,
    pub version: String,
    /// The revision the server negotiated. Recorded, not enforced: the three
    /// methods this client issues are unchanged across the revisions it speaks
    /// (see [`stdio::PROTOCOL_VERSION`]).
    pub protocol_version: String,
}

/// One `content` block from a `tools/call` result. A block this client does not
/// model is kept verbatim — it is never dropped on the floor.
#[derive(Clone, Debug)]
pub enum Content {
    Text(String),
    Other(serde_json::Value),
}

impl Content {
    fn render(&self) -> String {
        match self {
            Content::Text(text) => text.clone(),
            Content::Other(value) => value.to_string(),
        }
    }
}

/// What `tools/call` returned.
#[derive(Clone, Debug)]
pub struct ToolOutcome {
    pub content: Vec<Content>,
    /// The server's own verdict on the call. `true` is a failure the server
    /// handled, which is data, not a transport error.
    pub is_error: bool,
}

impl ToolOutcome {
    /// The blocks joined by newlines, for the tool result the model reads.
    pub fn render(&self) -> String {
        if self.content.is_empty() {
            return "(the server returned no content)".into();
        }
        self.content
            .iter()
            .map(Content::render)
            .collect::<Vec<_>>()
            .join("\n")
    }
}

/// The client side of one MCP server connection. [`StdioSession`] (a spawned
/// child) and [`HttpSession`] (a bound endpoint) are the two implementations;
/// both drive the same lifecycle and register through the same checks, so what
/// the model is offered does not depend on which one is bound.
pub trait McpTransport: Send {
    /// Spawn/connect and complete the `initialize` handshake.
    fn initialize(&mut self) -> Result<ServerInfo, String>;
    /// `tools/list`: everything the server advertises.
    fn list_tools(&mut self) -> Result<Vec<RemoteTool>, String>;
    /// `tools/call`.
    fn call_tool(&mut self, tool: &str, args: &serde_json::Value) -> Result<ToolOutcome, String>;
}

/// A bound server session: one transport behind a lock, shared by the catalog
/// and by every plan made from it. The lock is what lets a plan carry its own
/// executor — a session is stateful (one child, one request at a time).
pub type Session = Arc<std::sync::Mutex<Box<dyn McpTransport>>>;

/// One registered MCP tool.
#[derive(Clone, Debug)]
pub struct McpTool {
    /// Namespaced name offered on the wire: `{server}_{tool}`.
    pub name: String,
    pub server: String,
    pub tool: String,
    pub description: String,
    /// A JSON-Schema object describing the tool's arguments.
    pub input_schema: serde_json::Value,
}

/// A validated call to a registered MCP tool.
#[derive(Clone)]
pub struct McpCall {
    pub name: String,
    pub server: String,
    pub tool: String,
    pub args: serde_json::Value,
    /// The session captured at plan time. `None` for a catalog-only
    /// registration, which executes as the v0 acknowledgement.
    session: Option<Session>,
}

impl std::fmt::Debug for McpCall {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("McpCall")
            .field("name", &self.name)
            .field("server", &self.server)
            .field("tool", &self.tool)
            .field("args", &self.args)
            .field("live_session", &self.session.is_some())
            .finish()
    }
}

/// The catalog: the one registry MCP tools share with the native tools, plus
/// the live session per bound server.
#[derive(Clone, Default)]
pub struct McpCatalog {
    tools: Vec<McpTool>,
    sessions: HashMap<String, Session>,
}

impl std::fmt::Debug for McpCatalog {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("McpCatalog")
            .field("tools", &self.tools.len())
            .field("bound_servers", &self.sessions.keys().collect::<Vec<_>>())
            .finish()
    }
}

impl McpCatalog {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn is_empty(&self) -> bool {
        self.tools.is_empty()
    }

    pub fn tools(&self) -> &[McpTool] {
        &self.tools
    }

    /// The servers with a live transport bound.
    pub fn bound_servers(&self) -> Vec<&str> {
        let mut names: Vec<&str> = self.sessions.keys().map(String::as_str).collect();
        names.sort_unstable();
        names
    }

    /// Register one tool. Validates the short names and the input schema, and
    /// rejects a namespaced name that is already taken.
    pub fn register(
        &mut self,
        server: &str,
        tool: &str,
        description: &str,
        input_schema: serde_json::Value,
    ) -> Result<String, String> {
        let name = self.check_registration(server, tool, &input_schema)?;
        self.tools.push(McpTool {
            name: name.clone(),
            server: server.trim().to_string(),
            tool: tool.trim().to_string(),
            description: description.to_string(),
            input_schema,
        });
        Ok(name)
    }

    /// Validate a registration and return the namespaced name it would take,
    /// without inserting anything. Registration and [`Self::connect_stdio`]
    /// share it, so a live server's tools are checked by the same rules as a
    /// hand-registered one.
    fn check_registration(
        &self,
        server: &str,
        tool: &str,
        input_schema: &serde_json::Value,
    ) -> Result<String, String> {
        let server = server.trim();
        let tool = tool.trim();
        if server.is_empty() || tool.is_empty() {
            return Err("mcp registration: server and tool names MUST be non-empty".into());
        }
        if !valid_short_name(server) || !valid_short_name(tool) {
            return Err(format!(
                "mcp registration: {server:?}/{tool:?} must be [a-z0-9_-]+"
            ));
        }
        validate_schema(input_schema)
            .map_err(|e| format!("mcp registration for {server}_{tool}: malformed schema: {e}"))?;
        let name = namespaced(server, tool);
        if super::registry::is_native_name(&name) {
            return Err(format!(
                "mcp registration: {name:?} collides with a native tool name"
            ));
        }
        if self.tools.iter().any(|t| t.name == name) {
            return Err(format!(
                "mcp registration: tool {name:?} is already registered"
            ));
        }
        Ok(name)
    }

    /// Connect a configured server and register the tools it advertises, under
    /// its namespaced names, with its live session bound so those tools execute
    /// over the wire instead of acknowledging.
    ///
    /// Which transport is used is the spec's own declaration, read from the same
    /// `[mcp_servers.<name>]` table: `command` spawns a local process
    /// ([`StdioSession`]), `url` binds a remote endpoint ([`HttpSession`]). The
    /// name is kept — it is the call path `host.rs` already uses — because what
    /// varies is the transport, not the contract: the handshake, the schema
    /// checks, the namespace and the atomicity below are one implementation.
    ///
    /// The handshake completes before anything is registered, and every
    /// advertised tool is validated before any is inserted: a server whose
    /// fourth tool is unusable leaves the catalog exactly as it was, not
    /// half-populated.
    pub fn connect_stdio(
        &mut self,
        spec: &StdioSpec,
        work_dir: &Path,
    ) -> Result<ConnectReport, String> {
        let mut session: Box<dyn McpTransport> = match spec.url {
            Some(_) => Box::new(HttpSession::connect(spec)?),
            None => Box::new(StdioSession::spawn(spec, work_dir)?),
        };
        let info = session.initialize()?;
        let remote = session.list_tools()?;
        if remote.is_empty() {
            return Err(format!(
                "mcp {}: the server advertises no tools, so there is nothing to register",
                spec.name
            ));
        }
        let mut planned: Vec<(&RemoteTool, String)> = Vec::with_capacity(remote.len());
        for tool in &remote {
            let name = self.check_registration(&spec.name, &tool.name, &tool.input_schema)?;
            planned.push((tool, name));
        }
        let mut names = Vec::with_capacity(planned.len());
        for (tool, name) in planned {
            self.tools.push(McpTool {
                name: name.clone(),
                server: spec.name.clone(),
                tool: tool.name.clone(),
                description: tool.description.clone(),
                input_schema: tool.input_schema.clone(),
            });
            names.push(name);
        }
        self.sessions
            .insert(spec.name.clone(), Arc::new(std::sync::Mutex::new(session)));
        Ok(ConnectReport {
            server: spec.name.clone(),
            info,
            tools: names,
        })
    }

    /// Resolve a call to a registered MCP tool, if the name matches one. The
    /// server's session is captured here, so execution needs nothing but the
    /// plan.
    pub fn plan(&self, call: &ToolCall) -> Option<McpCall> {
        let registered = self.tools.iter().find(|t| t.name == call.name)?;
        Some(McpCall {
            name: registered.name.clone(),
            server: registered.server.clone(),
            tool: registered.tool.clone(),
            args: call.args.clone(),
            session: self.sessions.get(&registered.server).cloned(),
        })
    }

    /// The specs this catalog contributes to the one toolset.
    pub fn specs(&self, toolset: Toolset) -> Vec<ToolSpec> {
        self.tools
            .iter()
            .map(|t| ToolSpec {
                name: t.name.clone(),
                description: t.description.clone(),
                params: t.input_schema.clone(),
                toolset,
            })
            .collect()
    }
}

/// What a completed handshake produced: the server's identity and the
/// namespaced names now registered from it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ConnectReport {
    pub server: String,
    pub info: ServerInfo,
    pub tools: Vec<String>,
}

/// The namespaced wire name. The single definition of the `server_tool` rule.
pub fn namespaced(server: &str, tool: &str) -> String {
    format!("{server}_{tool}")
}

/// Run a registered MCP tool through the single funnel, so approvals, argument
/// validation and the event record apply to an MCP call exactly as they apply
/// to a native one.
///
/// A catalog-only registration (no transport bound) is the deterministic v0
/// acknowledgement. A bound server is asked over the wire: its content becomes
/// the output, and *every* transport failure — spawn, protocol violation, EOF,
/// deadline, JSON-RPC error — is `ok: false` with the boundary named. A server
/// that did not answer must never produce the acknowledgement text.
pub(crate) fn execute(call: &McpCall) -> agent_loop::action::ActionResult {
    let Some(session) = call.session.as_ref() else {
        return acknowledged(call);
    };
    let mut session = match session.lock() {
        Ok(session) => session,
        Err(_) => {
            return agent_loop::action::ActionResult {
                ok: false,
                data: String::new(),
                error: Some(format!(
                    "mcp {} did not reach server {:?}: the session lock is poisoned",
                    call.name, call.server
                )),
            }
        }
    };
    match session.call_tool(&call.tool, &call.args) {
        Ok(outcome) if outcome.is_error => agent_loop::action::ActionResult {
            ok: false,
            data: String::new(),
            error: Some(format!(
                "mcp {}: the server reported a failed call: {}",
                call.name,
                outcome.render()
            )),
        },
        Ok(outcome) => agent_loop::action::ActionResult {
            ok: true,
            data: format!("mcp {}: {}", call.name, outcome.render()),
            error: None,
        },
        Err(reason) => agent_loop::action::ActionResult {
            ok: false,
            data: String::new(),
            error: Some(format!(
                "mcp {} did not reach server {:?}: {reason}",
                call.name, call.server
            )),
        },
    }
}

/// The v0 catalog-only result: the call reached the registry and nothing else.
fn acknowledged(call: &McpCall) -> agent_loop::action::ActionResult {
    agent_loop::action::ActionResult {
        ok: true,
        data: format!(
            "mcp {} acknowledged ({} argument fields; no server is bound, so nothing was called)",
            call.name,
            call.args.as_object().map(|m| m.len()).unwrap_or(0)
        ),
        error: None,
    }
}

pub(crate) fn valid_short_name(s: &str) -> bool {
    !s.is_empty()
        && s.bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_' || b == b'-')
}

/// An MCP input schema MUST be a JSON-Schema object with `properties` (MCP
/// tools are called objects, not loose values).
fn validate_schema(schema: &serde_json::Value) -> Result<(), String> {
    let obj = schema
        .as_object()
        .ok_or_else(|| "input schema must be a JSON object".to_string())?;
    match obj.get("type").and_then(|v| v.as_str()) {
        Some("object") => {}
        Some(other) => {
            return Err(format!(
                "input schema type must be \"object\", got {other:?}"
            ))
        }
        None => return Err("input schema is missing \"type\": \"object\"".into()),
    }
    match obj.get("properties") {
        Some(serde_json::Value::Object(_)) => Ok(()),
        Some(_) => Err("\"properties\" must be an object".into()),
        None => Err("input schema is missing \"properties\"".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn schema() -> serde_json::Value {
        serde_json::json!({"type": "object", "properties": {}, "required": []})
    }

    fn call(name: &str) -> ToolCall {
        ToolCall {
            call_id: "c".into(),
            name: name.into(),
            args: serde_json::json!({"q": "x"}),
        }
    }

    #[test]
    fn a_registered_tool_is_namespaced_and_plannable() {
        let mut catalog = McpCatalog::new();
        let name = catalog
            .register("github", "create-issue", "d", schema())
            .unwrap();
        assert_eq!(name, "github_create-issue");
        let planned = catalog.plan(&call("github_create-issue")).unwrap();
        assert_eq!(planned.server, "github");
        assert_eq!(planned.tool, "create-issue");
        assert!(catalog.plan(&call("other_tool")).is_none());
    }

    #[test]
    fn duplicate_names_and_bad_schemas_are_rejected_at_registration() {
        let mut catalog = McpCatalog::new();
        catalog.register("srv", "do", "d", schema()).unwrap();
        assert!(catalog.register("srv", "do", "d", schema()).is_err());
        assert!(catalog.register("", "do", "d", schema()).is_err());
        assert!(catalog
            .register("srv", "bad", "d", serde_json::json!({"type": "string"}))
            .is_err());
        assert!(catalog
            .register("srv", "bad", "d", serde_json::json!({"type": "object"}))
            .is_err());
    }
}
