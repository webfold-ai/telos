//! Block identity, `prefix_hash`, shared-prefix length and per-block
//! composition (`docs/DIAGNOSTICS.md` §2.5 "Prefix hashing and cache
//! attribution").
//!
//! `block_id = sha256(kind || 0x1f || canonical_bytes)`. The canonical bytes
//! come from [`crate::store::canonical_json`], which sorts object keys and
//! never emits whitespace — a shuffle of equivalent JSON produces the same id
//! (the canonical-hash control). Timestamps and map iteration order cannot
//! enter.

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::stats::raw::PromptBlockRow;
use crate::store::{canonical_json, sha256_hex};

/// The section a prompt block belongs to (`docs/DIAGNOSTICS.md` §1).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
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
    /// Forward compatibility: an unknown section still gets attribution.
    Other,
}

impl BlockKind {
    pub fn as_str(self) -> &'static str {
        match self {
            BlockKind::System => "system",
            BlockKind::Tools => "tools",
            BlockKind::Instructions => "instructions",
            BlockKind::Memory => "memory",
            BlockKind::Skill => "skill",
            BlockKind::History => "history",
            BlockKind::ToolResult => "tool_result",
            BlockKind::Summary => "summary",
            BlockKind::Other => "other",
        }
    }

    pub fn parse(s: &str) -> Self {
        match s {
            "system" => BlockKind::System,
            "tools" => BlockKind::Tools,
            "instructions" => BlockKind::Instructions,
            "memory" => BlockKind::Memory,
            "skill" => BlockKind::Skill,
            "history" => BlockKind::History,
            "tool_result" => BlockKind::ToolResult,
            "summary" => BlockKind::Summary,
            _ => BlockKind::Other,
        }
    }
}

/// Per-block cache status (`docs/DIAGNOSTICS.md` §2.5): `read` for a shared
/// prefix span the provider reported, `write` on first sight, `miss` otherwise.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CacheStatus {
    Write,
    Read,
    Miss,
}

impl CacheStatus {
    pub fn parse(s: &str) -> Self {
        match s {
            "read" => CacheStatus::Read,
            "write" => CacheStatus::Write,
            _ => CacheStatus::Miss,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            CacheStatus::Write => "write",
            CacheStatus::Read => "read",
            CacheStatus::Miss => "miss",
        }
    }
}

/// Where a number came from (`docs/DIAGNOSTICS.md` §0 "Provenance"). An
/// unlabelled number MUST NOT be displayed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Provenance {
    ProviderReported,
    Estimated,
    Counterfactual,
}

impl Provenance {
    pub fn as_str(self) -> &'static str {
        match self {
            Provenance::ProviderReported => "provider_reported",
            Provenance::Estimated => "estimated",
            Provenance::Counterfactual => "counterfactual",
        }
    }

    /// A provider that reports nothing is `estimated`, never absent and never
    /// zero (the provenance control).
    pub fn from_reported(reported: bool) -> Self {
        if reported {
            Provenance::ProviderReported
        } else {
            Provenance::Estimated
        }
    }
}

/// One attributed prompt block.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Block {
    pub index: u32,
    pub kind: BlockKind,
    /// Token count; `None` is unknown, never zero.
    pub tokens: Option<i64>,
    /// Provenance of `tokens` (estimated when the provider reported nothing).
    pub tokens_source: Provenance,
    pub bytes: i64,
    pub cache_status: CacheStatus,
    /// The emitted per-block prefix hash, if the emitter recorded one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prefix_hash: Option<String>,
    /// `sha256(kind || 0x1f || canonical_bytes)`, or [`unknown_block_id`] when
    /// the emitter omitted `block_id`.
    pub block_id: String,
}

/// The identity of a block whose `block_id` the emitter omitted. It is
/// deliberately *unique per request position*: an absent id is **unknown**, and
/// an unknown block MUST NOT compare equal to another unknown block (or a real
/// break would vanish behind a kind-only fallback).
pub fn unknown_block_id(
    session: &str,
    turn: u64,
    attempt: u64,
    index: u32,
    kind: BlockKind,
) -> String {
    format!(
        "unknown\u{1f}{session}\u{1f}{turn}\u{1f}{attempt}\u{1f}{index}\u{1f}{}",
        kind.as_str()
    )
}

impl Block {
    pub fn estimated(index: u32, kind: BlockKind, bytes: i64, cache_status: CacheStatus) -> Self {
        Self {
            index,
            kind,
            tokens: None,
            tokens_source: Provenance::Estimated,
            bytes,
            cache_status,
            prefix_hash: None,
            block_id: unknown_block_id("", 0, 0, index, kind),
        }
    }
}

/// `sha256(kind || 0x1f || canonical_bytes)` for a JSON block body.
pub fn block_id(kind: BlockKind, content: &Value) -> String {
    block_id_from_parts(kind, canonical_json(content).as_bytes())
}

/// The same identity when the caller already holds canonical bytes.
pub fn block_id_from_parts(kind: BlockKind, canonical: &[u8]) -> String {
    let mut buf = Vec::with_capacity(kind.as_str().len() + 1 + canonical.len());
    buf.extend_from_slice(kind.as_str().as_bytes());
    buf.push(0x1f);
    buf.extend_from_slice(canonical);
    sha256_hex(&buf)
}

/// `prefix_hash(i) = sha256(block_id[0] || … || block_id[i])`.
pub fn prefix_hashes(block_ids: &[String]) -> Vec<String> {
    let mut acc = String::new();
    let mut out = Vec::with_capacity(block_ids.len());
    for id in block_ids {
        acc.push_str(id);
        out.push(sha256_hex(acc.as_bytes()));
    }
    out
}

/// The prefix hash through index `i` inclusive (or the empty-string hash when
/// `i` is out of range, which callers treat as "no prefix").
pub fn prefix_hash_at(block_ids: &[String], i: usize) -> String {
    let end = (i + 1).min(block_ids.len());
    let mut acc = String::new();
    for id in &block_ids[..end] {
        acc.push_str(id);
    }
    sha256_hex(acc.as_bytes())
}

/// Shared prefix length `L(prev, cur)` = the first index whose `block_id`
/// differs.
pub fn shared_prefix_len(prev: &[String], cur: &[String]) -> usize {
    prev.iter()
        .zip(cur.iter())
        .take_while(|(a, b)| a == b)
        .count()
}

/// The composition of one request: ordered blocks plus their attribution. The
/// sum of block buckets MUST equal the request total (`docs/DIAGNOSTICS.md`
/// §0 "Disjoint sums").
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Composition {
    pub session: String,
    pub turn: u64,
    pub attempt: u64,
    pub blocks: Vec<Block>,
    /// The request's own prompt total when a `response` reports one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub request_total: Option<i64>,
}

impl Composition {
    pub fn new(session: &str, turn: u64, attempt: u64, blocks: Vec<Block>) -> Self {
        Self {
            session: session.into(),
            turn,
            attempt,
            blocks,
            request_total: None,
        }
    }

    /// Sum of the known per-block token counts. Missing counts contribute
    /// nothing — they are `estimated`, never zero (`unknown ≠ zero`).
    pub fn sum_tokens(&self) -> i64 {
        self.blocks.iter().filter_map(|b| b.tokens).sum()
    }

    pub fn has_missing(&self) -> bool {
        self.blocks.iter().any(|b| b.tokens.is_none())
    }

    /// The provenance of the composition: provider-reported only when every
    /// block's tokens are provider-reported. A block carrying the pinned
    /// tokenizer's `estimated` label keeps the whole composition `estimated`
    /// even though every bucket has a number (`docs/DIAGNOSTICS.md` §0.3); a
    /// missing count is likewise `estimated`, never a fabricated total.
    pub fn provenance(&self) -> Provenance {
        if self.has_missing()
            || self
                .blocks
                .iter()
                .any(|b| b.tokens_source != Provenance::ProviderReported)
        {
            Provenance::Estimated
        } else {
            Provenance::ProviderReported
        }
    }

    pub fn block_ids(&self) -> Vec<String> {
        self.blocks.iter().map(|b| b.block_id.clone()).collect()
    }

    pub fn cache_read_tokens(&self) -> Option<i64> {
        let mut found = false;
        let mut total = 0;
        for b in &self.blocks {
            if b.cache_status == CacheStatus::Read {
                total += b.tokens?;
                found = true;
            }
        }
        found.then_some(total)
    }

    /// Cache hit rate over the attributed blocks. `None` when no number is
    /// known (never a fabricated zero).
    pub fn cache_hit_rate(&self) -> Option<f64> {
        if self.has_missing() {
            return None;
        }
        let total: i64 = self.sum_tokens();
        if total == 0 {
            return None;
        }
        Some(self.cache_read_tokens().unwrap_or(0) as f64 / total as f64)
    }

    /// Verify the composition-sum property: unless a block is missing (in
    /// which case the total is `estimated`), the buckets MUST sum to the
    /// request total.
    pub fn verify_sum(&self) -> Result<(), crate::stats::StatsError> {
        match self.request_total {
            Some(total) if !self.has_missing() && self.sum_tokens() != total => {
                Err(crate::stats::StatsError::CompositionSum {
                    session: self.session.clone(),
                    turn: self.turn,
                    sum: self.sum_tokens(),
                    request_total: total,
                })
            }
            _ => Ok(()),
        }
    }
}

impl From<&PromptBlockRow> for Block {
    fn from(row: &PromptBlockRow) -> Self {
        Block {
            index: row.index.max(0) as u32,
            kind: row.kind,
            tokens: row.tokens,
            tokens_source: row.tokens_source(),
            bytes: row.bytes,
            cache_status: row.cache_status,
            prefix_hash: row.prefix_hash.clone(),
            block_id: row.block_id.clone().unwrap_or_else(|| {
                unknown_block_id(
                    &row.session,
                    row.turn,
                    row.attempt,
                    row.index.max(0) as u32,
                    row.kind,
                )
            }),
        }
    }
}

/// Build compositions from raw `prompt_block` rows, keyed by
/// `(session, turn, attempt)` and ordered by block `index`. Input row order
/// does not matter — the grouping is sorted, so a rebuild is deterministic.
pub fn compositions_from_rows(rows: &[PromptBlockRow]) -> Vec<Composition> {
    use std::collections::BTreeMap;
    let mut grouped: BTreeMap<(String, u64, u64), Vec<&PromptBlockRow>> = BTreeMap::new();
    for row in rows {
        grouped
            .entry((row.session.clone(), row.turn, row.attempt))
            .or_default()
            .push(row);
    }
    grouped
        .into_iter()
        .map(|((session, turn, attempt), mut group)| {
            group.sort_by_key(|r| r.index);
            let blocks: Vec<Block> = group.into_iter().map(Block::from).collect();
            Composition::new(&session, turn, attempt, blocks)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn canonical_shuffle_keeps_the_block_id() {
        let a = json!({"b": 1, "a": {"y": 2, "x": 3}});
        let b = json!({"a": {"x": 3, "y": 2}, "b": 1});
        assert_eq!(
            block_id(BlockKind::Tools, &a),
            block_id(BlockKind::Tools, &b),
            "a canonical shuffle MUST keep the id"
        );
        assert_ne!(
            block_id(BlockKind::Tools, &a),
            block_id(BlockKind::System, &a),
            "kind is part of the identity"
        );
    }

    #[test]
    fn prefix_hash_and_shared_prefix_length() {
        let ids: Vec<String> = (0..4).map(|i| format!("id{i}")).collect();
        let hashes = prefix_hashes(&ids);
        assert_eq!(hashes.len(), 4);
        assert_eq!(hashes[3], prefix_hash_at(&ids, 3));
        assert_ne!(hashes[0], hashes[1]);

        let mut changed = ids.clone();
        changed[2] = "other".into();
        assert_eq!(shared_prefix_len(&ids, &changed), 2);
        assert_eq!(shared_prefix_len(&ids, &ids), 4);
        assert_eq!(shared_prefix_len(&ids, &[]), 0);
    }

    #[test]
    fn composition_sum_equals_request_total_and_missing_is_estimated() {
        let rows = vec![
            PromptBlockRow {
                session: "s".into(),
                turn: 1,
                attempt: 1,
                index: 0,
                kind: BlockKind::System,
                tokens: Some(100),
                source: None,
                bytes: 10,
                cache_status: CacheStatus::Read,
                prefix_hash: None,
                block_id: None,
            },
            PromptBlockRow {
                session: "s".into(),
                turn: 1,
                attempt: 1,
                index: 1,
                kind: BlockKind::History,
                tokens: Some(900),
                source: None,
                bytes: 90,
                cache_status: CacheStatus::Write,
                prefix_hash: None,
                block_id: None,
            },
        ];
        let mut comp = compositions_from_rows(&rows).pop().unwrap();
        comp.request_total = Some(1000);
        assert_eq!(comp.sum_tokens(), 1000);
        assert_eq!(comp.provenance(), Provenance::ProviderReported);
        assert!(comp.verify_sum().is_ok());
        assert_eq!(comp.cache_read_tokens(), Some(100));

        // Drop a block: the sum no longer matches and the property reddens.
        let dropped = Composition::new("s", 1, 1, vec![Block::from(&rows[0])]);
        let mut dropped = dropped;
        dropped.request_total = Some(1000);
        assert!(dropped.verify_sum().is_err());
    }

    #[test]
    fn absent_provider_number_is_estimated_not_zero() {
        let row = PromptBlockRow {
            session: "s".into(),
            turn: 1,
            attempt: 1,
            index: 0,
            kind: BlockKind::History,
            tokens: None,
            source: None,
            bytes: 12,
            cache_status: CacheStatus::Miss,
            prefix_hash: None,
            block_id: None,
        };
        let block = Block::from(&row);
        assert_eq!(block.tokens, None, "unknown is not zero");
        assert_eq!(block.tokens_source, Provenance::Estimated);
        let mut comp = Composition::new("s", 1, 1, vec![block]);
        assert_eq!(comp.provenance(), Provenance::Estimated);
        // A missing number means the sum check cannot fire (estimated, not 0).
        comp.request_total = Some(500);
        assert!(comp.verify_sum().is_ok());
    }

    #[test]
    fn declared_source_is_carried_through_not_re_derived() {
        let row = PromptBlockRow {
            session: "s".into(),
            turn: 1,
            attempt: 1,
            index: 0,
            kind: BlockKind::Tools,
            tokens: Some(500),
            // An emitter may declare `estimated` even with a number present
            // (e.g. a pinned tokenizer count); it MUST display `estimated`.
            source: Some(Provenance::Estimated),
            bytes: 50,
            cache_status: CacheStatus::Write,
            prefix_hash: None,
            block_id: None,
        };
        assert_eq!(Block::from(&row).tokens_source, Provenance::Estimated);

        // Absent declaration: a number is provider_reported (the old default).
        let mut undeclared = row.clone();
        undeclared.source = None;
        assert_eq!(
            Block::from(&undeclared).tokens_source,
            Provenance::ProviderReported
        );
    }

    #[test]
    fn absent_block_id_is_unknown_not_equal() {
        let row = |turn: u64, tokens: i64, bytes: i64| PromptBlockRow {
            session: "s".into(),
            turn,
            attempt: 1,
            index: 1,
            kind: BlockKind::Tools,
            tokens: Some(tokens),
            source: None,
            bytes,
            cache_status: CacheStatus::Write,
            prefix_hash: None,
            block_id: None,
        };
        let first = Block::from(&row(1, 200, 20));
        let grown = Block::from(&row(2, 5000, 99));
        assert!(
            first.block_id.starts_with("unknown"),
            "an omitted block_id is marked unknown: {}",
            first.block_id
        );
        assert_ne!(
            first.block_id, grown.block_id,
            "unknown blocks MUST NOT collapse to one kind-only identity"
        );
    }

    /// W20b read-side correction: a composition whose blocks all carry a number
    /// but are labelled `estimated` (the pinned tokenizer) MUST NOT report
    /// `provider_reported` at the composition level. The read-side meaning of
    /// the two labels is unchanged; only the aggregate label stops drifting.
    #[test]
    fn composition_provenance_reflects_the_block_source() {
        let row = PromptBlockRow {
            session: "s".into(),
            turn: 1,
            attempt: 1,
            index: 0,
            kind: BlockKind::System,
            tokens: Some(100),
            source: Some(Provenance::Estimated),
            bytes: 10,
            cache_status: CacheStatus::Write,
            prefix_hash: None,
            block_id: Some("sys1".into()),
        };
        let comp = compositions_from_rows(&[row])
            .pop()
            .expect("one composition");
        assert!(!comp.has_missing(), "every bucket has a number");
        assert_eq!(comp.provenance(), Provenance::Estimated);
    }
}
