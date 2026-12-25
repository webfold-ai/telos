//! Peregrine substrate re-export — the credential plane's `.kvlog` AOF
//! primitive. The AOF wire format is byte-identical to `sang db kv` and
//! the credential plane's own `kleis::kvlog::Kvlog`. Peregrine's own
//! `peregrine sbh` decision record, the `peregrine event` AOF, and the
//! `peregrine memory` AOF all share this one replay format so the
//! operator can grep a single file shape.
//!
//! One .kvlog = one `S\t<key>\t<value>\n` set / `D\t<key>\n` delete
//! stream, replayed last-write-wins into a `BTreeMap` on open. Reused
//! by `peregrine::store` for the per-team `.ptyktos/` state, by
//! `state::PeregrineState` for the daemon's event ledger, and now by
//! `sbh::decision_record::AofSink` for the guard's audit trail.

/// Re-export the `kvlog::Kvlog` type at the crate's `kleis::kvlog` path so
/// the call site can do `crate::kleis::kvlog::Kvlog::open(dir, "leases")`
/// matching how the upstream `kleis` crate and `peregrine::store` already
/// reference it. Peregrine substrate reuse — one `.kvlog` AOF shape across
/// the credential plane, the `peregrine memory` AOF, the `peregrine event`
/// AOF, and now the `peregrine sbh` decision record.
pub mod kvlog {
	pub use kleis::kvlog::Kvlog;
}

/// Re-export the `sha256::sha256` function. The SBH audit chain uses
/// truncated SHA-256 for tamper-evidence anchors; the FIPS-conformant
/// implementation lives in the credential plane.
pub mod sha256 {
	pub use kleis::sha256::sha256;
}

/// Append `S\t{key}\t{value}\n` to a path. Tiny helper used by
/// `peregrine sbh lease` and the event AOF writer.
pub fn append_set(path: &std::path::Path, key: &str, value: &str) -> std::io::Result<()> {
	use std::io::Write;
	let mut f = std::fs::OpenOptions::new()
		.create(true)
		.append(true)
		.open(path)?;
	writeln!(f, "S\t{key}\t{value}")
}

/// Append `D\t{key}\n` to a path.
pub fn append_delete(path: &std::path::Path, key: &str) -> std::io::Result<()> {
	use std::io::Write;
	let mut f = std::fs::OpenOptions::new()
		.create(true)
		.append(true)
		.open(path)?;
	writeln!(f, "D\t{key}")
}
