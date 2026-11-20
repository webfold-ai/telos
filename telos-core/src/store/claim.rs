//! Inbox claim identity (`docs/ARCHITECTURE.md` §6 "write-ahead claims").
//!
//! A claim is identified by a digest over `(ordinal, input)`. The ordinal is
//! the inbox's stable delivery slot (the producer assigns it once and reuses
//! it on redelivery), so:
//! - a redelivered input claims the SAME id and is idempotent;
//! - a genuinely repeated user message gets a new ordinal and a new id.
//!
//! Deriving the id from input content alone would collapse the second case, so
//! the ordinal is part of the identity, not part of the input.
//!
//! This module is pure: it hashes bytes and never decides *when* to claim.

use serde_json::Value;

use super::canonical::canonical_json;
use super::hash::sha256_hex;

/// The stable claim identity for one inbox delivery.
pub fn claim_id(ordinal: u64, input: &Value) -> String {
    sha256_hex(format!("claim\0{ordinal}\0{}", canonical_json(input)).as_bytes())
}

/// A content-only fingerprint of an input. Used to pair a claim with its ack
/// (`TurnStarted`) without re-deriving the claim id (which needs the ordinal).
/// Two distinct deliveries of the same text share this fingerprint by design —
/// pairing is positional, never by fingerprint alone.
pub fn input_fingerprint(input: &Value) -> String {
    sha256_hex(canonical_json(input).as_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn same_delivery_is_idempotent_and_repeats_are_distinct() {
        let input = json!({"kind": "user", "text": "hi"});
        assert_eq!(
            claim_id(7, &input),
            claim_id(7, &input),
            "redelivery stable"
        );
        assert_ne!(
            claim_id(7, &input),
            claim_id(8, &input),
            "a repeated message at a new slot is a new claim"
        );
        assert_ne!(
            claim_id(7, &input),
            claim_id(7, &json!({"kind": "user", "text": "ho"}))
        );
        // key order cannot change the identity
        let reordered: Value = serde_json::from_str(r#"{"text":"hi","kind":"user"}"#).unwrap();
        assert_eq!(claim_id(7, &input), claim_id(7, &reordered));
        assert_eq!(input_fingerprint(&input), input_fingerprint(&reordered));
    }
}
