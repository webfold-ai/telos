//! W10 additive event payloads (`docs/waves/w10-memory.md`, schema v1,
//! additive on the wire): the `memory` tool row, `memory_use` recall, the
//! `memory_curated` curation receipt and the `memory_hygiene` summary.
//! A v1 log without these kinds replays unchanged.

use serde::{Deserialize, Serialize};

/// One `memory` tool operation (`memory`). Additive on schema v1. The row
/// records what the tool did to the append-only store; the store record itself
/// is the evidence. `class` is the class the write path derived (never
/// writer-supplied).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MemoryEvent {
    /// `search` | `add` | `supersede` | `retract`.
    pub op: String,
    /// The record the op created; absent for `search`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub memory_id: Option<String>,
    /// The derived class wire spelling.
    pub class: String,
    /// The author wire spelling (`operator` | `agent:<session>`).
    pub author: String,
    pub session: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub receipt_id: Option<String>,
    pub scope: String,
}

/// A recall (`memory_use`): the memories a turn used, named individually
/// (`design/knowledge-design.md` §8, MAG default). The `block_id`/`tokens`
/// price the memory prefix block through the existing W20b `prompt_block`
/// path; absence is unknown, never zero. `price` is the same changed-block
/// counterfactual the W25 switch prices, resolved against the rate registry
/// (`docs/DIAGNOSTICS.md` §2.5): absent means unpriced (no table for the
/// model), never zero.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MemoryUseEvent {
    pub session: String,
    pub query: String,
    /// The memory ids offered to / used by the turn.
    pub memory_ids: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tokens: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub block_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub price: Option<MemoryUsePrice>,
}

/// One recall's changed memory block, priced through the same rate-registry
/// break path as a model switch (`docs/DIAGNOSTICS.md` §2.5):
/// `cost_write - cost_read` over the block at the table's `rate_version`.
/// Every input is stored so a reader can recompute the number; a model with
/// no table is unpriced (`None`), never zero.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MemoryUsePrice {
    /// The block's token count, the suffix size the two legs price.
    pub suffix_tokens: u64,
    /// `cost_write(suffix)` in micro-USD integers.
    pub write_micro_usd: i64,
    /// `cost_read(suffix)` in micro-USD integers.
    pub read_micro_usd: i64,
    /// The versioned rate table both numbers used.
    pub rate_version: String,
}

impl MemoryUsePrice {
    /// The write premium minus the read it displaced (integer micro-USD).
    pub fn micro_usd(&self) -> i64 {
        self.write_micro_usd - self.read_micro_usd
    }
}

/// One curation operation receipt (`memory_curated {op, from, to, reason,
/// evidence}`, `design/knowledge-design.md` §7.1). The Log shows one line per
/// op; the receipt id ties it to the store record.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MemoryCuratedEvent {
    pub session: String,
    pub turn: u64,
    pub boundary_id: String,
    /// `merge` | `supersede` | `tombstone` | `promote`.
    pub op: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub from: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub to: Option<String>,
    pub reason: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub evidence: Vec<String>,
    pub receipt_id: String,
}

/// The hygiene summary emitted at a compaction boundary (`design/knowledge-design.md`
/// §7.1; `docs/DIRECTION.md`): the stale ratio against the pre-registered bound,
/// the orphan count and the chain depth, for W32 and the Log summary.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MemoryHygieneEvent {
    pub session: String,
    pub turn: u64,
    pub boundary_id: String,
    pub live: u64,
    pub stale: u64,
    pub stale_ratio_permille: u32,
    pub bound_permille: u32,
    pub orphans: u64,
    pub max_chain_depth: u64,
    pub within_bound: bool,
}

#[cfg(test)]
mod tests {
    use super::*;

    /// W10: the memory payloads round-trip on the wire; an unknown token price
    /// stays omitted, never zero. (The `EventKind` tags and replay live in
    /// `telos-agent`.)
    #[test]
    fn w10_memory_payloads_round_trip_and_omit_unknown() {
        let tool = MemoryEvent {
            op: "add".into(),
            memory_id: Some("01ABC".into()),
            class: "agent-authored".into(),
            author: "agent:ses_1".into(),
            session: "ses_1".into(),
            receipt_id: Some("rcpt_1".into()),
            scope: "session:ses_1".into(),
        };
        let line = serde_json::to_string(&tool).unwrap_or_default();
        assert!(line.contains("\"op\":\"add\""), "{line}");
        let back: MemoryEvent = serde_json::from_str(&line).expect("memory round-trips");
        assert_eq!(back.memory_id.as_deref(), Some("01ABC"));

        let use_event = MemoryUseEvent {
            session: "ses_1".into(),
            query: "build".into(),
            memory_ids: vec!["01ABC".into()],
            tokens: None,
            block_id: None,
            price: None,
        };
        let line = serde_json::to_string(&use_event).unwrap_or_default();
        assert!(!line.contains("tokens"), "unknown omitted: {line}");
        assert!(!line.contains("price"), "unknown omitted: {line}");
        assert!(line.contains("\"memory_ids\":[\"01ABC\"]"), "{line}");
        let back: MemoryUseEvent = serde_json::from_str(&line).expect("memory_use round-trips");
        assert_eq!(back.memory_ids, vec!["01ABC".to_string()]);

        // A priced recall stores every input to the price (recomputable).
        let priced = MemoryUseEvent {
            price: Some(MemoryUsePrice {
                suffix_tokens: 1_000,
                write_micro_usd: 140,
                read_micro_usd: 14,
                rate_version: "ds-2026-09-01".into(),
            }),
            tokens: Some(1_000),
            block_id: Some("block".into()),
            ..use_event
        };
        let line = serde_json::to_string(&priced).unwrap_or_default();
        let back: MemoryUseEvent = serde_json::from_str(&line).expect("priced memory_use");
        let price = back.price.expect("a priced recall round-trips its price");
        assert_eq!(price.micro_usd(), 126);
        assert_eq!(price.rate_version, "ds-2026-09-01");
        assert_eq!(price.suffix_tokens, 1_000);

        let curated = MemoryCuratedEvent {
            session: "ses_1".into(),
            turn: 0,
            boundary_id: "b1".into(),
            op: "merge".into(),
            from: vec!["a".into(), "b".into()],
            to: Some("b".into()),
            reason: "duplicate body".into(),
            evidence: vec![],
            receipt_id: "cur_1".into(),
        };
        let line = serde_json::to_string(&curated).unwrap_or_default();
        let back: MemoryCuratedEvent =
            serde_json::from_str(&line).expect("memory_curated round-trips");
        assert_eq!(back.op, "merge");
        assert_eq!(back.from.len(), 2);

        let hygiene = MemoryHygieneEvent {
            session: "ses_1".into(),
            turn: 0,
            boundary_id: "b1".into(),
            live: 4,
            stale: 1,
            stale_ratio_permille: 250,
            bound_permille: 250,
            orphans: 0,
            max_chain_depth: 2,
            within_bound: true,
        };
        let line = serde_json::to_string(&hygiene).unwrap_or_default();
        let back: MemoryHygieneEvent =
            serde_json::from_str(&line).expect("memory_hygiene round-trips");
        assert!(back.within_bound);
    }
}
