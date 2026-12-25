//! peregrine-mcp — a Model Context Protocol server over the running engine.
//!
//! `peregrine mcp` speaks MCP (JSON-RPC 2.0, newline-delimited) on stdin/stdout
//! and proxies every tool into the engine's localhost IPC — the same
//! `peregrine_rpc` WebSocket the headed app and `peregrine sync` dial. Nothing
//! here talks to the edge or touches the filesystem: the engine stays the
//! single authority for chats, devices, projects, and the command plane.
//!
//! The server is hand-rolled rather than an SDK: the MCP surface a stdio
//! tool server needs is five methods (`initialize`, `ping`, `tools/list`,
//! `tools/call`, and the `initialized` notification), and the repo already
//! owns JSON-RPC framing for the Codex and ACP drivers. Zero new crates.
//!
//! When the engine launches a harness it can inject this server into the
//! agent's MCP config with `PEREGRINE_CHAT_ID` / `PEREGRINE_DEVICE_ID` in the
//! environment. Every send from such an agent is then attributed to its
//! originating chat, and a chat can never message itself.

mod jsonrpc;
mod peregrine;
mod tools;
mod transcript;

pub use jsonrpc::serve_stdio;
pub use peregrine::{Origin, Peregrine};
pub use tools::{ToolDef, Tools};
pub use transcript::{RenderOptions, RenderedMessage, render_entries};

/// How `peregrine mcp` finds the engine and who it speaks for.
#[derive(Debug, Clone)]
pub struct McpConfig {
	/// Loopback IPC port of the engine to proxy (`PEREGRINE_IPC_PORT`, default
	/// 27654).
	pub ipc_port: u16,
	/// The chat whose agent spawned this server, when injected by the engine.
	pub origin:   Origin,
}

impl McpConfig {
	/// Resolve from the process environment: `PEREGRINE_IPC_PORT` for the
	/// engine, `PEREGRINE_CHAT_ID` / `PEREGRINE_DEVICE_ID` for the originating
	/// chat.
	pub fn from_env() -> Self {
		let ipc_port = std::env::var("PEREGRINE_IPC_PORT")
			.ok()
			.and_then(|p| p.parse().ok())
			.unwrap_or(27654);
		Self { ipc_port, origin: Origin::from_env() }
	}
}

/// Run the MCP server on this process's stdin/stdout until stdin closes.
pub async fn run(config: McpConfig) -> anyhow::Result<()> {
	let peregrine = Peregrine::new(format!("ws://127.0.0.1:{}", config.ipc_port), config.origin);
	let tools = Tools::new(std::sync::Arc::new(peregrine));
	serve_stdio(std::sync::Arc::new(tools)).await
}
