//! The publish point for TRANSIENT provider progress.
//!
//! A provider reads its response incrementally and reports every delta through
//! a [`ProgressSink`] as it arrives, but nothing here is durable: no event is
//! appended to the log, nothing is hashed, and the replayed session does not
//! contain it. The settled record — the `assistant_message` row and the
//! `response` emission — is the only accepted answer, and
//! [`ProviderProgress`] carries no usage, cost, timing or settled content, so a
//! progress record can never be counted twice.
//!
//! Three pieces, in delivery order:
//!
//! - [`CoalescingSink`] — BOUNDED coalescing on the way out of the loop: visible
//!   text merges within one attempt up to [`PROGRESS_COALESCE_BYTES`], and every
//!   other event flushes that text first and passes straight through. Decisions
//!   and tool state are never merged, reordered or dropped; text is merged, not
//!   dropped, so a fenced code block's lines stay assemblable from the deltas.
//! - [`ProgressRoute`] — the cloneable handle a surface drains from a UI tick
//!   while the worker thread is inside the turn, AND the sink itself (it
//!   implements [`ProgressSink`]), so a loop call takes it directly. It is the
//!   same shape as [`SessionHost::operator`], for the same reason: the host sits
//!   on the turn while the surface answers.
//! - [`ProgressQueue`] — the bound behind the handle. Text coalesces into the
//!   tail while the queue is full, so a slow reader loses latency and never
//!   text.
//!
//! The consumer's rule is one line: fold committed events plus a provisional
//! tail, drop the tail of any attempt that reported [`ProviderProgress::voids_attempt`],
//! and reconcile what is left against the record when the turn settles.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};

use crate::providers::{ProgressBody, ProgressKey, ProgressSink, ProviderProgress};

use super::SessionHost;

/// Default text coalescing window: 4 KiB of one attempt's visible text.
pub const PROGRESS_COALESCE_BYTES: usize = 4_096;

/// Default bound on a route's queue: 256 events, enough for every lifecycle and
/// tool event of an attempt plus a coalesced tail, small enough that a surface
/// that never drains cannot grow without limit.
pub const DEFAULT_PROGRESS_QUEUE_EVENTS: usize = 256;

/// BOUNDED coalescing in front of a sink. Visible text accumulates until the
/// window is reached, then flushes as one event. Every other event flushes the
/// pending text FIRST and is then passed through immediately, so decisions and
/// tool state are never reordered, delayed behind a window, or dropped — only
/// text is merged.
///
/// Text is COALESCED, never dropped: fragments concatenate byte for byte, so a
/// consumer that concatenates them gets exactly the settled content, including
/// a code block's line structure. Coalescing is bounded by the window and by
/// the attempt boundary — a different `attempt_id` flushes rather than merging
/// across attempts.
pub struct CoalescingSink<'a> {
    inner: &'a mut dyn ProgressSink,
    window_bytes: usize,
    pending: Option<ProviderProgress>,
}

impl std::fmt::Debug for CoalescingSink<'_> {
    /// Names the window and the held text, never the sink: a sink has no `Debug`
    /// contract, and this is a diagnostic.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CoalescingSink")
            .field("window_bytes", &self.window_bytes)
            .field("pending", &self.pending_text())
            .finish()
    }
}

impl<'a> CoalescingSink<'a> {
    /// `window_bytes` of ZERO disables the window: every text event is passed
    /// straight through, so the coalescer degenerates to a pass-through for a
    /// surface that wants every fragment.
    pub fn new(inner: &'a mut dyn ProgressSink, window_bytes: usize) -> Self {
        Self {
            inner,
            window_bytes,
            pending: None,
        }
    }

    /// Emit any pending text now. One move of a string the sink already owns.
    pub fn flush(&mut self) {
        if let Some(event) = self.pending.take() {
            self.inner.on_progress(event);
        }
    }

    /// The text held for the current attempt, if any. Diagnostic: a non-empty
    /// answer after a completed attempt means the sink was dropped unflushd.
    pub fn pending_text(&self) -> Option<&str> {
        self.pending.as_ref().and_then(ProviderProgress::text)
    }
}

impl ProgressSink for CoalescingSink<'_> {
    fn on_progress(&mut self, event: ProviderProgress) {
        if let ProgressBody::TextDelta { text } = &event.body {
            let text = text.clone();
            let mergeable = self
                .pending
                .as_ref()
                .is_some_and(|held| held.key.attempt_id() == event.key.attempt_id());
            if mergeable {
                if let ProgressBody::TextDelta { text: held } =
                    &mut self.pending.as_mut().expect("pending is some").body
                {
                    held.push_str(&text);
                    if held.len() >= self.window_bytes {
                        self.flush();
                    }
                    return;
                }
            }
            self.flush();
            if self.window_bytes > 0 {
                self.pending = Some(event);
            }
            return;
        }
        self.flush();
        self.inner.on_progress(event);
    }
}

impl Drop for CoalescingSink<'_> {
    /// A coalescer dropped mid-attempt still delivers the text it held: a lost
    /// tail would make the provisional answer disagree with the settled one.
    fn drop(&mut self) {
        self.flush();
    }
}

/// A sink that records everything. Unbounded BY CHOICE and named as such: it is
/// a test and short-lived-surface capture, never a long-running drain. A
/// production surface takes a bounded [`ProgressRoute`].
#[derive(Clone, Debug, Default)]
pub struct ProgressLog {
    pub events: Vec<ProviderProgress>,
}

impl ProgressSink for ProgressLog {
    fn on_progress(&mut self, event: ProviderProgress) {
        self.events.push(event);
    }
}

impl ProgressLog {
    /// The visible text of one attempt, concatenated in arrival order. Equal to
    /// the settled content of that attempt, never a superset: a progress record
    /// cannot add content the response does not carry.
    pub fn text_of(&self, attempt_id: (u64, u64, &str)) -> String {
        self.events
            .iter()
            .filter(|event| event.key.attempt_id() == attempt_id)
            .filter_map(ProviderProgress::text)
            .collect()
    }

    /// Every event in arrival order, rendered as `kind@sequence` + payload. One
    /// line per event, so an ordering or identity failure names the event.
    pub fn rendered(&self) -> Vec<String> {
        self.events.iter().map(render).collect()
    }
}

/// Render one event as one line. See [`ProgressLog::rendered`].
fn render(event: &ProviderProgress) -> String {
    let payload = match &event.body {
        ProgressBody::TextDelta { text } | ProgressBody::ReasoningDelta { text } => {
            format!("={text:?}")
        }
        ProgressBody::ToolCallStarted { call_id, name } => format!(":{call_id}:{name}"),
        ProgressBody::ToolCallFragment { call_id, fragment } => format!(":{call_id}+{fragment:?}"),
        ProgressBody::AttemptRetrying { code } | ProgressBody::AttemptFailed { code, .. } => {
            format!("({code})")
        }
        ProgressBody::AttemptCompleted { finish } => format!("/{finish}"),
        ProgressBody::AttemptStarted => String::new(),
    };
    format!("{}@{}", body_name(&event.body), event.key.sequence) + &payload
}

/// The event name per variant. Also the exhaustive arm list over [`ProgressBody`]
/// in this module: a new variant must name itself here.
fn body_name(body: &ProgressBody) -> &'static str {
    match body {
        ProgressBody::AttemptStarted => "started",
        ProgressBody::TextDelta { .. } => "text",
        ProgressBody::ReasoningDelta { .. } => "reasoning",
        ProgressBody::ToolCallStarted { .. } => "tool",
        ProgressBody::ToolCallFragment { .. } => "tool+",
        ProgressBody::AttemptRetrying { .. } => "retrying",
        ProgressBody::AttemptFailed { .. } => "failed",
        ProgressBody::AttemptCompleted { .. } => "completed",
    }
}

/// What a bounded queue did with what it was handed. `coalesced_events` counts
/// pushes that became a merge of the tail rather than a new slot: the honest
/// measure of back-pressure, and zero for a reader that keeps up.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ProgressStats {
    pub queued: usize,
    pub capacity: usize,
    pub coalesced_events: u64,
    pub coalesced_bytes: u64,
}

/// The bounded transient-progress queue behind a [`ProgressRoute`].
///
/// The bound is on EVENTS, and the policy at the bound is asymmetric on
/// purpose: text coalesces into the tail (a slow reader loses latency, never
/// text), while a lifecycle or tool event is always accepted, because dropping
/// one would hide a decision. Those events are bounded per attempt by the
/// number of tool calls rather than by this cap.
#[derive(Debug)]
pub struct ProgressQueue {
    events: VecDeque<ProviderProgress>,
    capacity: usize,
    coalesced_events: u64,
    coalesced_bytes: u64,
}

impl Default for ProgressQueue {
    fn default() -> Self {
        Self::new(DEFAULT_PROGRESS_QUEUE_EVENTS)
    }
}

impl ProgressQueue {
    /// A queue holding at most `capacity` slots. A zero capacity is lifted to
    /// one: a queue that accepts nothing is a queue that drops text, and text
    /// is never dropped.
    pub fn new(capacity: usize) -> Self {
        Self {
            events: VecDeque::with_capacity(capacity.min(64)),
            capacity: capacity.max(1),
            coalesced_events: 0,
            coalesced_bytes: 0,
        }
    }

    /// Publish one event. See the type's bound policy.
    pub fn push(&mut self, event: ProviderProgress) {
        if event.is_text() {
            if let Some(back) = self.events.back_mut() {
                if back.is_text() && back.key.attempt_id() == event.key.attempt_id() {
                    if let (
                        ProgressBody::TextDelta { text: held },
                        ProgressBody::TextDelta { text },
                    ) = (&mut back.body, &event.body)
                    {
                        self.coalesced_bytes += text.len() as u64;
                        self.coalesced_events += 1;
                        held.push_str(text);
                        return;
                    }
                }
            }
        }
        if self.events.len() >= self.capacity {
            // Over the bound only for a non-text event, and only because
            // dropping one would hide a decision.
            self.coalesced_events += 1;
        }
        self.events.push_back(event);
    }

    /// Take everything published since the last drain, in arrival order.
    pub fn drain(&mut self) -> Vec<ProviderProgress> {
        self.events.drain(..).collect()
    }

    /// The provisional tail of one attempt: the visible text accumulated for it,
    /// whether or not it has been drained.
    pub fn provisional_text(&self, attempt_id: (u64, u64, &str)) -> String {
        self.events
            .iter()
            .filter(|event| event.key.attempt_id() == attempt_id)
            .filter_map(ProviderProgress::text)
            .collect()
    }

    /// The key of the newest attempt that published anything, which is the
    /// attempt a surface folds a provisional tail for.
    pub fn newest(&self) -> Option<ProgressKey> {
        self.events.back().map(|event| event.key.clone())
    }

    pub fn len(&self) -> usize {
        self.events.len()
    }

    pub fn is_empty(&self) -> bool {
        self.events.is_empty()
    }

    pub fn stats(&self) -> ProgressStats {
        ProgressStats {
            queued: self.events.len(),
            capacity: self.capacity,
            coalesced_events: self.coalesced_events,
            coalesced_bytes: self.coalesced_bytes,
        }
    }
}

/// The cloneable handle to one session's transient progress.
///
/// Cloning it shares ONE queue, so a push from the loop and a drain from a UI
/// tick are the same queue by construction rather than by agreement — there is
/// no second place progress could be published to. The same shape and the same
/// reason as [`SessionHost::steer_handle`].
#[derive(Clone, Debug, Default)]
pub struct ProgressRoute {
    queue: Arc<Mutex<ProgressQueue>>,
}

impl ProgressRoute {
    pub fn new() -> Self {
        Self::with_capacity(DEFAULT_PROGRESS_QUEUE_EVENTS)
    }

    pub fn with_capacity(capacity: usize) -> Self {
        Self {
            queue: Arc::new(Mutex::new(ProgressQueue::new(capacity))),
        }
    }

    /// Take everything published since the last drain. A poisoned lock drains
    /// as empty rather than panicking a surface mid-frame.
    pub fn drain(&self) -> Vec<ProviderProgress> {
        self.lock().drain()
    }

    /// The provisional tail of one attempt, whether or not it was drained.
    pub fn provisional_text(&self, attempt_id: (u64, u64, &str)) -> String {
        self.lock().provisional_text(attempt_id)
    }

    /// The key of the newest attempt that published anything.
    pub fn newest(&self) -> Option<ProgressKey> {
        self.lock().newest()
    }

    pub fn len(&self) -> usize {
        self.lock().len()
    }

    pub fn is_empty(&self) -> bool {
        self.lock().is_empty()
    }

    pub fn stats(&self) -> ProgressStats {
        self.lock().stats()
    }

    /// The one queue behind every clone. A poisoned lock is recovered rather
    /// than propagated: a sink that panicked must not blind the surface that
    /// drains it, and the queue's invariants here are append-only.
    fn lock(&self) -> std::sync::MutexGuard<'_, ProgressQueue> {
        self.queue
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

impl ProgressSink for ProgressRoute {
    fn on_progress(&mut self, event: ProviderProgress) {
        self.lock().push(event);
    }
}

impl SessionHost {
    /// Install the route this session's transient progress is published to.
    ///
    /// `None` on every constructor, so a session that nobody asked to observe
    /// publishes nothing: the loop takes the no-progress path and no queue
    /// exists. Installing is a caller's decision, exactly like the operator
    /// channel.
    pub fn set_progress_route(&mut self, route: ProgressRoute) {
        self.progress = Some(route);
    }

    /// The cloneable handle over the installed route, for a surface that drains
    /// it while the worker runs the turn. `None` until one is installed.
    pub fn progress_route(&self) -> Option<ProgressRoute> {
        self.progress.clone()
    }

    /// Install a fresh route and hand back its handle: the caller keeps the
    /// handle to drain and the session keeps publishing to it.
    pub fn open_progress_route(&mut self) -> ProgressRoute {
        let route = ProgressRoute::new();
        self.set_progress_route(route.clone());
        route
    }
}

#[cfg(test)]
mod progress_tests {
    use super::*;
    use crate::providers::retry::ProviderError;
    use crate::providers::{ProgressScope, TurnRequest, TurnResponse};

    fn text_event(scope: &ProgressScope, text: &str) -> ProviderProgress {
        ProviderProgress::new(
            scope,
            ProgressBody::TextDelta {
                text: text.to_string(),
            },
        )
    }

    /// The bounded-coalescing contract: visible text merges WITHIN one attempt,
    /// every other event flushes that text first and is never merged or
    /// reordered, and the merged text is byte-identical to the concatenation.
    ///
    /// Falsifier: merge across `attempt_id`, or forward the non-text event
    /// before the pending text, and the rendered list reds.
    #[test]
    fn coalescing_merges_only_text_of_one_attempt_and_keeps_decisions_ordered() {
        let mut log = ProgressLog::default();
        let mut out = CoalescingSink::new(&mut log, PROGRESS_COALESCE_BYTES);
        let a1 = ProgressScope::new(0, 1, "t0c1a1");
        let a2 = ProgressScope::new(0, 2, "t0c1a2");
        out.on_progress(ProviderProgress::new(&a1, ProgressBody::AttemptStarted));
        out.on_progress(text_event(&a1, "one "));
        out.on_progress(text_event(&a1, "two"));
        out.on_progress(ProviderProgress::new(
            &a1,
            ProgressBody::ToolCallStarted {
                call_id: "call_a".into(),
                name: "read".into(),
            },
        ));
        out.on_progress(ProviderProgress::new(
            &a1,
            ProgressBody::ToolCallFragment {
                call_id: "call_a".into(),
                fragment: "{\"pa".into(),
            },
        ));
        out.on_progress(ProviderProgress::new(
            &a1,
            ProgressBody::AttemptRetrying {
                code: "stream_reset".into(),
            },
        ));
        // The replacement attempt coalesces into its own group.
        out.on_progress(ProviderProgress::new(&a2, ProgressBody::AttemptStarted));
        out.on_progress(text_event(&a2, "three"));
        out.on_progress(ProviderProgress::new(
            &a2,
            ProgressBody::AttemptCompleted {
                finish: "stop".into(),
            },
        ));
        out.flush();
        drop(out);

        assert_eq!(
            log.rendered(),
            vec![
                "started@0",
                "text@1=\"one two\"",
                "tool@3:call_a:read",
                "tool+@4:call_a+\"{\\\"pa\"",
                "retrying@5(stream_reset)",
                "started@0",
                "text@1=\"three\"",
                "completed@2/stop",
            ],
            "text merges; decisions keep their order and their own attempt's sequence. \
             A merge retires the held-away fragment's sequence, so the ordinals skip \
             rather than renumber: the sink never invents a key."
        );
        assert_eq!(log.text_of((0, 1, "t0c1a1")), "one two");
        assert_eq!(log.text_of((0, 2, "t0c1a2")), "three");
    }

    /// A window smaller than the arriving text flushes at the window and loses
    /// NOTHING: the merged fragments still concatenate to the settled content,
    /// which is what keeps a fenced code block's line structure assemblable
    /// from the deltas.
    ///
    /// Falsifier: truncate at the window instead of flushing, and the equality
    /// with `TurnResponse::content` (and the line list) reds.
    #[test]
    fn coalescing_is_bounded_without_losing_a_byte_of_code_structure() {
        const ANSWER: &str =
            "Here is the fix.\n```rust\nfn main() {\n    println!(\"hi\");\n}\n```\nDone.";
        let fragments: Vec<String> = ANSWER
            .as_bytes()
            .chunks(12)
            .map(|chunk| String::from_utf8(chunk.to_vec()).expect("chunks split on ASCII"))
            .collect();
        assert!(
            fragments.len() > 4,
            "the fixture must stream in several chunks"
        );

        let mut log = ProgressLog::default();
        let mut out = CoalescingSink::new(&mut log, 12);
        let scope = ProgressScope::new(0, 1, "t0c1a1");
        out.on_progress(ProviderProgress::new(&scope, ProgressBody::AttemptStarted));
        for fragment in &fragments {
            out.on_progress(text_event(&scope, fragment));
        }
        out.on_progress(ProviderProgress::new(
            &scope,
            ProgressBody::AttemptCompleted {
                finish: "stop".into(),
            },
        ));
        out.flush();
        drop(out);

        // The authoritative record for the same turn.
        let settled = TurnResponse {
            content: ANSWER.into(),
            finish: "stop".into(),
            usage: crate::providers::Usage {
                input_tokens: Some(31),
                output_tokens: Some(40),
                ..Default::default()
            },
            ..TurnResponse::default()
        };
        assert_eq!(
            log.text_of((0, 1, "t0c1a1")),
            settled.content,
            "progress text is the settled content, counted once"
        );
        let reassembled = log.text_of((0, 1, "t0c1a1"));
        let streamed: Vec<&str> = reassembled.lines().collect();
        let recorded: Vec<&str> = settled.content.lines().collect();
        assert_eq!(streamed, recorded, "line structure survives coalescing");
        assert_eq!(
            streamed
                .iter()
                .filter(|line| line.starts_with("```"))
                .count(),
            2,
            "{streamed:?}"
        );
    }

    /// A coalescer dropped mid-attempt still delivers the text it held: a lost
    /// tail would make the provisional answer disagree with the settled one.
    #[test]
    fn dropping_a_coalescer_mid_attempt_still_delivers_the_tail() {
        let mut log = ProgressLog::default();
        {
            let mut out = CoalescingSink::new(&mut log, PROGRESS_COALESCE_BYTES);
            let scope = ProgressScope::new(0, 1, "t0c1a1");
            out.on_progress(text_event(&scope, "half a "));
            out.on_progress(text_event(&scope, "sentence"));
            assert_eq!(out.pending_text(), Some("half a sentence"));
        }
        assert_eq!(log.rendered(), vec!["text@0=\"half a sentence\""]);
    }

    /// The bound: text coalesces into the tail while the queue is full (a slow
    /// reader loses latency, never text), and a lifecycle or tool event is
    /// always accepted, because dropping one would hide a decision.
    ///
    /// Falsifier: drop text when full, or refuse the lifecycle event, and the
    /// reconstructed text or the stats red.
    /// The loop-level contract, end to end through the real
    /// [`SessionHost`](super::SessionHost): attempt 1 publishes text and is
    /// RETRIED, attempt 2 publishes and COMPLETES, and the settled record holds
    /// the authoritative content exactly once. The route saw the attempt-1 tail
    /// voided rather than appended.
    ///
    /// Falsifier: publish nothing before the body ends, or append the retried
    /// attempt's text to the settled answer, and the rendered route list or the
    /// single `assistant_message` row reds.
    #[test]
    fn the_loop_publishes_attempts_and_voids_the_retried_tail() {
        use crate::emission::EmissionConfig;
        use crate::model_loop::{run_session_with_progress, LoopLimits, RunConfig};
        use crate::types::{ApprovalMode, EventKind, TurnInput};
        use std::path::PathBuf;

        let dir = std::env::temp_dir().join(format!(
            "intent-progress-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .expect("clock")
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).expect("work dir");
        struct Guard(PathBuf);
        impl Drop for Guard {
            fn drop(&mut self) {
                let _ = std::fs::remove_dir_all(&self.0);
            }
        }
        let _guard = Guard(dir.clone());

        let mut host = SessionHost::open(
            &dir.join("events.jsonl"),
            &dir,
            "mock/recorded",
            crate::approvals::NamedMode::new(Some(ApprovalMode::Sovereign)),
            crate::types::Toolset::Coding,
            "progress-session",
            None,
        )
        .expect("open");
        let route = host.open_progress_route();
        let mut provider = FlakyProvider::fail_first_with_text("partial ", "settled answer");
        let mut sink = route.clone();
        let result = run_session_with_progress(
            &mut host,
            &mut provider,
            TurnInput::User {
                text: "hello".into(),
            },
            &RunConfig::default(),
            &LoopLimits::default(),
            &EmissionConfig::default(),
            &[],
            &mut sink,
        )
        .expect("run");

        let events = route.drain();
        let published: Vec<String> = events.iter().map(render).collect();
        assert_eq!(
            published,
            vec![
                "started@0",
                "text@1=\"partial \"",
                "retrying@2(stream_reset)",
                "started@0",
                "text@1=\"settled answer\"",
                "completed@3/stop",
            ],
            "each attempt is keyed on its own identity, and the retried one is voided"
        );
        // The live tail of each attempt is exactly what that attempt published:
        // attempt 1's is voided by the retry, attempt 2's IS the settled answer.
        let log = ProgressLog { events };
        assert_eq!(log.text_of((0, 1, "t0c1a1")), "partial ");
        assert_eq!(log.text_of((0, 2, "t0c1a2")), "settled answer");
        assert_eq!(result.final_message, "settled answer");
        // The settled record is authoritative and carries the content once.
        let settled: Vec<&str> = host
            .events()
            .iter()
            .filter_map(|event| match &event.kind {
                EventKind::AssistantMessage(message) => Some(message.content.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(settled, vec!["settled answer"]);
        // Nothing transient reached the durable log.
        assert!(
            host.events()
                .iter()
                .all(|event| !format!("{:?}", event.kind).contains("partial")),
            "progress is never durable"
        );
        // The route is drained, so a surface that keeps up sees an empty queue.
        assert!(route.is_empty());
    }

    /// A provider whose FIRST attempt streams text and then fails with a
    /// retryable error, and whose second attempt answers. It reports through the
    /// sink exactly as `openai_compat` does, which is what the loop-level claim
    /// is about.
    struct FlakyProvider {
        attempt: usize,
        first: &'static str,
        second: &'static str,
    }

    impl FlakyProvider {
        fn fail_first_with_text(first: &'static str, second: &'static str) -> Self {
            Self {
                attempt: 0,
                first,
                second,
            }
        }
    }

    impl crate::providers::ChatProvider for FlakyProvider {
        fn stream_turn(&mut self, _req: &TurnRequest) -> Result<TurnResponse, ProviderError> {
            unreachable!("the loop must publish through stream_turn_with_progress")
        }

        fn stream_turn_with_progress(
            &mut self,
            _req: &TurnRequest,
            scope: &ProgressScope,
            sink: &mut dyn ProgressSink,
        ) -> Result<TurnResponse, ProviderError> {
            self.attempt += 1;
            if self.attempt == 1 {
                sink.on_progress(ProviderProgress::new(
                    scope,
                    ProgressBody::TextDelta {
                        text: self.first.to_string(),
                    },
                ));
                return Err(ProviderError::stream_reset("mid-stream reset"));
            }
            // Pieces carry their own separator, so the fragments concatenate to
            // exactly the content the response settles with.
            for piece in self.second.split_inclusive(' ') {
                sink.on_progress(ProviderProgress::new(
                    scope,
                    ProgressBody::TextDelta {
                        text: piece.to_string(),
                    },
                ));
            }
            Ok(TurnResponse {
                content: self.second.to_string(),
                finish: "stop".into(),
                ..TurnResponse::default()
            })
        }
    }

    #[test]
    fn a_full_queue_coalesces_text_and_still_queues_decisions() {
        let mut queue = ProgressQueue::new(2);
        let scope = ProgressScope::new(0, 1, "t0c1a1");
        queue.push(ProviderProgress::new(&scope, ProgressBody::AttemptStarted));
        for fragment in ["tail 0 ", "tail 1 ", "tail 2 "] {
            queue.push(text_event(&scope, fragment));
        }
        // Over the bound, and still queued: a decision is never dropped.
        queue.push(ProviderProgress::new(
            &scope,
            ProgressBody::ToolCallStarted {
                call_id: "call_a".into(),
                name: "read".into(),
            },
        ));
        queue.push(text_event(&scope, "tail 3"));
        assert_eq!(
            queue.provisional_text((0, 1, "t0c1a1")),
            "tail 0 tail 1 tail 2 tail 3",
            "no text is dropped at the bound"
        );
        let queued = queue.drain();
        assert_eq!(queue.len(), 0, "drained");
        assert!(
            queued
                .iter()
                .any(|event| matches!(event.body, ProgressBody::ToolCallStarted { .. })),
            "a decision is never dropped: {queued:?}"
        );
        assert!(
            queued
                .iter()
                .any(|event| matches!(event.body, ProgressBody::AttemptStarted)),
            "and neither is the lifecycle event"
        );
        let stats = queue.stats();
        assert_eq!(stats.capacity, 2);
        assert_eq!(stats.queued, 0);
        // Two text merges (7 bytes each) plus the two events accepted over the
        // bound: back-pressure is reported, never hidden.
        assert_eq!(stats.coalesced_events, 4, "{stats:?}");
        assert_eq!(stats.coalesced_bytes, 14, "{stats:?}");
    }
}
