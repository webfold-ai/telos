//! The event-sourced store's pure core (W04): canonical encoding, digesting,
//! the log chain, inbox-claim algebra, the canonical fold, recovery, snapshot
//! trees and fork lineage.
//!
//! The store is deliberately split:
//! - this crate owns everything that is a pure function of bytes already in
//!   hand (hashing, canonicalization, the fold, chain arithmetic, tree
//!   comparison) plus the small filesystem edges the brief assigns here;
//! - `telos-agent` owns the *typed* event schema and its JSONL writer/reader,
//!   and passes serialized event values across the boundary.
//!
//! Nothing here runs a model or reaches the network. The snapshot tree is a
//! content-addressed exact-byte tree (see [`snapshot`]); git itself stays with
//! the worktree owner (W06), so this crate keeps its no-git boundary.

pub mod canonical;
pub mod claim;
pub mod fold;
pub mod fork;
pub use telos_pure_core::hash;
pub mod recover;
pub mod snapshot;

pub use canonical::{canonical_bytes, canonical_json};
pub use claim::{claim_id, input_fingerprint};
pub use fold::{fold, fold_hash, fold_of, CanonicalFold, FoldError, FoldedInput};
pub use fork::{
    fork_plan, governing_run_id, message_boundary, prefix_fold_hash, Boundary, ForkError, ForkPlan,
};
pub use hash::{sha256, sha256_hex, to_hex};
pub use recover::{recover, Recovery};
pub use snapshot::{capture, revert, tree_hash, Entry, Snapshot, SnapshotError};
