//! Git repository-location environment variables.
//!
//! Moved here from `pi-bash`'s `shell.rs` during the brush split. This is
//! plain data — no brush, no interpreter — and `pi-natives/src/pty.rs` needs it
//! to decide which inherited env vars to strip before spawning a child.
//! Leaving it in `pi-bash` would have kept `pty.rs` — which needs no
//! interpreter — blocked behind an unresolvable brush-core.

/// Environment variables that relocate a git repository. A child process
/// inheriting any of these is not operating on the repository the user meant.
pub const GIT_REPO_LOCATION_ENV_VARS: [&str; 6] = [
	"GIT_DIR",
	"GIT_COMMON_DIR",
	"GIT_WORK_TREE",
	"GIT_INDEX_FILE",
	"GIT_OBJECT_DIRECTORY",
	"GIT_ALTERNATE_OBJECT_DIRECTORIES",
];

/// Windows environment lookups are case-insensitive.
#[cfg(windows)]
#[must_use]
pub fn is_git_repo_location_var(key: &str) -> bool {
	GIT_REPO_LOCATION_ENV_VARS
		.iter()
		.any(|name| key.eq_ignore_ascii_case(name))
}

#[cfg(not(windows))]
#[must_use]
pub fn is_git_repo_location_var(key: &str) -> bool {
	GIT_REPO_LOCATION_ENV_VARS.contains(&key)
}
