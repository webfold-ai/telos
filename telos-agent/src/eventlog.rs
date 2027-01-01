//! Versioned JSONL event log (T4). One `Event` per line, `v` explicit, `seq`
//! assigned on append and strictly contiguous. The writer `sync_data`s per line
//! — a durability barrier, not a hand-off — so an append that returned has
//! reached the device before the crash. The reader tolerates exactly one torn
//! trailing line and reports it; anything else is an error.
//!
//! The supported crash model: an append that returned is durable; anything
//! written after the last returned append may be lost. The digest sidecar is
//! written AFTER the line, so a crash between the two leaves the sidecar one
//! append BEHIND — which `classify_chain` reports as `Verified`, never
//! `LostTail`. The sidecar is the only detector of a lost or rewritten tail:
//! `seq` contiguity is blind to a dropped FINAL line.
//!
//! The writer half is here. The read half (replay, the digest chain, the claim
//! pairings, `verify_seq`) is `eventlog_record`, re-exported below so every
//! call site keeps naming `eventlog::...` and no API path changes.

mod dependencies;
pub use dependencies::Observation;
mod memory_wake;
pub use memory_wake::{MemoryChanges, MemoryDependencies, ProjectionCodec};

use std::collections::HashSet;
use std::fs::OpenOptions;
use std::io::Write;
use std::path::{Path, PathBuf};

pub use crate::eventlog_record::{
    acked_claims, chain_path, pending_claims, read_chain, replay, resume, verify_claims,
    verify_seq, ChainHead, ChainStatus, Replay, Resumed, TornLine, CHAIN_SUFFIX,
};
use crate::eventlog_record::{extend, genesis, write_chain};
use crate::types::{
    AgentError, Event, EventKind, GapDetector, InboxClaimed, ResumeEvent, TurnInput,
};
use telos_core::clock::{
    classify_gap, ClockAnchor, ClockObservation, ClockSource, ClockTriad, GapInput, OsClock,
    RunClock,
};

/// Build the `resume` event that opens a resumed run, from the prior record's
/// last sampled triad and this run's first sample (`docs/DIAGNOSTICS.md` §1
/// `resume`; `docs/ARCHITECTURE.md` §10). The classification is the pure
/// `classify_gap`; a missing or negative wall gap refuses (`None`) rather than
/// defaulting to zero.
pub fn resume_event(
    prev_run_id: &str,
    prev: ClockTriad,
    prev_boot_id: &str,
    now: ClockTriad,
    now_boot_id: &str,
    clock_step_in_gap: bool,
) -> Option<ResumeEvent> {
    let same_boot = prev_boot_id == now_boot_id;
    let boot_gap_ms = if same_boot {
        now.boot_us.checked_sub(prev.boot_us).map(|us| us / 1_000)
    } else {
        None
    };
    let wall_gap_ms = now.wall_unix_ms.checked_sub(prev.wall_unix_ms)?;
    if wall_gap_ms < 0 {
        return None;
    }
    let report = classify_gap(&GapInput {
        same_run: false,
        same_boot,
        boot_gap_ms,
        wall_gap_ms,
        clock_step_in_gap,
    });
    Some(ResumeEvent {
        prev_run_id: prev_run_id.to_string(),
        wall_gap_ms: wall_gap_ms as u64,
        active_gap_ms: report.active_gap_ms.map(|v| v as u64),
        suspend_ms: report.suspend_ms.map(|v| v as u64),
        offline_ms: report.offline_ms.map(|v| v as u64),
        idle: report.class.into(),
        detector: if same_boot {
            GapDetector::BootRelative
        } else {
            GapDetector::WallOnly
        },
    })
}

pub struct EventLog {
    path: PathBuf,
    next_seq: u64,
    events: Vec<Event>,
    dependencies: dependencies::Dependencies,
    /// Running digest head for the sidecar written after each append.
    head: String,
    /// Claim ids already written by this writer. Rebuilt from the log on
    /// [`EventLog::open`], so idempotence survives a restart.
    claimed: HashSet<String>,
    /// The clock sampled on every append (`docs/ARCHITECTURE.md` §10). Unknown
    /// timing is impossible once a source is installed; tests install a
    /// [`telos_core::clock::FakeClock`].
    clock: Box<dyn ClockSource>,
    /// The task identity stamped on every event while a task is open (W24).
    /// `None` means no task is open, not task zero.
    current_task: Option<crate::types::TaskId>,
    /// Monotonicity watchdog over the sampled triads; a violation emits
    /// `clock_step` and never reorders the log (`docs/ARCHITECTURE.md` §10).
    run_clock: RunClock,
    /// False until the run's opening `clock_anchor` has been written.
    anchor_written: bool,
}

/// What happened when an input was claimed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ClaimOutcome {
    /// The claim was new; this event was appended and flushed.
    /// Boxed: `Event` carries the additive payloads (the cause field among
    /// them), and the unboxed variant tripped `large_enum_variant` at 232
    /// bytes against the 200 threshold.
    Claimed(Box<Event>),
    /// The same claim id was already durable; nothing was appended. This is
    /// the write-ahead idempotence that makes redelivery safe.
    AlreadyClaimed { claim_id: String },
    /// The input had already been acked (a `TurnStarted` for the same claim
    /// exists): claiming it again would be a double-apply.
    AlreadyAcked { claim_id: String },
}

impl EventLog {
    /// Create (truncate) a log and write nothing yet.
    pub fn create(path: &Path) -> Result<Self, AgentError> {
        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() {
                std::fs::create_dir_all(parent)
                    .map_err(|e| AgentError::Log(format!("create {}: {e}", parent.display())))?;
            }
        }
        std::fs::write(path, b"")
            .map_err(|e| AgentError::Log(format!("truncate {}: {e}", path.display())))?;
        // Reset the chain checkpoint: a fresh log starts at count 0.
        let head = genesis();
        write_chain(
            path,
            &ChainHead {
                count: 0,
                head: head.clone(),
            },
        )?;
        Ok(Self {
            path: path.to_path_buf(),
            next_seq: 0,
            events: Vec::new(),
            dependencies: Default::default(),
            head,
            claimed: HashSet::new(),
            clock: Box::new(OsClock::new()),
            current_task: None,
            run_clock: RunClock::new(),
            anchor_written: false,
        })
    }

    /// Append one event: assigns `seq`, writes the line, flushes, then updates
    /// the digest sidecar. The sidecar update is ordered AFTER the line flush:
    /// a crash leaves the sidecar at most one event behind, so every *acked*
    /// (returned) event is covered by the chain and a lost tail is detectable.
    pub fn append(&mut self, kind: EventKind) -> Result<Event, AgentError> {
        let sample = self.clock.sample();
        // A `clock_anchor` MUST open every run (`docs/ARCHITECTURE.md` §10). It
        // is written lazily on the first append so a clock installed after
        // `create`/`open` is the one that anchors the run.
        if !self.anchor_written {
            self.anchor_written = true;
            let supplied_anchor = matches!(kind, EventKind::ClockAnchor(_));
            if !supplied_anchor {
                let Some(triad) = sample else {
                    return Err(AgentError::Log(
                        "clock unavailable: refusing to open a run without a clock_anchor".into(),
                    ));
                };
                let anchor = ClockAnchor::from_sample(self.clock.as_ref(), triad);
                self.write_at(EventKind::ClockAnchor(anchor), Some(triad))?;
            }
        }
        // Fold the sample through the watchdog; a violation is emitted as
        // `clock_step` in arrival order, never as a silent reorder.
        if let Some(triad) = sample {
            if let ClockObservation::Step(step) = self.run_clock.observe(triad) {
                self.write_at(EventKind::ClockStep(step), Some(triad))?;
            }
        }
        self.write_at(kind, sample)
    }

    /// Write one event line: assign `seq`, flush, then update the digest
    /// sidecar (ordered AFTER the flush so an acked event is always covered).
    fn write_at(
        &mut self,
        kind: EventKind,
        triad: Option<ClockTriad>,
    ) -> Result<Event, AgentError> {
        let event = Event::with_context(self.next_seq, kind, triad, self.current_task);
        let line = serde_json::to_string(&event)
            .map_err(|e| AgentError::Log(format!("serialize event: {e}")))?;
        let mut file = OpenOptions::new()
            .append(true)
            .open(&self.path)
            .map_err(|e| AgentError::Log(format!("open {}: {e}", self.path.display())))?;
        writeln!(file, "{line}").map_err(|e| AgentError::Log(format!("write event: {e}")))?;
        // A durability barrier, not a hand-off: `flush` only moves bytes to the
        // kernel, so a power loss after an acked append could still lose it.
        file.sync_data()
            .map_err(|e| AgentError::Log(format!("sync event: {e}")))?;
        let head = extend(&self.head, line.as_bytes());
        write_chain(
            &self.path,
            &ChainHead {
                count: self.next_seq + 1,
                head: head.clone(),
            },
        )?;
        self.head = head;
        self.next_seq += 1;
        self.dependencies.observe(&event);
        self.events.push(event.clone());
        Ok(event)
    }

    pub fn events(&self) -> &[Event] {
        &self.events
    }

    pub fn len(&self) -> usize {
        self.events.len()
    }

    pub fn is_empty(&self) -> bool {
        self.events.is_empty()
    }

    /// The durable chain checkpoint after the last acked append.
    pub fn chain_head(&self) -> ChainHead {
        ChainHead {
            count: self.next_seq,
            head: self.head.clone(),
        }
    }

    /// Re-open an existing log for appending without truncating it. Rebuilds
    /// the claim set and the digest head from the record, and REFUSES a lost
    /// or diverged tail rather than appending onto a broken record. A legacy
    /// (unchained) log is accepted: the head is recomputed from its lines, so
    /// the next append starts a valid chain.
    pub fn open(path: &Path) -> Result<Self, AgentError> {
        let replayed = replay(path)?;
        replayed.chain.require_verified(path)?;
        verify_claims(&replayed.events)?;
        let claimed: HashSet<String> = replayed
            .events
            .iter()
            .filter_map(|e| match &e.kind {
                EventKind::InboxClaimed(c) => Some(c.claim_id.clone()),
                _ => None,
            })
            .collect();
        let mut log = Self {
            path: path.to_path_buf(),
            next_seq: replayed.events.len() as u64,
            dependencies: dependencies::Dependencies::replay(&replayed.events),
            events: replayed.events,
            head: replayed.head,
            claimed,
            clock: Box::new(OsClock::new()),
            current_task: None,
            run_clock: RunClock::new(),
            anchor_written: false,
        };
        // Seed the watchdog from the prior record's last sampled triad so a
        // resume continues monotonicity instead of restarting it.
        if let Some(last) = log.events.iter().rev().find_map(Event::triad) {
            log.run_clock.observe(last);
            log.clock.align(last);
        }
        Ok(log)
    }

    /// Install the clock source used for every subsequent append. Tests install
    /// a deterministic [`telos_core::clock::FakeClock`]; the host may install a
    /// platform source and align it to the prior record.
    pub fn set_clock(&mut self, clock: Box<dyn ClockSource>) {
        if let Some(last) = self.events.iter().rev().find_map(Event::triad) {
            clock.align(last);
            self.run_clock.observe(last);
        }
        self.clock = clock;
    }

    /// The current clock's triad sample, if the platform can read it. `None` is
    /// unknown, never zero.
    pub fn triad(&self) -> Option<telos_core::clock::ClockTriad> {
        self.clock.sample()
    }

    /// Build the `clock_anchor` payload that MUST open this run, if the clock
    /// can be sampled.
    pub fn anchor(&self) -> Option<ClockAnchor> {
        ClockAnchor::open(self.clock.as_ref())
    }

    /// Set the task identity stamped on subsequent events. The harness sets
    /// `Some(id)` when `task_open` is emitted and `None` after `task_close`;
    /// `None` is "no task open", never task zero.
    pub fn set_task(&mut self, task_id: Option<crate::types::TaskId>) {
        self.current_task = task_id;
    }

    /// The task identity currently stamped on appends.
    pub fn current_task(&self) -> Option<crate::types::TaskId> {
        self.current_task
    }

    /// Claim one inbox delivery BEFORE it is acked. Idempotent by claim id:
    /// redelivering the same `(ordinal, input)` after a crash returns
    /// [`ClaimOutcome::AlreadyClaimed`] and appends nothing; a claim whose ack
    /// already exists returns [`ClaimOutcome::AlreadyAcked`] so re-driving it
    /// can never double-apply. The claim line is flushed before this returns,
    /// so a crash after the claim and before the ack leaves recoverable
    /// pending work.
    pub fn claim(&mut self, ordinal: u64, input: &TurnInput) -> Result<ClaimOutcome, AgentError> {
        let value = serde_json::to_value(input)
            .map_err(|e| AgentError::Log(format!("serialize claim input: {e}")))?;
        let claim_id = telos_core::store::claim_id(ordinal, &value);
        self.claim_with_id(&claim_id, input)
    }

    /// The same write-ahead claim under a **caller-chosen** identity, and the
    /// same idempotence: a redelivery under an id this log already carries
    /// returns [`ClaimOutcome::AlreadyClaimed`] (the claim is still owed) or
    /// [`ClaimOutcome::AlreadyAcked`] (the turn consumed it) and appends
    /// nothing.
    ///
    /// The derived id of [`EventLog::claim`] is a function of the ordinal and
    /// the input, so it can only be replayed by a caller that knows both. A
    /// managed-session contract's `input_id` is the caller's own idempotency
    /// key — the id a redelivery carries — so the claim has to be writable
    /// under an id the caller chose. The row written is the same
    /// [`EventKind::InboxClaimed`] row, the same chain, the same digest: this
    /// is the one claim, not a second one.
    ///
    /// The id is bounded by the caller, not here: an empty id is refused by the
    /// caller that owns the contract, because an id nobody can name is not an
    /// idempotency key.
    pub fn claim_with_id(
        &mut self,
        claim_id: &str,
        input: &TurnInput,
    ) -> Result<ClaimOutcome, AgentError> {
        if self.claimed.contains(claim_id) {
            let pending = pending_claims(&self.events);
            let outcome = if pending.iter().any(|c| c.claim_id == claim_id) {
                ClaimOutcome::AlreadyClaimed {
                    claim_id: claim_id.to_string(),
                }
            } else {
                ClaimOutcome::AlreadyAcked {
                    claim_id: claim_id.to_string(),
                }
            };
            return Ok(outcome);
        }
        let event = self.append(EventKind::InboxClaimed(InboxClaimed {
            claim_id: claim_id.to_string(),
            input: input.clone(),
        }))?;
        self.claimed.insert(claim_id.to_string());
        Ok(ClaimOutcome::Claimed(Box::new(event)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::{SessionStarted, Toolset, TurnStarted, EVENT_SCHEMA_VERSION};

    fn input(text: &str) -> TurnInput {
        TurnInput::User { text: text.into() }
    }

    fn ack(log: &mut EventLog, turn: u64, input: &TurnInput) {
        log.append(EventKind::TurnStarted(TurnStarted {
            turn,
            input: input.clone(),
        }))
        .unwrap();
    }

    struct Guard(std::path::PathBuf);
    impl Drop for Guard {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn dir() -> (std::path::PathBuf, Guard) {
        static COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let n = COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let p = std::env::temp_dir().join(format!("intent-log-{}-{n}", std::process::id()));
        std::fs::create_dir_all(&p).unwrap();
        let guard = Guard(p.clone());
        (p, guard)
    }

    fn started() -> EventKind {
        EventKind::SessionStarted(SessionStarted {
            session_id: "s".into(),
            model: "mock/recorded".into(),
            approval: crate::types::ApprovalMode::Sovereign,
            toolset: Toolset::Coding,
            title: None,
        })
    }

    fn msg(turn: u64, content: &str) -> EventKind {
        EventKind::AssistantMessage(crate::types::AssistantMessage {
            turn,
            content: content.into(),
            reasoning: None,
        })
    }

    #[test]
    fn append_assigns_contiguous_seq_and_round_trips() {
        let (dir, _g) = dir();
        let path = dir.join("events.jsonl");
        let mut log = EventLog::create(&path).unwrap();
        log.append(started()).unwrap();
        log.append(msg(0, "one")).unwrap();
        log.append(msg(0, "two")).unwrap();
        // The run opens with a `clock_anchor` (seq 0), then the three events.
        assert_eq!(log.len(), 4);
        assert_eq!(log.events()[2].seq, 2);

        let replayed = replay(&path).unwrap();
        assert!(replayed.torn.is_none());
        assert_eq!(replayed.events, log.events().to_vec());
    }

    #[test]
    fn torn_trailing_line_is_dropped_and_reported() {
        let (dir, _g) = dir();
        let path = dir.join("events.jsonl");
        let mut log = EventLog::create(&path).unwrap();
        log.append(started()).unwrap();
        // simulate a torn write: half a line, no newline
        let mut text = std::fs::read_to_string(&path).unwrap();
        text.push_str("{\"v\":0,\"seq\":1,\"type\":\"assistant_mess");
        std::fs::write(&path, text).unwrap();

        let replayed = replay(&path).unwrap();
        assert_eq!(replayed.events.len(), 2);
        let torn = replayed.torn.expect("torn reported");
        assert!(torn.reason.contains("partial JSON"), "{torn:?}");
    }

    #[test]
    fn valid_json_without_newline_is_torn() {
        let (dir, _g) = dir();
        let path = dir.join("events.jsonl");
        let mut log = EventLog::create(&path).unwrap();
        log.append(started()).unwrap();
        let event = log.append(msg(0, "x")).unwrap();
        // rewrite the file without the final newline
        let text = std::fs::read_to_string(&path).unwrap();
        std::fs::write(&path, text.trim_end_matches('\n')).unwrap();
        let replayed = replay(&path).unwrap();
        assert_eq!(replayed.events.len(), 2);
        assert_eq!(replayed.torn.expect("torn").line_no, 3);
        let _ = event;
    }

    #[test]
    fn corrupt_line_in_the_middle_is_an_error() {
        let (dir, _g) = dir();
        let path = dir.join("events.jsonl");
        let mut log = EventLog::create(&path).unwrap();
        log.append(started()).unwrap();
        log.append(msg(0, "one")).unwrap();
        log.append(msg(0, "two")).unwrap();
        let lines: Vec<String> = std::fs::read_to_string(&path)
            .unwrap()
            .lines()
            .map(str::to_string)
            .collect();
        let broken = [lines[0].clone(), "not json".into(), lines[2].clone()].join("\n") + "\n";
        std::fs::write(&path, broken).unwrap();
        let err = replay(&path).unwrap_err();
        assert!(err.to_string().contains("middle"), "{err}");
    }

    #[test]
    fn dropped_event_is_detected_by_the_seq_gap() {
        let (dir, _g) = dir();
        let path = dir.join("events.jsonl");
        let mut log = EventLog::create(&path).unwrap();
        log.append(started()).unwrap();
        log.append(msg(0, "one")).unwrap();
        log.append(msg(0, "two")).unwrap();
        log.append(msg(0, "three")).unwrap();
        // drop the second line entirely
        let text = std::fs::read_to_string(&path).unwrap();
        let lines: Vec<&str> = text.lines().collect();
        let dropped = [lines[0], lines[2], lines[3]].join("\n") + "\n";
        std::fs::write(&path, dropped).unwrap();
        let err = replay(&path).unwrap_err();
        assert!(err.to_string().contains("seq gap"), "{err}");
        // and the in-memory list still verifies cleanly
        verify_seq(log.events()).unwrap();
    }

    #[test]
    fn version_mismatch_is_an_error() {
        let (dir, _g) = dir();
        let path = dir.join("events.jsonl");
        let mut log = EventLog::create(&path).unwrap();
        log.append(started()).unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        let first = text.lines().next().unwrap().to_string();
        let bumped = [first.clone(), first.replace("\"v\":1", "\"v\":9")].join("\n") + "\n";
        std::fs::write(&path, bumped).unwrap();
        let err = replay(&path).unwrap_err();
        assert!(err.to_string().contains("schema version"), "{err}");
    }

    /// T1: a v0 log (W01's record) replays under v1 by upgrading the stamp
    /// only; the events themselves are unchanged.
    #[test]
    fn v0_log_replays_under_v1_as_an_upgrade() {
        let (dir, _g) = dir();
        let path = dir.join("events.jsonl");
        // Hand-write two v0 lines, exactly the W01 wire shape.
        let v0 = [
            r#"{"v":0,"seq":0,"type":"session_started","session_id":"s","model":"mock/recorded","approval":"sovereign","toolset":"coding"}"#,
            r#"{"v":0,"seq":1,"type":"assistant_message","turn":0,"content":"hi"}"#,
        ]
        .join("\n")
            + "\n";
        std::fs::write(&path, v0).unwrap();
        assert!(read_chain(&path).is_none(), "legacy log has no sidecar");

        let replayed = replay(&path).unwrap();
        assert_eq!(replayed.chain, ChainStatus::Unchained);
        assert_eq!(replayed.events.len(), 2);
        assert!(
            replayed.events.iter().all(|e| e.v == EVENT_SCHEMA_VERSION),
            "v0 events must be stamped v1"
        );
        assert_eq!(replayed.events[1].kind.tag(), "assistant_message");
    }

    /// The digest chain catches a dropped tail, which `verify_seq` cannot.
    #[test]
    fn dropped_tail_is_detected_by_the_chain() {
        let (dir, _g) = dir();
        let path = dir.join("events.jsonl");
        let mut log = EventLog::create(&path).unwrap();
        log.append(started()).unwrap();
        log.append(msg(0, "one")).unwrap();
        log.append(msg(0, "two")).unwrap();
        let clean = replay(&path).unwrap();
        assert!(
            matches!(
                clean.chain,
                ChainStatus::Verified {
                    covered: 4,
                    found: 4,
                    ..
                }
            ),
            "{:?}",
            clean.chain
        );

        // Drop the tail line: seq stays contiguous (0..=1), so verify_seq is
        // blind to it — the chain is the only detector.
        let text = std::fs::read_to_string(&path).unwrap();
        let lines: Vec<&str> = text.lines().collect();
        std::fs::write(&path, [lines[0], lines[1]].join("\n") + "\n").unwrap();
        let replayed = replay(&path).unwrap();
        assert_eq!(
            replayed.chain,
            ChainStatus::LostTail {
                expected_count: 4,
                found_count: 2
            }
        );
        let err = replayed
            .chain
            .require_verified(&path)
            .expect_err("dropped tail MUST refuse");
        assert!(err.to_string().contains("dropped tail"), "{err}");
    }

    /// A crash between the line flush and the sidecar write leaves the
    /// sidecar *behind*; the acked prefix is still Verified (the extra
    /// event was never acked).
    #[test]
    fn sidecar_behind_the_log_is_verified_not_lost() {
        let (dir, _g) = dir();
        let path = dir.join("events.jsonl");
        let mut log = EventLog::create(&path).unwrap();
        log.append(started()).unwrap();
        log.append(msg(0, "one")).unwrap();
        // Rewind the sidecar to count 0: exactly the state a crash between the
        // second line flush and its sidecar write would leave.
        write_chain(
            &path,
            &ChainHead {
                count: 0,
                head: genesis(),
            },
        )
        .unwrap();
        let replayed = replay(&path).unwrap();
        assert!(
            matches!(
                replayed.chain,
                ChainStatus::Verified {
                    covered: 0,
                    found: 3,
                    ..
                }
            ),
            "{:?}",
            replayed.chain
        );
    }

    #[test]
    fn watch_only_recalled_memory_and_reuse_pending_claim_after_reopen() {
        use telos_core::memory::{LabeledWall, MemoryStore, NewMemory, Scope, WritePath};
        let (dir, _g) = dir();
        let path = dir.join("events.jsonl");
        let store = MemoryStore::project(&dir);
        let writer = WritePath::agent("s", "rcpt");
        let first = store
            .add(
                &writer,
                NewMemory::fact(Scope::Global, "one"),
                LabeledWall::from_system(1),
            )
            .unwrap();
        let mut log = EventLog::create(&path).unwrap();
        log.append(started()).unwrap();
        let seq = log
            .append(EventKind::MemoryUse(Box::new(
                crate::memory::MemoryUseEvent {
                    session: "s".into(),
                    query: "q".into(),
                    memory_ids: vec![first.memory_id.clone()],
                    tokens: None,
                    block_id: None,
                    price: None,
                },
            )))
            .unwrap()
            .seq;
        store
            .add(
                &writer,
                NewMemory::fact(Scope::Global, "unrelated"),
                LabeledWall::from_system(2),
            )
            .unwrap();
        assert!(log
            .claim_memory_update("w", "s", seq, &store.load().unwrap())
            .unwrap()
            .is_none());
        let next = store
            .supersede(&first, &writer, "two", vec![], LabeledWall::from_system(3))
            .unwrap();
        let records = store.load().unwrap();
        assert!(log
            .claim_memory_update("w", "other", seq, &records)
            .is_err());
        let mut index = MemoryDependencies::new("w", "s").unwrap();
        let authorized = std::collections::BTreeSet::from([seq]);
        assert!(index
            .dispatch_affected(&mut log, 0, &records[..2], &authorized)
            .unwrap()
            .is_empty());
        let (delta, claim) = index
            .dispatch_affected(&mut log, 2, &records[2..], &authorized)
            .unwrap()
            .remove(&seq)
            .unwrap();
        assert!(index
            .dispatch_affected(&mut log, 3, &[], &authorized)
            .unwrap()
            .is_empty());
        assert!(index.dispatch_affected(&mut log, 2, &[], &authorized).is_err());
        assert_eq!(delta[&first.memory_id], Some(next.memory_id));
        assert!(matches!(claim, ClaimOutcome::Claimed(_)));
        let count = log.len();
        drop(log);
        let mut log = EventLog::open(&path).unwrap();
        assert!(matches!(
            log.claim_memory_update("w", "s", seq, &records)
                .unwrap()
                .unwrap()
                .1,
            ClaimOutcome::AlreadyClaimed { .. }
        ));
        assert_eq!(log.len(), count);
    }

    #[test]
    fn claim_is_write_ahead_and_ids_survive_reopen() {
        let (dir, _g) = dir();
        let path = dir.join("events.jsonl");
        let mut log = EventLog::create(&path).unwrap();
        log.append(started()).unwrap();
        let first = input("go");
        let claimed = match log.claim(1, &first).unwrap() {
            ClaimOutcome::Claimed(e) => e,
            other => panic!("first claim must be new: {other:?}"),
        };
        assert_eq!(claimed.kind.tag(), "inbox_claimed");
        ack(&mut log, 0, &first);

        let replayed = replay(&path).unwrap();
        assert_eq!(replayed.events[2].kind.tag(), "inbox_claimed");
        assert_eq!(replayed.events[3].kind.tag(), "turn_started");
        assert!(pending_claims(&replayed.events).is_empty());
        assert_eq!(
            acked_claims(&replayed.events),
            vec![match &claimed.kind {
                EventKind::InboxClaimed(c) => c.clone(),
                _ => unreachable!(),
            }]
        );

        // Re-open: writer state is rebuilt from the record, so a redelivery
        // is still idempotent after a process restart.
        let mut reopened = EventLog::open(&path).unwrap();
        assert_eq!(reopened.events().len(), 4);
        assert!(
            matches!(
                reopened.claim(1, &first).unwrap(),
                ClaimOutcome::AlreadyAcked { .. }
            ),
            "redelivery after ack must not re-claim"
        );
    }

    #[test]
    fn claim_without_ack_is_pending_and_recoverable() {
        let (dir, _g) = dir();
        let path = dir.join("events.jsonl");
        let mut log = EventLog::create(&path).unwrap();
        log.append(started()).unwrap();
        let first = input("crash after claim");
        log.claim(3, &first).unwrap();
        // no ack: simulate a crash
        let replayed = replay(&path).unwrap();
        let pending = pending_claims(&replayed.events);
        assert_eq!(pending.len(), 1);
        assert_eq!(pending[0].input, first);
        assert!(acked_claims(&replayed.events).is_empty());
    }

    #[test]
    fn duplicate_claim_id_is_rejected_by_verify_claims() {
        let (dir, _g) = dir();
        let path = dir.join("events.jsonl");
        let mut log = EventLog::create(&path).unwrap();
        log.append(started()).unwrap();
        let first = input("go");
        let claim = match log.claim(1, &first).unwrap() {
            ClaimOutcome::Claimed(e) => match e.kind {
                EventKind::InboxClaimed(c) => c,
                _ => unreachable!(),
            },
            other => panic!("{other:?}"),
        };
        let mut events = log.events().to_vec();
        // inject a duplicate, as a writer with no idempotence would
        events.push(Event::new(
            events.len() as u64,
            EventKind::InboxClaimed(claim.clone()),
        ));
        let err = verify_claims(&events).expect_err("double claim MUST be detected");
        assert!(err.to_string().contains("double claim"), "{err}");
    }

    #[test]
    fn chain_head_tracks_append_order() {
        let (dir, _g) = dir();
        let path = dir.join("events.jsonl");
        let mut log = EventLog::create(&path).unwrap();
        assert_eq!(log.chain_head().count, 0);
        log.append(started()).unwrap();
        log.append(msg(0, "one")).unwrap();
        let head = log.chain_head();
        assert_eq!(head.count, 3, "anchor + two appends");
        assert_eq!(read_chain(&path).unwrap(), head);
    }

    /// T1: the clock triad is sampled on every append and `clock_anchor` opens
    /// the run; a wall step between appends changes wall, never mono.
    #[test]
    fn every_append_carries_the_clock_triad_and_the_anchor_opens_the_run() {
        let (dir, _g) = dir();
        let path = dir.join("events.jsonl");
        let mut log = EventLog::create(&path).unwrap();
        let clock = telos_core::clock::FakeClock::new(telos_core::clock::ClockTriad::new(
            1_000,
            2_000,
            1_700_000_000_000,
        ));
        log.set_clock(Box::new(clock.clone()));

        let anchor = log.anchor().expect("anchor sampled");
        assert_eq!(anchor.mono_origin_us, 1_000);
        assert_eq!(anchor.mono_source, "fake");
        let first = log
            .append(EventKind::ClockAnchor(anchor))
            .expect("anchor append");
        assert_eq!(first.kind.tag(), "clock_anchor", "anchor MUST open the run");
        assert_eq!(first.triad().map(|t| t.mono_us), Some(1_000));
        assert_eq!(log.events()[0].kind.tag(), "clock_anchor");
        assert_eq!(log.events()[0].seq, 0);

        clock.advance_mono_us(500);
        clock.step_wall_ms(3_600_000);
        let second = log.append(msg(0, "x")).unwrap();
        let t = second.triad().expect("sampled");
        assert_eq!(t.mono_us, 1_500, "sampled at append");
        assert_eq!(t.wall_unix_ms, 1_700_003_600_000, "clock step recorded");
        // The wall step is emitted as `clock_step` in arrival order, before the
        // event whose sample observed it — the log is not reordered.
        let tags: Vec<&str> = log.events().iter().map(|e| e.kind.tag()).collect();
        assert_eq!(
            tags,
            vec!["clock_anchor", "clock_step", "assistant_message"],
            "{tags:?}"
        );

        // Replay preserves the whole record, anchor included.
        let replayed = replay(&path).unwrap();
        assert_eq!(replayed.events, log.events().to_vec());
        assert_eq!(replayed.events[0].kind.tag(), "clock_anchor");
        assert_eq!(replayed.events[1].kind.tag(), "clock_step");
        assert_eq!(replayed.events[2].triad(), second.triad());
    }

    /// A `mono_us` regression is emitted as `clock_step` and the log order is
    /// preserved (MiMo review finding 5: `RunClock` must be wired).
    #[test]
    fn a_mono_regression_emits_clock_step_without_reordering() {
        let (dir, _g) = dir();
        let path = dir.join("events.jsonl");
        let mut log = EventLog::create(&path).unwrap();
        let clock = telos_core::clock::FakeClock::new(telos_core::clock::ClockTriad::new(
            10_000,
            10_000,
            1_700_000_000_000,
        ));
        log.set_clock(Box::new(clock.clone()));
        log.append(started()).unwrap();
        clock.set_triad(telos_core::clock::ClockTriad::new(
            5_000,
            5_000,
            1_700_000_000_000,
        ));
        log.append(msg(0, "x")).unwrap();

        let tags: Vec<&str> = log.events().iter().map(|e| e.kind.tag()).collect();
        assert_eq!(
            tags,
            vec![
                "clock_anchor",
                "session_started",
                "clock_step",
                "assistant_message"
            ],
            "{tags:?}"
        );
        assert!(
            log.events()
                .iter()
                .enumerate()
                .all(|(i, e)| e.seq == i as u64),
            "a clock_step MUST NOT reorder the log"
        );
    }

    /// T2: a 4 h wall gap with a 12 m boot gap is a suspend, not a 4 h active
    /// interval; a different boot is wall-only and uncertain.
    #[test]
    fn resume_gap_distinguishes_suspend_from_active() {
        let prev = telos_core::clock::ClockTriad::new(1_000_000, 5_000_000, 1_700_000_000_000);
        let wall_ms = 4 * 3_600_000i64; // 4 h in ms
        let boot_us = 12 * 60 * 1_000_000i64; // 12 m in µs
        let boot_ms = boot_us / 1_000;
        let now = telos_core::clock::ClockTriad::new(
            1_720_000,
            5_000_000 + boot_us,
            1_700_000_000_000 + wall_ms,
        );
        let r = resume_event("run-0", prev, "boot-a", now, "boot-a", false).expect("gap");
        assert_eq!(r.idle, crate::types::IdleClass::Suspended);
        assert_eq!(r.active_gap_ms, Some(boot_ms as u64));
        assert_eq!(r.suspend_ms, Some((wall_ms - boot_ms) as u64));
        assert_eq!(r.detector, crate::types::GapDetector::BootRelative);

        let reboot = resume_event("run-0", prev, "boot-a", now, "boot-b", false).expect("gap");
        assert_eq!(reboot.idle, crate::types::IdleClass::NotRunning);
        assert_eq!(reboot.offline_ms, Some(wall_ms as u64));
        assert_eq!(reboot.detector, crate::types::GapDetector::WallOnly);

        // A clock step inside the gap is Unknown, never a fabricated duration.
        let stepped = resume_event("run-0", prev, "boot-a", now, "boot-a", true).expect("gap");
        assert_eq!(stepped.idle, crate::types::IdleClass::Unknown);
    }

    /// Review probe 4 — a same-boot restart after two hours of host-up downtime
    /// MUST classify `Idle` (boot sees the downtime), not `Suspended` with a
    /// fabricated `active_gap_ms: Some(0)`.
    #[test]
    fn same_boot_restart_after_downtime_is_idle_not_suspended() {
        let os = telos_core::clock::OsClock::new();
        let sample = os.sample().expect("platform clock");
        let two_h_ms = 2 * 3_600_000i64;
        let prev = telos_core::clock::ClockTriad::new(
            sample.mono_us,
            sample.boot_us - two_h_ms * 1_000,
            sample.wall_unix_ms - two_h_ms,
        );
        os.align(prev);
        let now = os.sample().expect("platform clock");
        assert!(
            now.boot_us >= prev.boot_us,
            "boot clock must be boot-relative and see host uptime"
        );
        let boot_gap_ms = (now.boot_us - prev.boot_us) / 1_000;
        assert!(
            boot_gap_ms >= two_h_ms - 1_000,
            "expected the ~2h host-up downtime in boot_us, got {boot_gap_ms}ms"
        );
        let r = resume_event("run-0", prev, "boot-a", now, "boot-a", false).expect("gap");
        assert_eq!(
            r.idle,
            crate::types::IdleClass::Idle,
            "same-boot restart is Idle, not Suspended"
        );
        assert_eq!(r.active_gap_ms, Some(boot_gap_ms as u64));
        assert_ne!(r.idle, crate::types::IdleClass::Suspended);
    }

    /// T5: `task_id` is stamped on every event while a task is open and omitted
    /// when none is.
    #[test]
    fn task_id_is_stamped_while_a_task_is_open() {
        let (dir, _g) = dir();
        let path = dir.join("events.jsonl");
        let mut log = EventLog::create(&path).unwrap();
        log.set_task(Some(3));
        let opened = log.append(msg(0, "x")).unwrap();
        assert_eq!(opened.task_id, Some(3));
        log.set_task(None);
        let plain = log.append(msg(0, "y")).unwrap();
        assert_eq!(plain.task_id, None);
        let replayed = replay(&path).unwrap();
        // events: [0] clock_anchor, [1] msg "x", [2] msg "y"; the first two were
        // stamped while task 3 was open, the last after it closed.
        assert_eq!(replayed.events[0].task_id, Some(3));
        assert_eq!(replayed.events[1].task_id, Some(3));
        assert_eq!(replayed.events[2].task_id, None);
    }

    /// The writer's append MUST reach a durability barrier before it is acked.
    /// `flush` only hands bytes to the kernel, so a power loss after an acked
    /// append could still lose it. fsync is not observable from a unit test, so
    /// this is a SOURCE control in the same shape as `single_dispatch`: it
    /// reddens if either writer site reverts to a bare flush.
    ///
    /// The needle is assembled at runtime so this test's own source cannot
    /// satisfy the assertion it makes.
    #[test]
    fn both_writer_sites_call_a_durability_barrier() {
        let barrier = format!("sync_{}()", "data");
        assert!(
            include_str!("eventlog.rs").contains(&barrier),
            "the event-log writer lost its durability barrier"
        );
        assert!(
            include_str!("eventlog_record.rs").contains(&barrier),
            "the chain-sidecar writer lost its durability barrier"
        );
    }
}
