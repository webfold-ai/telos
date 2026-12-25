//! SBH errors — Peregrine substrate-native, no rusqlite, no std-only
//! fallbacks that bypass Peregrine's own AOF / store primitives.

use std::path::PathBuf;

#[derive(Debug, Clone, thiserror::Error)]
pub enum SbhError {
	/// Filesystem / I/O failure. `message` carries the pre-rendered
	/// `std::io::Error::to_string()` so the variant stays `Clone` (the
	/// original `io::Error` is not).
	#[error("io error at {path:?}: {message}")]
	Io { path: PathBuf, message: String },
	#[error("aof error: {0}")]
	Aof(String),
	#[error("refusing to delete: {0}")]
	Refused(String),
	#[error(
		"circuit breaker tripped: {consecutive_failures} consecutive failures, last error: {last}"
	)]
	CircuitBreaker { consecutive_failures: u32, last: String },
	#[error("score below threshold: {score:.3} < {min_score:.3}")]
	ScoreBelowThreshold { score: f64, min_score: f64 },
	#[error("path does not exist: {0}")]
	PathMissing(PathBuf),
}

pub type Result<T> = std::result::Result<T, SbhError>;
