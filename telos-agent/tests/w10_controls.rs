//! W10 falsifiable controls (`docs/waves/w10-memory.md` "Controls").
//!
//! Each named `ctrl_w10_*` test is the acceptance target of one seeded removal
//! in the `w10` group of `crates/intent-cli/src/tooling/control_catalog.json`,
//! executed by `./target/debug/telos-runtime controls --root . --group w10`: the
//! removal must redden the named test, and the restored tree must pass it. The
//! fixtures are self-contained; the runner applies and restores each removal in
//! a disposable shard copy and re-reads it byte-for-byte.
//!
//! Fixtures: a cross-session recall; a stale/duplicate/dead store whose single
//! curation pass drops the stale ratio below the pre-registered bound; a
//! compaction that wires the ladder + curation into the one loop; a hard-delete
//! attempt (tombstone required); a promotion without an operator decision; an
//! over-budget pass; and every curation op appearing in the Log with a receipt.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use telos_agent::model_loop::{run_session, LoopLimits, RunConfig};
use telos_agent::providers::mock::MockProvider;
use telos_agent::providers::ModelRef;
use telos_agent::types::{ApprovalMode, Event, EventKind, Toolset, TurnInput};
use telos_agent::SessionHost;
use telos_core::memory::record::{LabeledWall, NewMemory, Scope, WritePath};
use telos_core::memory::{hygiene, MemoryStore, MEMORY_RETENTION_MS, STALE_RATIO_BOUND_PERMILLE};

static N: AtomicU64 = AtomicU64::new(0);

struct Dir(PathBuf);
impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn workdir(label: &str) -> Dir {
    let n = N.fetch_add(1, Ordering::Relaxed);
    let p = std::env::temp_dir().join(format!("intent-w10-{label}-{}-{n}", std::process::id()));
    std::fs::create_dir_all(&p).expect("work dir");
    Dir(p)
}

fn fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../domains/tiny/fixtures/sse")
}

fn model() -> ModelRef {
    ModelRef::parse("mock/recorded").expect("model ref")
}

fn wall(ms: i64) -> LabeledWall {
    LabeledWall::from_system(ms)
}

/// A system prompt comfortably over the compaction threshold (the pinned
/// tokenizer counts `cl100k_base`).
fn big_prompt() -> String {
    "lorem ipsum dolor sit amet consectetur adipiscing elit ".repeat(2000)
}

/// Drive the one loop once with a large prompt, so the compaction ladder and
/// the curation pass run at the first step boundary.
fn run_loop(dir: &Path) -> Vec<Event> {
    let mut host = SessionHost::open(
        &dir.join("events.jsonl"),
        dir,
        "mock/recorded",
        telos_agent::approvals::NamedMode::new(Some(ApprovalMode::Sovereign)),
        Toolset::Coding,
        "ses_test",
        None,
    )
    .expect("open host");
    let mut provider = MockProvider::from_fixture(&fixtures().join("t01-two-turn.json"))
        .expect("fixture provider");
    let _ = run_session(
        &mut host,
        &mut provider,
        TurnInput::User {
            text: "do the task".into(),
        },
        &RunConfig {
            model: model(),
            system_prompt: Some(big_prompt()),
        },
        &LoopLimits::default(),
    )
    .expect("run session");
    host.events().to_vec()
}

/// Seed the stale/duplicate/dead fixture: every record is older than the
/// retention window, one body is duplicated and one is empty.
fn seed_dirty(store: &MemoryStore) {
    let path = WritePath::agent("ses_seed", "rcpt_seed");
    for (body, ms) in [
        ("old fact", 1i64),
        ("dup body", 1),
        ("dup body", 1),
        ("   ", 1),
    ] {
        store
            .add(&path, NewMemory::fact(Scope::Global, body), wall(ms))
            .expect("seed");
    }
}

fn tag_count(events: &[Event], tag: &str) -> usize {
    events.iter().filter(|e| e.kind.tag() == tag).count()
}

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

// ── Control: cross-session recall ───────────────────────────────────────

#[test]
fn ctrl_w10_recall() {
    use telos_agent::tools::memory::{run, MemoryRequest};
    let dir = workdir("recall");
    let add = MemoryRequest::parse(&serde_json::json!({
        "op": "add", "session": "ses_a", "receipt_id": "rcpt_a",
        "body": "the build uses cargo"
    }))
    .expect("parse add");
    let (result, event) = run(&add, &dir.0);
    assert!(result.ok, "{:?}", result.error);
    assert!(matches!(event, Some(EventKind::Memory(_))));

    // A different session recalls it from the same store.
    let search = MemoryRequest::parse(&serde_json::json!({
        "op": "search", "session": "ses_b", "query": "cargo"
    }))
    .expect("parse search");
    let (found, use_event) = run(&search, &dir.0);
    assert!(found.ok, "{:?}", found.error);
    assert!(
        found.data.contains("the build uses cargo"),
        "{}",
        found.data
    );
    assert!(found.data.contains("agent-authored"), "{}", found.data);
    let Some(EventKind::MemoryUse(payload)) = use_event else {
        panic!("recall MUST emit memory_use naming the memories used");
    };
    assert_eq!(payload.memory_ids.len(), 1);
    assert!(payload.block_id.is_some(), "recall is priced");
}

// ── Control: curation at compaction drops the stale ratio ───────────────

#[test]
fn ctrl_w10_curation_step() {
    let dir = workdir("curate");
    let store = MemoryStore::project(&dir.0);
    seed_dirty(&store);
    let before = hygiene(&store.load().expect("load"), now_ms(), MEMORY_RETENTION_MS);
    assert!(
        !before.within_bound(),
        "the fixture MUST start above the bound: {before:?}"
    );

    let events = run_loop(&dir.0);

    let after = hygiene(&store.load().expect("load"), now_ms(), MEMORY_RETENTION_MS);
    assert!(
        after.within_bound(),
        "compaction MUST leave the stale ratio under the pre-registered bound \
         ({}‰ > {}‰): {after:?}",
        after.stale_ratio_permille(),
        STALE_RATIO_BOUND_PERMILLE
    );
    assert!(
        tag_count(&events, "memory_curated") >= 1,
        "the curation step MUST appear in the Log"
    );
    let hygiene_rows: Vec<&Event> = events
        .iter()
        .filter(|e| e.kind.tag() == "memory_hygiene")
        .collect();
    assert!(!hygiene_rows.is_empty(), "the hygiene summary is recorded");
    assert!(
        events.iter().any(|e| matches!(
            &e.kind,
            EventKind::PromptBlock(b)
                if b.kind == telos_core::stats::prefix::BlockKind::Memory
        )),
        "the memory block is priced through the existing prompt_block path"
    );
}

// ── Control: every curation op is receipted in the Log ──────────────────

#[test]
fn ctrl_w10_curation_receipts() {
    let dir = workdir("receipts");
    let store = MemoryStore::project(&dir.0);
    seed_dirty(&store);
    let events = run_loop(&dir.0);
    let mut receipts = 0usize;
    for event in &events {
        if let EventKind::MemoryCurated(c) = &event.kind {
            assert!(!c.receipt_id.is_empty(), "every curation op is receipted");
            assert!(!c.reason.is_empty(), "every curation op names a reason");
            receipts += 1;
        }
    }
    assert!(receipts >= 1, "curation ops MUST appear in the Log");
}

// ── Control: an over-budget pass records memory_curation_skipped ────────

#[test]
fn ctrl_w10_over_budget() {
    let dir = workdir("budget");
    let store = MemoryStore::project(&dir.0);
    let path = WritePath::agent("ses_seed", "rcpt_seed");
    // More distinct stale records than the operation budget: the pass declares a
    // cost above the budget and MUST be skipped, never silently ignored.
    for i in 0..40 {
        store
            .add(
                &path,
                NewMemory::fact(Scope::Global, format!("old fact {i}")),
                wall(1),
            )
            .expect("seed");
    }
    let events = run_loop(&dir.0);
    let skipped: Vec<&Event> = events
        .iter()
        .filter(|e| e.kind.tag() == "memory_curation_skipped")
        .collect();
    assert!(
        !skipped.is_empty(),
        "an over-budget pass MUST record memory_curation_skipped"
    );
    let over = skipped.iter().any(|e| {
        matches!(
            &e.kind,
            EventKind::MemoryCurationSkipped(s) if s.reason
                == telos_agent::types::CurationSkipReason::OverBudget
        )
    });
    assert!(over, "the skip MUST name the over-budget reason");
}

// ── Control: no hard delete; a delete attempt is refused ────────────────

#[test]
fn ctrl_w10_no_hard_delete() {
    use telos_agent::tools::memory::{run, MemoryRequest};
    for op in ["delete", "purge"] {
        assert!(
            MemoryRequest::parse(&serde_json::json!({
                "op": op, "session": "ses_a", "receipt_id": "r",
                "memory_id": "m", "reason": "gone"
            }))
            .is_err(),
            "{op} MUST NOT be a memory op (a delete is a tombstone)"
        );
    }
    let dir = workdir("delete");
    let add = MemoryRequest::parse(&serde_json::json!({
        "op": "add", "session": "ses_a", "receipt_id": "r", "body": "keep me"
    }))
    .expect("parse add");
    let (added, _) = run(&add, &dir.0);
    assert!(added.ok, "{:?}", added.error);
    let store = MemoryStore::project(&dir.0);
    let target = store.load().expect("load").remove(0);
    let retract = MemoryRequest::parse(&serde_json::json!({
        "op": "retract", "session": "ses_a", "receipt_id": "r2",
        "memory_id": target.memory_id, "reason": "no longer true"
    }))
    .expect("parse retract");
    let (retracted, _) = run(&retract, &dir.0);
    assert!(retracted.ok, "{:?}", retracted.error);
    let records = store.load().expect("load");
    assert_eq!(records.len(), 2, "a retract appends a tombstone");
    assert!(
        records.iter().any(|r| r.memory_id == target.memory_id),
        "the target's bytes MUST remain (tombstone required, no hard delete)"
    );
}

// ── Control: no promotion without an operator decision ──────────────────

#[test]
fn ctrl_w10_provenance_gate() {
    let dir = workdir("promote");
    let store = MemoryStore::project(&dir.0);
    let path = WritePath::agent("ses_a", "rcpt_a");
    let record = store
        .add(&path, NewMemory::fact(Scope::Global, "agent fact"), wall(1))
        .expect("add");
    assert!(
        store
            .promote(&record, false, Some("rcpt_op"), wall(2))
            .is_err(),
        "an agent MUST NOT promote a record to human"
    );
    assert!(
        store.promote(&record, true, None, wall(2)).is_err(),
        "a promotion without an operator receipt MUST be refused"
    );
    let promoted = store
        .promote(&record, true, Some("rcpt_op"), wall(2))
        .expect("operator promotion");
    assert_eq!(
        promoted.class, record.class,
        "promotion MUST NOT rewrite the immutable class"
    );
    assert_eq!(promoted.promoted_by.as_deref(), Some("operator"));
}

// ── Control: the agent cannot supply its own provenance ─────────────────

#[test]
fn ctrl_w10_writer_provenance() {
    use telos_agent::tools::memory::MemoryRequest;
    for field in ["class", "origin", "author", "body_hash", "promoted_by"] {
        let mut args = serde_json::json!({
            "op": "add", "session": "ses_a", "receipt_id": "r", "body": "x"
        });
        args[field] = serde_json::json!("human");
        assert!(
            MemoryRequest::parse(&args).is_err(),
            "{field} MUST be refused as a writer argument (derived from the write path)"
        );
    }
}
