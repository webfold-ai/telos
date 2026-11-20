//! The read half of the event log: taking a record back off disk and proving
//! it. `replay` decodes one `Event` per line under the schema-version rule,
//! `verify_seq` checks `seq` contiguity, the digest chain in `ChainStatus`
//! catches the dropped tail that `seq` cannot see, and the claim pairings
//! recover the acked and still-pending work. The writer half is `EventLog` in
//! `crate::eventlog`, which re-exports every item here, so a caller keeps
//! naming `eventlog::replay` and not this path.

use std::collections::HashSet;
use std::fs::OpenOptions;
use std::io::Write;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::types::{AgentError, Event, EventKind, InboxClaimed, EVENT_SCHEMA_VERSION};

/// Sidecar suffix carrying the durable digest-chain head. The head is written
/// AFTER the event line is flushed, so a crash can leave the sidecar *behind*
/// the log (harmless: the extra events were never acked) but never ahead.
pub const CHAIN_SUFFIX: &str = ".chain";

/// The durable chain head: the number of acked events and the running digest
/// after the last one. `head` starts at `sha256("")` so count 0 is a valid
/// checkpoint.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChainHead {
    pub count: u64,
    pub head: String,
}

/// The digest chain is extended once per *complete* line: `head' =
/// sha256(head || '\n' || line_bytes)`. The line bytes are the exact JSON
/// emitted by the writer, so a re-serialized-but-equal event would diverge —
/// the chain commits to the record, not to a re-printer.
pub(crate) fn extend(head: &str, line: &[u8]) -> String {
    let mut buf = Vec::with_capacity(head.len() + 1 + line.len());
    buf.extend_from_slice(head.as_bytes());
    buf.push(b'\n');
    buf.extend_from_slice(line);
    telos_core::store::hash::sha256_hex(&buf)
}

pub(crate) fn genesis() -> String {
    telos_core::store::hash::sha256_hex(b"")
}

/// Where the sidecar for `path` lives.
pub fn chain_path(path: &Path) -> PathBuf {
    let mut s = path.as_os_str().to_owned();
    s.push(CHAIN_SUFFIX);
    PathBuf::from(s)
}

/// Read the durable chain head, if the log was written by a v1 writer.
pub fn read_chain(path: &Path) -> Option<ChainHead> {
    let text = std::fs::read_to_string(chain_path(path)).ok()?;
    serde_json::from_str(text.trim()).ok()
}

pub(crate) fn write_chain(path: &Path, chain: &ChainHead) -> Result<(), AgentError> {
    let sidecar = chain_path(path);
    let line = serde_json::to_string(chain)
        .map_err(|e| AgentError::Log(format!("serialize chain: {e}")))?;
    let mut file = OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .open(&sidecar)
        .map_err(|e| AgentError::Log(format!("open {}: {e}", sidecar.display())))?;
    writeln!(file, "{line}").map_err(|e| AgentError::Log(format!("write chain: {e}")))?;
    // Same barrier as the log line: an acked append must survive a power loss,
    // and the sidecar is what makes a dropped tail detectable at all.
    file.sync_data()
        .map_err(|e| AgentError::Log(format!("sync chain: {e}")))?;
    Ok(())
}

/// Pair each claim with the first later ack (`TurnStarted`) carrying the same
/// input. Pairing is positional/FIFO: two deliveries of identical text are
/// consumed in claim order, never collapsed.
fn pair_claims(events: &[Event]) -> (Vec<InboxClaimed>, Vec<InboxClaimed>) {
    let mut pending: Vec<InboxClaimed> = Vec::new();
    let mut acked: Vec<InboxClaimed> = Vec::new();
    for event in events {
        match &event.kind {
            EventKind::InboxClaimed(c) => pending.push(c.clone()),
            EventKind::TurnStarted(t) => {
                if let Some(pos) = pending.iter().position(|c| c.input == t.input) {
                    acked.push(pending.remove(pos));
                }
            }
            _ => {}
        }
    }
    (acked, pending)
}

/// Claims written but not yet acked — the work a resume MUST recover.
pub fn pending_claims(events: &[Event]) -> Vec<InboxClaimed> {
    pair_claims(events).1
}

/// Claims that have been acked (exactly-once candidates).
pub fn acked_claims(events: &[Event]) -> Vec<InboxClaimed> {
    pair_claims(events).0
}

/// A duplicate claim id is a double claim: the write-ahead idempotence was
/// bypassed. Detected structurally from the record, not from writer state.
pub fn verify_claims(events: &[Event]) -> Result<(), AgentError> {
    let mut seen: HashSet<&str> = HashSet::new();
    for event in events {
        if let EventKind::InboxClaimed(c) = &event.kind {
            if !seen.insert(c.claim_id.as_str()) {
                return Err(AgentError::Log(format!(
                    "double claim: claim id {} appears twice in the log (seq {})",
                    c.claim_id, event.seq
                )));
            }
        }
    }
    Ok(())
}

/// A torn trailing line: its byte range and why it was rejected.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TornLine {
    pub line_no: u64,
    pub reason: String,
}

/// Result of reading a log back.
#[derive(Clone, Debug)]
pub struct Replay {
    pub events: Vec<Event>,
    /// The single tolerated torn trailing line, if any.
    pub torn: Option<TornLine>,
    /// Whether the digest sidecar agrees with the record (tail-loss detector).
    pub chain: ChainStatus,
    /// The recomputed digest head over the complete lines (chain continuation
    /// and the fold's parent, independent of the sidecar verdict).
    pub head: String,
}

/// The verdict of recomputing the log's digest chain against its sidecar.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ChainStatus {
    /// No sidecar (legacy/v0 log): the chain was never recorded, so a dropped
    /// tail cannot be ruled out from the record alone. Callers that need the
    /// guarantee MUST refuse rather than assume.
    Unchained,
    /// The sidecar head lies on the recomputed chain. `covered` is the sidecar
    /// count; `found` is the number of complete lines on disk (>= `covered`
    /// when a crash left the sidecar one append behind).
    Verified {
        covered: u64,
        found: u64,
        head: String,
    },
    /// The sidecar covers more events than the file: the tail was lost.
    LostTail {
        expected_count: u64,
        found_count: u64,
    },
    /// The sidecar head is not on the recomputed chain: the record changed.
    Diverged {
        expected: ChainHead,
        found: ChainHead,
    },
}

impl ChainStatus {
    /// True only when the durable checkpoint is fully accounted for.
    pub fn is_verified(&self) -> bool {
        matches!(self, ChainStatus::Verified { .. })
    }

    /// The typed refusal message for a caller that requires the guarantee.
    pub fn require_verified(&self, path: &Path) -> Result<(), AgentError> {
        match self {
            ChainStatus::Verified { .. } => Ok(()),
            ChainStatus::Unchained => Ok(()), // legacy logs carry no checkpoint
            ChainStatus::LostTail {
                expected_count,
                found_count,
            } => Err(AgentError::Log(format!(
                "{}: dropped tail: chain covers {expected_count} events, log has {found_count}",
                path.display()
            ))),
            ChainStatus::Diverged { expected, found } => Err(AgentError::Log(format!(
                "{}: chain diverged: checkpoint {}@{} != recomputed {}@{}",
                path.display(),
                expected.head,
                expected.count,
                found.head,
                found.count
            ))),
        }
    }
}

/// Replay a log from disk. Rules:
/// - every complete line must parse as an `Event`; a v0 line is upgraded to
///   the current schema version (v0 is additive-compatible, so its meaning is
///   unchanged), and any other `v` mismatch is an error, not a
///   re-interpretation;
/// - a final line that is missing its newline or fails to parse is torn:
///   dropped and reported;
/// - `seq` must be contiguous from 0 — a gap means an event was lost;
/// - the digest chain is recomputed over the complete lines and reported
///   against the sidecar, so a *dropped tail* (which `seq` cannot see) is
///   visible.
///
/// **Tail tolerance is checkpoint-bounded (recover, not refuse — deliberate).**
/// Only a line the digest checkpoint does NOT cover may be dropped. The writer
/// flushes the line and only then advances the sidecar checkpoint (the ack
/// boundary), so an acked line is always covered; a malformed tail is
/// therefore, by construction, unacked work, and dropping it cannot
/// double-apply. A malformed final line that the sidecar *does* cover reports
/// [`ChainStatus::LostTail`] and `require_verified` refuses it. An unchained
/// legacy log has no checkpoint, so its malformed tail is also dropped and
/// reported: a caller that needs certainty MUST refuse `Unchained` rather than
/// assume the tail is intact.
///
/// The checkpoint is captured BEFORE the event bytes. The writer flushes a
/// line and only then advances the sidecar, so a checkpoint of count k
/// guarantees the event bytes read afterwards hold at least k complete lines:
/// a concurrent append can only raise `found`, never below the checkpoint, and
/// the pair is monotonic across the append. The opposite order could read the
/// events first and the sidecar after an append's advance — a healthy,
/// concurrently-written log misread as a `LostTail` refusal (SB-4). A genuinely
/// lost tail is still detected: the checkpoint read first exceeds the lines
/// found later.
pub fn replay(path: &Path) -> Result<Replay, AgentError> {
    let checkpoint = read_chain(path);
    let bytes = std::fs::read(path)
        .map_err(|e| AgentError::Log(format!("read {}: {e}", path.display())))?;
    let text = String::from_utf8_lossy(&bytes);
    let mut events = Vec::new();
    let mut torn: Option<TornLine> = None;
    let mut head = genesis();
    let mut heads: Vec<String> = Vec::new();
    let mut lines = text.split_inclusive('\n').enumerate().peekable();
    while let Some((i, raw)) = lines.next() {
        let is_last = lines.peek().is_none();
        let complete = raw.ends_with('\n');
        let body = raw.trim_end_matches('\n').trim_end_matches('\r');
        if body.is_empty() {
            continue;
        }
        let line_no = i as u64 + 1;
        match serde_json::from_str::<Event>(body) {
            Ok(event) => {
                if is_last && !complete {
                    // valid JSON but no newline: a write was in flight
                    torn = Some(TornLine {
                        line_no,
                        reason: "missing trailing newline".into(),
                    });
                } else if event.v == 0 {
                    // v0 → v1: additive, upgrade the stamp only.
                    let upgraded = Event {
                        v: EVENT_SCHEMA_VERSION,
                        ..event
                    };
                    head = extend(&head, raw.strip_suffix('\n').unwrap_or(raw).as_bytes());
                    heads.push(head.clone());
                    events.push(upgraded);
                } else if event.v != EVENT_SCHEMA_VERSION {
                    return Err(AgentError::Log(format!(
                        "line {line_no}: schema version {} != {}",
                        event.v, EVENT_SCHEMA_VERSION
                    )));
                } else {
                    head = extend(&head, raw.strip_suffix('\n').unwrap_or(raw).as_bytes());
                    heads.push(head.clone());
                    events.push(event);
                }
            }
            Err(e) => {
                if is_last {
                    torn = Some(TornLine {
                        line_no,
                        reason: format!("partial JSON: {e}"),
                    });
                } else {
                    return Err(AgentError::Log(format!(
                        "line {line_no}: corrupt line in the middle of the log: {e}"
                    )));
                }
            }
        }
    }
    verify_seq(&events)?;
    let chain = classify_chain(checkpoint, &heads, &head);
    Ok(Replay {
        events,
        torn,
        chain,
        head,
    })
}

fn classify_chain(
    checkpoint: Option<ChainHead>,
    heads: &[String],
    final_head: &str,
) -> ChainStatus {
    let Some(expected) = checkpoint else {
        return ChainStatus::Unchained;
    };
    let found_count = heads.len() as u64;
    let prefix = |count: u64| -> String {
        if count == 0 {
            genesis()
        } else {
            heads[(count - 1) as usize].clone()
        }
    };
    if found_count < expected.count {
        return ChainStatus::LostTail {
            expected_count: expected.count,
            found_count,
        };
    }
    if prefix(expected.count) == expected.head {
        return ChainStatus::Verified {
            covered: expected.count,
            found: found_count,
            head: final_head.to_string(),
        };
    }
    ChainStatus::Diverged {
        expected,
        found: ChainHead {
            count: found_count,
            head: final_head.to_string(),
        },
    }
}

/// The state a resume reconstructs from one session log.
#[derive(Clone, Debug)]
pub struct Resumed {
    /// The complete events, in order (the torn tail excluded).
    pub events: Vec<Event>,
    /// The digest-chain verdict the resume was made under.
    pub chain: ChainStatus,
    /// The canonical recovery: acked inputs, pending claims, fold hash.
    pub recovered: telos_core::store::Recovery,
}

/// Resume a session log: replay it, enforce the digest chain, and fold it.
///
/// - a torn trailing line is dropped (it was never acked) and reported in
///   [`Resumed::recovered`] — recovery, not silent double-apply;
/// - a lost or diverged chain is a **typed refusal** (`AgentError::Log`): a
///   resume MUST NOT continue onto a record whose tail may be missing;
/// - a legacy (unchained) log is accepted, since its tail cannot be ruled out
///   from the record either way, and the caller can see `Unchained`.
pub fn resume(path: &Path) -> Result<Resumed, AgentError> {
    let replayed = replay(path)?;
    replayed.chain.require_verified(path)?;
    let values: Vec<serde_json::Value> = replayed
        .events
        .iter()
        .map(serde_json::to_value)
        .collect::<Result<_, _>>()
        .map_err(|e| AgentError::Log(format!("serialize events for fold: {e}")))?;
    let recovered =
        telos_core::store::recover(&values, replayed.torn.as_ref().map(|t| t.reason.clone()))
            .map_err(|e| AgentError::Log(format!("{}: fold: {e}", path.display())))?;
    Ok(Resumed {
        events: replayed.events,
        chain: replayed.chain,
        recovered,
    })
}

/// Contiguity check — the mechanical detector for a dropped event.
pub fn verify_seq(events: &[Event]) -> Result<(), AgentError> {
    for (i, event) in events.iter().enumerate() {
        if event.seq != i as u64 {
            return Err(AgentError::Log(format!(
                "seq gap: events[{i}] has seq {} (expected {i}); an event was lost or dropped",
                event.seq
            )));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::{AssistantMessage, Event, EventKind};
    use std::sync::atomic::{AtomicU64, Ordering};

    struct Guard(std::path::PathBuf);
    impl Drop for Guard {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    /// SB-4: a concurrent append MUST NOT be refused as a lost
    /// tail. The writer flushes a line and only then advances the
    /// sidecar (`EventLog::write_at`), so a checkpoint of count k
    /// guarantees an event read that follows it sees at least k
    /// complete lines — but only when the checkpoint is captured
    /// BEFORE the event bytes. The old order (events first, sidecar
    /// second) could read the events, observe the sidecar after an
    /// append's advance, and refuse a healthy log as `LostTail`.
    ///
    /// The reproduction is deterministic: the event bytes are a
    /// FIFO. The writer parks on the FIFO open until the reader's
    /// byte read arrives (the rendezvous), streams N lines, closes —
    /// so the reader's `std::fs::read` returns exactly N lines —
    /// and only then advances the sidecar to N+1: the writer's real
    /// flush-then-advance order, pinned into the reader's parse
    /// window. Events-first, the reader parses the N lines while the
    /// writer advances and then reads the sidecar at N+1 > N: a
    /// false refusal. Checkpoint-first, the sidecar read happens
    /// while the writer is parked on the open and observes N, which
    /// the N lines that follow always cover: `Verified`.
    #[test]
    fn concurrent_append_never_refuses_a_live_tail() {
        static COUNTER: AtomicU64 = AtomicU64::new(0);
        const N: u64 = 100_000;
        let dir = std::env::temp_dir().join(format!(
            "intent-sb4-{}-{}",
            std::process::id(),
            COUNTER.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let _guard = Guard(dir.clone());
        let path = dir.join("events.jsonl");

        // N complete v1 lines; `head` is the chain over exactly
        // those bytes.
        let mut payload = String::new();
        let mut head = genesis();
        for i in 0..N {
            let event = Event::new(
                i,
                EventKind::AssistantMessage(AssistantMessage {
                    turn: 0,
                    content: "sb4".into(),
                    reasoning: None,
                }),
            );
            let line = serde_json::to_string(&event).unwrap();
            head = extend(&head, line.as_bytes());
            payload.push_str(&line);
            payload.push('\n');
        }
        // The checkpoint the writer has durably advanced to: N events.
        write_chain(
            &path,
            &ChainHead {
                count: N,
                head: head.clone(),
            },
        )
        .unwrap();

        // The (N+1)-th line: flushed by the writer, invisible to the
        // reader's byte snapshot, carried by the sidecar advance.
        let next = Event::new(
            N,
            EventKind::AssistantMessage(AssistantMessage {
                turn: 0,
                content: "sb4".into(),
                reasoning: None,
            }),
        );
        let next_line = serde_json::to_string(&next).unwrap();
        let advanced = extend(&head, next_line.as_bytes());

        let cpath = std::ffi::CString::new(path.as_os_str().to_str().unwrap()).unwrap();
        let rc = unsafe { libc::mkfifo(cpath.as_ptr(), 0o600) };
        assert_eq!(rc, 0, "mkfifo: {}", std::io::Error::last_os_error());

        let writer_path = path.clone();
        let writer = std::thread::spawn(move || {
            // Park on the open until the reader's byte read arrives.
            let mut fifo = OpenOptions::new().write(true).open(&writer_path).unwrap();
            fifo.write_all(payload.as_bytes()).unwrap();
            fifo.flush().unwrap();
            drop(fifo); // EOF: the reader's byte read returns exactly N lines
                        // The writer's advance: strictly after the flush, per write_at.
            write_chain(
                &writer_path,
                &ChainHead {
                    count: N + 1,
                    head: advanced,
                },
            )
            .unwrap();
        });

        let resumed = resume(&path);
        writer.join().unwrap();
        let resumed = resumed.expect("a live concurrently-appended tail MUST NOT be refused");
        assert!(
            matches!(resumed.chain, ChainStatus::Verified { .. }),
            "{:?}",
            resumed.chain
        );
        assert_eq!(resumed.events.len() as u64, N);
    }
}
