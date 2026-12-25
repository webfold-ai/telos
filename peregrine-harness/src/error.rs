//! Shared error helpers for the `peregrine` CLI.

use std::fmt;

pub struct StringError(pub String);

impl fmt::Display for StringError {
	fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
		write!(f, "{}", self.0)
	}
}
impl fmt::Debug for StringError {
	fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
		write!(f, "StringError({:?})", self.0)
	}
}
impl std::error::Error for StringError {}

/// Wrap any `String` (the error type many Peregrine substrate crates use) into
/// `wirefold::Error`.
pub fn wrap(s: String) -> wirefold::Error {
	wirefold::Error::new(StringError(s))
}

/// Bench-loop specific error wrapper. Same shape as [`wrap`] but typed so the
/// `cmd::bench` unit tests can match on its display text without false
/// positives on unrelated `StringError` payloads.
pub fn bench_err(s: String) -> wirefold::Error {
	wirefold::Error::new(StringError(format!("bench: {s}")))
}
