//! `peregrine event <kind> [json]` — Peregrine event append (conduit-shaped).
//!
//! Each invocation appends one line to `<repo>/.ptyktos/events.kvlog`. The
//! format is the same `S\t<key>\t<value>\n` AOF kleis uses for its `.kvlog`.
//! Phase 0 is the appender; Phase 1 replaces this with a real `conduit` hcom
//! event when the binary is wired into pi via a `peregrine event` extension.

use std::{io::Write, path::PathBuf};

use wirefold::{
	Error,
	codec::syntax::{Atom, Surface, SyntaxTerm, render_surface},
};

use crate::store;

pub fn run(args: &[String]) -> Result<(), Error> {
	let kind = args.first().cloned().ok_or_else(|| Error::new(Usage))?;
	let body = args.get(1).cloned().unwrap_or_default();
	let repo = parse_repo(args)?;
	let aof = store::events_aof(&repo)?;
	let nanos = std::time::SystemTime::now()
		.duration_since(std::time::UNIX_EPOCH)
		.map(|d| d.as_nanos())
		.unwrap_or(0);
	let key = format!("evt:{nanos}");
	let line = format!("S\t{key}\t{kind}\t{body}\n");
	std::fs::OpenOptions::new()
		.create(true)
		.append(true)
		.open(&aof)
		.map_err(crate::io_err)?
		.write_all(line.as_bytes())
		.map_err(crate::io_err)?;
	println!(
		"{}",
		render_surface(
			&SyntaxTerm::Bu(vec![
				("ok".into(), SyntaxTerm::B(Atom::Str("true".into()))),
				("kind".into(), SyntaxTerm::B(Atom::Str(kind))),
				("aof".into(), SyntaxTerm::B(Atom::Str(aof.display().to_string()))),
			]),
			Surface::Json,
		)
	);
	Ok(())
}

fn parse_repo(args: &[String]) -> Result<std::path::PathBuf, Error> {
	let pos = args
		.iter()
		.position(|a| a == "--repo")
		.ok_or_else(|| Error::new(Usage))?;
	let value = args.get(pos + 1).ok_or_else(|| Error::new(Usage))?;
	Ok(PathBuf::from(value))
}

#[derive(Debug)]
struct Usage;
impl std::fmt::Display for Usage {
	fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
		write!(f, "usage: peregrine event <kind> [body] --repo <path>")
	}
}
impl std::error::Error for Usage {}
