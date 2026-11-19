//! The **one** content-hash function.
//!
//! `docs/ROADMAP.md` W02 makes `edit`/`patch` anchors content hashes;
//! `design/documents-design.md` §2.8 ("one hash vocabulary") and §6.1 require
//! the W31 Notes model (`file_hash`, `context_hash`) and
//! `design/knowledge-design.md` (`body_hash`) to reuse *the same function*, so a
//! note and an edit agree about "which revision".
//!
//! The encoding is pinned: lowercase hexadecimal **SHA-256** over the raw bytes.
//! Callers MUST NOT invent a second spelling; `anchor_is_sha256_hex` in the
//! tests pins the shape and the empty-input vector.
//!
//! This is an encoding boundary, not a proof obligation: it converts bytes to a
//! fixed-size digest for comparison (`docs/PROOF.md` §1); correctness is the
//! standard construction plus the pinned vector, not Aeneas.

use sha2::{Digest, Sha256};

/// The content hash of `bytes`: lowercase hex SHA-256 (64 chars).
///
/// This is the vocabulary W02 anchors and W31 Notes share. A different hash
/// function in either place is a design failure (`documents-design.md` D10).
pub fn content_hash(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    let mut out = String::with_capacity(64);
    for byte in digest {
        out.push_str(&format!("{byte:02x}"));
    }
    out
}

/// True when `s` is well-formed output of [`content_hash`]. Used to reject a
/// malformed anchor before comparing, so "malformed" is never read as "drift".
pub fn is_anchor(s: &str) -> bool {
    s.len() == 64
        && s.bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn anchor_is_sha256_hex_and_pins_the_empty_vector() {
        let empty = content_hash(b"");
        assert_eq!(
            empty,
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
        assert!(is_anchor(&empty));
        assert_eq!(
            content_hash(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }

    #[test]
    fn malformed_anchors_are_rejected_as_anchors() {
        for bad in ["", "abc", &"A".repeat(64), &"g".repeat(64)] {
            assert!(!is_anchor(bad), "{bad:?} must not be a valid anchor");
        }
    }
}
