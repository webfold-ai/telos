//! `peregrine explain FILE LINE` — Peregrine explain
//! (iotadb::memory::git_history::explain_line).

use std::path::PathBuf;

use iotadb::memory::git_history;
use wirefold::{
	Error,
	codec::syntax::{Atom, Surface, SyntaxTerm, render_surface},
};

pub fn run(args: &[String]) -> Result<(), Error> {
	let file = args
		.first()
		.cloned()
		.ok_or_else(|| Error::new(ExplainUsage))?;
	let line: u32 = args
		.get(1)
		.and_then(|s| s.parse().ok())
		.ok_or_else(|| Error::new(ExplainUsage))?;
	let repo = parse_repo(args)?;
	let exp = git_history::explain_line(&repo, &file, line).map_err(crate::error::wrap)?;
	println!(
		"{}",
		render_surface(
			&SyntaxTerm::Bu(vec![
				("file".into(), SyntaxTerm::B(Atom::Str(exp.file))),
				("line".into(), SyntaxTerm::B(Atom::Num(exp.line.to_string()))),
				("commit".into(), SyntaxTerm::B(Atom::Str(exp.commit))),
				("author".into(), SyntaxTerm::B(Atom::Str(exp.author))),
				("committed_at".into(), SyntaxTerm::B(Atom::Str(exp.committed_at))),
				("diff_truncated".into(), SyntaxTerm::B(Atom::Str(exp.diff_truncated.to_string()))),
			]),
			Surface::Json,
		)
	);
	Ok(())
}

fn parse_repo(args: &[String]) -> Result<PathBuf, Error> {
	let pos = args
		.iter()
		.position(|a| a == "--repo")
		.ok_or_else(|| Error::new(ExplainUsage))?;
	args
		.get(pos + 1)
		.map(PathBuf::from)
		.ok_or_else(|| Error::new(ExplainUsage))
}

#[derive(Debug)]
struct ExplainUsage;
impl std::fmt::Display for ExplainUsage {
	fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
		write!(f, "usage: peregrine explain FILE LINE --repo <path>")
	}
}
impl std::error::Error for ExplainUsage {}
