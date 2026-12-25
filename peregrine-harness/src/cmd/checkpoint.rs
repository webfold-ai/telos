//! `peregrine checkpoint` — Peregrine capture (iotadb::memory::git_history).

use std::path::PathBuf;

use iotadb::memory::git_history;
use wirefold::{
	Error,
	codec::syntax::{Atom, Surface, SyntaxTerm, render_surface},
};

pub fn run(args: &[String]) -> Result<(), Error> {
	let action = args.first().map(String::as_str).unwrap_or("help");
	let rest = &args[1..];
	match action {
		"create" => create(rest),
		"restore" => restore(rest),
		"list" => list(rest),
		"search" => search(rest),
		"why" => why(rest),
		_ => {
			eprintln!(
				"peregrine checkpoint SUBCOMMANDS:\n  \
                 create                 (alias: checkpoint)  Peregrine capture at HEAD\n  \
                 restore <commitish> [--files]               Roll worktree back to a checkpoint\n  \
                 list                                        List Peregrine checkpoints in repo\n  \
                 search <query>                              Search Peregrine checkpoints\n  \
                 why <file> <line>                           Peregrine checkpoint for line's commit"
			);
			Ok(())
		},
	}
}

fn parse_repo(args: &[String]) -> Result<PathBuf, Error> {
	let pos = args
		.iter()
		.position(|a| a == "--repo")
		.ok_or_else(|| Error::new(NoRepo))?;
	let value = args.get(pos + 1).ok_or_else(|| Error::new(NoRepo))?;
	Ok(PathBuf::from(value))
}

fn out(term: SyntaxTerm) {
	println!("{}", render_surface(&term, Surface::Json));
}

fn out_err(e: String) {
	eprintln!("peregrine checkpoint: {e}");
	std::process::exit(1);
}

fn create(args: &[String]) -> Result<(), Error> {
	let repo = parse_repo(args)?;
	let inventory = std::env::var("PTYKTOS_INVENTORY").unwrap_or_default();
	let asserted: Vec<String> = std::env::var("PTYKTOS_ASSERTED")
		.unwrap_or_default()
		.split(',')
		.filter(|s| !s.is_empty())
		.map(String::from)
		.collect();
	let result = git_history::checkpoint(&repo, &inventory, &asserted);
	match result {
		Ok(c) => {
			out(SyntaxTerm::Bu(vec![
				("ok".into(), SyntaxTerm::B(Atom::Str("true".into()))),
				("commit".into(), SyntaxTerm::B(Atom::Str(c.commit))),
				("created_at".into(), SyntaxTerm::B(Atom::Str(c.created_at))),
				("changed_files".into(), SyntaxTerm::B(Atom::Num(c.changed_files.len().to_string()))),
				("sessions".into(), SyntaxTerm::B(Atom::Num(c.sessions.len().to_string()))),
			]));
			Ok(())
		},
		Err(e) => {
			eprintln!("peregrine checkpoint: {e}");
			std::process::exit(1);
		},
	}
}

/// `peregrine checkpoint restore <commitish> [--files] --repo <path>`
///
/// Same conservative rules as `git_history::restore`: requires the worktree
/// clean, requires the commit to carry a real checkpoint, refuses silently
/// nothing. `--files` restores only the checkpoint's changed files; the
/// default rolls the whole tree via `git reset --hard`.
fn restore(args: &[String]) -> Result<(), Error> {
	let repo = parse_repo(args)?;
	let commitish = args
		.first()
		.map(String::as_str)
		.filter(|a| !a.starts_with("--"))
		.unwrap_or("")
		.to_string();
	let files_only = args.iter().any(|a| a == "--files");
	if commitish.is_empty() {
		out_err("restore requires a commit (see: peregrine checkpoint list)".into());
		std::process::exit(1);
	}
	let report = git_history::restore(&repo, &commitish, files_only).map_err(crate::error::wrap)?;
	out(SyntaxTerm::Bu(vec![
		("ok".into(), SyntaxTerm::B(Atom::Str("true".into()))),
		("restored_to".into(), SyntaxTerm::B(Atom::Str(report.restored_to))),
		("previous_head".into(), SyntaxTerm::B(Atom::Str(report.previous_head))),
		("head_after".into(), SyntaxTerm::B(Atom::Str(report.head_after))),
		("files_only".into(), SyntaxTerm::B(Atom::Str(report.files_only.to_string()))),
		("restored_files".into(), SyntaxTerm::B(Atom::Num(report.restored_files.to_string()))),
	]));
	Ok(())
}

fn list(args: &[String]) -> Result<(), Error> {
	let repo = parse_repo(args)?;
	let list = git_history::list(&repo).map_err(crate::error::wrap)?;
	let entries: Vec<(String, SyntaxTerm)> = list
		.into_iter()
		.map(|c| {
			(
				c.commit.chars().take(12).collect::<String>(),
				SyntaxTerm::Bu(vec![
					("commit".into(), SyntaxTerm::B(Atom::Str(c.commit))),
					("created_at".into(), SyntaxTerm::B(Atom::Str(c.created_at))),
					(
						"changed_files".into(),
						SyntaxTerm::B(Atom::Num(c.changed_files.len().to_string())),
					),
					("sessions".into(), SyntaxTerm::B(Atom::Num(c.sessions.len().to_string()))),
				]),
			)
		})
		.collect();
	out(SyntaxTerm::Bu(entries));
	Ok(())
}

fn search(args: &[String]) -> Result<(), Error> {
	let repo = parse_repo(args)?;
	let query = args.first().cloned().unwrap_or_default();
	if query.is_empty() {
		out_err("search requires a query".into());
		return Ok(());
	}
	let results = git_history::search(&repo, &query).map_err(crate::error::wrap)?;
	let entries: Vec<(String, SyntaxTerm)> = results
		.into_iter()
		.map(|c| {
			(
				c.commit.chars().take(12).collect::<String>(),
				SyntaxTerm::Bu(vec![
					("commit".into(), SyntaxTerm::B(Atom::Str(c.commit))),
					("created_at".into(), SyntaxTerm::B(Atom::Str(c.created_at))),
					(
						"changed_files_count".into(),
						SyntaxTerm::B(Atom::Num(c.changed_files.len().to_string())),
					),
				]),
			)
		})
		.collect();
	out(SyntaxTerm::Bu(entries));
	Ok(())
}

fn why(args: &[String]) -> Result<(), Error> {
	let repo = parse_repo(args)?;
	let file = args.first().cloned().ok_or_else(|| Error::new(Usage))?;
	let line: u32 = args
		.get(1)
		.and_then(|s| s.parse().ok())
		.ok_or_else(|| Error::new(Usage))?;
	let c = git_history::why(&repo, &file, line).map_err(crate::error::wrap)?;
	out(SyntaxTerm::Bu(vec![
		("commit".into(), SyntaxTerm::B(Atom::Str(c.commit))),
		("created_at".into(), SyntaxTerm::B(Atom::Str(c.created_at))),
		("changed_files_count".into(), SyntaxTerm::B(Atom::Num(c.changed_files.len().to_string()))),
		("sessions_count".into(), SyntaxTerm::B(Atom::Num(c.sessions.len().to_string()))),
	]));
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
struct Usage;
impl std::fmt::Display for Usage {
	fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
		write!(f, "usage: peregrine checkpoint why <file> <line> --repo <path>")
	}
}
impl std::error::Error for Usage {}
