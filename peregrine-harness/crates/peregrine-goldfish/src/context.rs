//! The reviewer's world: the draft, the source it references, a standard, a
//! persona. Nothing else.
//!
//! [`ReviewerContext`] has no field and no constructor argument that could
//! carry a conversation, a transcript, a memory or an earlier report, so "the
//! reviewer received only the draft and the referenced source" is a property of
//! the type, not of a prompt that asks nicely.

use std::{
	collections::BTreeSet,
	fs,
	path::{Component, Path, PathBuf},
};

use crate::persona::{self, Persona};

/// A source file larger than this is refused rather than silently truncated.
pub const MAX_INPUT_BYTES: u64 = 512 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InputRole {
	Draft,
	ReferencedSource,
	Standard,
	Persona,
}

impl InputRole {
	pub fn as_str(self) -> &'static str {
		match self {
			Self::Draft => "draft",
			Self::ReferencedSource => "referenced_source",
			Self::Standard => "standard",
			Self::Persona => "persona",
		}
	}
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Input {
	pub role: InputRole,
	/// Repository-relative path (or `agents/<name>.md` / `standards/<name>.md`
	/// for embedded files).
	pub path: String,
	pub text: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ContextError {
	/// The path is absolute, empty, contains `..`, `:` or a backslash.
	UnsafePath(String),
	/// The path resolves (after symlinks) outside the root.
	EscapesRoot(String),
	Unreadable {
		path:   String,
		reason: String,
	},
	UnknownStandard(String),
}

impl std::fmt::Display for ContextError {
	fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
		match self {
			Self::UnsafePath(p) => write!(f, "unsafe path {p:?}"),
			Self::EscapesRoot(p) => write!(f, "{p:?} resolves outside the repository root"),
			Self::Unreadable { path, reason } => write!(f, "cannot read {path:?}: {reason}"),
			Self::UnknownStandard(s) => write!(f, "unknown standard {s:?}"),
		}
	}
}

impl std::error::Error for ContextError {}

/// What one goldfish reviewer is given.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReviewerContext {
	target:     String,
	references: Vec<String>,
	inputs:     Vec<Input>,
}

fn safe_relative(path: &str) -> bool {
	!path.is_empty()
		&& !path.contains('\\')
		&& !path.contains(':')
		&& !path.starts_with('~')
		&& Path::new(path)
			.components()
			.all(|c| matches!(c, Component::Normal(_)))
		&& !path.ends_with('/')
}

/// Read `rel` under `root`, refusing unsafe paths, symlink escapes, non-regular
/// files and huge files.
fn read_under_root(root: &Path, rel: &str) -> Result<String, ContextError> {
	if !safe_relative(rel) {
		return Err(ContextError::UnsafePath(rel.to_owned()));
	}
	let unreadable = |reason: String| ContextError::Unreadable { path: rel.to_owned(), reason };
	let canon_root = root.canonicalize().map_err(|e| unreadable(e.to_string()))?;
	let canon = root
		.join(rel)
		.canonicalize()
		.map_err(|e| unreadable(e.to_string()))?;
	if !canon.starts_with(&canon_root) {
		return Err(ContextError::EscapesRoot(rel.to_owned()));
	}
	let meta = fs::metadata(&canon).map_err(|e| unreadable(e.to_string()))?;
	if !meta.is_file() {
		return Err(unreadable("not a regular file".to_owned()));
	}
	if meta.len() > MAX_INPUT_BYTES {
		return Err(unreadable(format!("larger than {MAX_INPUT_BYTES} bytes")));
	}
	fs::read_to_string(&canon).map_err(|e| unreadable(e.to_string()))
}

/// Candidate paths a draft cites: markdown link targets and backticked tokens.
/// Only files that exist under `root`, are regular and stay inside it are
/// returned, sorted and de-duplicated.
pub fn referenced_paths(draft_text: &str, root: &Path) -> Vec<String> {
	let mut candidates: BTreeSet<String> = BTreeSet::new();
	// markdown links: ](target)
	let mut rest = draft_text;
	while let Some(i) = rest.find("](") {
		let after = &rest[i + 2..];
		if let Some(end) = after.find(')') {
			candidates.insert(after[..end].to_owned());
			rest = &after[end..];
		} else {
			break;
		}
	}
	// backticked spans
	for (n, span) in draft_text.split('`').enumerate() {
		if n % 2 == 1 {
			candidates.insert(span.to_owned());
		}
	}
	let mut out = BTreeSet::new();
	for raw in candidates {
		let mut c = raw.trim().to_owned();
		if let Some(hash) = c.find('#') {
			c.truncate(hash);
		}
		// trailing :line or :line:col
		while let Some(colon) = c.rfind(':') {
			if c[colon + 1..].chars().all(|ch| ch.is_ascii_digit()) && colon + 1 < c.len() {
				c.truncate(colon);
			} else {
				break;
			}
		}
		if c.is_empty() || c.contains(' ') || !safe_relative(&c) {
			continue;
		}
		if read_under_root(root, &c).is_ok() {
			out.insert(c);
		}
	}
	out.into_iter().collect()
}

impl ReviewerContext {
	/// Build the context for one reviewer. `draft` is repository-relative; the
	/// source it cites is discovered from the draft text itself, so the
	/// reviewer reads what the author pointed at.
	pub fn build(
		root: &Path,
		draft: &str,
		persona: Persona,
		standards: &[&str],
	) -> Result<Self, ContextError> {
		let draft_text = read_under_root(root, draft)?;
		let mut inputs = vec![Input {
			role: InputRole::Persona,
			path: format!("agents/{}.md", persona.shortname),
			text: persona.body.to_owned(),
		}];
		for name in standards {
			let s = persona::standard(name)
				.ok_or_else(|| ContextError::UnknownStandard((*name).to_owned()))?;
			inputs.push(Input {
				role: InputRole::Standard,
				path: format!("standards/{}.md", s.shortname),
				text: s.body.to_owned(),
			});
		}
		inputs.push(Input {
			role: InputRole::Draft,
			path: draft.to_owned(),
			text: draft_text.clone(),
		});
		let references: Vec<String> = referenced_paths(&draft_text, root)
			.into_iter()
			.filter(|p| p != draft)
			.collect();
		for path in &references {
			let text = read_under_root(root, path)?;
			inputs.push(Input { role: InputRole::ReferencedSource, path: path.clone(), text });
		}
		Ok(Self { target: draft.to_owned(), references, inputs })
	}

	pub fn target(&self) -> &str {
		&self.target
	}

	/// Source files the draft references (and that the reviewer was given).
	pub fn references(&self) -> &[String] {
		&self.references
	}

	pub fn inputs(&self) -> &[Input] {
		&self.inputs
	}

	/// The single prompt handed to a fresh subagent: persona, standards, draft,
	/// referenced source.
	pub fn prompt(&self) -> String {
		let mut out = String::new();
		for input in &self.inputs {
			out.push_str(&format!(
				"\n===== {} : {} =====\n{}\n",
				input.role.as_str(),
				input.path,
				input.text
			));
		}
		out.push_str("\nMode: REVIEW\n");
		out
	}
}

/// Where the repository root for a draft is: the nearest ancestor holding a
/// `.git` entry, else the draft's parent directory.
pub fn find_root(draft: &Path) -> PathBuf {
	let start = draft.canonicalize().unwrap_or_else(|_| draft.to_path_buf());
	let mut dir = start.parent();
	while let Some(d) = dir {
		if d.join(".git").exists() {
			return d.to_path_buf();
		}
		dir = d.parent();
	}
	start.parent().map(Path::to_path_buf).unwrap_or_default()
}
