//! W20b T1 — the pinned tokenizer (pre-registered decision).
//!
//! **Decision.** Intent estimates per-block prompt tokens with
//! [`tiktoken-rs`](https://crates.io/crates/tiktoken-rs) **0.12.0**, encoding
//! **`cl100k_base`**. The crate is pure Rust and its encoding files are
//! embedded at compile time (`include_str!` of `assets/*.tiktoken`), so a build
//! needs the crate source but a **run never fetches** an encoding over the
//! network. The exact crate version is pinned with `=` in
//! `telos-agent/Cargo.toml`.
//!
//! **Trade-off (recorded in `docs/DIAGNOSTICS.md` §5).** `cl100k_base` is not
//! the vendor tokenizer for every model Intent dials (DeepSeek, Gemini and
//! Xiaomi each ship their own BPE). A per-block count is therefore an
//! *estimate*: it is labelled [`Provenance::Estimated`](telos_core::stats::prefix::Provenance)
//! and carries [`TOKENIZER_VERSION`] so two runs can be compared. Where a
//! provider reports a total, that number is preferred for the response row
//! (`provider_reported`). The alternative — per-block tokens *unknown*, never
//! zero, provider totals only — was rejected because the composition-sum
//! acceptance and per-section attribution are core W20 deliverables; a pinned
//! estimate keeps them honest.
//!
//! `estimated (tokenizer cl100k_base @ 0.12.0)` is the human label; on the wire
//! the count carries `source = "estimated"` plus `tokenizer = "cl100k_base@0.12.0"`.

use telos_core::stats::prefix::Provenance;

/// The pinned crate version (must equal the `=` pin in `Cargo.toml`).
pub const TOKENIZER_CRATE: &str = "tiktoken-rs";
/// The pinned crate version.
pub const TOKENIZER_VERSION: &str = "0.12.0";
/// The pinned encoding.
pub const TOKENIZER_ENCODING: &str = "cl100k_base";

/// The label every estimated count carries (`docs/DIAGNOSTICS.md` §0.3).
pub fn label() -> String {
    format!("estimated (tokenizer {TOKENIZER_ENCODING} @ {TOKENIZER_VERSION})")
}

/// The wire spelling stored beside an estimated count.
pub fn version_tag() -> String {
    format!("{TOKENIZER_ENCODING}@{TOKENIZER_VERSION}")
}

/// Count tokens in `text` with the pinned encoding. `encode_ordinary` is used
/// deliberately: prompt text is not chat markup, so special-token spellings in
/// the user's content must be counted as text, never swallowed as control
/// tokens. A count is always a real number (the tokenizer cannot fail on a
/// `&str`); `None` is reserved for callers with no bytes to count.
pub fn count(text: &str) -> Option<u64> {
    let bpe = tiktoken_rs::cl100k_base_singleton();
    Some(bpe.encode_ordinary(text).len() as u64)
}

/// Count the UTF-8 lossy spelling of canonical bytes (tool schemas are
/// canonical JSON, guaranteed valid UTF-8 in practice; a stray invalid byte is
/// lossily replaced rather than dropped, so the count stays a real estimate).
pub fn count_bytes(bytes: &[u8]) -> Option<u64> {
    match std::str::from_utf8(bytes) {
        Ok(text) => count(text),
        Err(_) => count(&String::from_utf8_lossy(bytes)),
    }
}

/// Count bytes and attach the estimate provenance + version tag in one step.
pub fn estimate_bytes(bytes: &[u8]) -> (Option<u64>, Provenance, String) {
    (count_bytes(bytes), Provenance::Estimated, version_tag())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pinned_constants_are_the_pre_registered_decision() {
        assert_eq!(TOKENIZER_CRATE, "tiktoken-rs");
        assert_eq!(TOKENIZER_VERSION, "0.12.0");
        assert_eq!(TOKENIZER_ENCODING, "cl100k_base");
        assert_eq!(label(), "estimated (tokenizer cl100k_base @ 0.12.0)");
        assert_eq!(version_tag(), "cl100k_base@0.12.0");
    }

    #[test]
    fn counting_is_deterministic_and_nonzero_for_real_text() {
        let a = count("the quick brown fox").expect("count");
        let b = count("the quick brown fox").expect("count");
        assert_eq!(a, b, "the pinned tokenizer MUST be deterministic");
        assert!(a > 0);
        // cl100k_base is a fixed table; pin one small real example so a silent
        // encoding swap reddens.
        assert_eq!(count("hello world").expect("count"), 2);
    }

    #[test]
    fn empty_text_is_a_real_zero_not_unknown() {
        // A genuinely empty block has zero tokens; that is a measured zero, not
        // a missing value. (Unknown ≠ zero applies to *unmeasured* counts.)
        assert_eq!(count("").expect("count"), 0);
    }

    #[test]
    fn estimate_bytes_carries_the_estimate_label() {
        let (tokens, source, tag) = estimate_bytes(b"hello world");
        assert_eq!(tokens, Some(2));
        assert_eq!(source, Provenance::Estimated);
        assert_eq!(tag, "cl100k_base@0.12.0");
    }

    #[test]
    fn invalid_utf8_is_counted_lossily_not_dropped() {
        assert!(count_bytes(&[0xff, 0xfe, b'a']).is_some());
    }
}
