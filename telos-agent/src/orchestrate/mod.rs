//! W26 — non-blocking streams (`docs/ARCHITECTURE.md` §11).
//!
//! A session is an event log; a stream is a unit of work owned by exactly one
//! session, driven by the SAME loop code. This module is the thin orchestration
//! surface: it dispatches `task_start` through the single seam, schedules
//! streams with pure cores, classifies child notifications, and harvests
//! results. It MUST NOT become a second runtime (`docs/ARCHITECTURE.md` §11):
//! the main-stream step function never awaits a child — child results arrive as
//! [`crate::types::TurnInput::ChildEvent`] at a step boundary, and the only
//! blocking primitive is `task_wait`, capped and interruptible.
//!
//! Files:
//! - [`schedule`] — caps and the serialised priority surface.
//! - [`schedule_core`] — the pure `schedule_ready`/`admit_dispatch` bodies.
//! - [`engine`] — `DispatchSpec`, `task_start`, the stream table and harvest.
//! - [`notify`] — digest coalescing and the wire spelling of a child event.
//! - [`notify_core`] — the pure `classify_notification` core.

pub mod engine;
pub mod notify;
pub mod notify_core;
pub mod receipt;
pub mod schedule;
pub mod schedule_core;
pub mod tasks;
pub mod visibility;

pub use engine::{
    reconstruct, recover_orphans, ChildOutcome, DispatchError, DispatchReceipt, Orchestrator,
    StreamBudget, StreamRecord, StreamResultView, StreamStatus, WaitCtx, WaitOutcome,
    MAX_WAIT_FRACTION_PERCENT,
};
pub use notify::{
    classify_notification, ChildEventKind, Digest, DigestCoalescer, NotifyCtx, DIGEST_WINDOW_US,
};
pub use receipt::{
    compute_correctness_rate, readjudicate_correctness, recompute_correctness, CanonicalF64,
    Censored, CensoredSplit, Endpoints, Receipt, ReceiptCore, RecomputeError, SliceScore,
    StratumRow, TerminalMix, TrialVerdict,
};
pub use schedule::{
    admit_dispatch, priority_of, schedule_ready, Priority, ScheduleError, SchedulePlan, StreamCaps,
    StreamView, MAX_DEPTH, MAX_QUEUED, MAX_RUNNING,
};
pub use tasks::{emit_boundaries, session_id, task_event, tracker_from_log, turn_subject};
pub use visibility::{
    coverage, pair_estimate, tool_calibration, tool_counts, CoverageGap, CoverageGapReason,
    CoverageReport, EstimatePair, ToolCalibration,
};

use serde::{Deserialize, Serialize};

use crate::types::StreamKind;

/// The one dispatch shape (`docs/study/design-synthesis-2026-09-25.md` §3).
/// `budget` is the child's deadline budget in monotonic microseconds; `None` is
/// unknown, never zero.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DispatchSpec {
    pub kind: StreamKind,
    pub prompt: String,
    pub model: String,
    pub tools: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub budget: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expect_us: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub worktree: Option<String>,
}

impl DispatchSpec {
    /// The content-addressed stream id: a spawn is deterministic and replayable,
    /// so two identical specs name the same stream (the same rule W02's spawn
    /// stub already uses).
    pub fn stream_id(&self) -> String {
        let canonical = serde_json::to_string(self).unwrap_or_default();
        format!(
            "st-{}",
            &crate::tools::hash::content_hash(canonical.as_bytes())[..12]
        )
    }
}
