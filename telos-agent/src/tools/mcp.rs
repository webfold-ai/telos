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

use conduit_mcp::client::document::{self, DocumentKey};
use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::Arc;

use crate::types::{ToolCall, ToolSpec, Toolset};

// The client itself (both transports, the shared types and the spec validation) is `conduit-mcp`'s `client` module. This
// crate keeps what is its own: the catalog, the path jail a stdio server's `cwd` must stay inside, and reading
// `[mcp_servers.<name>]` out of its TOML config.
pub use conduit_mcp::client::{
    http, stdio, ClientIdentity, Content, HttpSession, McpTransport, RemoteTool, ServerInfo,
    StdioSession, StdioSpec, ToolOutcome,
};

mod spec;
pub use spec::{StdioSpecExt, MCP_SERVERS_KEY};

/// What this crate announces in `initialize`.
fn identity() -> ClientIdentity {
    ClientIdentity::new("telos-agent", env!("CARGO_PKG_VERSION"))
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
    // Clones of an approved plan are retries of one operation. An entropy
    // failure stays a failed plan, never an unkeyed network request.
    document_key: Option<Result<DocumentKey, String>>,
}

impl McpCall {
    /// The host can retain this before submission, including across reconnects.
    pub fn document_key(&self) -> Result<Option<&str>, &str> {
        self.document_key
            .as_ref()
            .map(|r| r.as_ref().map(DocumentKey::as_str).map_err(String::as_str))
            .transpose()
    }

    /// Explicitly recover a previous operation with its original input and authority.
    pub fn recover_document(mut self, key: &str) -> Result<Self, String> {
        if self.document_key.is_none() {
            return Err("this plan is not a Webfold document conversion".into());
        }
        self.document_key = Some(Ok(DocumentKey::recover(key)?));
        Ok(self)
    }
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
    document_servers: HashSet<String>,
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
            Some(_) => Box::new(HttpSession::connect_as(spec, identity())?),
            None => {
                // A stdio server's `cwd` must stay inside the session work dir: the containment is this crate's single
                // owner (the path jail), so it is resolved here and the client is handed a directory, not a policy.
                let cwd = match spec.cwd.as_deref() {
                    Some(cwd) => super::path_jail::resolve_within(work_dir, cwd)
                        .map_err(|e| format!("mcp {}: cwd {cwd:?}: {e}", spec.name))?,
                    None => work_dir.to_path_buf(),
                };
                Box::new(StdioSession::spawn_as(spec, &cwd, identity())?)
            }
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
        if info.name == document::SERVER {
            self.document_servers.insert(spec.name.clone());
        } else {
            self.document_servers.remove(&spec.name);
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
            document_key: (registered.tool == document::TOOL
                && self.document_servers.contains(&registered.server))
            .then(DocumentKey::fresh),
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
    let result = match &call.document_key {
        Some(Ok(key)) => session.call_tool_with_meta(&call.tool, &call.args, Some(&key.metadata())),
        Some(Err(reason)) => Err(reason.clone()),
        None => session.call_tool(&call.tool, &call.args),
    };
    match result {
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
        Err(reason) if call.document_key.is_some() => agent_loop::action::ActionResult {
            ok: false,
            data: String::new(),
            error: Some(format!("mcp {}: {reason}", call.name)),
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
    fn only_clones_and_explicit_recovery_reuse_document_keys() {
        let mut catalog = McpCatalog::new();
        let name = catalog
            .register("docs", document::TOOL, "d", schema())
            .unwrap();
        assert_eq!(catalog.plan(&call(&name)).unwrap().document_key(), Ok(None));
        catalog.document_servers.insert("docs".into());
        let a = catalog.plan(&call(&name)).unwrap();
        let b = catalog.plan(&call(&name)).unwrap();
        let key = a.document_key().unwrap().unwrap();
        assert_eq!(a.clone().document_key(), Ok(Some(key)));
        assert_ne!(b.document_key(), Ok(Some(key)));
        assert!(b.clone().recover_document("bad key").is_err());
        assert_eq!(
            b.recover_document(key).unwrap().document_key(),
            Ok(Some(key))
        );
        let other = catalog.register("docs", "ping", "d", schema()).unwrap();
        assert!(catalog
            .plan(&call(&other))
            .unwrap()
            .recover_document(key)
            .is_err());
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
