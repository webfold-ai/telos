//! The transcript stores void reads: the name each one has in a session key, a
//! saved layout and a resume command, and the name `telos-session` knows it by.

use std::path::{Path, PathBuf};

use uuid::Uuid;

/// A harness store that `telos-session` can both discover and import.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Provider {
	Claude,
	Codex,
	OpenCode,
	Pi,
}

/// The length of a UUID as text: the tail of a Codex rollout name.
const UUID_LEN: usize = 36;

impl Provider {
	/// Every provider, in the order the fleet list asks for them.
	pub const ALL: [Provider; 4] =
		[Provider::Claude, Provider::Codex, Provider::OpenCode, Provider::Pi];

	/// The provider behind a name [`Provider::name`] produced. `None` for
	/// anything else: a saved layout may still name a provider void no longer
	/// reads, such as Orca.
	pub fn parse(name: &str) -> Option<Provider> {
		Self::ALL
			.into_iter()
			.find(|provider| provider.name() == name)
	}

	/// The name void uses in session keys, saved layouts and resume commands.
	pub fn name(self) -> &'static str {
		match self {
			Provider::Claude => "claude",
			Provider::Codex => "codex",
			Provider::OpenCode => "opencode",
			Provider::Pi => "pi",
		}
	}

	/// The `source` `telos-session discover` reports, and the `--from` value
	/// `telos-session import` takes.
	pub fn source(self) -> &'static str {
		match self {
			Provider::Claude => "claude-code",
			Provider::Codex => "codex",
			Provider::OpenCode => "opencode",
			Provider::Pi => "pi",
		}
	}

	/// The flag that points `telos-session import` at one discovered path:
	/// OpenCode is listed as a directory, every other store as a file.
	pub fn import_flag(self) -> &'static str {
		match self {
			Provider::OpenCode => "--dir",
			Provider::Claude | Provider::Codex | Provider::Pi => "--file",
		}
	}

	/// The title a session gets when nothing else names it. `discover` reports
	/// no title, so this is every inventory entry until a store says otherwise.
	pub fn fallback_title(self) -> &'static str {
		match self {
			Provider::Claude => "Claude Code session",
			Provider::Codex => "Codex session",
			Provider::OpenCode => "OpenCode session",
			Provider::Pi => "pi session",
		}
	}

	/// The session id a store encodes in the path `discover` reports, since
	/// `discover` does not name the session itself.
	///
	/// Each store has one naming: Claude Code writes `<sessionId>.jsonl`, pi
	/// `<timestamp>_<sessionId>.jsonl`, Codex
	/// `rollout-<timestamp>-<sessionId>.jsonl`, and OpenCode one directory per
	/// session. A path that does not follow it still yields its own file stem,
	/// so the session stays addressable.
	pub fn session_id(self, path: &Path) -> String {
		let stem = path
			.file_stem()
			.and_then(|stem| stem.to_str())
			.unwrap_or_default();
		match self {
			Provider::Claude => stem.to_owned(),
			Provider::Pi => stem
				.split('_')
				.nth(1)
				.filter(|id| !id.is_empty())
				.unwrap_or(stem)
				.to_owned(),
			Provider::Codex => stem
				.get(stem.len().saturating_sub(UUID_LEN)..)
				.filter(|tail| Uuid::parse_str(tail).is_ok())
				.unwrap_or(stem)
				.to_owned(),
			Provider::OpenCode => path
				.file_name()
				.and_then(|name| name.to_str())
				.unwrap_or_default()
				.to_owned(),
		}
	}

	/// The working directory when the store's path states it, and `""` when
	/// only the transcript does (read on open, see [`super::session_activity`]).
	///
	/// Claude Code files each session under a slug of its directory:
	/// `-home-me-projects` for `/home/me/projects`. The slug is turned back
	/// into a path only where that path exists; a name with a dash of its own
	/// (`sales-docs`) cannot be told apart from a separator.
	pub fn directory_from_path(self, path: &Path) -> String {
		match self {
			Provider::Claude => {},
			Provider::Codex | Provider::OpenCode | Provider::Pi => return String::new(),
		}
		let slug = path
			.parent()
			.and_then(|parent| parent.file_name())
			.and_then(|name| name.to_str())
			.unwrap_or("claude");
		if !slug.starts_with('-') {
			return slug.to_owned();
		}
		let candidate = PathBuf::from(format!("/{}", slug[1..].replace('-', "/")));
		if candidate.is_dir() {
			candidate.display().to_string()
		} else {
			slug.to_owned()
		}
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	/// A Claude Code path under the project slug `slug`.
	fn claude_path(slug: &str) -> PathBuf {
		PathBuf::from(format!("/store/{slug}/4c6e8365-af50-41b6-8f76-82a223a6a731.jsonl"))
	}

	#[test]
	fn each_store_s_session_id_is_read_off_its_own_naming() {
		let claude = claude_path("-home-me-projects");
		let pi = PathBuf::from("/store/2026-11-07T09-13-52_01a1b549_-home-me-projects.jsonl");
		let codex = PathBuf::from(
			"/store/rollout-2026-05-05T13-32-09-019df631-7380-7343-a4ee-7db8f3af6900.jsonl",
		);
		let opencode = PathBuf::from("/store/ses_3eca5d557ffeqKuExTIvi71upR");
		// The Codex id is the UUID at the end of the name, not the whole stem.
		let ids = [
			(Provider::Claude.session_id(&claude), "4c6e8365-af50-41b6-8f76-82a223a6a731"),
			(Provider::Pi.session_id(&pi), "01a1b549"),
			(Provider::Codex.session_id(&codex), "019df631-7380-7343-a4ee-7db8f3af6900"),
			(Provider::OpenCode.session_id(&opencode), "ses_3eca5d557ffeqKuExTIvi71upR"),
		];
		for (id, expected) in ids {
			assert_eq!(id, expected);
		}
	}

	#[test]
	fn a_path_outside_the_naming_keeps_its_file_stem_as_the_session_id() {
		let odd = PathBuf::from("/store/rollout-not-a-uuid");
		assert_eq!(Provider::Codex.session_id(&odd), "rollout-not-a-uuid");
		assert_eq!(Provider::Pi.session_id(&odd), "rollout-not-a-uuid");
		// `before__after` has an empty second field, so there is no id to take.
		let empty_field = PathBuf::from("/store/before__after.jsonl");
		assert_eq!(Provider::Pi.session_id(&empty_field), "before__after");
	}

	#[test]
	fn only_claude_code_states_a_directory_and_only_where_the_slug_decodes_to_one() {
		// The slug `-` decodes to `/`, which is a directory.
		assert_eq!(Provider::Claude.directory_from_path(&claude_path("-")), "/");
		// A slug naming no directory on disk is shown as written.
		let missing = claude_path("-no-such-dir-xyz");
		assert_eq!(Provider::Claude.directory_from_path(&missing), "-no-such-dir-xyz");
		for provider in [Provider::Codex, Provider::OpenCode, Provider::Pi] {
			assert_eq!(provider.directory_from_path(&claude_path("-home-me")), "");
		}
	}

	#[test]
	fn a_provider_round_trips_through_void_s_name_and_never_through_telos_s() {
		for provider in Provider::ALL {
			assert_eq!(Provider::parse(provider.name()), Some(provider));
		}
		// telos-session's own spelling and a retired provider are not void names.
		assert_eq!(Provider::parse("claude-code"), None);
		assert_eq!(Provider::parse("orca"), None);
	}
}
