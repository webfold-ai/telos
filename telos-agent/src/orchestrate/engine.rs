//! The stream engine (W26 T1+): `DispatchSpec` → `task_start` through the
//! single seam, and the stream table the harvest tools read.
//!
//! `task_start` is a *tool call through the single seam*: it builds the canonical
//! `spawn` call (`telos-agent/src/tools/subagent.rs`), dispatches it via
//! [`crate::model_loop::dispatch_call`] — the one production route, which
//! consults the gate iff the host carries an operator — and returns the receipt
//! immediately. It never runs the child's work inline and never awaits it — the
//! child advances through the ordinary [`crate::types::TurnInput`] path, so the
//! main loop cannot block (`docs/ARCHITECTURE.md` §11).

use crate::seam;
use crate::types::{
    AgentError, DigestEvent, EventKind, Host, StreamDispatch, StreamResultEvent, StreamState,
    StreamStateEvent, StreamWaitEvent, ToolCall,
};

use telos_core::clock::task::{TaskBoundary, TaskEvent, TaskTracker};

use super::notify::{classify_notification, ChildEventKind, DigestCoalescer, NotifyCtx};
use super::schedule::{
    admit_dispatch, priority_of, schedule_ready, ScheduleError, StreamCaps, StreamView,
};
use super::tasks;
use super::DispatchSpec;

/// One stream as the engine holds it. This is derived state: it is
/// reconstructed from the log by resume/fork (T6/T7).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StreamRecord {
    pub id: String,
    pub kind: crate::types::StreamKind,
    pub state: StreamState,
    /// The dispatching stream; the main stream is named by `session`.
    pub parent: String,
    pub session: String,
    /// A steered stream is promoted in scheduling priority (T4).
    pub steered: bool,
    pub expect_us: Option<i64>,
    pub output: Option<String>,
    pub error: Option<String>,
}

/// The immediate receipt `task_start` returns. `state` is `Running` when a run
/// slot was free at admission, `Queued` otherwise.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DispatchReceipt {
    pub stream_id: String,
    pub state: StreamState,
    pub tool_call_id: String,
    /// The child-session receipt text recorded by the seam.
    pub receipt: String,
}

/// A typed dispatch refusal. Never a panic, never a second dispatch path.
#[derive(Debug)]
pub enum DispatchError {
    QueueFull {
        running: u32,
        queued: u32,
        max_running: u32,
        max_queued: u32,
    },
    DepthExceeded {
        depth: u32,
        max_depth: u32,
    },
    /// The seam (or the tool) refused the spawn.
    Denied(String),
    /// A stream with this id already has a lifecycle: the content-addressed id
    /// names ONE stream, terminal or not.
    Duplicate(String),
    /// An unknown or already-terminal stream id.
    UnknownStream(String),
    Host(AgentError),
}

impl std::fmt::Display for DispatchError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::QueueFull {
                running,
                queued,
                max_running,
                max_queued,
            } => write!(
                f,
                "queue full: {running} running / {queued} queued (caps {max_running}/{max_queued})"
            ),
            Self::DepthExceeded { depth, max_depth } => {
                write!(f, "depth {depth} exceeds cap {max_depth}")
            }
            Self::Denied(reason) => write!(f, "dispatch denied: {reason}"),
            Self::Duplicate(id) => write!(
                f,
                "stream {id} already has a lifecycle (one lifecycle per content-addressed id)"
            ),
            Self::UnknownStream(id) => write!(f, "unknown or terminal stream {id}"),
            Self::Host(e) => write!(f, "{e}"),
        }
    }
}

impl std::error::Error for DispatchError {}

impl From<AgentError> for DispatchError {
    fn from(e: AgentError) -> Self {
        Self::Host(e)
    }
}

/// The orchestrator: one session's stream table plus its caps.
pub struct Orchestrator {
    session: String,
    caps: StreamCaps,
    streams: Vec<StreamRecord>,
    /// Child tool calls whose request is on the wire but whose result is not —
    /// settled by cancellation (never-orphan across cancel).
    pending_calls: Vec<(String, ToolCall, u64)>,
    /// Digest coalescer for child notifications (T4).
    digest: DigestCoalescer,
    /// W24 task boundary fold; `finish_task` flushes the deferred close (T6).
    tracker: TaskTracker,
}

impl Orchestrator {
    pub fn new(session: impl Into<String>) -> Self {
        Self {
            session: session.into(),
            caps: StreamCaps::default(),
            streams: Vec::new(),
            pending_calls: Vec::new(),
            digest: DigestCoalescer::new(),
            tracker: TaskTracker::new(),
        }
    }

    pub fn with_caps(session: impl Into<String>, caps: StreamCaps) -> Self {
        Self {
            session: session.into(),
            caps: caps.bounded(),
            streams: Vec::new(),
            pending_calls: Vec::new(),
            digest: DigestCoalescer::new(),
            tracker: TaskTracker::new(),
        }
    }

    pub fn session(&self) -> &str {
        &self.session
    }

    pub fn caps(&self) -> StreamCaps {
        self.caps
    }

    pub fn streams(&self) -> &[StreamRecord] {
        &self.streams
    }

    pub fn stream(&self, id: &str) -> Option<&StreamRecord> {
        self.streams.iter().find(|s| s.id == id)
    }

    pub fn running_count(&self) -> u32 {
        self.streams
            .iter()
            .filter(|s| s.state == StreamState::Running)
            .count() as u32
    }

    pub fn queued_count(&self) -> u32 {
        self.streams
            .iter()
            .filter(|s| s.state == StreamState::Queued)
            .count() as u32
    }

    /// Admit one new dispatch at `depth` through the pure core (`Running` when a
    /// slot is free, `Queued` when the run slots are full but queue room
    /// remains, typed `QueueFull` when both are full).
    fn admit(
        &self,
        kind: crate::types::StreamKind,
        depth: u32,
    ) -> Result<StreamState, DispatchError> {
        let views = self.views();
        match admit_dispatch(&views, &self.caps, kind, depth) {
            Ok(state) => Ok(state),
            Err(ScheduleError::QueueFull {
                running,
                queued,
                max_running,
                max_queued,
            }) => Err(DispatchError::QueueFull {
                running,
                queued,
                max_running,
                max_queued,
            }),
            Err(ScheduleError::DepthExceeded { depth, max_depth }) => {
                Err(DispatchError::DepthExceeded { depth, max_depth })
            }
        }
    }

    /// Promote queued streams into free run slots (`schedule_ready`, highest
    /// priority first), appending one `stream_state(Running)` per promotion and
    /// returning the promoted ids. Called by `terminate` whenever a run slot
    /// frees, so a stream queued behind a full run budget cannot starve. The
    /// boot/quiescence driver call site is W27's.
    pub fn promote_ready<H: Host>(&mut self, host: &mut H) -> Result<Vec<String>, DispatchError> {
        let plan = match schedule_ready(&self.views(), &self.caps, 0) {
            Ok(plan) => plan,
            // An over-cap backlog (reachable only after recovering a crash that
            // left running + queued above one cap) promotes nothing this pass;
            // the admission path still refuses new streams.
            Err(ScheduleError::QueueFull { .. }) => return Ok(Vec::new()),
            Err(ScheduleError::DepthExceeded { .. }) => return Ok(Vec::new()),
        };
        let mut promoted = Vec::new();
        for i in 0..plan.n_admitted {
            let idx = plan.admitted[i] as usize;
            let Some(record) = self.streams.get(idx) else {
                continue;
            };
            if record.state != StreamState::Queued {
                continue;
            }
            let id = record.id.clone();
            let parent = record.parent.clone();
            host.append(EventKind::StreamState(StreamStateEvent {
                stream: id.clone(),
                state: StreamState::Running,
                parent,
                session: self.session.clone(),
            }))?;
            self.streams[idx].state = StreamState::Running;
            promoted.push(id);
        }
        Ok(promoted)
    }

    /// The stream table as integer views for the pure scheduler.
    pub fn views(&self) -> Vec<StreamView> {
        self.streams
            .iter()
            .enumerate()
            .map(|(i, s)| StreamView {
                id: i as u64,
                priority: priority_of(s.kind, s.steered),
                state: s.state,
                ready_at_us: 0,
            })
            .collect()
    }

    /// Dispatch a child through the single seam and return its receipt at once.
    ///
    /// Event order on the wire: the seam's `tool_call_requested` /
    /// `tool_result_appended` (the spawn receipt), then `stream_dispatch` and
    /// the initial `stream_state`. The child's completion is *not* awaited
    /// (`docs/ARCHITECTURE.md` §11).
    pub fn task_start<H: Host>(
        &mut self,
        host: &mut H,
        spec: &DispatchSpec,
        turn: u64,
    ) -> Result<DispatchReceipt, DispatchError> {
        let id = spec.stream_id();
        // One lifecycle per content-addressed id. A terminal id is refused too:
        // re-admitting it would leave two records under one id, make `task_status`
        // report the stale record, and fold the log to two contradictory states.
        if self.streams.iter().any(|s| s.id == id) {
            return Err(DispatchError::Duplicate(id));
        }
        let state = self.admit(spec.kind, 1)?;

        // The one dispatch path: a `spawn` tool call through the seam
        // (validate → policy → sandbox → execute → record). No second path.
        let tool_call_id = format!("call_{id}");
        let call = ToolCall {
            call_id: tool_call_id.clone(),
            name: "spawn".into(),
            args: serde_json::json!({ "task": spec.prompt }),
        };
        let result = crate::model_loop::dispatch_call(host, &call, turn)?;
        if !result.ok {
            return Err(DispatchError::Denied(
                result.error.unwrap_or_else(|| "spawn refused".into()),
            ));
        }

        let parent = self.session.clone();
        // The child's OWN session id, named by the one rule the seam used for
        // the spawn call above (`args = {"task": spec.prompt}`), so the event
        // carries the session a steer or a cancel must be addressed to — not
        // `parent`, which is the dispatching session (W33/R2).
        let child_session = crate::tools::subagent::child_session_id(&spec.prompt);
        // T0: a descendant dispatch extends the task window (the `mono_us` is
        // unused by this arm; `0` here is a placeholder, not a measurement).
        let _ = self
            .tracker
            .observe(TaskEvent::StreamDispatched { turn, mono_us: 0 });
        host.append(EventKind::StreamDispatch(Box::new(StreamDispatch {
            stream: id.clone(),
            kind: spec.kind,
            parent: parent.clone(),
            session: self.session.clone(),
            child_session: Some(child_session),
            prompt: spec.prompt.clone(),
            model: spec.model.clone(),
            tools: spec.tools.clone(),
            budget: spec.budget,
            expect_us: spec.expect_us,
            worktree: spec.worktree.clone(),
        })))?;
        host.append(EventKind::StreamState(StreamStateEvent {
            stream: id.clone(),
            state,
            parent: parent.clone(),
            session: self.session.clone(),
        }))?;

        self.streams.push(StreamRecord {
            id: id.clone(),
            kind: spec.kind,
            state,
            parent,
            session: self.session.clone(),
            steered: false,
            expect_us: spec.expect_us,
            output: None,
            error: None,
        });
        Ok(DispatchReceipt {
            stream_id: id,
            state,
            tool_call_id,
            receipt: result.output,
        })
    }

    /// Settle a stream once (`Done`/`Failed`): the single terminal result every
    /// stream MUST have. A second settlement is a typed refusal, so cancellation
    /// and normal completion cannot both terminate the same stream (T3).
    pub fn settle_stream<H: Host>(
        &mut self,
        host: &mut H,
        id: &str,
        ok: bool,
        output: &str,
        error: Option<&str>,
    ) -> Result<(), DispatchError> {
        let terminal = if ok {
            StreamState::Done
        } else {
            StreamState::Failed
        };
        self.terminate(host, id, terminal, ok, output, error)
    }

    /// Accept-then-settle a cancellation: append the typed `stream_cancel`
    /// acceptance, then emit the stream's single terminal state/result through
    /// `terminate` (which drains any mid-flight child tool call — never-orphan
    /// across cancel). Cancelling a terminal stream is refused so a stream can
    /// never have two terminal events (`docs/ARCHITECTURE.md` §11).
    pub fn cancel_stream<H: Host>(
        &mut self,
        host: &mut H,
        id: &str,
        reason: &str,
    ) -> Result<StreamState, DispatchError> {
        let Some(idx) = self.streams.iter().position(|s| s.id == id) else {
            return Err(DispatchError::UnknownStream(id.to_string()));
        };
        if self.streams[idx].state.is_terminal() {
            return Err(DispatchError::UnknownStream(id.to_string()));
        }
        let parent = self.streams[idx].parent.clone();
        host.append(EventKind::StreamCancel(crate::types::StreamCancelEvent {
            stream: id.to_string(),
            reason: reason.to_string(),
            parent: parent.clone(),
            session: self.session.clone(),
        }))?;
        // The single drain site is `terminate`; cancel only records acceptance.
        self.terminate(host, id, StreamState::Cancelled, false, "", Some(reason))?;
        Ok(StreamState::Cancelled)
    }

    /// Record a child stream's in-flight tool call (the request half of
    /// never-orphan). Cancellation settles it with exactly one result.
    pub fn child_request<H: Host>(
        &mut self,
        host: &mut H,
        stream_id: &str,
        call: ToolCall,
        turn: u64,
    ) -> Result<(), DispatchError> {
        let Some(record) = self.streams.iter().find(|s| s.id == stream_id) else {
            return Err(DispatchError::UnknownStream(stream_id.to_string()));
        };
        if record.state.is_terminal() {
            return Err(DispatchError::UnknownStream(stream_id.to_string()));
        }
        host.append(EventKind::ToolCallRequested(
            crate::types::ToolCallRequested {
                turn,
                call_id: call.call_id.clone(),
                name: call.name.clone(),
                args: call.args.clone(),
            },
        ))?;
        self.pending_calls.push((stream_id.to_string(), call, turn));
        Ok(())
    }

    fn terminate<H: Host>(
        &mut self,
        host: &mut H,
        id: &str,
        terminal: StreamState,
        ok: bool,
        output: &str,
        error: Option<&str>,
    ) -> Result<(), DispatchError> {
        let Some(idx) = self.streams.iter().position(|s| s.id == id) else {
            return Err(DispatchError::UnknownStream(id.to_string()));
        };
        if self.streams[idx].state.is_terminal() {
            return Err(DispatchError::UnknownStream(id.to_string()));
        }
        // Never-orphan for EVERY terminal transition, not only cancel: a child
        // tool call still on the wire when the stream completes (or is
        // cancelled) MUST receive exactly one canonical result. This is the
        // single drain site, so the settle happens exactly once.
        let pending: Vec<(ToolCall, u64)> = self
            .pending_calls
            .iter()
            .filter(|(sid, _, _)| sid == id)
            .map(|(_, call, turn)| (call.clone(), *turn))
            .collect();
        for (call, turn) in &pending {
            seam::settle_requested_cancelled(host, call, *turn)?;
        }
        self.pending_calls.retain(|(sid, _, _)| sid != id);
        let parent = self.streams[idx].parent.clone();
        host.append(EventKind::StreamState(StreamStateEvent {
            stream: id.to_string(),
            state: terminal,
            parent: parent.clone(),
            session: self.session.clone(),
        }))?;
        let result = host.append(EventKind::StreamResult(StreamResultEvent {
            stream: id.to_string(),
            ok,
            output: output.to_string(),
            error: error.map(str::to_string),
            parent,
            session: self.session.clone(),
        }))?;
        // T0: the descendant terminal is the task's close candidate.
        let (mono_us, wall_unix_ms) = result
            .triad()
            .map(|t| (t.mono_us, t.wall_unix_ms))
            .unwrap_or((0, 0));
        let _ = self.tracker.observe(TaskEvent::StreamTerminal {
            mono_us,
            wall_unix_ms,
        });
        self.streams[idx].state = terminal;
        self.streams[idx].output = Some(output.to_string());
        self.streams[idx].error = error.map(str::to_string);
        // A run slot just freed: promote the highest-priority queued stream so
        // a stream admitted while the budget was full still runs.
        self.promote_ready(host)?;
        Ok(())
    }

    // ── T5: the harvest tools ──────────────────────────────────────────────

    /// `task_status`: the stream's lifecycle state, or `None` for an unknown id.
    pub fn task_status(&self, id: &str) -> Option<StreamStatus> {
        self.stream(id).map(|s| StreamStatus {
            id: s.id.clone(),
            state: s.state,
        })
    }

    /// `task_result`: the terminal result if the stream is terminal, else
    /// `None` (a non-terminal stream has no result yet — unknown, not empty).
    pub fn task_result(&self, id: &str) -> Option<StreamResultView> {
        let s = self.stream(id)?;
        if !s.state.is_terminal() {
            return None;
        }
        Some(StreamResultView {
            id: s.id.clone(),
            state: s.state,
            ok: s.state == StreamState::Done,
            output: s.output.clone().unwrap_or_default(),
            error: s.error.clone(),
        })
    }

    /// The non-terminal stream ids, in table order (the `behind` list of D8).
    pub fn outstanding(&self) -> Vec<String> {
        self.streams
            .iter()
            .filter(|s| !s.state.is_terminal())
            .map(|s| s.id.clone())
            .collect()
    }

    /// `task_wait(timeout)`: the ONLY blocking primitive. It is timeout-capped,
    /// interruptible by a pending main-stream input, and charged to the parent's
    /// deadline (`docs/EVOLVER.md` D8): the granted slice is the minimum of the
    /// timeout, the parent's remaining pre-registered wait allowance, and the
    /// time the clock can reach before `StreamBudget.deadline_mono_us`. A wait
    /// at or past the deadline is refused and books nothing.
    ///
    /// The engine returns *now*: it grants a bounded slice and books exactly
    /// that slice against the deadline; the caller (W27's driver) does the
    /// parking. Booking is therefore always reachable by the clock and can
    /// never exceed the deadline — no unspendable time is charged.
    pub fn task_wait<H: Host>(
        &mut self,
        host: &mut H,
        id: &str,
        timeout_us: i64,
        ctx: WaitCtx,
    ) -> Result<WaitOutcome, DispatchError> {
        let status = self
            .task_status(id)
            .ok_or_else(|| DispatchError::UnknownStream(id.to_string()))?;
        // Interruptible: a pending main-stream input returns immediately.
        if ctx.pending_input {
            return Ok(WaitOutcome::Interrupted { status });
        }
        // Already terminal: no block at all.
        if status.state.is_terminal() {
            return Ok(WaitOutcome::Ready { status });
        }
        // Pre-registered fraction of the parent's turn budget for waits. Beyond
        // it the wait returns immediately with the current status.
        let allowance_us = ctx
            .budget
            .turn_budget_us
            .saturating_mul(MAX_WAIT_FRACTION_PERCENT as i64)
            / 100;
        let remaining = allowance_us.saturating_sub(ctx.waited_before_us);
        // Book only time the clock can reach: a wait MUST NOT charge past the
        // parent's deadline (`StreamBudget.deadline_mono_us`).
        let deadline_remaining = ctx.budget.deadline_mono_us.saturating_sub(ctx.now_us);
        let wait_us = timeout_us.min(remaining).min(deadline_remaining);
        if wait_us <= 0 {
            return Ok(WaitOutcome::Refused {
                status,
                waited_us: 0,
                allowance_us,
            });
        }
        // Charge the wait to the deadline: a visible `stream_wait` event.
        let behind = self.outstanding();
        host.append(EventKind::StreamWait(StreamWaitEvent {
            behind,
            waited_us: wait_us,
            parent: self.session.clone(),
            session: self.session.clone(),
        }))?;
        let status = self
            .task_status(id)
            .ok_or_else(|| DispatchError::UnknownStream(id.to_string()))?;
        if status.state.is_terminal() {
            Ok(WaitOutcome::Ready { status })
        } else {
            Ok(WaitOutcome::TimedOut {
                status,
                waited_us: wait_us,
            })
        }
    }

    /// Ingest one `TurnInput::ChildEvent` at a step boundary: settle a terminal
    /// child, classify the notification, and coalesce a digest. This is the
    /// path by which child results reach the main loop — never an await.
    pub fn child_event<H: Host>(
        &mut self,
        host: &mut H,
        stream: &str,
        payload: &serde_json::Value,
        now_us: i64,
        step_boundary: bool,
    ) -> Result<ChildOutcome, DispatchError> {
        let kind = ChildEventKind::from_wire(
            payload
                .get("kind")
                .and_then(|v| v.as_str())
                .unwrap_or("unknown"),
        );
        let ctx = NotifyCtx {
            budget_breached: payload
                .get("budget_breached")
                .and_then(|v| v.as_bool())
                .unwrap_or(false),
        };
        let class = classify_notification(kind, ctx);
        match kind {
            ChildEventKind::Done => {
                let output = payload
                    .get("output")
                    .and_then(|v| v.as_str())
                    .unwrap_or_default();
                self.settle_stream(host, stream, true, output, None)?;
            }
            ChildEventKind::Fail => {
                let output = payload
                    .get("output")
                    .and_then(|v| v.as_str())
                    .unwrap_or_default();
                let error = payload
                    .get("error")
                    .and_then(|v| v.as_str())
                    .unwrap_or("child failed");
                self.settle_stream(host, stream, false, output, Some(error))?;
            }
            _ => {}
        }
        let mut digest_event = None;
        if class == crate::types::NotificationClass::Digest {
            let emitted = if step_boundary {
                self.digest.record_at_boundary(class, now_us)
            } else {
                self.digest.record(class, now_us)
            };
            if let Some(d) = emitted {
                let event = DigestEvent {
                    parent: self.session.clone(),
                    session: self.session.clone(),
                    class: crate::types::NotificationClass::Digest,
                    count: d.count,
                    first_mono_us: d.first_us,
                    last_mono_us: d.last_us,
                };
                host.append(EventKind::Digest(event.clone()))?;
                digest_event = Some(event);
            }
        }
        Ok(ChildOutcome {
            class,
            digest: digest_event,
        })
    }

    // ── T6: lifecycle, recovery and the W24 task-close obligation ───────────

    /// Feed the W24 task fold one abstract event. The harness (W27) maps its
    /// concrete turn/stream events onto these; W26 only guarantees the fold is
    /// driven and flushed.
    pub fn observe_task(&mut self, event: TaskEvent) -> Vec<TaskBoundary> {
        self.tracker.observe(event)
    }

    /// The W24 interface obligation: at stream/session quiescence, flush the
    /// deferred task close so the last task of a session does not stay open
    /// (`docs/waves/w24-closure.md` addendum; the one-step deferral). Returning
    /// the boundaries lets the loop emit `task_close` with its own identity.
    pub fn finish_task(&mut self) -> Vec<TaskBoundary> {
        self.tracker.finish()
    }

    /// W27 T0: quiescence. Flush the deferred close AND write the
    /// `task_open`/`task_close` pair through the host, exactly once. A second
    /// call is empty (no open task), and a tracker seeded via [`from_log`] over
    /// a log that already carries the close is empty too.
    ///
    /// [`from_log`]: Orchestrator::from_log
    pub fn quiesce<H: Host>(&mut self, host: &mut H) -> Result<Vec<TaskBoundary>, DispatchError> {
        let boundaries = self.tracker.finish();
        tasks::emit_boundaries(host, &boundaries)?;
        Ok(boundaries)
    }

    /// Seed the task fold (and the stream table) from a durable log so a
    /// resumed/forked session does not re-emit a close it already wrote.
    pub fn from_log(session: impl Into<String>, events: &[crate::types::Event]) -> Self {
        let mut orch = Self::new(session);
        orch.tracker = tasks::tracker_from_log(events);
        orch.streams = reconstruct(events);
        orch
    }

    /// The current open task id (for the harness's `task_id` stamping).
    pub fn open_task(&self) -> Option<u64> {
        self.tracker.open_task()
    }

    /// Rebuild the stream table from the log. A stream that was in flight when
    /// the record ends is `Orphaned` — a recovery verdict, not a completion
    /// (`docs/ARCHITECTURE.md` §11).
    pub fn recover(&mut self, events: &[crate::types::Event]) -> Vec<String> {
        self.streams = recover_orphans(events);
        self.pending_calls.clear();
        let orphans: Vec<String> = self
            .streams
            .iter()
            .filter(|s| s.state == StreamState::Orphaned)
            .map(|s| s.id.clone())
            .collect();
        orphans
    }

    /// Requeue every orphaned stream exactly once: append a `stream_state`
    /// (`Queued`) and clear the orphan verdict. A second call is a no-op in
    /// memory, and after the requeue is durable a *fresh* engine over the same
    /// log sees the trailing `Queued` and does not re-orphan it — so a
    /// redelivered recovery across processes cannot double-requeue either.
    pub fn requeue_orphans<H: Host>(&mut self, host: &mut H) -> Result<Vec<String>, DispatchError> {
        let orphans: Vec<String> = self
            .streams
            .iter()
            .filter(|s| s.state == StreamState::Orphaned)
            .map(|s| s.id.clone())
            .collect();
        for id in &orphans {
            let Some(idx) = self.streams.iter().position(|s| s.id == *id) else {
                continue;
            };
            let parent = self.streams[idx].parent.clone();
            host.append(EventKind::StreamState(StreamStateEvent {
                stream: id.clone(),
                state: StreamState::Queued,
                parent,
                session: self.session.clone(),
            }))?;
            self.streams[idx].state = StreamState::Queued;
        }
        Ok(orphans)
    }
}

/// Reconstruct stream records from a log without a recovery verdict (used by
/// fork: a child running in the parent stays derived state, not an orphan).
pub fn reconstruct(events: &[crate::types::Event]) -> Vec<StreamRecord> {
    let mut out: Vec<StreamRecord> = Vec::new();
    for e in events {
        match &e.kind {
            EventKind::StreamDispatch(d) => {
                out.push(StreamRecord {
                    id: d.stream.clone(),
                    kind: d.kind,
                    state: StreamState::Queued,
                    parent: d.parent.clone(),
                    session: d.session.clone(),
                    steered: false,
                    expect_us: d.expect_us,
                    output: None,
                    error: None,
                });
            }
            EventKind::StreamState(s) => {
                if let Some(r) = out.iter_mut().find(|r| r.id == s.stream) {
                    r.state = s.state;
                }
            }
            EventKind::StreamResult(r) => {
                if let Some(x) = out.iter_mut().find(|x| x.id == r.stream) {
                    // A `stream_result` after an explicit terminal `stream_state`
                    // MUST NOT overwrite it: `Cancelled` is ok=false, and folding
                    // it to `Failed` would misreport a cancelled child on resume
                    // and fork. Only an as-yet-non-terminal record is settled by
                    // the result (a result without a preceding state event).
                    if !x.state.is_terminal() {
                        x.state = if r.ok {
                            StreamState::Done
                        } else {
                            StreamState::Failed
                        };
                    }
                    x.output = Some(r.output.clone());
                    x.error = r.error.clone();
                }
            }
            _ => {}
        }
    }
    out
}

/// Reconstruct then mark every non-terminal stream `Orphaned` — the crash
/// recovery verdict (`docs/ARCHITECTURE.md` §11).
///
/// A stream whose last durable state is already `Queued` is left `Queued`: it is
/// pending, and a redelivered recovery over the same log MUST NOT append a
/// second requeue. This is the exactly-once requeue across processes — the
/// log, not in-memory idempotence, is the authority.
pub fn recover_orphans(events: &[crate::types::Event]) -> Vec<StreamRecord> {
    let mut out = reconstruct(events);
    for r in out.iter_mut() {
        if !r.state.is_terminal() && r.state != StreamState::Queued {
            r.state = StreamState::Orphaned;
        }
    }
    out
}

/// `task_status`'s value.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StreamStatus {
    pub id: String,
    pub state: StreamState,
}

/// `task_result`'s value.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StreamResultView {
    pub id: String,
    pub state: StreamState,
    pub ok: bool,
    pub output: String,
    pub error: Option<String>,
}

/// D8 PRE-REGISTRATION (`docs/EVOLVER.md` D8 and its pre-registration checklist
/// row `max_wait_fraction`, due W26): the parent's waits may consume at most
/// this percentage of its turn budget. One named constant for every caller —
/// a caller cannot widen the pre-registered share.
pub const MAX_WAIT_FRACTION_PERCENT: u32 = 10;

/// D8: the parent stream's budget. `task_wait` charges against
/// `deadline_mono_us`; a wait never books time past the parent's deadline.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StreamBudget {
    /// The parent stream's monotonic deadline (µs).
    pub deadline_mono_us: i64,
    /// The parent turn's budget (µs); the pre-registered wait fraction's base.
    pub turn_budget_us: i64,
}

/// Wait accounting context (D8).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WaitCtx {
    /// The parent's budget: the deadline the wait is charged against.
    pub budget: StreamBudget,
    /// The caller's monotonic reading at the wait (µs).
    pub now_us: i64,
    /// Time already booked to the parent's wait allowance (µs).
    pub waited_before_us: i64,
    /// A main-stream user/steer input is pending: return immediately.
    pub pending_input: bool,
}

/// How `task_wait` returned. Every arm returns *now*; none awaits a child. The
/// engine never parks — the caller parks for the granted `waited_us` (W27).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WaitOutcome {
    /// The child was already terminal.
    Ready { status: StreamStatus },
    /// The child is not terminal; park for the deadline-bounded `waited_us`.
    TimedOut {
        status: StreamStatus,
        waited_us: i64,
    },
    /// A pending main-stream input interrupted the wait.
    Interrupted { status: StreamStatus },
    /// The pre-registered wait fraction is exhausted; no time was charged.
    Refused {
        status: StreamStatus,
        waited_us: i64,
        allowance_us: i64,
    },
}

/// The result of ingesting one child event.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChildOutcome {
    pub class: crate::types::NotificationClass,
    pub digest: Option<DigestEvent>,
}

/// G2-T2b: the production route consults the gate.
///
/// These cases live here rather than in `host.rs` (1188 of its 1200-line cap at
/// HEAD) or in `model_loop.rs`, whose test module is a `#[path]`-included file:
/// `engine.rs` is one of the two production call sites and has the budget. They
/// exercise [`crate::model_loop::dispatch_call`], the one route both call sites
/// share, so a re-point of either back to [`crate::seam::dispatch`] reds here.
#[cfg(test)]
mod route_tests {
    use super::*;

    use crate::host::{default_tool_specs, OperatorVerdict, SessionHost};
    use crate::types::{AgentError, ApprovalMode, Event, EventKind, ToolResult, ToolSpec, Toolset};
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicU64, Ordering};

    static N: AtomicU64 = AtomicU64::new(0);

    /// A scratch work dir, removed when the test ends. O(1) in the path length.
    struct Work(PathBuf);
    impl Drop for Work {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn workdir() -> (PathBuf, Work) {
        let n = N.fetch_add(1, Ordering::Relaxed);
        let p = std::env::temp_dir().join(format!("intent-g2t2b1-{}-{n}", std::process::id()));
        std::fs::create_dir_all(&p).unwrap();
        (p.clone(), Work(p))
    }

    /// A `Guarded` [`SessionHost`], so every mutating call is an ask.
    fn guarded(dir: &Path) -> SessionHost {
        // INTENT-W44: a current deployment, so this suite reaches the operator
        // rather than the authority gate.
        let mut host = SessionHost::open(
            &dir.join("events.jsonl"),
            dir,
            "mock/recorded",
            crate::approvals::NamedMode::new(Some(ApprovalMode::Guarded)),
            Toolset::Coding,
            "g2t2b1",
            None,
        )
        .unwrap();
        let (deployment, authority) = crate::host::stub_deployment(7, "engine-route-fixture");
        host.set_deployment(deployment, authority);
        host
    }

    fn write_of(name: &str) -> ToolCall {
        ToolCall {
            call_id: format!("call_{name}"),
            name: "write".into(),
            args: serde_json::json!({"path": name, "content": "x"}),
        }
    }

    /// The wire tags of this session's seam rows; `SessionHost::open` writes two
    /// session-open rows first, which are filtered by name as in `guard_trip.rs`.
    fn tags(host: &SessionHost) -> Vec<&'static str> {
        host.events()
            .iter()
            .map(|e: &Event| e.kind.tag())
            .filter(|tag| !matches!(*tag, "session_started" | "clock_anchor"))
            .collect()
    }

    /// A `Host` that attaches no operator: it does not override
    /// [`crate::types::Host::operator`], so the trait's default `None` applies.
    /// `executed` counts reaches of the raw executor below the seam, so "the call
    /// ran" is observed rather than inferred from the result alone.
    struct Unattached {
        specs: Vec<ToolSpec>,
        log: Vec<Event>,
        executed: usize,
        /// INTENT-W44: kept so `&self` can answer with a reference; see the
        /// `Host` impl below.
        authority: Option<crate::host::DeploymentAuthority>,
    }

    impl Unattached {
        fn new() -> Self {
            Self {
                specs: default_tool_specs(Toolset::Coding),
                log: Vec::new(),
                executed: 0,
                authority: Some(crate::host::stub_deployment(7, "engine-route-fixture").1),
            }
        }

        fn tags(&self) -> Vec<&'static str> {
            self.log.iter().map(|e| e.kind.tag()).collect()
        }

        fn denials(&self) -> Vec<String> {
            self.log
                .iter()
                .filter_map(|e| match &e.kind {
                    EventKind::ApprovalDenied(d) => Some(d.reason.clone()),
                    _ => None,
                })
                .collect()
        }
    }

    impl Host for Unattached {
        fn approval_mode(&self) -> ApprovalMode {
            ApprovalMode::Guarded
        }

        fn toolset(&self) -> Toolset {
            Toolset::Coding
        }

        fn tool_specs(&self) -> &[ToolSpec] {
            &self.specs
        }

        fn cancelled(&self) -> bool {
            false
        }

        fn append(&mut self, kind: EventKind) -> Result<Event, AgentError> {
            let event = Event::new(self.log.len() as u64, kind);
            self.log.push(event.clone());
            Ok(event)
        }

        fn execute(&mut self, call: &ToolCall) -> ToolResult {
            self.executed += 1;
            ToolResult {
                call_id: call.call_id.clone(),
                ok: true,
                output: "executed".into(),
                error: None,
            }
        }

        /// INTENT-W44: this host attaches no operator, and that is what the suite
        /// tests. It still names a current deployment, so the call reaches the
        /// operator attachment and is denied THERE — a denial for want of
        /// authority would test neither.
        fn current_deployment(&self) -> Option<crate::host::CurrentDeployment> {
            Some(crate::host::stub_deployment(7, "engine-route-fixture").0)
        }

        fn deployment_authority(&self) -> Option<&crate::host::DeploymentAuthority> {
            self.authority.as_ref()
        }
    }

    fn spec(prompt: &str) -> DispatchSpec {
        DispatchSpec {
            kind: crate::types::StreamKind::Subagent,
            prompt: prompt.into(),
            model: "mock/recorded".into(),
            tools: vec![],
            budget: None,
            expect_us: Some(5_000),
            worktree: None,
        }
    }

    /// The attached half. The production route asks the attached operator and,
    /// on `Allow`, the guarded write runs. The `guard_trip` row is the proof it
    /// was ASKED rather than waved through by an ungated path.
    #[test]
    fn an_asked_call_in_a_production_turn_asks_the_attached_operator() {
        let (dir, _w) = workdir();
        let mut host = guarded(&dir);
        host.submit_verdict(OperatorVerdict::Allow {
            target: "write greeting.txt".into(),
        });

        let result =
            crate::model_loop::dispatch_call(&mut host, &write_of("greeting.txt"), 3).unwrap();

        assert!(
            result.ok,
            "the allowed guarded call ran: {:?}",
            result.error
        );
        assert!(
            dir.join("greeting.txt").is_file(),
            "the allowed write touched the work dir"
        );
        assert_eq!(
            tags(&host),
            vec!["tool_call_requested", "guard_trip", "tool_result_appended"],
            "the guarded call was ASKED and executed, with no denial"
        );
        assert_eq!(host.pending_verdicts(), 0, "the verdict was consumed");
    }

    /// The unattached half. A host that attaches no operator keeps the
    /// fail-closed route: the same guarded write is denied and the executor
    /// below the seam is never reached.
    #[test]
    fn a_host_without_an_attached_operator_keeps_the_fail_closed_route() {
        let mut host = Unattached::new();
        assert!(
            Host::operator(&host).is_none(),
            "the default attachment is None"
        );

        let result = crate::model_loop::dispatch_call(
            &mut host,
            &ToolCall {
                call_id: "call_w".into(),
                name: "write".into(),
                args: serde_json::json!({"path": "secret.txt", "content": "x"}),
            },
            7,
        )
        .unwrap();

        assert!(!result.ok, "an unattached host cannot allow an asked call");
        assert_eq!(
            host.executed, 0,
            "the raw executor below the seam was never reached"
        );
        assert_eq!(
            host.tags(),
            vec![
                "tool_call_requested",
                "guard_trip",
                "approval_denied",
                "tool_result_appended"
            ]
        );
        let reasons = host.denials();
        assert_eq!(reasons.len(), 1, "{reasons:?}");
        assert!(
            reasons[0].contains("no approver is connected"),
            "{reasons:?}"
        );
    }

    /// The second production call site, in this file, is gated too: `spawn` is
    /// mutating, so `task_start` asks, and an attached operator's `Allow` is what
    /// admits the stream. `target_of("spawn", ..)` is `spawn` — the call carries a
    /// `task` prompt, not a `path`/`command` subject.
    #[test]
    fn the_engine_spawn_route_asks_the_attached_operator() {
        let (dir, _w) = workdir();
        let mut host = guarded(&dir);
        host.submit_verdict(OperatorVerdict::Allow {
            target: "spawn".into(),
        });
        let mut orch = Orchestrator::new("parent");

        let receipt = orch
            .task_start(&mut host, &spec("summarize the repository"), 0)
            .expect("an allowed spawn is admitted");

        assert_eq!(receipt.state, crate::types::StreamState::Running);
        assert!(
            tags(&host).contains(&"guard_trip"),
            "the spawn was ASKED before it ran: {:?}",
            tags(&host)
        );
        assert_eq!(host.pending_verdicts(), 0, "the verdict was consumed");
    }

    /// The same engine call site with no operator attached refuses the spawn and
    /// admits no stream — so `task_start` is not merely reaching the gate, it is
    /// honouring the answer only when one is attached.
    #[test]
    fn the_engine_spawn_route_refuses_without_an_attached_operator() {
        let mut host = Unattached::new();
        let mut orch = Orchestrator::new("parent");

        let refused = orch.task_start(&mut host, &spec("summarize the repository"), 0);

        assert!(
            matches!(refused, Err(DispatchError::Denied(_))),
            "an unattached host refuses the spawn: {refused:?}"
        );
        assert_eq!(
            host.executed, 0,
            "the raw executor below the seam was never reached"
        );
        assert!(orch.streams.is_empty(), "no stream was admitted");
    }
}
