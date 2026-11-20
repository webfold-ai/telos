//! `AgentError`'s `Display` / `Error` / `From<io::Error>` impls.
//!
//! Split out of `types.rs` — the frozen wire-types file — so that file stays
//! under the 1200-line cap (`docs/LESSONS.md` #12, `docs/DIRECTION.md`
//! 2026-09-30 owner decision). Same crate, same type; the impls are unchanged.

use crate::types::AgentError;

impl std::fmt::Display for AgentError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            AgentError::Usage(m) => write!(f, "usage: {m}"),
            AgentError::Provider { code, message } => write!(f, "provider[{code}]: {message}"),
            AgentError::Log(m) => write!(f, "log: {m}"),
            AgentError::Io(m) => write!(f, "io: {m}"),
            AgentError::Cancelled(m) => write!(f, "cancelled: {m}"),
            AgentError::UnknownTool { name } => write!(f, "unknown tool: {name}"),
        }
    }
}

impl std::error::Error for AgentError {}

impl From<std::io::Error> for AgentError {
    fn from(e: std::io::Error) -> Self {
        AgentError::Io(e.to_string())
    }
}
