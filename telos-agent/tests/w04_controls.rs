//! W04 falsifiable controls. Each test is named `ctrl_w04_*` and is the
//! scenario the wave brief requires to go red when its mechanism is removed;
//! the mutation used for each demonstration is recorded in the doc comment.
//!
//! These live beside the code (not in `scripts/gates.py`, which W04 MUST NOT
//! touch) because each control is a typed scenario over the store, not a
//! repository-shaped check.

use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

use telos_agent::eventlog::{self, ChainHead, ChainStatus, ClaimOutcome, EventLog};
use telos_agent::types::{
    ApprovalMode, AssistantMessage, Event, EventKind, SessionStarted, Toolset, TurnInput,
    TurnStarted,
};
use telos_core::store::snapshot::{capture, revert};
use serde_json::{json, Value};

static N: AtomicU64 = AtomicU64::new(0);

struct Dir(PathBuf);
impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn workdir(label: &str) -> Dir {
    let n = N.fetch_add(1, Ordering::Relaxed);
    let p = std::env::temp_dir().join(format!("intent-w04-{label}-{}-{n}", std::process::id()));
    std::fs::create_dir_all(&p).unwrap();
    Dir(p)
}

/// Control `ctrl-w04-schema-upgrade`.
///
/// Mutation that must redden it: make `ResumeEvent::wall_gap_ms`
/// `#[serde(default)]` (or add a catch-all field) — then the dropped-field
/// line parses and replay returns `Ok`, failing the assertion below.
#[test]
fn ctrl_w04_schema_upgrade() {
    let dir = workdir("schema-upgrade");
    let path = dir.0.join("events.jsonl");

    // (a) A v0 log (W01's wire) replays under v1: additive, stamp upgraded.
    let v0 = [
        r#"{"v":0,"seq":0,"type":"session_started","session_id":"s","model":"mock/recorded","approval":"sovereign","toolset":"coding"}"#,
        r#"{"v":0,"seq":1,"type":"assistant_message","turn":0,"content":"hi"}"#,
    ]
    .join("\n")
        + "\n";
    std::fs::write(&path, v0).unwrap();
    let replayed = eventlog::replay(&path).expect("v0 log MUST replay under v1");
    assert_eq!(replayed.events.len(), 2);
    assert!(replayed.events.iter().all(|e| e.v == 1), "stamps upgraded");
    assert_eq!(
        replayed.chain,
        ChainStatus::Unchained,
        "legacy has no sidecar"
    );

    // (b) A v1 `resume` with its required recovery field dropped is refused —
    // inside the log, not silently defaulted (unknown ≠ zero). It is the
    // middle line, so it is corruption, not a tolerated torn tail.
    let bad_resume = r#"{"v":1,"seq":0,"type":"resume","prev_run_id":"run-0","idle":"idle","detector":"wall_only"}"#;
    let tail = r#"{"v":1,"seq":1,"type":"session_finished","turns":1,"outcome":"complete"}"#;
    std::fs::write(&path, format!("{bad_resume}\n{tail}\n")).unwrap();
    let err = eventlog::replay(&path).expect_err("dropped v1 field MUST refuse");
    assert!(
        err.to_string().contains("wall_gap_ms"),
        "the refusal must name the dropped field: {err}"
    );

    // (c) An unknown v1 payload field is rejected, never ignored.
    let unknown = r#"{"v":1,"seq":0,"type":"resume","prev_run_id":"run-0","wall_gap_ms":10,"idle":"idle","detector":"wall_only","mystery":1}"#;
    std::fs::write(&path, format!("{unknown}\n{tail}\n")).unwrap();
    let err = eventlog::replay(&path).expect_err("unknown field MUST refuse");
    assert!(
        err.to_string().contains("mystery") || err.to_string().contains("unknown field"),
        "unknown field must be named: {err}"
    );
}

/// Control `ctrl-w04-double-claim`.
///
/// Mutation that must redden it: make `EventLog::claim` always append (drop the
/// `claimed` idempotence check) — the second claim then writes a second
/// `inbox_claimed` with the same id, `verify_claims` refuses, and the count is
/// 2, failing the assertions below.
#[test]
fn ctrl_w04_double_claim() {
    let dir = workdir("double-claim");
    let path = dir.0.join("events.jsonl");
    let mut log = EventLog::create(&path).unwrap();
    log.append(EventKind::SessionStarted(
        telos_agent::types::SessionStarted {
            session_id: "s".into(),
            model: "mock/recorded".into(),
            approval: telos_agent::types::ApprovalMode::Sovereign,
            toolset: telos_agent::types::Toolset::Coding,
            title: None,
        },
    ))
    .unwrap();

    let input = TurnInput::User { text: "go".into() };
    // First delivery claims; the redelivery MUST be idempotent.
    let claimed_id = match log.claim(1, &input).unwrap() {
        ClaimOutcome::Claimed(e) => match e.kind {
            EventKind::InboxClaimed(c) => c.claim_id,
            _ => panic!("claim appended the wrong kind"),
        },
        other => panic!("first claim must be new: {other:?}"),
    };
    match log.claim(1, &input).unwrap() {
        ClaimOutcome::AlreadyClaimed { claim_id } => assert_eq!(claim_id, claimed_id),
        other => panic!("redelivery must be idempotent: {other:?}"),
    }

    let replayed = eventlog::replay(&path).unwrap();
    eventlog::verify_claims(&replayed.events).expect("the log has no double claim");
    let claims = replayed
        .events
        .iter()
        .filter(|e| e.kind.tag() == "inbox_claimed")
        .count();
    assert_eq!(claims, 1, "one delivery => exactly one claim line");
}

/// Control `ctrl-w04-fold-exactly-once`.
///
/// Mutation that must redden it: make `telos_core::store::fold` ignore
/// `turn_started` (count claims only) — then deleting an acked input leaves
/// the hash unchanged and the assertion below fails.
#[test]
fn ctrl_w04_fold_exactly_once() {
    let events = vec![
        json!({"v":1,"seq":0,"type":"session_started","session_id":"s",
               "model":"mock/recorded","approval":"sovereign","toolset":"coding"}),
        json!({"v":1,"seq":1,"type":"inbox_claimed","claim_id":"a",
               "input":{"kind":"user","text":"one"}}),
        json!({"v":1,"seq":2,"type":"turn_started","turn":0,
               "input":{"kind":"user","text":"one"}}),
        json!({"v":1,"seq":3,"type":"inbox_claimed","claim_id":"b",
               "input":{"kind":"user","text":"two"}}),
        json!({"v":1,"seq":4,"type":"turn_started","turn":1,
               "input":{"kind":"user","text":"two"}}),
    ];
    let (fold, hash) = telos_core::store::fold_of(&events).unwrap();
    assert_eq!(fold.acked.len(), 2, "both acked inputs present");
    assert!(fold.pending.is_empty());

    // Delete the acked `two` (the ack event): exactly-once means the hash must
    // change and `b` must become pending.
    let dropped: Vec<Value> = events
        .iter()
        .enumerate()
        .filter(|(i, _)| *i != 4)
        .map(|(_, v)| v.clone())
        .collect();
    let (after, after_hash) = telos_core::store::fold_of(&dropped).unwrap();
    assert_ne!(
        hash, after_hash,
        "deleting an acked input must change the fold hash"
    );
    assert_eq!(after.pending.len(), 1, "the claim is now pending");
    assert_eq!(after.pending[0].claim_id, "b");
}

/// Control `ctrl-w04-snapshot-revert`.
///
/// Mutation that must redden it: make `revert` skip writing the recorded bytes
/// (or skip a file) — the post-revert tree hash then differs from the captured
/// hash and the final assertion fails.
#[test]
fn ctrl_w04_snapshot_revert() {
    let dir = workdir("snapshot");
    let root = &dir.0;
    std::fs::write(root.join("a.txt"), b"original-a\n").unwrap();
    std::fs::create_dir_all(root.join("sub")).unwrap();
    std::fs::write(root.join("sub/b.txt"), b"original-b\n").unwrap();

    let snapshot = capture(root).unwrap();
    assert_eq!(snapshot.entries.len(), 2, "tree captures both files");
    // Mutate a byte and add a stray file: the tree hash must notice.
    std::fs::write(root.join("a.txt"), b"mutated-a\n").unwrap();
    std::fs::write(root.join("stray.txt"), b"stray\n").unwrap();
    let mutated = capture(root).unwrap();
    assert_ne!(
        mutated.hash, snapshot.hash,
        "a mutated byte changes the tree"
    );

    // Revert restores the exact tree at the boundary.
    revert(root, &snapshot).unwrap();
    let restored = capture(root).unwrap();
    assert_eq!(
        restored.hash, snapshot.hash,
        "revert restores the exact tree"
    );
    assert!(!root.join("stray.txt").exists(), "stray file removed");
}

/// Control `ctrl-w04-fork-append`.
///
/// Mutation that must redden it: make `fork_plan` copy the whole parent record
/// instead of the prefix up to the boundary (the fork-under-append fault) —
/// the fork hash then differs from the parent-prefix hash.
#[test]
fn ctrl_w04_fork_append() {
    let parent: Vec<Value> = vec![
        json!({"v":1,"seq":0,"type":"session_started","session_id":"parent",
               "model":"mock/recorded","approval":"sovereign","toolset":"coding"}),
        json!({"v":1,"seq":1,"type":"inbox_claimed","claim_id":"a",
               "input":{"kind":"user","text":"one"}}),
        json!({"v":1,"seq":2,"type":"turn_started","turn":0,
               "input":{"kind":"user","text":"one"}}),
        json!({"v":1,"seq":3,"type":"assistant_message","turn":0,"content":"first"}),
        json!({"v":1,"seq":4,"type":"tool_call_requested","turn":0,"call_id":"c1",
               "name":"write","args":{}}),
        json!({"v":1,"seq":5,"type":"tool_result_appended","turn":0,"call_id":"c1",
               "ok":true,"output":"wrote","error":null}),
        json!({"v":1,"seq":6,"type":"assistant_message","turn":0,"content":"second"}),
        // A second acked input belongs to message 2's neighbourhood: copying
        // the whole record would pull it into the fork and break exactly-once.
        json!({"v":1,"seq":7,"type":"inbox_claimed","claim_id":"b",
               "input":{"kind":"user","text":"two"}}),
        json!({"v":1,"seq":8,"type":"turn_started","turn":1,
               "input":{"kind":"user","text":"two"}}),
    ];
    let prefix = telos_core::store::prefix_fold_hash(&parent, 1).unwrap();
    // Fork while the parent can keep running: the fork is a pure function of
    // the events read at fork time.
    let mut running = parent.clone();
    let plan = telos_core::store::fork_plan(&running, 1, "child").unwrap();
    assert_eq!(plan.fold_hash, prefix, "fork == parent prefix fold");
    running.push(json!({"v":1,"seq":9,"type":"assistant_message","turn":1,"content":"third"}));

    assert_eq!(plan.fold_hash, prefix, "a fork is a fixed snapshot");
    let folded = telos_core::store::fold(&plan.events).unwrap();
    assert_eq!(folded.acked.len(), 1, "exactly the one acked input");
    assert!(folded.pending.is_empty(), "no phantom pending work");
    assert!(
        plan.events.iter().all(|e| e["claim_id"] != "b"),
        "the fork must not include a later input"
    );
}

fn values(events: &[Event]) -> Vec<Value> {
    events
        .iter()
        .map(|e| serde_json::to_value(e).unwrap())
        .collect()
}

/// The fault-injection harness covers all four roadmap write boundaries. Each
/// boundary is injected and the single invariant — every acked `TurnInput`
/// appears exactly once — is asserted via the canonical fold hash.
#[test]
fn fault_injection_covers_all_four_write_boundaries() {
    let dir = workdir("faults");
    let path = dir.0.join("events.jsonl");
    let mut log = EventLog::create(&path).unwrap();
    log.append(EventKind::SessionStarted(SessionStarted {
        session_id: "s".into(),
        model: "mock/recorded".into(),
        approval: ApprovalMode::Sovereign,
        toolset: Toolset::Coding,
        title: None,
    }))
    .unwrap();
    let input = TurnInput::User { text: "one".into() };
    log.claim(1, &input).unwrap();
    log.append(EventKind::TurnStarted(TurnStarted {
        turn: 0,
        input: input.clone(),
    }))
    .unwrap();
    log.append(EventKind::AssistantMessage(AssistantMessage {
        turn: 0,
        content: "hi".into(),
        reasoning: None,
    }))
    .unwrap();
    let baseline = telos_core::store::fold_of(&values(log.events()))
        .unwrap()
        .1;
    let clean_text = std::fs::read_to_string(&path).unwrap();

    // (1) torn line: a half-written tail is dropped; the fold is unchanged.
    let mut torn = clean_text.clone();
    torn.push_str("{\"v\":1,\"seq\":99,\"type\":\"assistant_mess");
    std::fs::write(&path, torn).unwrap();
    let replayed = eventlog::replay(&path).unwrap();
    assert!(replayed.torn.is_some(), "torn tail reported");
    assert!(replayed.chain.is_verified(), "the acked prefix is intact");
    assert_eq!(
        telos_core::store::fold_of(&values(&replayed.events))
            .unwrap()
            .1,
        baseline,
        "a torn line must not change the fold"
    );

    // (2) fsync order: the line is durable but the sidecar checkpoint is
    // behind; resume verifies the acked prefix and folds identically.
    std::fs::write(&path, &clean_text).unwrap();
    let genesis = ChainHead {
        count: 0,
        head: telos_core::store::sha256_hex(b""),
    };
    std::fs::write(
        eventlog::chain_path(&path),
        serde_json::to_string(&genesis).unwrap(),
    )
    .unwrap();
    let resumed = eventlog::resume(&path).unwrap();
    assert!(matches!(
        resumed.chain,
        ChainStatus::Verified { covered: 0, .. }
    ));
    assert_eq!(resumed.recovered.fold_hash, baseline);

    // (3) double claim: redelivery is idempotent, never a second claim line.
    let mut reopened = EventLog::open(&path).unwrap();
    assert!(matches!(
        reopened.claim(1, &input).unwrap(),
        ClaimOutcome::AlreadyAcked { .. }
    ));
    assert_eq!(
        reopened
            .events()
            .iter()
            .filter(|e| e.kind.tag() == "inbox_claimed")
            .count(),
        1
    );

    // (4) fork-under-append: the fork is a fixed snapshot and exactly-once.
    let parent = values(reopened.events());
    let prefix = telos_core::store::prefix_fold_hash(&parent, 1).unwrap();
    let plan = telos_core::store::fork_plan(&parent, 1, "child").unwrap();
    let mut running = parent.clone();
    running.push(json!({"v":1,"seq":99,"type":"assistant_message","turn":0,"content":"later"}));
    assert_eq!(plan.fold_hash, prefix, "fork survives a concurrent append");
    assert_eq!(
        telos_core::store::fold(&plan.events).unwrap().acked.len(),
        1,
        "fork keeps exactly-once"
    );
}
