//! [`PrefixShape`] — the projection difference from which break causes are
//! derived (`docs/DIAGNOSTICS.md` §2.5, `docs/ARCHITECTURE.md` §12).
//!
//! A cause MUST be derived, never declared: a mutation path that forgets to
//! declare a rewrite still changes the projection, so the compare below still
//! produces a cause (with [`BreakCause::PrefixRewritten`] as the honest
//! fallback for an early block change that matches no named section).
//!
//! The serialized shape is frozen; W20 consumes it concurrently. See the
//! module docs of [`crate::cache`] for the pinned example.

use serde::{Deserialize, Serialize};

use super::{prefix_hash, shared_prefix_len, BlockKind};

/// One block's identity in a projection: its kind and content-addressed id.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShapeBlock {
    pub kind: BlockKind,
    pub id: String,
}

/// A derived break cause (`docs/DIAGNOSTICS.md` §2.5 priority order). Every
/// variant except [`BreakCause::ContentAppended`] is a cache break.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BreakCause {
    /// provider/model reference changed — highest priority.
    ModelSwitch,
    /// the tools block id changed (the wire tool array differs).
    ToolsChanged,
    /// the system block id changed.
    SystemChanged,
    /// the instructions block (AGENTS.md / memory sources) changed.
    InstructionsChanged,
    /// history was replaced by a summary block at a higher rewrite version.
    Compaction,
    /// only the tail grew; explicitly **not** a break.
    ContentAppended,
    /// an early block changed and matched no named section: still a break, and
    /// the signal that a mutation path forgot to be attributable.
    PrefixRewritten,
}

impl BreakCause {
    /// `false` only for [`BreakCause::ContentAppended`]: the tail grew, so the
    /// provider-cached prefix is preserved.
    pub const fn is_break(self) -> bool {
        !matches!(self, Self::ContentAppended)
    }

    /// The frozen wire spelling.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::ModelSwitch => "model_switch",
            Self::ToolsChanged => "tools_changed",
            Self::SystemChanged => "system_changed",
            Self::InstructionsChanged => "instructions_changed",
            Self::Compaction => "compaction",
            Self::ContentAppended => "content_appended",
            Self::PrefixRewritten => "prefix_rewritten",
        }
    }
}

/// The derived projection difference between two consecutive requests.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PrefixDiff {
    /// First differing block index (== `min(len)` when one list is a prefix).
    pub shared_prefix_len: usize,
    /// Indices whose block id differs (or that are new/removed).
    pub changed_blocks: Vec<usize>,
    /// `None` when the shapes are identical; otherwise the derived cause.
    pub cause: Option<BreakCause>,
}

/// A request's projection identity. Compare two consecutive values with
/// [`diff`] to derive the cause; the fields are the documented compare tuple
/// plus the ordered blocks needed for shared-prefix length.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PrefixShape {
    /// Hash of the provider/model reference (model-switch detection).
    pub model_hash: String,
    /// `block_id` of the system block (empty when the request has none).
    pub system_hash: String,
    /// `block_id` of the tools block (empty when the request has none).
    pub tools_hash: String,
    /// `block_id` of the instructions block, `None` when absent.
    pub instructions_hash: Option<String>,
    /// Digest of session context; MUST exclude message counts, timestamps and
    /// projection hashes (the `lineage_key` rule).
    pub context_digest: String,
    /// Monotonic compaction rewrite version (0 before the first compaction).
    pub rewrite_version: u64,
    /// Full prefix hash over the ordered block ids — the snapshot's cache
    /// identity. It changes when the append-only tail grows, so it is **not**
    /// the classifier's input (see [`Self::frozen_prefix_hash`]).
    pub prefix_hash: String,
    /// Tail-invariant prefix hash over the stable-first blocks only
    /// (`system`/`tools`/`instructions`/`memory`/`skill`/`summary`); the
    /// append-only `history`/`tool_result` tail is excluded.
    ///
    /// This is the `prefix_hash` the `stats::shape::PrefixShape` seam exposes
    /// (`docs/DIAGNOSTICS.md` §2.5): a tail append leaves it bit-identical, so
    /// [`diff`] derives `content_appended` rather than a break. It is computed
    /// by [`frozen_prefix_hash`] at construction and cannot drift from the
    /// blocks.
    pub frozen_prefix_hash: String,
    /// True when the projection carries a summary block.
    pub compacted: bool,
    /// Ordered blocks, for shared-prefix length and change attribution.
    pub blocks: Vec<ShapeBlock>,
}

/// Whether a block kind belongs to the frozen (tail-invariant) prefix. The
/// append-only tail is [`BlockKind::History`] and [`BlockKind::ToolResult`];
/// [`BlockKind::Summary`] joins the frozen head because compaction replaces
/// the history tail with it.
const fn is_frozen_kind(kind: BlockKind) -> bool {
    !matches!(kind, BlockKind::History | BlockKind::ToolResult)
}

/// `prefix_hash` over only the stable-first blocks (`system`, `tools`,
/// `instructions`, `memory`, `skill`, `summary`), in order — the frozen prefix
/// "as a whole" the classifier compares (`docs/DIAGNOSTICS.md` §2.5).
///
/// A tail append leaves this bit-identical, which is exactly why
/// [`crate::stats::shape::PrefixShape::prefix_hash`] must map to it rather than
/// to the full [`PrefixShape::prefix_hash`] (the cache identity, which does
/// change on append).
pub fn frozen_prefix_hash(blocks: &[ShapeBlock]) -> String {
    let ids: Vec<String> = blocks
        .iter()
        .filter(|b| is_frozen_kind(b.kind))
        .map(|b| b.id.clone())
        .collect();
    prefix_hash(&ids)
}

impl PrefixShape {
    /// Build a shape from ordered blocks. `system_hash`/`tools_hash` are taken
    /// from the first block of each kind (empty when absent), so the named
    /// cause inputs cannot drift from the block list.
    pub fn new(
        model_hash: impl Into<String>,
        context_digest: impl Into<String>,
        rewrite_version: u64,
        blocks: Vec<ShapeBlock>,
    ) -> Self {
        let first = |kind: BlockKind| blocks.iter().find(|b| b.kind == kind).map(|b| b.id.clone());
        let ids: Vec<String> = blocks.iter().map(|b| b.id.clone()).collect();
        let frozen_prefix_hash = frozen_prefix_hash(&blocks);
        Self {
            model_hash: model_hash.into(),
            system_hash: first(BlockKind::System).unwrap_or_default(),
            tools_hash: first(BlockKind::Tools).unwrap_or_default(),
            instructions_hash: first(BlockKind::Instructions),
            context_digest: context_digest.into(),
            rewrite_version,
            prefix_hash: prefix_hash(&ids),
            frozen_prefix_hash,
            compacted: blocks.iter().any(|b| b.kind == BlockKind::Summary),
            blocks,
        }
    }

    /// Derive the difference of `next` from `self` (self is the previous
    /// request). See [`diff`].
    pub fn diff(&self, next: &PrefixShape) -> PrefixDiff {
        diff(self, next)
    }
}

/// Derive the projection difference and its cause (`docs/DIAGNOSTICS.md`
/// §2.5 priority order): `model_switch` → `tools_changed` → `system_changed` →
/// `instructions_changed` → `compaction` → `content_appended`; anything else
/// early is `prefix_rewritten`.
pub fn diff(prev: &PrefixShape, cur: &PrefixShape) -> PrefixDiff {
    let prev_ids: Vec<String> = prev.blocks.iter().map(|b| b.id.clone()).collect();
    let cur_ids: Vec<String> = cur.blocks.iter().map(|b| b.id.clone()).collect();
    let shared = shared_prefix_len(&prev_ids, &cur_ids);

    if prev == cur {
        return PrefixDiff {
            shared_prefix_len: shared,
            changed_blocks: Vec::new(),
            cause: None,
        };
    }

    let meta_unchanged = prev.model_hash == cur.model_hash
        && prev.system_hash == cur.system_hash
        && prev.tools_hash == cur.tools_hash
        && prev.instructions_hash == cur.instructions_hash
        && prev.context_digest == cur.context_digest
        && prev.rewrite_version == cur.rewrite_version;
    let blocks_appended = shared >= prev.blocks.len() && cur.blocks.len() >= prev.blocks.len();

    let cause = if prev.model_hash != cur.model_hash {
        BreakCause::ModelSwitch
    } else if prev.tools_hash != cur.tools_hash {
        BreakCause::ToolsChanged
    } else if prev.system_hash != cur.system_hash {
        BreakCause::SystemChanged
    } else if prev.instructions_hash != cur.instructions_hash {
        BreakCause::InstructionsChanged
    } else if cur.rewrite_version > prev.rewrite_version && cur.compacted {
        BreakCause::Compaction
    } else if blocks_appended && meta_unchanged {
        BreakCause::ContentAppended
    } else {
        BreakCause::PrefixRewritten
    };

    let bound = prev.blocks.len().max(cur.blocks.len());
    let changed_blocks = (0..bound)
        .filter(|i| prev_ids.get(*i) != cur_ids.get(*i))
        .collect();

    PrefixDiff {
        shared_prefix_len: shared,
        changed_blocks,
        cause: Some(cause),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cache::{block_id, prefix_hash};

    fn ids() -> (String, String, String, String) {
        (
            block_id(BlockKind::System, b"you are intent"),
            block_id(BlockKind::Tools, b"[]"),
            block_id(BlockKind::Instructions, b"AGENTS.md"),
            block_id(BlockKind::History, b"turn:0"),
        )
    }

    fn example() -> PrefixShape {
        let (s, t, i, h) = ids();
        PrefixShape::new(
            "29443ceb33169dcc989fb90f1acf1bec4da5b383de312241b3c5923d7559f0f9",
            "3836f98b3b119252a0c4cb67470d050a9f8ffa318c02fffded2fdd1eff9fe54f",
            0,
            vec![
                ShapeBlock {
                    kind: BlockKind::System,
                    id: s,
                },
                ShapeBlock {
                    kind: BlockKind::Tools,
                    id: t,
                },
                ShapeBlock {
                    kind: BlockKind::Instructions,
                    id: i,
                },
                ShapeBlock {
                    kind: BlockKind::History,
                    id: h,
                },
            ],
        )
    }

    /// The frozen shape W20 consumes. Do not reformat: W20 deserializes this.
    #[test]
    fn prefix_shape_serialization_is_frozen() {
        let shape = example();
        let value = serde_json::to_value(&shape).expect("shape serializes");
        assert_eq!(
            value,
            serde_json::json!({
                "model_hash": "29443ceb33169dcc989fb90f1acf1bec4da5b383de312241b3c5923d7559f0f9",
                "system_hash": "465b9c3697ab1da8478cdc57f2ecb75b625f537b59d6f15f79528440f96824de",
                "tools_hash": "903f4ae3a83df29fd7a99aed3dba8720c7d3e1692f8d3644c02628f2e3fd68c9",
                "instructions_hash": "1fc01aa2680745a36c3979ee948cbc8be9ef14e01fc8e46f5b3f38a9078cf240",
                "context_digest": "3836f98b3b119252a0c4cb67470d050a9f8ffa318c02fffded2fdd1eff9fe54f",
                "rewrite_version": 0,
                "prefix_hash": "fd5b56ef81d98f1ebf58f55387f4eddb9ee80455109485c535db5284fe5ee9f3",
                "frozen_prefix_hash": "7ab4292823a27c6ed8f688d49c5649467e4be4d2b941717a73b7854f603b2703",
                "compacted": false,
                "blocks": [
                    {"kind": "system", "id": "465b9c3697ab1da8478cdc57f2ecb75b625f537b59d6f15f79528440f96824de"},
                    {"kind": "tools", "id": "903f4ae3a83df29fd7a99aed3dba8720c7d3e1692f8d3644c02628f2e3fd68c9"},
                    {"kind": "instructions", "id": "1fc01aa2680745a36c3979ee948cbc8be9ef14e01fc8e46f5b3f38a9078cf240"},
                    {"kind": "history", "id": "62f313aaf8cc798c0a3a7c29943bd2af59168663e023bf4ce7cb3271b142ff94"}
                ]
            })
        );
        // The frozen example round-trips.
        let text = serde_json::to_string(&shape).expect("shape serializes");
        let back: PrefixShape = serde_json::from_str(&text).expect("shape replays");
        assert_eq!(back, shape);
    }

    #[test]
    fn identical_shapes_have_no_cause() {
        assert_eq!(example().diff(&example()).cause, None);
    }

    /// Control 1 seed (W05): a schema reorder changes the tools block id and
    /// therefore the prefix hash and the derived cause.
    #[test]
    fn tools_reorder_is_derived_as_tools_changed() {
        let prev = example();
        let (_s, _t, i, h) = ids();
        let reordered = PrefixShape::new(
            prev.model_hash.clone(),
            prev.context_digest.clone(),
            prev.rewrite_version,
            vec![
                ShapeBlock {
                    kind: BlockKind::System,
                    id: prev.system_hash.clone(),
                },
                ShapeBlock {
                    kind: BlockKind::Tools,
                    id: block_id(BlockKind::Tools, b"[swapped]"),
                },
                ShapeBlock {
                    kind: BlockKind::Instructions,
                    id: i,
                },
                ShapeBlock {
                    kind: BlockKind::History,
                    id: h,
                },
            ],
        );
        let d = prev.diff(&reordered);
        assert_eq!(d.cause, Some(BreakCause::ToolsChanged));
        assert_eq!(d.shared_prefix_len, 1, "system shares, tools breaks");
        assert_eq!(d.changed_blocks, vec![1]);
    }

    #[test]
    fn model_switch_outranks_tools_changed() {
        let prev = example();
        let mut cur = prev.clone();
        cur.model_hash = "other".into();
        cur.tools_hash = "other-tools".into();
        assert_eq!(prev.diff(&cur).cause, Some(BreakCause::ModelSwitch));
    }

    #[test]
    fn tail_growth_is_content_appended_not_a_break() {
        let prev = example();
        let mut cur = prev.clone();
        cur.blocks.push(ShapeBlock {
            kind: BlockKind::ToolResult,
            id: block_id(BlockKind::ToolResult, b"result:1"),
        });
        cur.prefix_hash = prefix_hash(&cur.blocks.iter().map(|b| b.id.clone()).collect::<Vec<_>>());
        let d = prev.diff(&cur);
        assert_eq!(d.cause, Some(BreakCause::ContentAppended));
        assert!(!d.cause.unwrap_or(BreakCause::ContentAppended).is_break());
        assert_eq!(d.shared_prefix_len, prev.blocks.len());
        // A same-shaped tail swap (not growth) is a rewrite, not an append.
        let mut swapped = prev.clone();
        swapped.blocks[3] = ShapeBlock {
            kind: BlockKind::History,
            id: block_id(BlockKind::History, b"turn:1"),
        };
        swapped.prefix_hash = prefix_hash(
            &swapped
                .blocks
                .iter()
                .map(|b| b.id.clone())
                .collect::<Vec<_>>(),
        );
        assert_eq!(prev.diff(&swapped).cause, Some(BreakCause::PrefixRewritten));
    }

    /// The two hashes are distinct and must not drift: the full
    /// `prefix_hash` is the cache identity (it tracks the tail) while
    /// `frozen_prefix_hash` is the classifier's tail-invariant input.
    #[test]
    fn full_and_frozen_prefix_hash_differ_only_by_the_tail() {
        let prev = example();
        let mut grown = prev.clone();
        grown.blocks.push(ShapeBlock {
            kind: BlockKind::History,
            id: block_id(BlockKind::History, b"turn:1"),
        });
        grown.prefix_hash = prefix_hash(
            &grown
                .blocks
                .iter()
                .map(|b| b.id.clone())
                .collect::<Vec<_>>(),
        );
        grown.frozen_prefix_hash = frozen_prefix_hash(&grown.blocks);

        assert_ne!(
            prev.prefix_hash, grown.prefix_hash,
            "the full hash tracks the append-only tail"
        );
        assert_eq!(
            prev.frozen_prefix_hash, grown.frozen_prefix_hash,
            "the frozen hash is tail-invariant"
        );
        assert_eq!(
            prev.frozen_prefix_hash,
            prefix_hash(&[
                prev.system_hash.clone(),
                prev.tools_hash.clone(),
                prev.instructions_hash.clone().unwrap_or_default(),
            ]),
            "the frozen hash covers exactly the stable-first blocks in order"
        );
        // A stable-first change moves the frozen hash.
        let mut rewritten = prev.clone();
        rewritten.blocks[2].id = block_id(BlockKind::Instructions, b"AGENTS-v2.md");
        rewritten.frozen_prefix_hash = frozen_prefix_hash(&rewritten.blocks);
        assert_ne!(prev.frozen_prefix_hash, rewritten.frozen_prefix_hash);
    }

    #[test]
    fn compaction_is_derived_from_a_rewrite_bump() {
        let mut prev = example();
        prev.rewrite_version = 1;
        let mut cur = prev.clone();
        cur.rewrite_version = 2;
        cur.compacted = true;
        cur.blocks = vec![
            ShapeBlock {
                kind: BlockKind::System,
                id: prev.system_hash.clone(),
            },
            ShapeBlock {
                kind: BlockKind::Tools,
                id: prev.tools_hash.clone(),
            },
            ShapeBlock {
                kind: BlockKind::Instructions,
                id: prev.instructions_hash.clone().unwrap_or_default(),
            },
            ShapeBlock {
                kind: BlockKind::Summary,
                id: block_id(BlockKind::Summary, b"summary:1"),
            },
        ];
        cur.prefix_hash = prefix_hash(&cur.blocks.iter().map(|b| b.id.clone()).collect::<Vec<_>>());
        cur.frozen_prefix_hash = frozen_prefix_hash(&cur.blocks);
        assert_eq!(prev.diff(&cur).cause, Some(BreakCause::Compaction));
    }
}
