//! In-place migration of `<repo>/.ptyktos/` between schema versions.
//!
//! Migration is **safe-by-default**: every destructive operation is preceded by
//! an archive copy of the pre-migration state at
//! `.ptyktos/archives/<old>-<ts>/`. A bad migration can be rolled back by hand:
//! `mv .ptyktos/archives/<old>-<ts>/* .ptyktos/`.
//!
//! ## Forward + backward compat (SemVer 2.0 §11 + caretaker methodology)
//!
//! Peregrine's per-repo state is forward-compatible within a major version: a
//! Peregrine `0.x.y` binary can read any `0.x.*` state (where `x == current.x`)
//! by walking the migration chain at cold-start. Cross-major reads are blocked.
//!
//! The daemons forward-compat rule: `state.schema_version <=
//! binary.max_supported_version` AND `state.schema_version >=
//! binary.min_supported_version`.
//!
//! The mig command prints the gap explicitly before running:
//!
//! ```text
//! $ peregrine migrate --repo /path
//! peregrine: state at /path/.ptyktos/ is schema V0
//! peregrine: binary at V1 (Peregrine 0.1.0)
//! peregrine: V0 → V1: append-only AOF re-encoding (no semantic change)
//! peregrine: archive at /path/.ptyktos/archives/v0-2026-09-25T18-00-00Z/
//! peregrine: migrated
//! ```

use std::path::{Path, PathBuf};

use wirefold::Error;

use crate::store::{
	SchemaVersion, archive_dir, read_schema_version, state_is_newer_than_binary,
	state_needs_upgrade, write_schema_version,
};

/// Result of a single in-place migration step.
#[derive(Debug)]
pub struct MigrationStep {
	pub from:    SchemaVersion,
	pub to:      SchemaVersion,
	pub archive: PathBuf,
}

#[derive(Debug)]
pub enum MigrateError {
	/// The state dir is at a schema version newer than the running binary.
	/// Downgrade explicitly: `peregrine migrate --downgrade`.
	/// (The daemon refuses to start in this state too — refuse rather than
	/// corrupt by misinterpreting new-format data as old-format.)
	NewerThanBinary { state: SchemaVersion, binary: SchemaVersion },
	/// State is already at the current schema version. No-op.
	AlreadyCurrent,
	/// I/O error during the migration.
	Io(std::io::Error),
	/// User invoked `--downgrade` but no prior version is archived to roll back
	/// to.
	NoArchiveForDowngrade,
}

impl std::fmt::Display for MigrateError {
	fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
		match self {
			MigrateError::NewerThanBinary { state, binary } => write!(
				f,
				"peregrine binary schema {binary:?} cannot read state schema {state:?}; \
                 upgrade the binary, or run `peregrine migrate --downgrade` after \
                 archiving this state"
			),
			MigrateError::AlreadyCurrent => write!(
				f,
				"peregrine state schema is already at {} (current)",
				SchemaVersion::CURRENT.as_str()
			),
			MigrateError::Io(e) => write!(f, "peregrine migrate: io: {e}"),
			MigrateError::NoArchiveForDowngrade => {
				write!(f, "no prior-schema archive at `.ptyktos/archives/`; cannot downgrade")
			},
		}
	}
}

impl std::error::Error for MigrateError {}

/// Run the in-place upgrade chain from `state` to `SchemaVersion::CURRENT`.
/// Each step archives the pre-migration state under a timestamped dir.
pub fn upgrade_chain(repo: &Path) -> Result<Vec<MigrationStep>, Error> {
	let mut steps = Vec::new();
	let mut from = read_schema_version(repo)?;
	if from > SchemaVersion::CURRENT {
		return Err(crate::str_err(format!("{}", MigrateError::NewerThanBinary {
			state:  from,
			binary: SchemaVersion::CURRENT,
		})));
	}
	while from < SchemaVersion::CURRENT {
		let to = next_version(from);
		let step = run_step(repo, from, to)?;
		write_schema_version(repo, to)?;
		steps.push(step);
		from = to;
	}
	Ok(steps)
}

/// Downgrade by restoring the most recent archive. Caller is responsible for
/// confirming they want to roll back.
pub fn downgrade_from_archive(repo: &Path) -> Result<SchemaVersion, Error> {
	let archive = crate::store::archive_dir(repo)?;
	if !archive.exists() {
		return Err(crate::str_err(format!("{}", MigrateError::NoArchiveForDowngrade)));
	}
	let mut entries: Vec<_> = std::fs::read_dir(&archive)
		.map_err(super::io_err)?
		.filter_map(|e| e.ok())
		.filter(|e| e.file_type().ok().map(|t| t.is_dir()).unwrap_or(false))
		.collect();
	entries.sort_by_key(|e| e.file_name());
	let latest = entries
		.last()
		.ok_or_else(|| crate::str_err(format!("{}", MigrateError::NoArchiveForDowngrade)))?;
	let archived_state = latest.path().join("VERSION");
	let target_v = if archived_state.exists() {
		let s = std::fs::read_to_string(&archived_state).map_err(super::io_err)?;
		SchemaVersion::parse(&s).map_err(crate::str_err)?
	} else {
		SchemaVersion::V0
	};
	// Restore everything except VERSION (which gets rewritten by
	// write_schema_version).
	let peregrine_dir = repo.join(".ptyktos");
	for entry in std::fs::read_dir(latest.path()).map_err(super::io_err)? {
		let entry = entry.map_err(super::io_err)?;
		let name = entry.file_name();
		if name == "VERSION" || name == "archives" {
			continue;
		}
		let src = entry.path();
		let dst = peregrine_dir.join(&name);
		if entry.file_type().ok().map(|t| t.is_dir()).unwrap_or(false) {
			copy_dir_recursive(&src, &dst)?;
		} else {
			std::fs::copy(&src, &dst).map_err(super::io_err)?;
		}
	}
	write_schema_version(repo, target_v)?;
	Ok(target_v)
}

fn next_version(v: SchemaVersion) -> SchemaVersion {
	match v {
		SchemaVersion::V0 => SchemaVersion::V1,
		SchemaVersion::V1 => SchemaVersion::V1, // terminal; bump here on next schema break
	}
}

fn run_step(repo: &Path, from: SchemaVersion, to: SchemaVersion) -> Result<MigrationStep, Error> {
	debug_assert!(to > from);
	// Use seconds-only for the archive name. Sub-second uniqueness comes
	// from the rare-migration assumption (operators don't run multiple
	// migrations in the same second). Keeps the path well under NAME_MAX
	// (255 bytes) on every filesystem.
	let now = std::time::SystemTime::now()
		.duration_since(std::time::UNIX_EPOCH)
		.map(|d| d.as_secs())
		.unwrap_or(0);
	let archive_name = format!("v{}-{now}", from.as_str());
	let archive_path = archive_dir(repo)?.join(&archive_name);
	std::fs::create_dir_all(&archive_path).map_err(super::io_err)?;
	copy_dir_recursive(&repo.join(".ptyktos"), &archive_path)?;
	// V0 → V1: the on-disk shape didn't change; the only effect is writing
	// VERSION. Nothing else needs rewriting.
	Ok(MigrationStep { from, to, archive: archive_path })
}

fn copy_dir_recursive(src: &Path, dst: &Path) -> Result<(), Error> {
	std::fs::create_dir_all(dst).map_err(super::io_err)?;
	for entry in std::fs::read_dir(src).map_err(super::io_err)? {
		let entry = entry.map_err(super::io_err)?;
		let name = entry.file_name();
		let src_child = entry.path();
		let dst_child = dst.join(&name);
		// The archive lives inside `.ptyktos/archives/<v0-ts>/` and `.ptyktos`
		// itself contains an `archives/` subdir; copying that subdir into the
		// new archive is recursive (archives/ contains its own archives/),
		// so we explicitly skip it. The next migration's archive gets its
		// own `archives/` at its top level; nothing inside is meant to be
		// preserved across migrations.
		if name == "archives" {
			continue;
		}
		if entry.file_type().ok().map(|t| t.is_dir()).unwrap_or(false) {
			copy_dir_recursive(&src_child, &dst_child)?;
		} else {
			std::fs::copy(&src_child, &dst_child).map_err(super::io_err)?;
		}
	}
	Ok(())
}

/// One-shot helper used by the daemon's cold_start to refuse-to-start when
/// the state is newer than the binary, and to upgrade-in-place when the state
/// is older. Returns the schema version of the state after the call (which
/// equals CURRENT on success).
pub fn reconcile_on_cold_start(repo: &Path) -> Result<SchemaVersion, Error> {
	if state_is_newer_than_binary(repo) {
		// Either explicitly-newer OR unknown schema. Both block.
		// Use CURRENT as a placeholder for the unknown case so the error
		// is still informative; the operator's next move is the same
		// either way (upgrade the binary or run `migrate downgrade`).
		let state_v = read_schema_version(repo).unwrap_or(SchemaVersion::CURRENT);
		return Err(crate::str_err(format!("{}", MigrateError::NewerThanBinary {
			state:  state_v,
			binary: SchemaVersion::CURRENT,
		})));
	}
	if state_needs_upgrade(repo) {
		let steps = upgrade_chain(repo)?;
		for step in steps {
			eprintln!(
				"peregrine: migrated {:?} → {:?} (archive: {})",
				step.from,
				step.to,
				step.archive.display()
			);
		}
	}
	let v = read_schema_version(repo)?;
	// First-time init: stamp the current version so subsequent reads are
	// closed-form (no more "missing file = V0" inference).
	if !repo.join(".ptyktos").join("VERSION").exists() {
		write_schema_version(repo, SchemaVersion::CURRENT)?;
	}
	Ok(v)
}

#[cfg(test)]
mod tests {
	use tempfile::TempDir;

	use super::*;
	use crate::store::version_path;

	#[test]
	fn fresh_state_reconciles_to_current() {
		let dir = TempDir::new().unwrap();
		let v = reconcile_on_cold_start(dir.path()).unwrap();
		assert_eq!(v, SchemaVersion::CURRENT);
		assert!(version_path(dir.path()).unwrap().exists());
	}

	#[test]
	fn older_state_upgrades_in_place_and_archives() {
		let dir = TempDir::new().unwrap();
		std::fs::create_dir_all(dir.path().join(".ptyktos")).unwrap();
		std::fs::write(dir.path().join(".ptyktos/VERSION"), "0").unwrap();
		std::fs::write(dir.path().join(".ptyktos/memory.kvlog"), "test data\n").unwrap();
		let v = reconcile_on_cold_start(dir.path()).unwrap();
		assert_eq!(v, SchemaVersion::V1);
		let archives: Vec<_> = std::fs::read_dir(dir.path().join(".ptyktos/archives"))
			.unwrap()
			.filter_map(|e| e.ok())
			.collect();
		assert_eq!(archives.len(), 1, "exactly one archive should exist");
		assert!(archives[0].file_name().to_string_lossy().starts_with("v0-"));
		assert!(dir.path().join(".ptyktos/memory.kvlog").exists());
		// The pre-migration memory.kvlog should be preserved in the archive.
		let archived_kvlog = archives[0].path().join("memory.kvlog");
		assert_eq!(std::fs::read_to_string(&archived_kvlog).unwrap(), "test data\n");
	}

	#[test]
	fn newer_state_refuses_to_start() {
		let dir = TempDir::new().unwrap();
		std::fs::create_dir_all(dir.path().join(".ptyktos")).unwrap();
		std::fs::write(dir.path().join(".ptyktos/VERSION"), "99").unwrap();
		let e = reconcile_on_cold_start(dir.path()).unwrap_err();
		let s = format!("{e}");
		eprintln!("error string: {s}");
		assert!(s.contains("cannot read state schema"), "unexpected error: {s}");
	}

	#[test]
	fn downgrade_restores_from_archive() {
		let dir = TempDir::new().unwrap();
		// Seed V0
		std::fs::create_dir_all(dir.path().join(".ptyktos")).unwrap();
		std::fs::write(dir.path().join(".ptyktos/VERSION"), "0").unwrap();
		std::fs::write(dir.path().join(".ptyktos/memory.kvlog"), "old\n").unwrap();
		// Upgrade
		reconcile_on_cold_start(dir.path()).unwrap();
		// Tamper: write a different marker into the live memory.kvlog
		std::fs::write(dir.path().join(".ptyktos/memory.kvlog"), "tampered\n").unwrap();
		// Downgrade
		let v = downgrade_from_archive(dir.path()).unwrap();
		assert_eq!(v, SchemaVersion::V0);
		let restored = std::fs::read_to_string(dir.path().join(".ptyktos/memory.kvlog")).unwrap();
		assert_eq!(restored, "old\n");
	}
}
