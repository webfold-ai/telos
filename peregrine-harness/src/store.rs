//! Peregrine state store: per-repo Peregrine working dir at `<repo>/.ptyktos/`.
//!
//! Layout (all paths are Peregrine-only — no sqlite, no JSON, no serde):
//!
//! ```text
//! <repo>/.ptyktos/
//! ├── VERSION              # schema version of the per-repo state (in-place upgrade target)
//! ├── memory.kvlog         # kleis AOF — append-only Peregrine memory (replaces pi session log)
//! ├── rel.kvlog            # kleis AOF — iotaDB rel face (replaces sqlite session tables)
//! ├── events.kvlog         # kleis AOF — conduit-shaped event ledger
//! ├── ontology/             # iotaDB Lorelake — songdb's words/postings/edges (the memory surface)
//! ├── checkpoints/         # iotadb::memory::git_history refs live here; everything in refs/memoryfold/
//! └── ifc/                 # gate.rs's IFC sensitivity labels (see below) — one tiny text file
//!                           # per key, not a kvlog: these are current-value lookups (mutable,
//!                           # read-then-max-then-overwrite), not an append-only history.
//! ```
//!
//! ## IFC labels
//!
//! `.ptyktos/ifc/session-<session_id>.label` holds the running agent session's
//! accumulated high-water-mark data-sensitivity label (see
//! `telos_signature::classify_sensitivity`/ `label_max`);
//! `.ptyktos/ifc/file-<hash>.label` holds one file's own classification, keyed
//! by a hash of its normalized path (arbitrary paths aren't safe filenames —
//! see `file_label_key`). Each file holds exactly one label string
//! (`public`/`internal`/`confidential`/ `highly_confidential`), overwritten in
//! place. `cmd::gate` is the only reader/writer.
//!
//! ## In-place upgrade + forward/backward compat
//!
//! The `VERSION` file is the schema version of the per-repo state. The
//! Peregrine daemon refuses to start if it sees an UNKNOWN schema version
//! (forward compat: new binary reading old data is allowed iff the daemon knows
//! that version). Older clients reading new data: the daemon's read path is
//! forward-compatible for the same major version (we follow SemVer 2.0 §11).
//!
//! - Peregrine binary >= VERSION writes or stays = no upgrade needed
//! - Peregrine binary < VERSION writes, state dir at VERSION = upgrade needed,
//!   run `peregrine migrate`
//! - Peregrine binary > VERSION reads, state dir at VERSION = blocked
//!   ("Peregrine <V> cannot read state schema <v>; upgrade the binary, or run
//!   `peregrine migrate --downgrade` first")
//!
//! Migration is in-place: state files are read, transformed, and rewritten in
//! place; the old version is archived to `.ptyktos/archives/<old>-<timestamp>/`
//! before any destructive write so a bad migration can be rolled back by hand.

use std::path::{Path, PathBuf};

use wirefold::Error;

/// Schema versions of the per-repo `.ptyktos/` state. Bump on any change to
/// the on-disk format (memory.kvlog shape, ontology/ Lorelake layout, events
/// schema, etc.). Migration paths between versions are in [`crate::migrate`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum SchemaVersion {
	/// Pre-versioned state (no VERSION file). The `migrate` command promotes
	/// this to `V1` on first write; reads work transparently.
	V0,
	/// Initial schema-versioned state. Peregrine 0.1.0.
	V1,
}

impl SchemaVersion {
	pub const CURRENT: SchemaVersion = SchemaVersion::V1;

	pub fn as_str(self) -> &'static str {
		match self {
			SchemaVersion::V0 => "0",
			SchemaVersion::V1 => "1",
		}
	}

	pub fn parse(s: &str) -> Result<Self, String> {
		match s.trim() {
			"0" => Ok(SchemaVersion::V0),
			"1" => Ok(SchemaVersion::V1),
			other => Err(format!(
				"unknown Peregrine state schema version `{other}` (current is `{}`)",
				SchemaVersion::CURRENT.as_str()
			)),
		}
	}
}

pub fn peregrine_dir(repo: &Path) -> Result<PathBuf, Error> {
	let dir = repo.join(".ptyktos");
	if !dir.exists() {
		std::fs::create_dir_all(&dir).map_err(super::io_err)?;
	}
	Ok(dir)
}

pub fn version_path(repo: &Path) -> Result<PathBuf, Error> {
	Ok(peregrine_dir(repo)?.join("VERSION"))
}

/// Read the schema version of `<repo>/.ptyktos/`. Returns `V0` if the file is
/// missing (pre-versioned state) — older Peregrine clients and freshly-init'd
/// dirs both yield `V0` until something writes `VERSION`.
pub fn read_schema_version(repo: &Path) -> Result<SchemaVersion, Error> {
	let path = version_path(repo)?;
	if !path.exists() {
		return Ok(SchemaVersion::V0);
	}
	let s = std::fs::read_to_string(&path).map_err(super::io_err)?;
	SchemaVersion::parse(&s).map_err(crate::str_err)
}

/// Write the schema version. Used by `peregrine migrate` after a successful
/// upgrade. The Peregrine daemon also writes this on first cold-start so the
/// read path is closed-form for subsequent loads.
pub fn write_schema_version(repo: &Path, v: SchemaVersion) -> Result<(), Error> {
	let path = version_path(repo)?;
	std::fs::write(&path, v.as_str()).map_err(super::io_err)
}

/// Returns true iff the state at `repo` was written by a version of Peregrine
/// newer than the running binary, AND no downgrade was performed. The daemon
/// refuses to start in this state.
///
/// Unknown versions (forward-compat fail) are reported as "newer than binary"
/// — the binary can't reason about a format it doesn't know.
pub fn state_is_newer_than_binary(repo: &Path) -> bool {
	match read_schema_version(repo) {
		Ok(v) => v > SchemaVersion::CURRENT,
		Err(_) => true,
	}
}

/// Returns true iff `state` requires an in-place upgrade to read. The migration
/// is "in-place + archived" (see [`crate::migrate`]).
pub fn state_needs_upgrade(repo: &Path) -> bool {
	match read_schema_version(repo) {
		Ok(v) => v < SchemaVersion::CURRENT,
		Err(_) => false, // unknown = "newer than binary", handled by the other branch
	}
}

pub fn memory_aof(repo: &Path) -> Result<PathBuf, Error> {
	Ok(peregrine_dir(repo)?.join("memory.kvlog"))
}

pub fn rel_aof(repo: &Path) -> Result<PathBuf, Error> {
	Ok(peregrine_dir(repo)?.join("rel.kvlog"))
}

pub fn events_aof(repo: &Path) -> Result<PathBuf, Error> {
	Ok(peregrine_dir(repo)?.join("events.kvlog"))
}

pub fn ontology_dir(repo: &Path) -> Result<PathBuf, Error> {
	Ok(peregrine_dir(repo)?.join("ontology"))
}

pub fn checkpoints_dir(repo: &Path) -> Result<PathBuf, Error> {
	Ok(peregrine_dir(repo)?.join("checkpoints"))
}

pub fn archive_dir(repo: &Path) -> Result<PathBuf, Error> {
	Ok(peregrine_dir(repo)?.join("archives"))
}

pub fn ifc_dir(repo: &Path) -> Result<PathBuf, Error> {
	let dir = peregrine_dir(repo)?.join("ifc");
	if !dir.exists() {
		std::fs::create_dir_all(&dir).map_err(super::io_err)?;
	}
	Ok(dir)
}

/// A filesystem-safe key for an arbitrary file path: not every path is a valid
/// filename (separators, length, case-folding on some filesystems), so this
/// hashes the normalized path (FNV-1a, dependency-free) rather than sanitizing
/// it — two different paths never collide onto the same key just because their
/// sanitized forms happen to match.
fn file_label_key(normalized_path: &str) -> String {
	let mut h: u32 = 0x811c_9dc5;
	for b in normalized_path.bytes() {
		h ^= u32::from(b);
		h = h.wrapping_mul(0x0100_0193);
	}
	format!("file-{h:08x}")
}

pub fn trajectory_label_path(repo: &Path, session_id: &str) -> Result<PathBuf, Error> {
	Ok(ifc_dir(repo)?.join(format!("session-{session_id}.label")))
}

pub fn file_label_path(repo: &Path, normalized_path: &str) -> Result<PathBuf, Error> {
	Ok(ifc_dir(repo)?.join(format!("{}.label", file_label_key(normalized_path))))
}

/// Read a persisted label, defaulting to `"public"` (the floor, never a
/// fabricated higher label) when nothing has classified this key yet.
pub fn read_label(path: &Path) -> Result<String, Error> {
	if !path.exists() {
		return Ok("public".into());
	}
	Ok(std::fs::read_to_string(path)
		.map_err(super::io_err)?
		.trim()
		.to_string())
}

pub fn write_label(path: &Path, label: &str) -> Result<(), Error> {
	std::fs::write(path, label).map_err(super::io_err)
}

/// Root of the cross-harness configuration snapshot (`cmd::setup` /
/// `cmd::sync`).
///
/// Files rather than a kvlog, for the same reason `ifc_dir` is files: these are
/// CURRENT-VALUE lookups (the latest snapshot of each tracked config file), not
/// an append-only history. A kvlog would force replay-and-fold on every plan
/// for data that is only ever read as "what did we last capture". Deliberately
/// NOT iotaDB/lorelake either — the snapshot is opaque file content keyed by
/// (harness, path), not graph rows; putting config blobs in the memory
/// surface would pollute the same index the memory recall queries.
///
/// Explicitly not sqlite. See `store`'s module doc.
pub fn harness_dir(repo: &Path) -> Result<PathBuf, Error> {
	let dir = peregrine_dir(repo)?.join("harness");
	if !dir.exists() {
		std::fs::create_dir_all(&dir).map_err(super::io_err)?;
	}
	Ok(dir)
}

/// Where one harness's snapshot of one tracked file lives.
///
/// The relative path keeps its directory structure (`extensions/foo.ts` stays
/// nested) so a restore can write the tree back verbatim rather than through a
/// lossy encoding. Traversal is rejected rather than sanitized: every tracked
/// path comes from the static `harness::REGISTRY`, so a `..` segment means the
/// registry is wrong and that should be loud, not silently rewritten.
pub fn harness_snapshot_path(
	repo: &Path,
	harness_id: &str,
	rel_path: &str,
) -> Result<PathBuf, Error> {
	let rel = std::path::Path::new(rel_path);
	if rel.is_absolute()
		|| rel
			.components()
			.any(|c| matches!(c, std::path::Component::ParentDir))
	{
		return Err(super::io_err(std::io::Error::new(
			std::io::ErrorKind::InvalidInput,
			format!("harness snapshot path escapes the store: {rel_path}"),
		)));
	}
	Ok(harness_dir(repo)?.join(harness_id).join(rel))
}

#[cfg(test)]
mod tests {
	use tempfile::TempDir;

	use super::*;

	#[test]
	fn v0_when_version_file_missing() {
		let dir = TempDir::new().unwrap();
		let v = read_schema_version(dir.path()).unwrap();
		assert_eq!(v, SchemaVersion::V0);
	}

	#[test]
	fn round_trip_v1() {
		let dir = TempDir::new().unwrap();
		write_schema_version(dir.path(), SchemaVersion::V1).unwrap();
		assert_eq!(read_schema_version(dir.path()).unwrap(), SchemaVersion::V1);
	}

	#[test]
	fn unknown_version_returns_err() {
		let dir = TempDir::new().unwrap();
		std::fs::create_dir_all(dir.path().join(".ptyktos")).unwrap();
		std::fs::write(dir.path().join(".ptyktos/VERSION"), "99").unwrap();
		let e = read_schema_version(dir.path()).unwrap_err();
		assert!(format!("{e}").contains("unknown"));
	}

	#[test]
	fn state_is_newer_detects_downgrade_required() {
		let dir = TempDir::new().unwrap();
		std::fs::create_dir_all(dir.path().join(".ptyktos")).unwrap();
		std::fs::write(dir.path().join(".ptyktos/VERSION"), "99").unwrap();
		assert!(state_is_newer_than_binary(dir.path()));
		assert!(!state_needs_upgrade(dir.path()));
	}

	#[test]
	fn read_label_defaults_to_public_when_never_classified() {
		let dir = TempDir::new().unwrap();
		let path = trajectory_label_path(dir.path(), "abc123").unwrap();
		assert_eq!(read_label(&path).unwrap(), "public");
	}

	#[test]
	fn write_then_read_label_round_trips() {
		let dir = TempDir::new().unwrap();
		let path = trajectory_label_path(dir.path(), "abc123").unwrap();
		write_label(&path, "highly_confidential").unwrap();
		assert_eq!(read_label(&path).unwrap(), "highly_confidential");
	}

	#[test]
	fn different_sessions_get_different_trajectory_label_paths() {
		let dir = TempDir::new().unwrap();
		let a = trajectory_label_path(dir.path(), "session-a").unwrap();
		let b = trajectory_label_path(dir.path(), "session-b").unwrap();
		assert_ne!(a, b);
	}

	#[test]
	fn different_file_paths_get_different_label_paths() {
		let dir = TempDir::new().unwrap();
		let a = file_label_path(dir.path(), "/repo/a.txt").unwrap();
		let b = file_label_path(dir.path(), "/repo/b.txt").unwrap();
		assert_ne!(a, b, "different paths must not collide onto the same label file");
	}

	#[test]
	fn the_same_file_path_always_gets_the_same_label_path() {
		let dir = TempDir::new().unwrap();
		let a = file_label_path(dir.path(), "/repo/a.txt").unwrap();
		let b = file_label_path(dir.path(), "/repo/a.txt").unwrap();
		assert_eq!(a, b);
	}

	#[test]
	fn file_label_path_is_safe_for_paths_with_separators_and_odd_characters() {
		let dir = TempDir::new().unwrap();
		let path = file_label_path(dir.path(), "/repo/weird dir/../name?.txt").unwrap();
		write_label(&path, "confidential").unwrap();
		assert_eq!(read_label(&path).unwrap(), "confidential");
	}
}
