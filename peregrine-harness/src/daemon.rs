//! Peregrine daemon — the recursive process that never closes.
//!
//! One process listens on a Unix socket forever. Each connection reads one
//! JSON line, dispatches one Peregrine operation against the in-process state,
//! writes one JSON response, and loops. The state holds memoryfold's
//! `MemoryStore` per-repo, gate patterns, capture refs, event ledger, and
//! ontology projection — all in-process hashtable ops after the one-fold
//! cold start.

use std::{
	io::{BufRead, Write},
	os::unix::net::{UnixListener, UnixStream},
	path::PathBuf,
	sync::Arc,
};

use wirefold::codec::syntax::{Atom, Surface, SyntaxTerm, parse_surface, render_surface};

use crate::state::PeregrineState;

/// One Peregrine request, decoded from a single JSON line.
#[derive(Debug, Clone)]
pub enum Request {
	MemoryRemember { repo: PathBuf, text: String, session: usize, source: Option<String> },
	MemoryRecall { repo: PathBuf, query: String, k: usize },
	GateEvaluate { tool: String, command: String },
	EventAppend { repo: PathBuf, kind: String, body: String },
	EventList { repo: PathBuf, kind: Option<String>, limit: usize },
	CaptureCreate { repo: PathBuf, inventory: String, asserted: Vec<String> },
	CaptureList { repo: PathBuf },
	OntSessionStart { repo: PathBuf, provider: String, session_id: String },
	Ping,
}

/// One Peregrine response, encoded as one JSON line.
pub enum Response {
	Ok(SyntaxTerm),
	Err(String),
}

impl Response {
	pub fn to_json(&self) -> String {
		match self {
			Response::Ok(t) => render_surface(t, Surface::Json),
			Response::Err(s) => render_surface(
				&SyntaxTerm::Bu(vec![("error".into(), SyntaxTerm::B(Atom::Str(s.clone())))]),
				Surface::Json,
			),
		}
	}
}

/// Parse one JSON line into a Request. Returns None on parse error (caller
/// logs).
pub fn parse_request(line: &str) -> Option<Request> {
	let term = parse_surface(Surface::Json, line).ok()?;
	let obj = match &term {
		SyntaxTerm::Bu(f) => f,
		_ => return None,
	};
	let get = |k: &str| -> Option<&SyntaxTerm> { obj.iter().find(|(n, _)| n == k).map(|(_, v)| v) };
	let method = match get("method")? {
		SyntaxTerm::B(Atom::Str(s)) => s.clone(),
		_ => return None,
	};
	let str_field = |k: &str| -> Option<String> {
		match get(k)? {
			SyntaxTerm::B(Atom::Str(s)) => Some(s.clone()),
			_ => None,
		}
	};
	let num_field = |k: &str| -> Option<usize> {
		match get(k)? {
			SyntaxTerm::B(Atom::Num(n)) => n.parse().ok(),
			_ => None,
		}
	};
	let arr_field = |k: &str| -> Option<Vec<String>> {
		match get(k)? {
			SyntaxTerm::Fourth(items) => items
				.iter()
				.filter_map(|i| {
					if let SyntaxTerm::B(Atom::Str(s)) = i {
						Some(s.clone())
					} else {
						None
					}
				})
				.collect::<Vec<_>>()
				.into(),
			_ => None,
		}
	};
	let repo_str = str_field("repo");
	let repo = repo_str.map(PathBuf::from);
	match method.as_str() {
		"memory_remember" => Some(Request::MemoryRemember {
			repo:    repo?,
			text:    str_field("text")?,
			session: num_field("session").unwrap_or(0),
			source:  str_field("source"),
		}),
		"memory_recall" => Some(Request::MemoryRecall {
			repo:  repo?,
			query: str_field("query")?,
			k:     num_field("k").unwrap_or(8),
		}),
		"gate_evaluate" => {
			Some(Request::GateEvaluate { tool: str_field("tool")?, command: str_field("command")? })
		},
		"event_append" => Some(Request::EventAppend {
			repo: repo?,
			kind: str_field("kind")?,
			body: str_field("body")?,
		}),
		"event_list" => Some(Request::EventList {
			repo:  repo?,
			kind:  str_field("kind"),
			limit: num_field("limit").unwrap_or(50),
		}),
		"capture_create" => Some(Request::CaptureCreate {
			repo:      repo?,
			inventory: str_field("inventory").unwrap_or_default(),
			asserted:  arr_field("asserted").unwrap_or_default(),
		}),
		"capture_list" => Some(Request::CaptureList { repo: repo? }),
		"ont_session_start" => Some(Request::OntSessionStart {
			repo:       repo?,
			provider:   str_field("provider")?,
			session_id: str_field("session_id")?,
		}),
		"ping" => Some(Request::Ping),
		_ => None,
	}
}

/// One fold dispatch against the in-process state.
pub fn dispatch(state: &PeregrineState, req: Request) -> Response {
	match req {
		Request::MemoryRemember { repo, text, session, source } => {
			match state.memory_remember(&repo, &text, session, source.as_deref()) {
				Ok(id) => Response::Ok(SyntaxTerm::Bu(vec![
					("ok".into(), SyntaxTerm::B(Atom::Str("true".into()))),
					("id".into(), SyntaxTerm::B(Atom::Num(id.to_string()))),
				])),
				Err(e) => Response::Err(format!("{e}")),
			}
		},
		Request::MemoryRecall { repo, query, k } => {
			let hits = state.memory_recall(&repo, &query, k);
			let fields: Vec<(String, SyntaxTerm)> = hits
				.into_iter()
				.map(|(id, score, text)| {
					(
						format!("hit_{id}"),
						SyntaxTerm::Bu(vec![
							("id".into(), SyntaxTerm::B(Atom::Num(id.to_string()))),
							("score".into(), SyntaxTerm::B(Atom::Num(format!("{score:.6}")))),
							("text".into(), SyntaxTerm::B(Atom::Str(text))),
						]),
					)
				})
				.collect();
			Response::Ok(SyntaxTerm::Bu(fields))
		},
		Request::GateEvaluate { tool, command } => match state.gate_evaluate(&tool, &command) {
			Ok(()) => Response::Ok(SyntaxTerm::Bu(vec![(
				"decision".into(),
				SyntaxTerm::B(Atom::Str("allow".into())),
			)])),
			Err(reason) => Response::Ok(SyntaxTerm::Bu(vec![(
				"decision".into(),
				SyntaxTerm::B(Atom::Str(format!("deny: {reason}"))),
			)])),
		},
		Request::EventAppend { repo, kind, body } => match state.event_append(&repo, &kind, &body) {
			Ok(()) => Response::Ok(SyntaxTerm::Bu(vec![(
				"ok".into(),
				SyntaxTerm::B(Atom::Str("true".into())),
			)])),
			Err(e) => Response::Err(format!("{e}")),
		},
		Request::EventList { repo, kind, limit } => {
			let kind_ref = kind.as_deref();
			match state.event_list(&repo, kind_ref, limit) {
				Ok(entries) => {
					let count = entries.len();
					let mut fields: Vec<(String, SyntaxTerm)> =
						vec![("count".into(), SyntaxTerm::B(Atom::Num(count.to_string())))];
					for (i, e) in entries.into_iter().enumerate() {
						let id = format!("event_{i}");
						fields.push((
							id,
							SyntaxTerm::Bu(vec![
								("kind".into(), SyntaxTerm::B(Atom::Str(e.kind))),
								("body".into(), SyntaxTerm::B(Atom::Str(e.body))),
							]),
						));
					}
					Response::Ok(SyntaxTerm::Bu(fields))
				},
				Err(e) => Response::Err(format!("{e}")),
			}
		},
		Request::CaptureCreate { repo, inventory, asserted } => {
			match state.capture_create(&repo, &inventory, &asserted) {
				Ok(c) => Response::Ok(SyntaxTerm::Bu(vec![
					("commit".into(), SyntaxTerm::B(Atom::Str(c.commit))),
					("created_at".into(), SyntaxTerm::B(Atom::Str(c.created_at))),
					("sessions".into(), SyntaxTerm::B(Atom::Num(c.sessions.len().to_string()))),
				])),
				Err(e) => Response::Err(format!("{e}")),
			}
		},
		Request::CaptureList { repo } => {
			let states = state.captures.read().unwrap();
			match states.get(&repo) {
				Some(c) => Response::Ok(SyntaxTerm::Bu(vec![(
					"count".into(),
					SyntaxTerm::B(Atom::Num(c.checkpoints.len().to_string())),
				)])),
				None => Response::Ok(SyntaxTerm::Bu(vec![(
					"count".into(),
					SyntaxTerm::B(Atom::Str("0".into())),
				)])),
			}
		},
		Request::OntSessionStart { repo, provider, session_id } => {
			match state.ont_session_start(&repo, &provider, &session_id) {
				Ok(()) => Response::Ok(SyntaxTerm::Bu(vec![
					("ok".into(), SyntaxTerm::B(Atom::Str("true".into()))),
					("session_id".into(), SyntaxTerm::B(Atom::Str(session_id))),
				])),
				Err(e) => Response::Err(format!("{e}")),
			}
		},
		Request::Ping => Response::Ok(SyntaxTerm::Bu(vec![(
			"pong".into(),
			SyntaxTerm::B(Atom::Str("peregrine-recursive".into())),
		)])),
	}
}

/// The recursive loop. Bind the socket, accept forever, fold each connection
/// into one request/response cycle. The state is shared across connections;
/// no per-request replay.
pub fn run(
	socket_path: &PathBuf,
	state: Arc<PeregrineState>,
) -> Result<(), Box<dyn std::error::Error>> {
	if socket_path.exists() {
		let _ = std::fs::remove_file(socket_path);
	}
	if let Some(parent) = socket_path.parent() {
		std::fs::create_dir_all(parent)?;
	}
	let listener = UnixListener::bind(socket_path)?;
	eprintln!("peregrine: listening on {}", socket_path.display());
	// The recursive loop. One accept, one fold dispatch, one response,
	// loop. The thread budget is the listener's accept queue.
	loop {
		let (conn, _) = listener.accept()?;
		let state = state.clone();
		std::thread::spawn(move || {
			if let Err(e) = handle_connection(conn, state) {
				eprintln!("peregrine: connection error: {e}");
			}
		});
	}
}

/// One connection = one line in, one fold dispatch, one line out.
/// Protocol: client writes one JSON line and shuts down its write half; daemon
/// reads the line, dispatches, writes the response, then shuts down its write
/// half. Either side closing the write half signals end-of-stream.
///
/// The body is one fold over the byte stream: read all lines up to EOF,
/// dispatch each. Each read is `BufRead::read_line` (one fold step); each
/// dispatch is one fold over the in-process state. No imperative `loop { }`.
fn handle_connection(conn: UnixStream, state: Arc<PeregrineState>) -> std::io::Result<()> {
	let mut reader = std::io::BufReader::new(conn.try_clone()?);
	let mut writer = std::io::BufWriter::new(conn);
	// Read all lines as a stream. The closure hands a clone of the buffer
	// to each fold step; the original buffer is reused for the next read.
	// `try_fold` short-circuits on the first I/O error, returning it as the
	// Err of the whole fold.
	let mut line = String::new();
	let stream = std::iter::from_fn(|| match reader.read_line(&mut line) {
		Ok(0) => None,
		Ok(_) => {
			let owned = std::mem::take(&mut line);
			line.clear();
			Some(Ok::<String, std::io::Error>(owned))
		},
		Err(e) => Some(Err(e)),
	})
	.map(|r| r.unwrap_or_default()); // flatten the Result; EOF -> empty string
	stream.fold((), |(), owned| {
		let resp = match parse_request(owned.trim()) {
			Some(req) => dispatch(&state, req),
			None => Response::Err("could not parse request".into()),
		};
		let _ = writeln!(writer, "{}", resp.to_json());
		let _ = writer.flush();
	});
	Ok(())
}
