//! The W31 Notes model: append-only, provenance-carrying records anchored to
//! content hashes (`design/documents-design.md` §6).
//!
//! A note is *evidence, not view state* (§2.4). It is written once and never
//! edited in place: curation appends a `supersede`/`retract`/`relocate` record
//! that points at its target, so the store is replayable and diffable. Opening a
//! document validates every record against the file on disk and classifies it
//! **fresh**, **relocated** or **orphaned** — never silently dropped and never
//! re-attached to a guess (§6.2).
//!
//! # One hash vocabulary (D10)
//!
//! [`content_hash`] is lowercase hex SHA-256 over the raw bytes, computed with
//! the store's verified instrument ([`crate::store::sha256_hex`]). It is the
//! same encoding as the W02 edit anchor
//! ([`telos_agent::tools::hash::content_hash`]); the W31 controls pin the two
//! equal on shared vectors so the note and the edit agree about "which
//! revision".
//!
//! # Store
//!
//! Project notes live at `.intent/notes.jsonl` (git-ignored by default, made
//! shareable with `--share`); global notes at `<config>/intent/notes.jsonl` for
//! documents outside a repository (`design/documents-design.md` §6.1, §12.2).

pub mod anchor;
pub mod record;
pub mod store;

pub use anchor::{
    context_hash, line_starts, resolve, Anchor, AnchorState, Attachment, OrphanReason,
    ANCHOR_RULE_VERSION, CONTEXT_K, RELOCATE_WINDOW_LINES,
};
pub use record::{
    content_hash, is_content_hash, Author, LabeledWall, NoteKind, NoteRecord, NOTES_SCHEMA_VERSION,
};
pub use store::{
    default_ignore_line, effective, EffectiveNote, NoteStore, NoteStoreError, PurgeReceipt,
};

#[cfg(test)]
mod tests {
    use super::*;

    /// The empty-string vector pins the encoding at the module boundary.
    #[test]
    fn content_hash_is_sha256_hex() {
        assert_eq!(
            content_hash(b""),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
        assert_eq!(
            content_hash(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        assert!(is_content_hash(&content_hash(b"abc")));
        for bad in ["", "abc", &"A".repeat(64)] {
            assert!(!is_content_hash(bad), "{bad:?} must not be a valid anchor");
        }
    }
}
