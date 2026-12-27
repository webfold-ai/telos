//! Native adapters shared by the local CLI and trusted host callers.
#[cfg(all(feature = "managed-history", unix))]
pub mod governed_recovery;
