//! W05 wire payloads for the three additive event kinds (`compaction`,
//! `memory_curation_skipped`, `tool_retention`).
//!
//! They live beside the prompt/compaction machinery that produces them (W05's
//! ownership) and are **re-exported by [`crate::types`]**, so the public path
//! `telos_agent::types::CompactionEvent` is unchanged for W20. The union
//! itself remains append-only: a v1 log without these kinds replays unchanged
//! and no existing payload is reinterpreted.
//!
//! `types.rs` keeps only the [`crate::types::EventKind`] variants and the tag
//! mapping; the payloads moved here to keep the frozen interface file under the
//! repository line budget.

use serde::{Deserialize, Serialize};

/// What started a compaction (`docs/DIAGNOSTICS.md` §1 `compaction.trigger`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CompactionTrigger {
    /// A policy threshold was crossed (automatic).
    Auto,
    /// The operator requested compaction.
    Manual,
    /// A turn-boundary checkpoint compacted pre-emptively.
    Checkpoint,
}

impl CompactionTrigger {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::Manual => "manual",
            Self::Checkpoint => "checkpoint",
        }
    }
}

/// One rung of the compaction ladder, cheapest first (`crate::prompt`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CompactionStrategy {
    /// Replace old tool results with stubs; history structure is untouched.
    DropToolResults,
    /// Coalesce the oldest turns into digest blocks.
    DigestOldest,
    /// Replace history with a summary block (the strongest rewrite).
    SummarizeOldest,
}

impl CompactionStrategy {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::DropToolResults => "drop_tool_results",
            Self::DigestOldest => "digest_oldest",
            Self::SummarizeOldest => "summarize_oldest",
        }
    }
}

/// Why the memory-curation pass did not run (`docs/DIRECTION.md` 2026-09-25
/// owner decision: curation is part of compaction). The stale-memory ratio
/// bound itself is pre-registered with W10; W05 emits the skip.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CurationSkipReason {
    /// No `CurationPass` was installed for this session.
    Absent,
    /// The pass's declared cost exceeded the curation budget.
    OverBudget,
}

/// A compaction boundary marker (`docs/DIAGNOSTICS.md` §1 `compaction`).
/// `boundary_id` is a hash chain over `prev_boundary_id` + the boundary
/// content, so lineage is verifiable across resume/fork; the formula is frozen
/// in [`crate::prompt::compaction`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CompactionEvent {
    pub turn: u64,
    /// Content-addressed boundary identity (hash chain).
    pub boundary_id: String,
    /// The previous boundary on this session's chain, `None` for the first.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prev_boundary_id: Option<String>,
    pub trigger: CompactionTrigger,
    pub strategy: CompactionStrategy,
    /// Tokens before the rewrite (provider/tokenizer-sourced; `saved` is derived).
    pub tokens_before: u64,
    /// Tokens after the rewrite.
    pub tokens_after: u64,
    /// `tokens_before - tokens_after` (saturating).
    pub saved: u64,
    /// The **derived** prefix break cause (`PrefixShape` compare), never a
    /// free-text declaration. `None` when the compaction preserved the prefix.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cache_break: Option<telos_core::cache::BreakCause>,
}

/// The memory-curation pass was absent or over budget, so the owner-mandated
/// curation at compaction did not run (`docs/DIRECTION.md`). The fields are
/// `None` when the quantity is unknown (unknown ≠ zero).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MemoryCurationSkipped {
    pub turn: u64,
    pub boundary_id: String,
    pub reason: CurationSkipReason,
    /// The pass's declared operation count, when a pass existed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub declared_ops: Option<u64>,
    /// The pass's declared token cost, when a pass existed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub declared_tokens: Option<u64>,
    /// The operation budget in force.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub budget_ops: Option<u64>,
    /// The token budget in force.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub budget_tokens: Option<u64>,
}

/// A mid-turn tool-set change was observed while the already-sent prefix's
/// tool definitions were **retained** for the rest of the turn
/// (`docs/ARCHITECTURE.md` §12): the frozen prefix survives, and the retained
/// definition is recorded here. `retained_hash` is the block id of the tools
/// actually sent; `live_hash` is the block id of the new registry state.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ToolRetentionEvent {
    pub turn: u64,
    pub retained_hash: String,
    pub live_hash: String,
    /// The retained wire names, in the order sent.
    pub retained_tools: Vec<String>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::{Event, EventKind};

    /// The three additive kinds round-trip, omit unknown quantities (unknown ≠
    /// zero), and keep their frozen wire spellings.
    #[test]
    fn w05_compaction_kinds_round_trip_and_omit_unknown() {
        let compaction = EventKind::Compaction(CompactionEvent {
            turn: 3,
            boundary_id: "b1".into(),
            prev_boundary_id: None,
            trigger: CompactionTrigger::Auto,
            strategy: CompactionStrategy::SummarizeOldest,
            tokens_before: 900,
            tokens_after: 400,
            saved: 500,
            cache_break: Some(telos_core::cache::BreakCause::Compaction),
        });
        assert_eq!(compaction.tag(), "compaction");
        let line = serde_json::to_string(&Event::new(7, compaction)).unwrap_or_default();
        assert!(line.contains("\"type\":\"compaction\""), "{line}");
        assert!(
            !line.contains("prev_boundary_id"),
            "unknown omitted: {line}"
        );
        let back: Event = serde_json::from_str(&line).unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(back.kind.tag(), "compaction");

        let skipped = EventKind::MemoryCurationSkipped(MemoryCurationSkipped {
            turn: 3,
            boundary_id: "b1".into(),
            reason: CurationSkipReason::Absent,
            declared_ops: None,
            declared_tokens: None,
            budget_ops: None,
            budget_tokens: None,
        });
        assert_eq!(skipped.tag(), "memory_curation_skipped");
        let line = serde_json::to_string(&Event::new(8, skipped)).unwrap_or_default();
        assert!(line.contains("\"reason\":\"absent\""), "{line}");
        assert!(!line.contains("declared_ops"), "unknown omitted: {line}");

        let retention = EventKind::ToolRetention(ToolRetentionEvent {
            turn: 3,
            retained_hash: "t0".into(),
            live_hash: "t1".into(),
            retained_tools: vec!["read".into(), "shell".into()],
        });
        assert_eq!(retention.tag(), "tool_retention");
        let line = serde_json::to_string(&Event::new(9, retention)).unwrap_or_default();
        assert!(
            line.contains("\"retained_tools\":[\"read\",\"shell\"]"),
            "{line}"
        );
    }
}
