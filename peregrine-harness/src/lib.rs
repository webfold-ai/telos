//! Peregrine library — shared between the `peregrine` CLI binary and the
//! `peregrine_napi` Node.js native module. Both consumers see the same
//! recursive `PeregrineState` and the same fold-dispatch hot paths.
//!
//! ATTR: Peregrine substrate replaces the upstream pi-coding-agent surface.
//! See ATTRIBUTION.md for the per-file mapping. Peregrine does NOT delete
//! upstream TS; the upstream code lives at upstream/ (git subtree) for
//! attribution, and Peregrine extensions shadow the bundled implementations
//! at runtime via pi's lifecycle hooks.
//!
//! ATTR: Peregrine substrate replaces the upstream pi-coding-agent surface.
//! See ATTRIBUTION.md for the per-file mapping. Peregrine does NOT delete
//! upstream TS; the upstream code lives at upstream/ (git subtree) for
//! attribution, and Peregrine extensions shadow the bundled implementations
//! at runtime via pi's lifecycle hooks.
pub mod cmd;
pub mod daemon;
pub mod error;
pub mod gate_risk;
pub mod harness;
pub mod kleis;
pub mod migrate;
pub mod ontology;
pub mod rrsi_peregrine_coding;
pub mod sbh;
pub mod state;
pub mod store;

pub use state::PeregrineState;

/// RFC 3339 timestamp of "now" in microsecond precision — Peregrine's
/// shared wire-format timestamp. The `state.rs` JSON surface, the
/// event AOF, and `peregrine sbh`'s decision record all use this so an
/// auditor can sort across the three without a column type guess.
pub fn now_rfc3339() -> String {
	chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Micros, true)
}

pub struct EventEntry {
	pub kind: String,
	pub body: String,
	pub at:   String,
}

pub struct SessionInfo {
	pub session_id: String,
	pub provider:   String,
	pub started_at: String,
	pub ended_at:   Option<String>,
	pub n_events:   u32,
}

pub struct CompactionDecision {
	pub admissible: bool,
	pub reason:     String,
	pub delta_s:    f64,
	pub delta_c:    f64,
	pub nu:         f64,
}

pub struct DecideResult {
	pub kind:       String,
	pub class:      u32,
	pub proba:      f64,
	pub score:      f64,
	pub confidence: f64,
}

pub struct ScoreResult {
	pub score:      f64,
	pub confidence: f64,
}

pub struct NoulResult {
	pub proba: f64,
}

pub struct ForkInfo {
	pub parent_session_id: String,
	pub fork_id:           String,
	pub n_events:          u32,
}

pub struct TelemetryEntry {
	pub kind:  String,
	pub body:  String,
	pub attrs: String,
	pub at:    String,
}

pub struct CredentialResult {
	pub action: String,
	pub key:    String,
	pub found:  bool,
	pub value:  String,
}

pub fn io_err(e: std::io::Error) -> wirefold::Error {
	wirefold::Error::new(e)
}

/// Wrap a `String` error message as a Peregrine error. Peregrine surfaces
/// string errors from memoryfold (`Result<_, String>`) and from migration
/// checks; this helper collapses the difference into one error type so the CLI
/// commands can return a single `Result<(), wirefold::Error>`.
pub fn str_err<E: Into<String>>(e: E) -> wirefold::Error {
	let msg: String = e.into();
	#[derive(Debug)]
	struct Msg(String);
	impl std::fmt::Display for Msg {
		fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
			write!(f, "{}", self.0)
		}
	}
	impl std::error::Error for Msg {}
	wirefold::Error::new(Msg(msg))
}
