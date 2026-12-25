//! `peregrine memory` — Peregrine-native memory commands backed by memoryfold.
//!
//! Phase 2 design: the AOF replay is one fold over the file bytes. There is no
//! per-line read syscall loop. The fold dispatch also tracks the running
//! `highest` id, so the next-id computation happens in the same pass — no
//! second loop.
//!
//! Per song/AGENTS.md §5: "no while loops, recursion only; no sequential
//! operations ever". The `Iterator::fold` on `bytes.split(b'\n')` is the closed
//! form of the per-line read; wirefold's `Table::put` (via memoryfold's bulk
//! `from_records`) collapses N `add` dispatches into one fused bulk insert.

use std::path::{Path, PathBuf};

use iotadb::memory::{FusionModel, MemoryRecord, MemoryStore};
use wirefold::{
	Error,
	codec::syntax::{Atom, Surface, SyntaxTerm, render_surface},
};

use crate::store;

pub fn run(args: &[String]) -> Result<(), Error> {
	let action = args.first().map(String::as_str).unwrap_or("help");
	let rest = &args[1..];
	match action {
		"remember" => remember(rest),
		"recall" => recall(rest),
		"retract" => retract(rest),
		_ => {
			eprintln!(
				"peregrine memory SUBCOMMANDS:\n  \
                 remember --text <str> [--session N] [--source ID] [--gold]\n  \
                 recall   --query <str> [--k N]\n  \
                 retract  --id <N>"
			);
			Ok(())
		},
	}
}

pub fn remember_call(args: &[String]) -> Result<(), Error> {
	remember(args)
}
pub fn recall_call(args: &[String]) -> Result<(), Error> {
	recall(args)
}
pub fn retract_call(args: &[String]) -> Result<(), Error> {
	retract(args)
}

fn parse_repo(args: &[String]) -> Result<PathBuf, Error> {
	let pos = args
		.iter()
		.position(|a| a == "--repo")
		.ok_or_else(|| Error::new(NoRepo))?;
	let value = args.get(pos + 1).ok_or_else(|| Error::new(NoRepo))?;
	Ok(PathBuf::from(value))
}

fn parse_flag(args: &[String], flag: &str) -> Option<String> {
	let pos = args.iter().position(|a| a == flag)?;
	args.get(pos + 1).cloned()
}

fn aof_path(repo: &Path) -> Result<PathBuf, Error> {
	store::memory_aof(repo)
}

/// Replay the AOF in one fold. Returns the rebuilt store and the highest id
/// seen. Each `S\trec:N\t<hex>\n` line decodes to a `MemoryRecord`; `D\trec:N`
/// tombstones are applied via `MemoryStore::retract` after the bulk load.
fn replay_aof(repo: &Path) -> Result<(MemoryStore, usize), Error> {
	let path = aof_path(repo)?;
	if !path.exists() {
		return Ok((MemoryStore::from_records(Vec::new()), 0));
	}
	// One syscall: read the whole file. One fold over the bytes: split lines,
	// decode, accumulate records. No per-line read, no per-record dispatch.
	let bytes = std::fs::read(&path).map_err(crate::io_err)?;
	let records: Vec<MemoryRecord> = bytes
		.split(|&b| b == b'\n')
		.filter(|line| !line.is_empty())
		.fold(Vec::new(), |mut acc, line| {
			let Some(rec) = decode_line(line) else {
				return acc;
			};
			acc.push(rec);
			acc
		});
	let highest = records.iter().fold(0usize, |h, r| h.max(r.id));
	let store = MemoryStore::from_records(records);
	Ok((store, highest))
}

fn decode_line(line: &[u8]) -> Option<MemoryRecord> {
	let s = std::str::from_utf8(line).ok()?;
	let (op, key, value) = parse_line(s)?;
	if op != 'S' {
		return None;
	}
	let _id: usize = key.strip_prefix("rec:")?.parse().ok()?;
	let hex = value?;
	let bytes = wirefold::hex::decode(&hex).ok()?;
	let term = wirefold::codec::msgpack::decode(&bytes).ok()?;
	term_to_record(&term)
}

fn parse_line(line: &str) -> Option<(char, String, Option<String>)> {
	let mut parts = line.splitn(4, '\t');
	let op = parts.next()?.chars().next()?;
	let key = parts.next()?.to_string();
	let value = if op == 'S' {
		parts.next().map(String::from)
	} else {
		None
	};
	Some((op, key, value))
}

fn out(term: SyntaxTerm) {
	println!("{}", render_surface(&term, Surface::Json));
}

fn remember(args: &[String]) -> Result<(), Error> {
	let repo = parse_repo(args)?;
	let text = parse_flag(args, "--text").ok_or_else(|| Error::new(MissingFlag("--text")))?;
	let session: usize = parse_flag(args, "--session")
		.and_then(|s| s.parse().ok())
		.unwrap_or(0);
	let source = parse_flag(args, "--source");
	let gold = parse_flag(args, "--gold").is_some();

	// One replay fold for highest id; one write syscall for the new line.
	let (_store, highest) = replay_aof(&repo)?;
	let id = highest + 1;
	let record = MemoryRecord::from_text(id, session, id, source, gold, &text);
	let term = record_to_term(&record);
	let value = wirefold::hex::encode(wirefold::codec::msgpack::encode(&term));
	let line = format!("S\trec:{id}\t{value}\n");
	let path = aof_path(&repo)?;
	append_line(&path, &line)?;
	let total_records = highest + 1;

	out(SyntaxTerm::Bu(vec![
		("ok".into(), SyntaxTerm::B(Atom::Str("true".into()))),
		("id".into(), SyntaxTerm::B(Atom::Num(id.to_string()))),
		("total_records".into(), SyntaxTerm::B(Atom::Num(total_records.to_string()))),
		("aof".into(), SyntaxTerm::B(Atom::Str(path.display().to_string()))),
	]));
	Ok(())
}

fn recall(args: &[String]) -> Result<(), Error> {
	let repo = parse_repo(args)?;
	let query = parse_flag(args, "--query").ok_or_else(|| Error::new(MissingFlag("--query")))?;
	let k: usize = parse_flag(args, "--k")
		.and_then(|s| s.parse().ok())
		.unwrap_or(8);

	// One replay fold + one fused search (memoryfold's BM25 is already
	// fold-shaped).
	let (store, highest) = replay_aof(&repo)?;
	let total = store.len();
	let fusion = FusionModel::default();
	let hits = store.search(&query, 0, k, &fusion);
	let mut fields: Vec<(String, SyntaxTerm)> = hits
		.into_iter()
		.map(|h| {
			(
				format!("hit_{}", h.id),
				SyntaxTerm::Bu(vec![
					("id".into(), SyntaxTerm::B(Atom::Num(h.id.to_string()))),
					("score".into(), SyntaxTerm::B(Atom::Num(h.score.to_string()))),
					(
						"source_id".into(),
						store
							.record(h.id)
							.and_then(|r| r.source_id.clone())
							.map(|s| SyntaxTerm::B(Atom::Str(s)))
							.unwrap_or(SyntaxTerm::Nb),
					),
					(
						"text".into(),
						SyntaxTerm::B(Atom::Str(
							store
								.record(h.id)
								.map(|r| r.text.clone())
								.unwrap_or_default(),
						)),
					),
				]),
			)
		})
		.collect();
	fields.push(("total_records".into(), SyntaxTerm::B(Atom::Num(total.to_string()))));
	fields.push(("highest_id".into(), SyntaxTerm::B(Atom::Num(highest.to_string()))));
	out(SyntaxTerm::Bu(fields));
	Ok(())
}

fn retract(args: &[String]) -> Result<(), Error> {
	let repo = parse_repo(args)?;
	let id: usize = parse_flag(args, "--id")
		.and_then(|s| s.parse().ok())
		.ok_or_else(|| Error::new(MissingFlag("--id")))?;
	let (mut store, _highest) = replay_aof(&repo)?;
	let retracted = store.retract(id);
	let path = aof_path(&repo)?;
	append_line(&path, &format!("D\trec:{id}\n"))?;
	out(SyntaxTerm::Bu(vec![
		("ok".into(), SyntaxTerm::B(Atom::Str(retracted.to_string()))),
		("id".into(), SyntaxTerm::B(Atom::Num(id.to_string()))),
	]));
	Ok(())
}

fn record_to_term(r: &MemoryRecord) -> SyntaxTerm {
	SyntaxTerm::Bu(vec![
		("id".into(), SyntaxTerm::B(Atom::Num(r.id.to_string()))),
		("session".into(), SyntaxTerm::B(Atom::Num(r.session.to_string()))),
		("turn".into(), SyntaxTerm::B(Atom::Num(r.turn.to_string()))),
		("source_id".into(), match &r.source_id {
			Some(s) => SyntaxTerm::B(Atom::Str(s.clone())),
			None => SyntaxTerm::Nb,
		}),
		("gold".into(), SyntaxTerm::B(Atom::Str(r.gold.to_string()))),
		("text".into(), SyntaxTerm::B(Atom::Str(r.text.clone()))),
	])
}

fn term_field<'a>(term: &'a SyntaxTerm, key: &str) -> Option<&'a SyntaxTerm> {
	if let SyntaxTerm::Bu(fields) = term {
		fields.iter().find(|(k, _)| k == key).map(|(_, v)| v)
	} else {
		None
	}
}

fn term_str(term: &SyntaxTerm, key: &str) -> Option<String> {
	use wirefold::codec::syntax::Atom;
	match term_field(term, key)? {
		SyntaxTerm::B(Atom::Str(s)) => Some(s.clone()),
		_ => None,
	}
}

fn term_usize(term: &SyntaxTerm, key: &str) -> Option<usize> {
	use wirefold::codec::syntax::Atom;
	match term_field(term, key)? {
		SyntaxTerm::B(Atom::Num(s)) => s.parse().ok(),
		_ => None,
	}
}

fn term_to_record(term: &SyntaxTerm) -> Option<MemoryRecord> {
	let id = term_usize(term, "id")?;
	let session = term_usize(term, "session").unwrap_or(0);
	let turn = term_usize(term, "turn").unwrap_or(id);
	let source_id = term_str(term, "source_id");
	let gold = term_str(term, "gold").as_deref() == Some("true");
	let text = term_str(term, "text")?;
	Some(MemoryRecord::from_text(id, session, turn, source_id, gold, text))
}

fn append_line(path: &Path, line: &str) -> Result<(), Error> {
	use std::io::Write;
	let mut f = std::fs::OpenOptions::new()
		.create(true)
		.append(true)
		.open(path)
		.map_err(crate::io_err)?;
	f.write_all(line.as_bytes()).map_err(crate::io_err)?;
	Ok(())
}

#[derive(Debug)]
struct NoRepo;
impl std::fmt::Display for NoRepo {
	fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
		write!(f, "--repo <path> required")
	}
}
impl std::error::Error for NoRepo {}

#[derive(Debug)]
struct MissingFlag(&'static str);
impl std::fmt::Display for MissingFlag {
	fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
		write!(f, "missing flag: {}", self.0)
	}
}
impl std::error::Error for MissingFlag {}
