//! MCP stdio transport: newline-delimited JSON-RPC 2.0 on stdin/stdout.
//!
//! Requests are handled concurrently (a `wait_for_turn` may block for
//! minutes while the client keeps pinging); responses are serialized through
//! one writer task so frames never interleave. Notifications from the client
//! (`notifications/initialized`, `notifications/cancelled`) are accepted and
//! ignored — there is no server-side state to initialize or cancel.

use std::sync::Arc;

use conduit_mcp::{
	CallError, Describe, Routed, ServerInfo, Tool, ToolResult, call_response, route, route_value,
};
use serde_json::{Value, json};
use tokio::{
	io::{AsyncBufReadExt, AsyncWriteExt, BufReader},
	sync::mpsc,
};

use crate::tools::Tools;

// The protocol itself (framing, the initialize handshake and version
// negotiation, ping, tools/list, tools/call validation, notifications, the
// JSON-RPC error codes) is `conduit-mcp`. This file supplies the tool catalogue
// and runs the one async `tools/call`, concurrently, so a long `wait_for_turn`
// never blocks a ping.

const INSTRUCTIONS: &str = "\
Peregrine runs coding agents in chats, each hosted on a device inside a project \
(a folder on that device). These tools operate the local Peregrine engine: \
discover devices/projects/chats, create chats with a chosen harness and \
model, read transcripts, and send messages between chats.\n\
\n\
Chats are referenced by full id, a unique id prefix, or an exact title. Use \
`whoami` to learn which chat you are speaking from; messages you send are \
attributed to it and a chat cannot message itself. For request/response \
with a single chat, `send_message` with `wait: true` returns its reply. \
For parallel delegation, use `create_chats` with a prompt for each chat or \
`send_messages` for existing chats. These batch tools launch requests concurrently \
even if your harness executes tool calls sequentially. Alternatively, launch ALL \
chats/messages with `wait: false` first, then use `wait_for_turn` to collect replies. \
Do not wait for one worker before launching the next independent worker. \
If a chat is `awaitingInput`, answer it with `respond_to_input`.";

/// What `initialize` and `tools/list` report: peregrine's catalogue, read once.
struct Described {
	tools: Vec<Tool>,
}

impl Described {
	fn new(tools: &Tools) -> Self {
		let tools = tools
			.list()
			.iter()
			.filter_map(|def| {
				serde_json::to_value(def)
					.ok()
					.and_then(|v| Tool::from_json(&v))
			})
			.collect();
		Self { tools }
	}
}

impl Describe for Described {
	fn info(&self) -> ServerInfo {
		let mut info = ServerInfo::new("peregrine", env!("CARGO_PKG_VERSION"));
		info.instructions = Some(INSTRUCTIONS.to_string());
		info
	}

	fn tools(&self) -> Vec<Tool> {
		self.tools.clone()
	}
}

/// Run one `tools/call` the protocol core routed to us. A name peregrine does
/// not list never reaches the tools (a protocol error); a tool that returns
/// `Err(message)` is a result with `isError`, a message the model should read.
async fn run_call(tools: &Tools, name: &str, arguments: Value) -> Result<ToolResult, CallError> {
	if !tools.has(name) {
		return Err(CallError::UnknownTool(name.to_string()));
	}
	Ok(match tools.call(name, arguments).await {
		Ok(value) => ToolResult::text(pretty(&value)).with_structured(wrap_structured(value)),
		Err(message) => ToolResult::error(message),
	})
}

/// Serve MCP on this process's stdin/stdout until stdin closes.
pub async fn serve_stdio(tools: Arc<Tools>) -> anyhow::Result<()> {
	let described = Arc::new(Described::new(&tools));
	let (out_tx, mut out_rx) = mpsc::channel::<String>(64);
	let writer = tokio::spawn(async move {
		let mut stdout = tokio::io::stdout();
		while let Some(line) = out_rx.recv().await {
			if stdout.write_all(line.as_bytes()).await.is_err()
				|| stdout.write_all(b"\n").await.is_err()
				|| stdout.flush().await.is_err()
			{
				break;
			}
		}
	});

	let mut lines = BufReader::new(tokio::io::stdin()).lines();
	while let Ok(Some(line)) = lines.next_line().await {
		let line = line.trim();
		if line.is_empty() {
			continue;
		}
		match route(described.as_ref(), line) {
			Routed::Silent => {},
			Routed::Reply(reply) => {
				let _ = out_tx.send(reply.to_string()).await;
			},
			Routed::Call { id, name, arguments } => {
				let tools = tools.clone();
				let out = out_tx.clone();
				tokio::spawn(async move {
					let reply = call_response(id, run_call(&tools, &name, arguments).await);
					let _ = out.send(reply.to_string()).await;
				});
			},
		}
	}
	drop(out_tx);
	let _ = writer.await;
	Ok(())
}

/// Answer one request. Public for tests and for embedding the dispatcher behind
/// another transport.
pub async fn handle_request(tools: &Tools, id: Value, method: &str, params: Value) -> Value {
	let described = Described::new(tools);
	let message = json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params });
	match route_value(&described, &message) {
		Routed::Reply(reply) => reply,
		Routed::Call { id, name, arguments } => {
			call_response(id, run_call(tools, &name, arguments).await)
		},
		// A request always has an id, so it is never silent.
		Routed::Silent => Value::Null,
	}
}

/// `structuredContent` must be an object; arrays and scalars are wrapped.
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
