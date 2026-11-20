//! W05 — prefix discipline and compaction (`docs/waves/w05-prefix-compaction.md`).
//!
//! The prompt is an append-only assembly with a byte-stable frozen head:
//!
//! - [`StablePrefix`] + [`CacheHash`] own the system prompt and the tool
//!   schemas (`docs/ARCHITECTURE.md` §12); two snapshots are
//!   cache-interchangeable iff their hash matches.
//! - [`AppendOnlyLog`] appends volatile blocks after the frozen head and never
//!   rewrites an already-sent index.
//! - [`CompactionLadder`] + [`CompactionBreaker`] walk the sanctioned cache
//!   break and stop a runaway loop; [`BoundaryLineage`] chains the boundary
//!   markers across resume.
//! - [`CurationPass`] is the memory-curation hook, run at compaction; a missing
//!   or over-budget pass emits `memory_curation_skipped`. The production wiring
//!   is `model_loop::compact_and_curate`, called at every
//!   [`run_session`](crate::model_loop::run_session) step boundary: once the
//!   projected prompt exceeds
//!   [`COMPACTION_THRESHOLD_TOKENS`](crate::model_loop::COMPACTION_THRESHOLD_TOKENS)
//!   it walks [`run_ladder`], appends the `compaction` row for the boundary it
//!   reached ([`CompactionBoundary::to_event`]), then runs
//!   [`run_curation_and_record`]. At or below the threshold it returns before
//!   the walk, so no row is appended.
//!
//! The projection type W20 prices lives in
//! [`telos_core::cache::PrefixShape`]; this module re-exports it so prompt
//! consumers need one import.

pub mod assemble;
pub mod compaction;
pub mod curation;
pub mod events;
pub mod instruction_lifecycle;
pub mod instructions;
pub mod stable;
pub mod workspace_view;

pub use assemble::system_prompt;
pub use compaction::{
    run_ladder, BoundaryLineage, BreakerPolicy, BreakerTrip, CompactStep, CompactionAttempt,
    CompactionBoundary, CompactionBreaker, CompactionLadder, LadderOutcome, LadderRequest,
    LadderStop, LineageError, StepResult,
};
pub use curation::{
    run_curation, run_curation_and_record, CurationBudget, CurationContext, CurationCost,
    CurationError, CurationOp, CurationOutcome, CurationPass, CurationReceipt, CurationSkip,
};
pub use events::{
    CompactionEvent, CompactionStrategy, CompactionTrigger, CurationSkipReason,
    MemoryCurationSkipped, ToolRetentionEvent,
};
pub use instruction_lifecycle::{
    diff_sources, discover_nested, InstructionChange, MAX_NESTED_DEPTH,
};
pub use stable::{
    canonical_tools_bytes, context_digest, model_hash, AppendOnlyLog, PrefixBlock, StablePrefix,
    ToolRetention,
};
pub use workspace_view::{
    build_workspace_view, Entry, EntryKind, ScanFailure, WorkspaceView, DEFAULT_BUDGET, DOC_FILES,
    EXCLUDED, MANIFESTS, MAX_DEPTH, SOURCE_DIRS,
};

// The projection interface W20 consumes (owned by `telos-core/src/cache`).
pub use telos_core::cache::{
    diff, BlockKind, BreakCause, CacheHash, PrefixDiff, PrefixShape, ShapeBlock,
};
