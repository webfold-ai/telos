//! `peregrine migrate` — in-place upgrade of the per-repo `.ptyktos/` state.
//!
//! The per-repo state has a
//! versioned schema. Older Peregrine binaries reading newer state are blocked;
//! newer Peregrine binaries reading older state run the in-place upgrade
//! automatically at cold-start. The `peregrine migrate` CLI lets an operator
//! force the upgrade ahead of time, downgrade from an archive, or inspect
//! the gap without starting the daemon.
//!
//! Subcommands:
//!   peregrine migrate status   — print schema version + gap
//!   peregrine migrate upgrade  — run the in-place upgrade chain
//!   peregrine migrate downgrade — restore the most recent pre-upgrade archive

use wirefold::Error;

use crate::{
	migrate::{MigrateError, downgrade_from_archive, reconcile_on_cold_start, upgrade_chain},
	store::{SchemaVersion, read_schema_version, state_is_newer_than_binary, state_needs_upgrade},
};

pub fn run(args: &[String]) -> Result<(), Error> {
	let action = args.first().map(String::as_str).unwrap_or("status");
	let rest = &args[1..];
	match action {
		"status" => status(rest),
		"upgrade" => upgrade(rest),
		"downgrade" => downgrade(rest),
		_ => {
			eprintln!(
				"peregrine migrate SUBCOMMANDS:\n  \
                 status     --repo <path>     show schema version + gap\n  \
                 upgrade    --repo <path>     run the in-place upgrade chain (idempotent)\n  \
                 downgrade  --repo <path>     restore the most recent pre-upgrade archive"
			);
			Ok(())
		},
	}
}

fn status(args: &[String]) -> Result<(), Error> {
	let repo = parse_repo(args)?;
	let state = read_schema_version(&repo).ok();
	let bin = SchemaVersion::CURRENT;
	let action = if state_is_newer_than_binary(&repo) {
		"blocked: binary too old for state (or unknown schema); upgrade the binary"
	} else if state_needs_upgrade(&repo) {
		"needs upgrade: run `peregrine migrate upgrade`"
	} else {
		"ok: state matches binary"
	};
	match state {
		Some(v) => println!("peregrine: state schema = {}", v.as_str()),
		None => println!("peregrine: state schema = <none> (state dir missing or unreadable)"),
	}
	println!(
		"peregrine: binary schema = {} (Peregrine {})",
		bin.as_str(),
		env!("CARGO_PKG_VERSION")
	);
	println!("peregrine: {action}");
	Ok(())
}

fn upgrade(args: &[String]) -> Result<(), Error> {
	let repo = parse_repo(args)?;
	if state_is_newer_than_binary(&repo) {
		let err = MigrateError::NewerThanBinary {
			state:  read_schema_version(&repo).unwrap_or(SchemaVersion::CURRENT),
			binary: SchemaVersion::CURRENT,
		};
		return Err(crate::str_err(format!("{err}")));
	}
	let steps = upgrade_chain(&repo)?;
	if steps.is_empty() {
		println!("peregrine: no upgrade needed");
	} else {
		for step in steps {
			println!(
				"peregrine: migrated {:?} → {:?} (archive: {})",
				step.from.as_str(),
				step.to.as_str(),
				step.archive.display()
			);
		}
	}
	Ok(())
}

fn downgrade(args: &[String]) -> Result<(), Error> {
	let repo = parse_repo(args)?;
	let v = downgrade_from_archive(&repo)?;
	println!("peregrine: downgraded to schema V{}", v.as_str());
	Ok(())
}

/// Cold-start reconciliation. Called by the daemon on every `peregrine serve`.
/// Public so the CLI's `serve` subcommand can invoke it before binding the
/// socket (fail-fast instead of refusing an inbound connection).
pub fn reconcile(repo: &std::path::Path) -> Result<(), Error> {
	let v = reconcile_on_cold_start(repo)?;
	eprintln!(
		"peregrine: cold-start reconciled (state at V{}, binary at V{})",
		v.as_str(),
		SchemaVersion::CURRENT.as_str()
	);
	Ok(())
}

fn parse_repo(args: &[String]) -> Result<std::path::PathBuf, Error> {
	let pos = args
		.iter()
		.position(|a| a == "--repo")
		.ok_or_else(|| crate::str_err("peregrine: --repo <path> required"))?;
	let s = args
		.get(pos + 1)
		.ok_or_else(|| crate::str_err("peregrine: --repo <path> required"))?;
	Ok(std::path::PathBuf::from(s))
}
