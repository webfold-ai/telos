//! Local, worktree-scoped gates. No network, no commit/push/review/merge
//! authority. `pre-commit` inspects the index (not HEAD); `pre-pr` inspects the
//! branch range.
use std::{
	path::Path,
	process::{Command, Output},
};

use wirefold::Error;

pub(super) fn run(phase: &str, args: &[String]) -> Result<(), Error> {
	let repo = flag(args, "--repo").unwrap_or(".");
	let mut options = args.chunks_exact(2);
	for pair in &mut options {
		if !matches!(pair[0].as_str(), "--repo" | "--base") || pair[1].starts_with("--") {
			return Err(fail("unknown or incomplete option"));
		}
	}
	if !options.remainder().is_empty()
		|| args.iter().filter(|a| a.as_str() == "--repo").count() > 1
		|| args.iter().filter(|a| a.as_str() == "--base").count() > 1
	{
		return Err(fail("duplicate or incomplete option"));
	}
	let root = git(Path::new(repo), &["rev-parse", "--show-toplevel"])?;
	let root = String::from_utf8(root.stdout).map_err(|_| fail("non-UTF8 repository path"))?;
	let root = root.trim();
	let root = Path::new(root);
	let result = match phase {
		"pre-commit" if flag(args, "--base").is_none() => pre_commit(root),
		"pre-pr" => {
			pre_pr(root, flag(args, "--base").ok_or_else(|| fail("pre-pr requires --base REF"))?)
		},
		_ => Err(fail("expected pre-commit or pre-pr")),
	}?;
	println!(
		"{{\"ok\":true,\"phase\":\"{phase}\",\"files\":{},\"subject\":\"{}\"}}",
		result.0, result.1
	);
	Ok(())
}

fn flag<'a>(args: &'a [String], name: &str) -> Option<&'a str> {
	args
		.windows(2)
		.find(|w| w[0] == name)
		.map(|w| w[1].as_str())
}
fn fail(message: &str) -> Error {
	crate::error::wrap(format!("ci worktree gate: {message}"))
}
fn git(root: &Path, args: &[&str]) -> Result<Output, Error> {
	let out = Command::new("git")
		.arg("-C")
		.arg(root)
		.args(args)
		.output()
		.map_err(|e| fail(&format!("cannot run git: {e}")))?;
	if !out.status.success() {
		return Err(fail(&format!(
			"git {} failed: {} {}",
			args.first().unwrap_or(&""),
			String::from_utf8_lossy(&out.stderr).trim(),
			String::from_utf8_lossy(&out.stdout).trim()
		)));
	}
	Ok(out)
}
fn paths(bytes: &[u8]) -> Vec<&[u8]> {
	bytes.split(|b| *b == 0).filter(|v| !v.is_empty()).collect()
}
fn pre_commit(root: &Path) -> Result<(usize, String), Error> {
	let staged =
		git(root, &["diff", "--cached", "--name-only", "-z", "--diff-filter=ACMRD"])?.stdout;
	let staged = paths(&staged);
	if staged.is_empty() {
		return Err(fail("nothing staged"));
	}
	if !git(root, &["ls-files", "-u", "-z"])?.stdout.is_empty() {
		return Err(fail("unmerged index entries"));
	}
	let unstaged = git(root, &["diff", "--name-only", "-z"])?.stdout;
	if paths(&unstaged).iter().any(|p| staged.contains(p)) {
		return Err(fail(
			"staged paths also have unstaged changes; stage the final content before checking",
		));
	}
	git(root, &["diff", "--cached", "--check"])?;
	let tree = git(root, &["write-tree"])?.stdout;
	// Autonomous integration: after the pre-commit gate passes, fire
	// the destructive-action guard's auto-clean against the worktree.
	// Refuses everything inside a VCS checkout so the post-step is
	// safe; only stale (≥1d) build artifacts get a destructive
	// verdict. Skipped when there's no `.ptyktos/` state dir.
	if let Ok(pwd) = std::env::current_dir() {
		if pwd.join(".ptyktos").is_dir() {
			crate::cmd::sbh::run(&[
				"scan".to_string(),
				"--auto-clean".to_string(),
				pwd.display().to_string(),
			])
			.ok();
		}
	}
	Ok((staged.len(), String::from_utf8_lossy(&tree).trim().into()))
}
fn pre_pr(root: &Path, base: &str) -> Result<(usize, String), Error> {
	// Ref cannot be an option, revision expression or injected git argument.
	if base.is_empty() || base.starts_with('-') || base.contains("..") || base.contains(['\n', '\r'])
	{
		return Err(fail("invalid --base ref"));
	}
	if !git(root, &["status", "--porcelain", "-z"])?
		.stdout
		.is_empty()
	{
		return Err(fail("worktree must be clean before PR (including untracked files)"));
	}
	git(root, &["symbolic-ref", "--quiet", "HEAD"])?;
	git(root, &["rev-parse", "--verify", &format!("{base}^{{commit}}")])?;
	let ahead = git(root, &["rev-list", "--count", &format!("{base}..HEAD")])?;
	let count: usize = String::from_utf8_lossy(&ahead.stdout)
		.trim()
		.parse()
		.map_err(|_| fail("invalid commit count"))?;
	if count == 0 {
		return Err(fail("branch has no commits ahead of base"));
	}
	let range = format!("{base}...HEAD");
	let changed = git(root, &["diff", "--name-only", "-z", &range])?.stdout;
	let files = paths(&changed).len();
	if files == 0 {
		return Err(fail("branch has no changes against base"));
	}
	git(root, &["diff", "--check", &range])?;
	let head = git(root, &["rev-parse", "HEAD"])?.stdout;
	// Autonomous integration: after the pre-PR gate passes, fire the
	// destructive-action guard's auto-clean against the worktree. The
	// guard refuses anything inside a VCS checkout, so this is a
	// safe post-step (the pre-commit / pre-PR verdict was already
	// decided; this just keeps the worktree clean for the next push).
	// Skipped when the worktree has no `.ptyktos/` state dir (e.g.
	// when the test suite exercises a fresh tempdir).
	if let Ok(pwd) = std::env::current_dir() {
		if pwd.join(".ptyktos").is_dir() {
			crate::cmd::sbh::run(&[
				"scan".to_string(),
				"--auto-clean".to_string(),
				pwd.display().to_string(),
			])
			.ok();
		}
	}
	Ok((files, String::from_utf8_lossy(&head).trim().into()))
}

#[cfg(test)]
mod tests {
	use super::*;
	fn repo() -> tempfile::TempDir {
		let dir = tempfile::tempdir().unwrap();
		let p = dir.path();
		git(p, &["init", "-q"]).unwrap();
		git(p, &["config", "user.email", "test@example.invalid"]).unwrap();
		git(p, &["config", "user.name", "Test"]).unwrap();
		std::fs::write(p.join("a"), "base\n").unwrap();
		git(p, &["add", "a"]).unwrap();
		git(p, &["commit", "-qm", "base"]).unwrap();
		dir
	}
	#[test]
	fn index_and_worktree_are_not_confused() {
		let d = repo();
		let p = d.path();
		std::fs::write(p.join("a"), "changed\n").unwrap();
		git(p, &["add", "a"]).unwrap();
		assert_eq!(pre_commit(p).unwrap().0, 1);
		std::fs::write(p.join("a"), "changed again\n").unwrap();
		assert!(pre_commit(p).unwrap_err().to_string().contains("unstaged"));
	}
	#[test]
	fn pre_pr_needs_a_clean_branch_with_real_diff() {
		let d = repo();
		let p = d.path();
		let base = String::from_utf8(git(p, &["rev-parse", "HEAD"]).unwrap().stdout).unwrap();
		let base = base.trim();
		assert!(pre_pr(p, base).is_err());
		std::fs::write(p.join("a"), "changed\n").unwrap();
		git(p, &["add", "a"]).unwrap();
		git(p, &["commit", "-qm", "next"]).unwrap();
		assert_eq!(pre_pr(p, base).unwrap().0, 1);
		std::fs::write(p.join("untracked"), "x").unwrap();
		assert!(pre_pr(p, base).unwrap_err().to_string().contains("clean"));
		assert!(pre_pr(p, "--output=/tmp/bad").is_err());
	}
	#[test]
	fn whitespace_and_conflicts_fail_closed() {
		let d = repo();
		let p = d.path();
		std::fs::write(p.join("a"), "bad trailing  \n").unwrap();
		git(p, &["add", "a"]).unwrap();
		assert!(pre_commit(p).is_err());
	}
}
