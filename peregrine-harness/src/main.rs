//! `peregrine` — Peregrine-native CLI for pi-coding-agent extensions.
//!
//! One binary, two roles:
//!
//! - **`peregrine serve`** — the recursive daemon. Listens on a Unix socket
//!   forever. Holds the in-process Peregrine state. One fold dispatch per
//!   connection. Never exits until killed.
//!
//! - **`peregrine <subcommand> [args]`** — a client. Opens one connection to
//!   the daemon, sends one JSON line, reads one JSON response, exits.
//!   Stateless. Falls back to in-process execution if no daemon is running
//!   (Phase 0: the per-call CLI path from before the daemon existed).
//!
//! Peregrine primitives only: no serde, no chrono, no sha2, no anyhow, no
//! tracing. Wire format is `wirefold::codec::syntax::Surface::Json` everywhere.

use std::{path::PathBuf, sync::Arc};

use peregrine::{PeregrineState, cmd, daemon};
use wirefold::Error;

mod client;

fn main() {
	let args: Vec<String> = std::env::args().collect();
	let result = match args.get(1).map(String::as_str) {
		Some("serve") => run_daemon(&args[2..]),
		// All other subcommands go through the daemon. If the daemon is not
		// running, fall back to the in-process CLI (the original path).
		Some("memory") => {
			client_or_fallback(&args[2..], |rest| match rest.first().map(String::as_str) {
				Some("remember") => cmd::memory::remember_call(&rest[1..]),
				Some("recall") => cmd::memory::recall_call(&rest[1..]),
				Some("retract") => cmd::memory::retract_call(&rest[1..]),
				_ => cmd::memory::run(rest),
			})
		},
		Some("migrate") => cmd::migrate::run(&args[2..]),
		Some("version") => cmd::version::run(&args[2..]),
		Some("checkpoint") => {
			let rest: Vec<String> = if args.get(2).is_some() {
				args[2..].to_vec()
			} else {
				vec![String::from("create")]
			};
			client_or_fallback(&rest, cmd::checkpoint::run)
		},
		Some("explain") => client_or_fallback(&args[2..], cmd::explain::run),
		Some("gate") => client_or_fallback(&args[2..], cmd::gate::run),
		Some("event") => client_or_fallback(&args[2..], cmd::event::run),
		Some("ont") => client_or_fallback(&args[2..], cmd::ont::run),
		Some("ci") => cmd::ci::run(&args[2..]),
		Some("port") => cmd::port::run(&args[2..]),
		Some("sbh") => cmd::sbh::run(&args[2..]),
		Some("ops") => client_or_fallback(&args[2..], cmd::ops::run),
		// Bench exec runs the user's --change / --measure shell directly;
		// routing through the daemon would mean the user's process lives
		// across the daemon's pid and would surprise agents that expect a
		// synchronous, in-process result.
		Some("bench") => cmd::bench::run(&args[2..]),
		Some("ping") => ping_via_daemon(),
		Some("help") | None => cmd::help::run(),
		Some(other) => {
			eprintln!("unknown subcommand: {other}");
			eprintln!("usage: peregrine serve | peregrine help");
			Ok(())
		},
	};
	if let Err(e) = result {
		eprintln!("peregrine: {e}");
		std::process::exit(1);
	}
}

/// Run the recursive daemon. `peregrine serve [socket-path]`. Default socket:
/// `$PTYKTOS_SOCKET` or `$HOME/.ptyktos/peregrine.sock`. Never returns under
/// normal operation.
fn run_daemon(args: &[String]) -> Result<(), Error> {
	let socket = args
		.first()
		.map(PathBuf::from)
		.unwrap_or_else(client::socket_path);
	let state = Arc::new(PeregrineState::new());
	if let Err(e) = daemon::run(&socket, state) {
		return Err(Error::new(PeregrineError(format!("daemon: {e}"))));
	}
	Ok(())
}

#[derive(Debug)]
struct PeregrineError(String);
impl std::fmt::Display for PeregrineError {
	fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
		write!(f, "{}", self.0)
	}
}
impl std::error::Error for PeregrineError {}

/// One-shot CLI dispatch through the daemon. If the daemon socket is reachable,
/// forward. Otherwise run the in-process handler.
fn client_or_fallback<F>(args: &[String], fallback: F) -> Result<(), Error>
where
	F: FnOnce(&[String]) -> Result<(), Error>,
{
	let socket = client::socket_path();
	if socket.exists() {
		// Daemon is reachable. Map the CLI args to a request, send, print.
		let Some(req) = cli_args_to_request(args) else {
			return fallback(args);
		};
		return match client::send(&socket, &req) {
			Ok(s) => {
				println!("{s}");
				Ok(())
			},
			Err(_) => fallback(args),
		};
	}
	fallback(args)
}

fn ping_via_daemon() -> Result<(), Error> {
	let socket = client::socket_path();
	if socket.exists() {
		if let Ok(s) = client::send(&socket, &daemon::Request::Ping) {
			println!("{s}");
			return Ok(());
		}
	}
	eprintln!("peregrine: no daemon running at {}", socket.display());
	Ok(())
}

/// Translate CLI args into a daemon Request. Returns None if the subcommand
/// shape isn't a single-request op (e.g. `peregrine memory help`); the caller
/// falls back to the in-process handler.
fn cli_args_to_request(args: &[String]) -> Option<daemon::Request> {
	let parse_repo = |args: &[String]| -> Option<PathBuf> {
		let pos = args.iter().position(|a| a == "--repo")?;
		args.get(pos + 1).map(PathBuf::from)
	};
	match args.first().map(String::as_str) {
		Some("remember") => {
			let text = args
				.iter()
				.position(|a| a == "--text")
				.and_then(|i| args.get(i + 1).cloned())?;
			let repo = parse_repo(args)?;
			let session = args
				.iter()
				.position(|a| a == "--session")
				.and_then(|i| args.get(i + 1))
				.and_then(|s| s.parse().ok())
				.unwrap_or(0);
			let source = args
				.iter()
				.position(|a| a == "--source")
				.and_then(|i| args.get(i + 1).cloned());
			Some(daemon::Request::MemoryRemember { repo, text, session, source })
		},
		Some("recall") => {
			let query = args
				.iter()
				.position(|a| a == "--query")
				.and_then(|i| args.get(i + 1).cloned())?;
			let repo = parse_repo(args)?;
			let k = args
				.iter()
				.position(|a| a == "--k")
				.and_then(|i| args.get(i + 1))
				.and_then(|s| s.parse().ok())
				.unwrap_or(8);
			Some(daemon::Request::MemoryRecall { repo, query, k })
		},
		Some("create") | None
			if args.first().map(String::as_str) == Some("create") || args.is_empty() =>
		{
			// `peregrine checkpoint create` (the default for `peregrine checkpoint`)
			let repo = parse_repo(args)?;
			let inventory = std::env::var("PTYKTOS_INVENTORY").unwrap_or_default();
			let asserted: Vec<String> = std::env::var("PTYKTOS_ASSERTED")
				.unwrap_or_default()
				.split(',')
				.filter(|s| !s.is_empty())
				.map(String::from)
				.collect();
			Some(daemon::Request::CaptureCreate { repo, inventory, asserted })
		},
		Some("bash") => {
			let tool = args.first()?.clone();
			let command = args.get(1..).map(|a| a.join(" ")).unwrap_or_default();
			let repo = parse_repo(args)?;
			// Gate doesn't use repo, but route through the same dispatch path
			// so future repo-scoped gates can be added.
			let _ = repo;
			Some(daemon::Request::GateEvaluate { tool, command })
		},
		Some(kind) if matches!(kind, "tool_call" | "tool_result") => {
			let repo = parse_repo(args)?;
			let body = args.get(1..).map(|a| a.join(" ")).unwrap_or_default();
			Some(daemon::Request::EventAppend { repo, kind: kind.to_string(), body })
		},
		Some("session-start") => {
			let repo = parse_repo(args)?;
			let provider = args
				.iter()
				.position(|a| a == "--provider")
				.and_then(|i| args.get(i + 1).cloned())?;
			let session_id = args
				.iter()
				.position(|a| a == "--session-id")
				.and_then(|i| args.get(i + 1).cloned())?;
			Some(daemon::Request::OntSessionStart { repo, provider, session_id })
		},
		_ => None,
	}
}
