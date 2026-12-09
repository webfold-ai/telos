//! W05 — the pure cache-stability primitives: deterministic block ids, the
//! append-only prefix hash, the frozen snapshot [`CacheHash`], and the
//! projection-difference type ([`PrefixShape`]) from which break causes are
//! **derived**, never declared (`docs/DIAGNOSTICS.md` §2.5,
//! `docs/ARCHITECTURE.md` §12).
//!
//! Everything here is a pure function of bytes already in hand: no clock, no
//! map-iteration order, no filesystem. The instrument is
//! [`crate::store::hash::sha256_hex`], validated against the FIPS 180-4
//! vectors in the store; this module adds no second hash implementation.
//!
//! ## Frozen encoding
//!
//! ```text
//! block_id(kind, canonical_bytes)
//!     = sha256_hex( kind.as_str() || 0x1f || canonical_bytes )
//! prefix_hash([id_0, …, id_n])
//!     = sha256_hex( id_0 || … || id_n )          # ASCII lowercase hex, in order
//! frozen_prefix_hash(blocks)
//!     = prefix_hash(ids of the stable-first blocks only)   # no history/tool_result
//! CacheHash
//!     = prefix_hash([ block_id(System, system_bytes),
//!                     block_id(Tools,  tools_bytes) ])
//! ```
//!
//! `kind` is the lowercase [`BlockKind`] spelling; `0x1f` is the unit
//! separator (it cannot appear in a kind spelling). Order is significant: a
//! shuffle of two distinct block ids changes `prefix_hash`, while a shuffle of
//! the *keys inside* one canonical block does not (canonicalization is the
//! caller's job, via [`crate::store::canonical_bytes`]).
//!
//! **Two prefix hashes, two jobs.** [`PrefixShape::prefix_hash`] is the full
//! hash over *every* block — the snapshot's cache identity; it changes when
//! the append-only tail grows. [`PrefixShape::frozen_prefix_hash`] is the
//! tail-invariant hash over the stable-first blocks only, and is the value the
//! `stats::shape::PrefixShape` seam exposes to the break classifier. The
//! classifier's `content_appended` arm requires the **frozen** hash to be
//! equal (`docs/DIAGNOSTICS.md` §2.5): a history/tool-result append must not
//! register as a break. Keep the two spellings distinct — mapping the seam to
//! the full hash makes every tail append an intent-side break.
//!
//! ## Frozen `PrefixShape` example (W20 consumes this)
//!
//! Built from `block_id`/`prefix_hash` alone, with the examples frozen in
//! [`shape::tests::prefix_shape_serialization_is_frozen`]:
//!
//! ```json
//! {
//!   "model_hash": "29443ceb33169dcc989fb90f1acf1bec4da5b383de312241b3c5923d7559f0f9",
//!   "system_hash": "465b9c3697ab1da8478cdc57f2ecb75b625f537b59d6f15f79528440f96824de",
//!   "tools_hash": "903f4ae3a83df29fd7a99aed3dba8720c7d3e1692f8d3644c02628f2e3fd68c9",
//!   "instructions_hash": "1fc01aa2680745a36c3979ee948cbc8be9ef14e01fc8e46f5b3f38a9078cf240",
//!   "context_digest": "3836f98b3b119252a0c4cb67470d050a9f8ffa318c02fffded2fdd1eff9fe54f",
//!   "rewrite_version": 0,
//!   "prefix_hash": "fd5b56ef81d98f1ebf58f55387f4eddb9ee80455109485c535db5284fe5ee9f3",
//!   "frozen_prefix_hash": "7ab4292823a27c6ed8f688d49c5649467e4be4d2b941717a73b7854f603b2703",
//!   "compacted": false,
//!   "blocks": [
//!     {"kind":"system","id":"465b9c3697ab1da8478cdc57f2ecb75b625f537b59d6f15f79528440f96824de"},
//!     {"kind":"tools","id":"903f4ae3a83df29fd7a99aed3dba8720c7d3e1692f8d3644c02628f2e3fd68c9"},
//!     {"kind":"instructions","id":"1fc01aa2680745a36c3979ee948cbc8be9ef14e01fc8e46f5b3f38a9078cf240"},
//!     {"kind":"history","id":"62f313aaf8cc798c0a3a7c29943bd2af59168663e023bf4ce7cb3271b142ff94"}
//!   ]
//! }
//! ```
//!
//! The four block inputs are `b"you are intent"`, `b"[]"`, `b"AGENTS.md"` and
//! `b"turn:0"`; `model_hash`/`context_digest` are opaque to this crate and
//! shown as `sha256("model\0deepseek/deepseek-chat")` and
//! `sha256("context\0sess-1\0")`. `prefix_hash` therefore covers all four
//! blocks while `frozen_prefix_hash` covers only the first three (the
//! `history` tail is excluded). The eight identifiers above plus the new
//! frozen hash were recomputed independently with `python3 hashlib` before the
//! Rust implementation was run (`docs/DIAGNOSTICS.md` §2.5).

pub mod shape;

use serde::{Deserialize, Serialize};

use crate::store::hash::{to_hex, Sha256};

pub use shape::{diff, frozen_prefix_hash, BreakCause, PrefixDiff, PrefixShape, ShapeBlock};

/// The block vocabulary shared by prompt assembly and the `prompt_block` event
/// (`docs/DIAGNOSTICS.md` §1). Spellings are frozen wire strings.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BlockKind {
    System,
    Tools,
    Instructions,
    Memory,
    Skill,
    History,
    ToolResult,
    Summary,
}

impl BlockKind {
    /// The lowercase wire spelling (also the `block_id` domain separator).
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::System => "system",
            Self::Tools => "tools",
            Self::Instructions => "instructions",
            Self::Memory => "memory",
            Self::Skill => "skill",
            Self::History => "history",
            Self::ToolResult => "tool_result",
            Self::Summary => "summary",
        }
    }
}

/// The unit-separator byte between the kind and the canonical bytes
/// (`docs/DIAGNOSTICS.md` §2.5).
pub const BLOCK_ID_SEP: u8 = 0x1f;

/// `block_id = sha256_hex(kind || 0x1f || canonical_bytes)`.
pub fn block_id(kind: BlockKind, canonical: &[u8]) -> String {
    let mut h = Sha256::new();
    h.update(kind.as_str().as_bytes());
    h.update(&[BLOCK_ID_SEP]);
    h.update(canonical);
    to_hex(&h.finalize())
}

/// `prefix_hash(i) = sha256_hex(block_id_0 || … || block_id_i)` over the ASCII
/// lowercase hex spellings, in order. Total for any input: a non-hex string is
/// hashed as its literal bytes, so this cannot panic on a malformed projection.
pub fn prefix_hash(ids: &[String]) -> String {
    let mut h = Sha256::new();
    for id in ids {
        h.update(id.as_bytes());
    }
    to_hex(&h.finalize())
}

/// `L(prev, cur)` — the first index whose block id differs, or `min(len)` when
/// one list is a prefix of the other (`docs/DIAGNOSTICS.md` §2.5).
pub fn shared_prefix_len(prev: &[String], cur: &[String]) -> usize {
    prev.iter()
        .zip(cur.iter())
        .take_while(|(a, b)| a == b)
        .count()
}

/// The frozen runtime snapshot's cache identity: system prompt + tool schemas.
///
/// Two snapshots are **cache-interchangeable iff their `CacheHash` matches**
/// (`docs/ARCHITECTURE.md` §12). It is a [`prefix_hash`] over exactly the
/// System and Tools block ids, so it inherits block-id order and canonical
/// byte stability.
///
/// **Precondition:** the two ids MUST be well-formed [`block_id`] outputs
/// (64 lowercase hex characters). [`prefix_hash`] concatenates ids with no
/// length delimiter, so arbitrary strings are not injective:
/// `of_snapshot("ab", "cd") == of_snapshot("a", "bcd")`. Production ids are
/// always 64-hex, so this cannot collide there; the fold is deliberately
/// delimiter-free to keep the frozen encoding stable.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct CacheHash(String);

impl CacheHash {
    /// The snapshot hash over `[system_id, tools_id]`, in order.
    ///
    /// Both ids MUST be 64-hex [`block_id`] outputs (see the type docs); the
    /// fold is ambiguous on malformed ids by construction.
    pub fn of_snapshot(system_id: &str, tools_id: &str) -> Self {
        Self(prefix_hash(&[system_id.to_string(), tools_id.to_string()]))
    }

    /// Rebuild from an already-folded prefix hash (e.g. a resumed projection).
    pub fn from_hex(hex: impl Into<String>) -> Self {
        Self(hex.into())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    pub fn into_string(self) -> String {
        self.0
    }
}

impl std::fmt::Display for CacheHash {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn block_kind_spellings_are_frozen() {
        let kinds = [
            (BlockKind::System, "system"),
            (BlockKind::Tools, "tools"),
            (BlockKind::Instructions, "instructions"),
            (BlockKind::Memory, "memory"),
            (BlockKind::Skill, "skill"),
            (BlockKind::History, "history"),
            (BlockKind::ToolResult, "tool_result"),
            (BlockKind::Summary, "summary"),
        ];
        for (kind, spelling) in kinds {
            assert_eq!(kind.as_str(), spelling);
            assert_eq!(
                serde_json::to_string(&kind).unwrap_or_default(),
                format!("\"{spelling}\"")
            );
        }
    }

    /// The independent instrument check: python `hashlib` computed these for
    /// the same formula before the Rust implementation was run
    /// (`docs/DIAGNOSTICS.md` §2.5).
    #[test]
    fn block_id_matches_the_python_reference() {
        assert_eq!(
            block_id(BlockKind::System, b"you are intent"),
            "465b9c3697ab1da8478cdc57f2ecb75b625f537b59d6f15f79528440f96824de"
        );
        assert_eq!(
            block_id(BlockKind::Tools, b"[]"),
            "903f4ae3a83df29fd7a99aed3dba8720c7d3e1692f8d3644c02628f2e3fd68c9"
        );
        assert_eq!(
            prefix_hash(&[
                block_id(BlockKind::System, b"you are intent"),
                block_id(BlockKind::Tools, b"[]"),
            ]),
            "4d9ab85ce3bde59c40ff46da5974467413ebbd13a4a29415636c3aa615fec335"
        );
    }

    #[test]
    fn shared_prefix_len_stops_at_the_first_difference() {
        let ids = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        let a = ids(&["a", "b", "c"]);
        let b = ids(&["a", "b", "d"]);
        let c = ids(&["a", "b", "c", "d"]);
        assert_eq!(shared_prefix_len(&a, &b), 2);
        assert_eq!(shared_prefix_len(&a, &c), 3, "prefix of the longer list");
        assert_eq!(shared_prefix_len(&a, &a), 3);
        assert_eq!(shared_prefix_len(&[], &a), 0);
    }

    /// T1 property: identical inputs rebuild the identical block ids and
    /// snapshot hash, over many deterministic permutations of the input space.
    #[test]
    fn rebuild_from_identical_inputs_is_byte_identical() {
        let mut seed = 0x5eed_1234_abcd_9876u64;
        let mut next = move || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed
        };
        for _ in 0..128 {
            let n = (next() % 6) as usize;
            let mut system = Vec::new();
            let mut tools = Vec::new();
            for _ in 0..n {
                system.push((next() % 251) as u8);
                tools.push((next() % 251) as u8);
            }
            let s1 = block_id(BlockKind::System, &system);
            let t1 = block_id(BlockKind::Tools, &tools);
            let s2 = block_id(BlockKind::System, &system);
            let t2 = block_id(BlockKind::Tools, &tools);
            assert_eq!((s1.clone(), t1.clone()), (s2, t2));
            assert_eq!(
                CacheHash::of_snapshot(&s1, &t1),
                CacheHash::of_snapshot(&s1, &t1)
            );
        }
    }

    /// T1: order is significant; swapping two distinct block ids changes the
    /// prefix but swapping the *keys inside* a canonical block cannot (the
    /// latter is the caller's canonicalization).
    #[test]
    fn prefix_hash_is_order_sensitive() {
        let a = block_id(BlockKind::System, b"a");
        let b = block_id(BlockKind::Tools, b"b");
        assert_ne!(
            prefix_hash(&[a.clone(), b.clone()]),
            prefix_hash(&[b, a]),
            "a schema reorder MUST change the prefix hash"
        );
    }

    /// F4: the delimiter-free `CacheHash` fold is injective only on 64-hex
    /// block ids — the documented precondition. This test pins the boundary:
    /// well-formed ids never collide here, malformed ones can.
    #[test]
    fn cache_hash_fold_is_unambiguous_on_well_formed_block_ids() {
        let sys = block_id(BlockKind::System, b"sys");
        let tools = block_id(BlockKind::Tools, b"tools");
        assert_eq!(sys.len(), 64, "block ids are 64-hex (the precondition)");
        assert_eq!(tools.len(), 64);
        assert_ne!(
            CacheHash::of_snapshot(&sys, &tools),
            CacheHash::of_snapshot(&tools, &sys),
            "distinct well-formed ids must not collide"
        );

        // The documented caveat on malformed ids (not reachable from
        // `block_id`, which always emits 64-hex).
        assert_eq!(
            CacheHash::of_snapshot("ab", "cd"),
            CacheHash::of_snapshot("a", "bcd"),
            "the delimiter-free fold is ambiguous on malformed ids"
        );
    }
}
