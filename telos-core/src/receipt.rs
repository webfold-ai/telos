//! The fused receipt half of the core.
//!
//! # Why this module exists
//!
//! Two cores used to answer "what happened" in two different shapes:
//!
//! - intent's core carried the **trial/attempt model** — a [`Trial`](crate::eval::Trial),
//!   its terminal mix, the fleet events and the event-sourced store's fold — and
//!   recorded a returned task's receipt as a *path* plus free-text prose
//!   ([`FleetReceiptEvent`](crate::payloads::FleetReceiptEvent)). A path is not
//!   evidence: nothing can check it, and no policy can evaluate prose.
//! - telos's `telos-receipt` carried the **receipt/proof half** — the canonical
//!   `DecisionReceipt` shape, its content address, and the `ReceiptStore` seam
//!   that persists it.
//!
//! The fused core keeps intent's trial/attempt model and telos's
//! receipt/signature/proof half, and the overlap is resolved HERE: a fleet
//! receipt row carries the receipt body's **content address** — the artifact
//! integrity column — next to the path it was read from. The path is
//! provenance; the content address is the thing a verifier can check and an
//! index can key on.
//!
//! The digest is telos's own ([`telos_receipt::content_address`], SHA3-256 over
//! the body), not a second hash implementation: one receipt half, one digest.
//! The store's own log-chain digest (SHA-256, [`crate::store::hash`]) is the
//! event-log chain and stays the store's; the two are different chains over
//! different bytes and neither replaces the other.

use telos_receipt::content_address;

/// The integrity column of a receipt body: the content address telos computes
/// for it. Empty body in, known address out — deterministic, no RNG, no clock.
pub fn receipt_integrity(body: &str) -> String {
    content_address(body)
}

/// The integrity column for a receipt body read from disk.
///
/// A body that cannot be read yields `None`: there is no receipt to address,
/// and inventing an address for unreadable bytes would be a claim nobody can
/// check. The caller records the path and leaves the integrity column empty,
/// which the fleet fold already treats as "accepted without a receipt".
pub fn receipt_integrity_of_file(path: &std::path::Path) -> Option<String> {
    let body = std::fs::read_to_string(path).ok()?;
    Some(receipt_integrity(&body))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The integrity column is telos's content address, byte for byte — one
    /// receipt half, one digest. If this ever stops being true, two receipt
    /// digests are in the graph and the column stops meaning anything.
    #[test]
    fn integrity_is_the_telos_content_address() {
        assert_eq!(
            receipt_integrity("{}"),
            telos_receipt::content_address("{}"),
            "the fused core must not carry a second digest implementation"
        );
    }

    /// Same bytes, same address; different bytes, different address. Without
    /// this the column is a constant and proves nothing.
    #[test]
    fn integrity_tracks_the_body_bytes() {
        assert_eq!(receipt_integrity("a"), receipt_integrity("a"));
        assert_ne!(receipt_integrity("a"), receipt_integrity("b"));
    }

    /// NEGATIVE CONTROL: flip one byte of the body and the address MUST move.
    /// If the address were computed over anything but the body — a constant, a
    /// path, a timestamp — this test would still pass and the column would be
    /// decoration.
    #[test]
    fn one_flipped_byte_moves_the_integrity_column() {
        let body = "{\"task\":\"t-1\",\"result\":\"ok\"}";
        let mut mutated = body.to_string();
        mutated.replace_range(20..21, "x");
        assert_ne!(receipt_integrity(body), receipt_integrity(&mutated));
    }

    /// The file form: same address as the in-memory form for the same bytes.
    #[test]
    fn file_integrity_matches_the_body_address() {
        let dir = std::env::temp_dir().join(format!("telos-core-receipt-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("temp dir");
        let path = dir.join("receipt.json");
        std::fs::write(&path, "{\"task\":\"t-1\"}").expect("write receipt");
        assert_eq!(
            receipt_integrity_of_file(&path).as_deref(),
            Some(receipt_integrity("{\"task\":\"t-1\"}").as_str())
        );
        std::fs::remove_file(&path).ok();
        std::fs::remove_dir(&dir).ok();
    }

    /// A body that cannot be read has NO integrity column: the address of
    /// unreadable bytes is not a claim anyone can check.
    #[test]
    fn an_unreadable_body_has_no_integrity_column() {
        assert_eq!(
            receipt_integrity_of_file(std::path::Path::new("/nonexistent/telos/receipt.json")),
            None
        );
    }
}
