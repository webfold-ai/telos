//! The `PrefixShape` seam and the derived break-cause classifier
//! (`docs/DIAGNOSTICS.md` §2.5).
//!
//! **W05 merge point (landed).** `telos_core::cache::PrefixShape` (W05 T5) is
//! the owned concrete type; the adapter impl below wires it into this seam, and
//! every consumer (the classifier, the break pricer) keeps taking
//! `&dyn PrefixShape` over either representation. Nothing here writes under
//! `telos-core/src/cache/`.
//!
//! Causes are **derived** from the projection difference, never declared: a
//! mutation path that changes the prefix without announcing a rewrite still
//! produces a cause (the final [`BreakCause::RewriteVersionChanged`] arm).

use crate::stats::prefix::BlockKind;

/// The documented prefix-projection shape (a subset of W05's type: the fields
/// that decide cache continuity).
pub trait PrefixShape {
    fn system_hash(&self) -> &str;
    fn tools_hash(&self) -> &str;
    /// Hash of the **frozen** prefix as a whole, tail-invariant: a
    /// `history`/`tool_result` append leaves it bit-identical, so
    /// [`BreakCause::ContentAppended`] is derivable. For
    /// `cache::PrefixShape` this is its `frozen_prefix_hash`, never the full
    /// block-list hash (which stays the cache identity and does track the
    /// tail).
    fn prefix_hash(&self) -> &str;
    /// Digest of the stable-first session-context envelope (instructions,
    /// memory, skill snapshots).
    fn session_context_digest(&self) -> Option<&str>;
    /// Monotonic rewrite counter advanced by any projection rewrite.
    fn rewrite_version(&self) -> u64;
    /// Tool-schema tokens, if the emitter recorded them.
    fn tool_schema_tokens(&self) -> Option<i64> {
        None
    }
}

/// A concrete shape for fixtures and for the stats pipeline before W05 lands.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LocalPrefixShape {
    pub system_hash: String,
    pub tools_hash: String,
    pub prefix_hash: String,
    pub session_context_digest: Option<String>,
    pub rewrite_version: u64,
    pub tool_schema_tokens: Option<i64>,
}

impl LocalPrefixShape {
    pub fn new(system: &str, tools: &str, prefix: &str) -> Self {
        Self {
            system_hash: system.into(),
            tools_hash: tools.into(),
            prefix_hash: prefix.into(),
            session_context_digest: None,
            rewrite_version: 0,
            tool_schema_tokens: None,
        }
    }

    pub fn with_session_context(mut self, digest: &str) -> Self {
        self.session_context_digest = Some(digest.into());
        self
    }

    pub fn with_rewrite_version(mut self, v: u64) -> Self {
        self.rewrite_version = v;
        self
    }
}

/// W05's owned projection shape satisfies this seam (the documented merge
/// point). Written on the consumer side so `cache` stays free of `stats`.
///
/// The seam's `prefix_hash` maps to the **frozen** (tail-invariant) hash, not
/// the full `prefix_hash` cache identity: `ContentAppended` requires the frozen
/// prefix to be equal (`docs/DIAGNOSTICS.md` §2.5), and mapping the full hash
/// here is what made every tail append an intent-side break.
impl PrefixShape for crate::cache::PrefixShape {
    fn system_hash(&self) -> &str {
        &self.system_hash
    }

    fn tools_hash(&self) -> &str {
        &self.tools_hash
    }

    // The seam's method name is fixed by the trait; it maps to
    // `frozen_prefix_hash` by contract (see the trait doc), so clippy's
    // same-name-field heuristic is wrong here.
    #[allow(clippy::misnamed_getters)]
    fn prefix_hash(&self) -> &str {
        &self.frozen_prefix_hash
    }

    fn session_context_digest(&self) -> Option<&str> {
        Some(&self.context_digest)
    }

    fn rewrite_version(&self) -> u64 {
        self.rewrite_version
    }
}

impl PrefixShape for LocalPrefixShape {
    fn system_hash(&self) -> &str {
        &self.system_hash
    }
    fn tools_hash(&self) -> &str {
        &self.tools_hash
    }
    fn prefix_hash(&self) -> &str {
        &self.prefix_hash
    }
    fn session_context_digest(&self) -> Option<&str> {
        self.session_context_digest.as_deref()
    }
    fn rewrite_version(&self) -> u64 {
        self.rewrite_version
    }
    fn tool_schema_tokens(&self) -> Option<i64> {
        self.tool_schema_tokens
    }
}

/// Why a cache break happened, in the normative priority order
/// (`docs/DIAGNOSTICS.md` §2.5). [`BreakCause::ContentAppended`] is explicitly
/// *not* a break.
#[derive(
    Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, serde::Serialize, serde::Deserialize,
)]
pub enum BreakCause {
    ModelSwitch,
    ToolsChanged,
    SystemChanged,
    InstructionsChanged,
    Compaction,
    /// A projection rewrite with no finer derived cause. The fallback exists so
    /// an undeclared rewrite is still detectable.
    RewriteVersionChanged,
    /// Only the tail grew; the prefix is intact.
    ContentAppended,
}

impl BreakCause {
    pub fn as_str(self) -> &'static str {
        match self {
            BreakCause::ModelSwitch => "model_switch",
            BreakCause::ToolsChanged => "tools_changed",
            BreakCause::SystemChanged => "system_changed",
            BreakCause::InstructionsChanged => "instructions_changed",
            BreakCause::Compaction => "compaction",
            BreakCause::RewriteVersionChanged => "rewrite_version_changed",
            BreakCause::ContentAppended => "content_appended",
        }
    }

    /// A real cache break (everything except a tail append).
    pub fn is_break(self) -> bool {
        !matches!(self, BreakCause::ContentAppended)
    }

    /// "Burned by avoidable breaks": an Intent-side change rather than a real
    /// content change (`docs/DIAGNOSTICS.md` §2).
    pub fn is_intent_side(self) -> bool {
        matches!(
            self,
            BreakCause::ToolsChanged
                | BreakCause::SystemChanged
                | BreakCause::InstructionsChanged
                | BreakCause::RewriteVersionChanged
        )
    }
}

/// Derive the cause from two projections and the first differing block kind.
///
/// * `prev_model`/`cur_model` — the vendor model identity that produced each
///   projection (a change is `model_switch`, highest priority).
/// * `first_diff` — the kind of the first block whose id differs, when the
///   caller has the block diff. `None` means the caller only has the shape.
pub fn classify_change(
    prev: &dyn PrefixShape,
    cur: &dyn PrefixShape,
    prev_model: &str,
    cur_model: &str,
    first_diff: Option<BlockKind>,
) -> BreakCause {
    if prev_model != cur_model {
        return BreakCause::ModelSwitch;
    }
    if prev.tools_hash() != cur.tools_hash() || matches!(first_diff, Some(BlockKind::Tools)) {
        return BreakCause::ToolsChanged;
    }
    if prev.system_hash() != cur.system_hash() || matches!(first_diff, Some(BlockKind::System)) {
        return BreakCause::SystemChanged;
    }
    let context_changed = prev.session_context_digest() != cur.session_context_digest();
    if context_changed
        || matches!(
            first_diff,
            Some(BlockKind::Instructions) | Some(BlockKind::Memory) | Some(BlockKind::Skill)
        )
    {
        return BreakCause::InstructionsChanged;
    }
    if matches!(first_diff, Some(BlockKind::Summary)) {
        return BreakCause::Compaction;
    }
    if prev.prefix_hash() == cur.prefix_hash() {
        // The frozen prefix is intact: only the tail grew.
        return BreakCause::ContentAppended;
    }
    // An undeclared projection rewrite is still a detectable break.
    BreakCause::RewriteVersionChanged
}

#[cfg(test)]
mod tests {
    use super::*;

    fn base() -> LocalPrefixShape {
        LocalPrefixShape::new("sys", "tools", "prefix").with_session_context("ctx")
    }

    #[test]
    fn priority_order_is_derived_from_the_projection_difference() {
        let prev = base();
        assert_eq!(
            classify_change(&prev, &base(), "m1", "m2", None),
            BreakCause::ModelSwitch
        );

        let mut tools = base();
        tools.tools_hash = "tools2".into();
        assert_eq!(
            classify_change(&prev, &tools, "m", "m", Some(BlockKind::Tools)),
            BreakCause::ToolsChanged
        );

        let mut sys = base();
        sys.system_hash = "sys2".into();
        assert_eq!(
            classify_change(&prev, &sys, "m", "m", Some(BlockKind::System)),
            BreakCause::SystemChanged
        );

        let mut ctx = base();
        ctx.session_context_digest = Some("ctx2".into());
        assert_eq!(
            classify_change(&prev, &ctx, "m", "m", Some(BlockKind::Instructions)),
            BreakCause::InstructionsChanged
        );

        // History replaced by a summary.
        assert_eq!(
            classify_change(&prev, &base(), "m", "m", Some(BlockKind::Summary)),
            BreakCause::Compaction
        );
    }

    #[test]
    fn append_is_not_a_break_but_an_undeclared_rewrite_is() {
        let prev = base();
        assert_eq!(
            classify_change(&prev, &base(), "m", "m", None),
            BreakCause::ContentAppended
        );
        assert!(!BreakCause::ContentAppended.is_break());

        let mut rewritten = base();
        rewritten.prefix_hash = "different".into();
        rewritten.rewrite_version = 7;
        let cause = classify_change(&prev, &rewritten, "m", "m", None);
        assert_eq!(cause, BreakCause::RewriteVersionChanged);
        assert!(cause.is_break(), "an undeclared rewrite must redden");
        assert!(cause.is_intent_side());
    }

    #[test]
    fn w05_projection_shape_satisfies_the_seam() {
        use crate::cache::{BlockKind as CacheBlockKind, ShapeBlock};

        let shape = crate::cache::PrefixShape::new(
            "model-a",
            "ctx-a",
            3,
            vec![ShapeBlock {
                kind: CacheBlockKind::System,
                id: "sys-1".into(),
            }],
        );
        let seam: &dyn PrefixShape = &shape;
        assert_eq!(seam.system_hash(), shape.system_hash.as_str());
        assert_eq!(seam.tools_hash(), shape.tools_hash.as_str());
        assert_eq!(
            seam.prefix_hash(),
            shape.frozen_prefix_hash.as_str(),
            "the seam exposes the frozen (tail-invariant) hash, not the cache identity"
        );
        assert_eq!(
            seam.session_context_digest(),
            Some(shape.context_digest.as_str())
        );
        assert_eq!(seam.rewrite_version(), 3);

        // The classifier consumes the concrete W05 type without a wrapper.
        let next = crate::cache::PrefixShape::new(
            "model-b",
            "ctx-a",
            3,
            vec![ShapeBlock {
                kind: CacheBlockKind::System,
                id: "sys-1".into(),
            }],
        );
        assert_eq!(
            classify_change(&shape, &next, "model-a", "model-b", None),
            BreakCause::ModelSwitch
        );
    }

    // --- F1 differential probe: the real `cache::PrefixShape` through the
    // seam, so the adapter/classifier pairing is exercised, not just
    // `LocalPrefixShape`. ---

    fn real_shape(
        blocks: &[(crate::cache::BlockKind, &str)],
        rewrite_version: u64,
    ) -> crate::cache::PrefixShape {
        crate::cache::PrefixShape::new(
            "model",
            "ctx",
            rewrite_version,
            blocks
                .iter()
                .map(|(kind, id)| crate::cache::ShapeBlock {
                    kind: *kind,
                    id: (*id).to_string(),
                })
                .collect(),
        )
    }

    /// `first_diff` as the stats pipeline derives it: the kind of the first
    /// block whose id differs (`sqlite::derive_breaks`).
    fn seam_first_diff(
        prev: &crate::cache::PrefixShape,
        cur: &crate::cache::PrefixShape,
    ) -> Option<BlockKind> {
        let ids = |s: &crate::cache::PrefixShape| {
            s.blocks.iter().map(|b| b.id.clone()).collect::<Vec<_>>()
        };
        let shared = crate::cache::shared_prefix_len(&ids(prev), &ids(cur));
        cur.blocks.get(shared).map(|b| cache_kind(b.kind))
    }

    fn cache_kind(kind: crate::cache::BlockKind) -> BlockKind {
        use crate::cache::BlockKind as C;
        match kind {
            C::System => BlockKind::System,
            C::Tools => BlockKind::Tools,
            C::Instructions => BlockKind::Instructions,
            C::Memory => BlockKind::Memory,
            C::Skill => BlockKind::Skill,
            C::History => BlockKind::History,
            C::ToolResult => BlockKind::ToolResult,
            C::Summary => BlockKind::Summary,
        }
    }

    fn stable_head() -> Vec<(crate::cache::BlockKind, &'static str)> {
        use crate::cache::BlockKind as C;
        vec![
            (C::System, "sys"),
            (C::Tools, "tools"),
            (C::Instructions, "instr"),
            (C::History, "h0"),
        ]
    }

    #[test]
    fn real_shape_tail_append_is_content_appended_through_the_classifier() {
        use crate::cache::BlockKind as C;
        let base = stable_head();
        let prev = real_shape(&base, 0);

        // History appended, then a ToolResult on top: both are tail growth.
        let mut grown_blocks = base.clone();
        grown_blocks.push((C::History, "h1"));
        let grown = real_shape(&grown_blocks, 0);
        assert_eq!(
            prev.diff(&grown).cause,
            Some(crate::cache::BreakCause::ContentAppended),
            "cache::diff is the reference on the identical pair"
        );
        assert!(
            prev.frozen_prefix_hash == grown.frozen_prefix_hash
                && prev.prefix_hash != grown.prefix_hash,
            "the append moves the cache identity, never the frozen prefix"
        );
        let cause = classify_change(
            &prev,
            &grown,
            "model",
            "model",
            seam_first_diff(&prev, &grown),
        );
        assert_eq!(cause, BreakCause::ContentAppended);
        assert!(!cause.is_break());
        assert!(
            !cause.is_intent_side(),
            "a tail append is never intent-side"
        );

        let mut with_result = grown_blocks.clone();
        with_result.push((C::ToolResult, "r1"));
        let cur = real_shape(&with_result, 0);
        let cause = classify_change(&prev, &cur, "model", "model", seam_first_diff(&prev, &cur));
        assert_eq!(cause, BreakCause::ContentAppended);
        assert!(!cause.is_break());
        assert!(!cause.is_intent_side());
    }

    #[test]
    fn real_shape_compaction_is_derived_through_the_classifier() {
        use crate::cache::BlockKind as C;
        let prev = real_shape(&stable_head(), 1);
        let cur = real_shape(
            &[
                (C::System, "sys"),
                (C::Tools, "tools"),
                (C::Instructions, "instr"),
                (C::Summary, "sum"),
            ],
            2,
        );
        assert_eq!(
            prev.diff(&cur).cause,
            Some(crate::cache::BreakCause::Compaction)
        );
        let cause = classify_change(&prev, &cur, "model", "model", seam_first_diff(&prev, &cur));
        assert_eq!(cause, BreakCause::Compaction);
        assert!(cause.is_break());
    }

    #[test]
    fn real_shape_named_changes_are_derived_through_the_classifier() {
        use crate::cache::BlockKind as C;
        let prev = real_shape(&stable_head(), 0);

        let tools = real_shape(
            &[
                (C::System, "sys"),
                (C::Tools, "tools-v2"),
                (C::Instructions, "instr"),
                (C::History, "h0"),
            ],
            0,
        );
        let cause = classify_change(
            &prev,
            &tools,
            "model",
            "model",
            seam_first_diff(&prev, &tools),
        );
        assert_eq!(cause, BreakCause::ToolsChanged);
        assert!(cause.is_break() && cause.is_intent_side());

        let system = real_shape(
            &[
                (C::System, "sys-v2"),
                (C::Tools, "tools"),
                (C::Instructions, "instr"),
                (C::History, "h0"),
            ],
            0,
        );
        assert_eq!(
            classify_change(
                &prev,
                &system,
                "model",
                "model",
                seam_first_diff(&prev, &system)
            ),
            BreakCause::SystemChanged
        );

        // The session-context digest moves without a block-id change.
        let mut ctx = prev.clone();
        ctx.context_digest = "ctx-v2".into();
        assert_eq!(
            classify_change(&prev, &ctx, "model", "model", seam_first_diff(&prev, &ctx)),
            BreakCause::InstructionsChanged
        );

        // Model identity change outranks everything.
        assert_eq!(
            classify_change(&prev, &tools, "model-a", "model-b", None),
            BreakCause::ModelSwitch
        );
    }

    #[test]
    fn real_shape_undeclared_rewrite_falls_back_to_rewrite_version_changed() {
        use crate::cache::BlockKind as C;
        let prev = real_shape(&stable_head(), 0);
        // The stable region was rewritten (instructions id changed) with a
        // rewrite-version bump and no finer first-diff attribution: the honest
        // fallback, not `content_appended`.
        let cur = real_shape(
            &[
                (C::System, "sys"),
                (C::Tools, "tools"),
                (C::Instructions, "instr-v2"),
                (C::History, "h0"),
            ],
            1,
        );
        let cause = classify_change(&prev, &cur, "model", "model", None);
        assert_eq!(cause, BreakCause::RewriteVersionChanged);
        assert!(cause.is_break(), "an undeclared rewrite must redden");
        assert!(cause.is_intent_side());
    }
}
