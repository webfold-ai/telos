//! Peregrine client — one-shot CLI invocations that talk to the recursive
//! daemon.
//!
//! Each `peregrine <subcommand>` invocation opens one Unix socket connection,
//! sends one JSON line, reads one JSON response, exits. The daemon owns the
//! state; the client is stateless.

use std::{
	io::{Read, Write},
	os::unix::net::UnixStream,
	path::PathBuf,
};

use wirefold::codec::syntax::{Atom, Surface, SyntaxTerm, render_surface};

use crate::daemon::Request;

pub fn send(socket_path: &PathBuf, req: &Request) -> Result<String, String> {
	use std::net::Shutdown;
	let term = request_to_term(req);
	let line = render_surface(&term, Surface::Json);
	let mut conn = UnixStream::connect(socket_path).map_err(|e| format!("connect: {e}"))?;
	conn
		.write_all(line.as_bytes())
		.and_then(|_| conn.write_all(b"\n"))
		.map_err(|e| format!("write: {e}"))?;
	// Half-close: signal end-of-stream on the write side so the daemon's
	// read_line returns. Reading continues until the daemon closes its write
	// half after responding.
	conn
		.shutdown(Shutdown::Write)
		.map_err(|e| format!("shutdown: {e}"))?;
	let mut s = String::new();
	conn
		.read_to_string(&mut s)
		.map_err(|e| format!("read: {e}"))?;
	Ok(s.trim().to_string())
}

fn request_to_term(req: &Request) -> SyntaxTerm {
	let mut fields: Vec<(String, SyntaxTerm)> = Vec::new();
	let method = match req {
		Request::MemoryRemember { .. } => "memory_remember",
		Request::MemoryRecall { .. } => "memory_recall",
		Request::GateEvaluate { .. } => "gate_evaluate",
		Request::EventAppend { .. } => "event_append",
		Request::EventList { .. } => "event_list",
		Request::CaptureCreate { .. } => "capture_create",
		Request::CaptureList { .. } => "capture_list",
		Request::OntSessionStart { .. } => "ont_session_start",
		Request::Ping => "ping",
	};
	fields.push(("method".into(), SyntaxTerm::B(Atom::Str(method.into()))));
	match req {
		Request::MemoryRemember { repo, text, session, source } => {
			fields.push(("repo".into(), SyntaxTerm::B(Atom::Str(repo.display().to_string()))));
			fields.push(("text".into(), SyntaxTerm::B(Atom::Str(text.clone()))));
			fields.push(("session".into(), SyntaxTerm::B(Atom::Num(session.to_string()))));
			if let Some(s) = source {
				fields.push(("source".into(), SyntaxTerm::B(Atom::Str(s.clone()))));
			}
		},
		Request::MemoryRecall { repo, query, k } => {
			fields.push(("repo".into(), SyntaxTerm::B(Atom::Str(repo.display().to_string()))));
			fields.push(("query".into(), SyntaxTerm::B(Atom::Str(query.clone()))));
			fields.push(("k".into(), SyntaxTerm::B(Atom::Num(k.to_string()))));
		},
		Request::GateEvaluate { tool, command } => {
			fields.push(("tool".into(), SyntaxTerm::B(Atom::Str(tool.clone()))));
			fields.push(("command".into(), SyntaxTerm::B(Atom::Str(command.clone()))));
		},
		Request::EventAppend { repo, kind, body } => {
			fields.push(("repo".into(), SyntaxTerm::B(Atom::Str(repo.display().to_string()))));
			fields.push(("kind".into(), SyntaxTerm::B(Atom::Str(kind.clone()))));
			fields.push(("body".into(), SyntaxTerm::B(Atom::Str(body.clone()))));
		},
		Request::EventList { repo, kind, limit } => {
			fields.push(("repo".into(), SyntaxTerm::B(Atom::Str(repo.display().to_string()))));
			if let Some(k) = kind {
				fields.push(("kind".into(), SyntaxTerm::B(Atom::Str(k.clone()))));
			}
			fields.push(("limit".into(), SyntaxTerm::B(Atom::Num(limit.to_string()))));
		},
		Request::CaptureCreate { repo, inventory, asserted } => {
			fields.push(("repo".into(), SyntaxTerm::B(Atom::Str(repo.display().to_string()))));
			fields.push(("inventory".into(), SyntaxTerm::B(Atom::Str(inventory.clone()))));
			fields.push((
				"asserted".into(),
				SyntaxTerm::Fourth(
					asserted
						.iter()
						.map(|s| SyntaxTerm::B(Atom::Str(s.clone())))
						.collect(),
				),
			));
		},
		Request::CaptureList { repo } => {
			fields.push(("repo".into(), SyntaxTerm::B(Atom::Str(repo.display().to_string()))));
		},
		Request::OntSessionStart { repo, provider, session_id } => {
			fields.push(("repo".into(), SyntaxTerm::B(Atom::Str(repo.display().to_string()))));
			fields.push(("provider".into(), SyntaxTerm::B(Atom::Str(provider.clone()))));
			fields.push(("session_id".into(), SyntaxTerm::B(Atom::Str(session_id.clone()))));
		},
		Request::Ping => {},
	}
	SyntaxTerm::Bu(fields)
}

pub fn socket_path() -> PathBuf {
	if let Ok(p) = std::env::var("PTYKTOS_SOCKET") {
		return PathBuf::from(p);
	}
	let home = std::env::var("HOME").unwrap_or_else(|_| ".".into());
	PathBuf::from(home).join(".ptyktos").join("peregrine.sock")
}

pub fn default_response() -> String {
	String::new()
}
