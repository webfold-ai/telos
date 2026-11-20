//! W05 falsifiable controls. Each test is named `ctrl_w05_*` and is the
//! scenario the wave brief requires to go red when its mechanism is removed;
//! the mutation used for each demonstration is recorded in the doc comment and
//! was exercised before this file was committed (the quoted failure output is
//! in the wave report).
//!
//! 1. `ctrl_w05_schema_reorder` — the hash tie (tools bytes folded into the
//!    snapshot) is removed ⇒ a schema reorder no longer changes the hash.
//! 2. `ctrl_w05_breaker` — the breaker's no-progress trip is removed ⇒ the
//!    failing fixture exhausts the ladder instead of stopping.
//! 3. `ctrl_w05_snapshot_rebuild` — a volatile nonce is folded into the
//!    snapshot ⇒ two identical rebuilds differ.
//! 4. `ctrl_w05_curation_skip` — the skip append is removed ⇒ no
//!    `memory_curation_skipped` event is recorded.

use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};

use telos_agent::model_loop::{run_session, LoopLimits, RunConfig};
use telos_agent::prompt::{
    run_curation_and_record, AppendOnlyLog, BoundaryLineage, BreakerPolicy, BreakerTrip,
    CompactStep, CompactionBreaker, CompactionLadder, CurationBudget, CurationContext,
    CurationCost, CurationError, CurationPass, CurationReceipt, LadderStop, StablePrefix,
    StepResult,
};
use telos_agent::providers::retry::ProviderError;
use telos_agent::providers::{ChatProvider, ModelRef, TurnRequest, TurnResponse};
use telos_agent::types::{
    AgentError, ApprovalMode, CompactionStrategy, CompactionTrigger, CurationSkipReason, EventKind,
    Host, ToolCall, ToolResult, ToolSpec, Toolset, TurnInput,
};
use telos_agent::{eventlog, SessionHost};
use telos_core::cache::BreakCause;
use telos_core::clock::{ClockTriad, FakeClock};

static N: AtomicU64 = AtomicU64::new(0);

struct Dir(PathBuf);
impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn workdir(label: &str) -> Dir {
    let n = N.fetch_add(1, Ordering::Relaxed);
    let p = std::env::temp_dir().join(format!("intent-w05-{label}-{}-{n}", std::process::id()));
    std::fs::create_dir_all(&p).unwrap();
    Dir(p)
}

fn spec(name: &str, description: &str) -> ToolSpec {
    ToolSpec {
        name: name.into(),
        description: description.into(),
        params: serde_json::json!({"type": "object", "properties": {}}),
        toolset: Toolset::Coding,
    }
}

fn host(dir: &Path) -> SessionHost {
    SessionHost::open_with_clock(
        &dir.join("events.jsonl"),
        dir,
        "mock/recorded",
        telos_agent::approvals::NamedMode::new(Some(ApprovalMode::Sovereign)),
        Toolset::Coding,
        "w05",
        None,
        Box::new(FakeClock::new(ClockTriad::new(0, 0, 0))),
    )
    .expect("open session host")
}

fn tags(events: &[telos_agent::types::Event]) -> Vec<&'static str> {
    events.iter().map(|e| e.kind.tag()).collect()
}

/// Control `ctrl-w05-schema-reorder`.
///
/// Mutation that must redden it: drop the tools bytes from the snapshot hash
/// (e.g. `StablePrefix::new` sets `tools_bytes = Vec::new()`) — the two
/// reordered snapshots then share a `CacheHash` and the first assertion fails.
#[test]
fn ctrl_w05_schema_reorder() {
    let a = vec![spec("read", "Read."), spec("write", "Write.")];
    let b = vec![spec("write", "Write."), spec("read", "Read.")];
    let pa = StablePrefix::new("sys", &a);
    let pb = StablePrefix::new("sys", &b);
    assert_ne!(
        pa.cache_hash(),
        pb.cache_hash(),
        "a schema reorder MUST change the snapshot CacheHash"
    );
    assert_ne!(pa.tools_block_id(), pb.tools_block_id());

    // The cause is derived from the projection difference, never declared.
    let sa = AppendOnlyLog::from_stable(&pa).shape("deepseek/deepseek-chat", "ctx", 0);
    let sb = AppendOnlyLog::from_stable(&pb).shape("deepseek/deepseek-chat", "ctx", 0);
    let d = sa.diff(&sb);
    assert_eq!(d.cause, Some(BreakCause::ToolsChanged));
    assert_eq!(d.shared_prefix_len, 1, "the system block still shares");
    assert_ne!(sa.prefix_hash, sb.prefix_hash);
}

/// Control `ctrl-w05-breaker`.
///
/// Mutation that must redden it: remove the `saved < min_saved` trip from
/// `CompactionBreaker::record` — the failing fixture then exhausts all rungs
/// and stops with `AttemptBudget`/`Exhausted` instead of `NoProgress`.
#[test]
fn ctrl_w05_breaker() {
    struct Failing;
    impl CompactStep for Failing {
        fn apply(&mut self, _strategy: CompactionStrategy) -> StepResult {
            StepResult {
                tokens_after: 900,
                cache_break: Some(BreakCause::Compaction),
            }
        }
    }

    let mut lineage = BoundaryLineage::new();
    let mut ladder = CompactionLadder::standard();
    let mut breaker = CompactionBreaker::new(BreakerPolicy {
        max_attempts: 3,
        min_saved: 1,
    });
    let outcome = telos_agent::prompt::run_ladder(
        &mut lineage,
        &mut Failing,
        &mut ladder,
        &mut breaker,
        telos_agent::prompt::LadderRequest {
            turn: 0,
            trigger: CompactionTrigger::Auto,
            tokens_before: 900,
            target: 100,
        },
    )
    .expect("the boundary is recorded even when the breaker trips");
    assert_eq!(
        outcome.stop,
        LadderStop::Breaker(BreakerTrip::NoProgress),
        "the breaker MUST stop the failing fixture on the first no-progress rung"
    );
    assert_eq!(outcome.attempts.len(), 1, "bounded: one rung, not a loop");
    assert_eq!(lineage.boundaries().len(), 1);
}

/// Control `ctrl-w05-snapshot-rebuild`.
///
/// Mutation that must redden it: fold a volatile nonce (counter/time) into the
/// snapshot bytes — the two rebuilds then differ.
#[test]
fn ctrl_w05_snapshot_rebuild() {
    let tools = vec![spec("read", "Read."), spec("shell", "Run.")];
    let a = StablePrefix::new("you are intent", &tools);
    let b = StablePrefix::new("you are intent", &tools);
    assert_eq!(a.cache_hash(), b.cache_hash());
    let abytes: Vec<Vec<u8>> = a.blocks().iter().map(|bl| bl.bytes().to_vec()).collect();
    let bbytes: Vec<Vec<u8>> = b.blocks().iter().map(|bl| bl.bytes().to_vec()).collect();
    assert_eq!(
        abytes, bbytes,
        "identical inputs MUST rebuild byte-identically"
    );

    // Long-run property: 64 rebuilds stay byte-identical.
    for _ in 0..64 {
        let again = StablePrefix::new("you are intent", &tools);
        assert_eq!(again.cache_hash(), a.cache_hash());
        assert_eq!(
            again
                .blocks()
                .iter()
                .map(|bl| bl.bytes().to_vec())
                .collect::<Vec<_>>(),
            abytes
        );
    }
}

/// A pass that declares more than the budget; `curate` must never run.
struct Costly;
impl CurationPass for Costly {
    fn estimate(&self) -> CurationCost {
        CurationCost {
            ops: 9,
            tokens: 1_000,
        }
    }
    fn curate(&mut self, _ctx: &CurationContext<'_>) -> Result<CurationReceipt, CurationError> {
        panic!("an over-budget pass MUST NOT run");
    }
}

/// Control `ctrl-w05-curation-skip`.
///
/// Mutation that must redden it: drop the `host.append(MemoryCurationSkipped)`
/// in `run_curation_and_record` — the replay then finds no skip events.
#[test]
fn ctrl_w05_curation_skip() {
    let dir = workdir("curation");
    let mut h = host(&dir.0);
    let budget = CurationBudget::new(4, 100);
    let ids: Vec<String> = Vec::new();
    let ctx = CurationContext {
        turn: 0,
        boundary_id: "b1",
        memory_ids: &ids,
    };

    let absent = run_curation_and_record(&mut h, None, &budget, &ctx).expect("absent skip");
    assert_eq!(absent.skip_reason(), Some(CurationSkipReason::Absent));

    let mut costly = Costly;
    let over = run_curation_and_record(
        &mut h,
        Some(&mut costly as &mut dyn CurationPass),
        &budget,
        &ctx,
    )
    .expect("over-budget skip");
    assert_eq!(over.skip_reason(), Some(CurationSkipReason::OverBudget));

    let replayed = eventlog::replay(&dir.0.join("events.jsonl")).expect("replay");
    let skips: Vec<_> = replayed
        .events
        .iter()
        .filter_map(|e| match &e.kind {
            EventKind::MemoryCurationSkipped(s) => Some(s.clone()),
            _ => None,
        })
        .collect();
    assert_eq!(skips.len(), 2, "both skips were recorded as events");
    assert_eq!(skips[0].reason, CurationSkipReason::Absent);
    assert_eq!(skips[0].declared_ops, None, "unknown is omitted, not zero");
    assert_eq!(skips[1].reason, CurationSkipReason::OverBudget);
    assert_eq!(skips[1].declared_ops, Some(9));
    assert_eq!(skips[1].budget_ops, Some(4));
}

/// Control `ctrl-w05-boundary-lineage` (with W04 resume).
///
/// Mutation that must redden it: make `BoundaryLineage::push` skip the
/// predecessor check — a boundary with a forged `prev_boundary_id` then
/// replays instead of being refused.
#[test]
fn ctrl_w05_boundary_lineage() {
    let dir = workdir("lineage");
    let mut h = host(&dir.0);
    let mut lineage = BoundaryLineage::new();
    for (turn, strategy) in [
        (0u64, CompactionStrategy::DigestOldest),
        (1, CompactionStrategy::SummarizeOldest),
    ] {
        let boundary = lineage.next(turn, CompactionTrigger::Auto, strategy, 900, 500);
        h.append(boundary.to_event(Some(BreakCause::Compaction)))
            .expect("append boundary");
        lineage.push(boundary).expect("chain the boundary");
    }

    // Resume (W04 replay) rebuilds the same chain from the log.
    let replayed = eventlog::replay(&dir.0.join("events.jsonl")).expect("replay");
    let resumed = BoundaryLineage::from_events(&replayed.events).expect("lineage survives resume");
    assert_eq!(resumed.boundaries(), lineage.boundaries());
    assert_eq!(
        resumed.boundaries()[1].prev_boundary_id.as_deref(),
        Some(resumed.boundaries()[0].boundary_id.as_str())
    );
}

/// T2 integration: a live tool-set change mid-turn must not invalidate the
/// already-sent prefix; the second request re-sends the retained definitions
/// and the change is recorded once.
#[test]
fn tool_set_change_mid_turn_retains_the_sent_prefix() {
    struct Scripted {
        calls: Rc<RefCell<Vec<TurnRequest>>>,
    }
    impl ChatProvider for Scripted {
        fn stream_turn(&mut self, req: &TurnRequest) -> Result<TurnResponse, ProviderError> {
            self.calls.borrow_mut().push(req.clone());
            if self.calls.borrow().len() == 1 {
                Ok(TurnResponse {
                    content: "thinking".into(),
                    tool_calls: vec![ToolCall {
                        call_id: "c1".into(),
                        name: "think".into(),
                        args: serde_json::json!({"thought": "check"}),
                    }],
                    finish: "tool_calls".into(),
                    ..Default::default()
                })
            } else {
                Ok(TurnResponse {
                    content: "done".into(),
                    finish: "stop".into(),
                    ..Default::default()
                })
            }
        }
    }

    /// Returns the bound set for the first two observations, then a grown set.
    struct Shifty {
        inner: SessionHost,
        first: Vec<ToolSpec>,
        second: Vec<ToolSpec>,
        observed: Cell<u32>,
    }
    impl Host for Shifty {
        fn approval_mode(&self) -> ApprovalMode {
            self.inner.approval_mode()
        }
        fn toolset(&self) -> Toolset {
            self.inner.toolset()
        }
        fn tool_specs(&self) -> &[ToolSpec] {
            let n = self.observed.get() + 1;
            self.observed.set(n);
            if n <= 2 {
                &self.first
            } else {
                &self.second
            }
        }
        fn cancelled(&self) -> bool {
            self.inner.cancelled()
        }
        fn append(&mut self, kind: EventKind) -> Result<telos_agent::types::Event, AgentError> {
            self.inner.append(kind)
        }
        fn execute(&mut self, call: &ToolCall) -> ToolResult {
            self.inner.execute(call)
        }
    }

    let dir = workdir("retention");
    let inner = host(&dir.0);
    let first = inner.tool_specs().to_vec();
    let mut second = first.clone();
    second.push(spec("read_extra", "An extra tool registered mid-turn."));
    let calls = Rc::new(RefCell::new(Vec::new()));
    let mut shifty = Shifty {
        inner,
        first: first.clone(),
        second,
        observed: Cell::new(0),
    };
    let mut provider = Scripted {
        calls: Rc::clone(&calls),
    };

    let config = RunConfig {
        model: ModelRef::parse("mock/recorded").unwrap(),
        system_prompt: Some("sys".into()),
    };
    let result = run_session(
        &mut shifty,
        &mut provider,
        TurnInput::User { text: "go".into() },
        &config,
        &LoopLimits::default(),
    )
    .expect("run completes");
    assert_eq!(result.final_message, "done");

    let request_tools: Vec<Vec<String>> = calls
        .borrow()
        .iter()
        .map(|r| r.tools.iter().map(|t| t.name.clone()).collect())
        .collect();
    assert_eq!(request_tools.len(), 2, "two model calls");
    assert_eq!(
        request_tools[0], request_tools[1],
        "the already-sent prefix's tool definitions MUST be retained"
    );
    let first_names: Vec<String> = first.iter().map(|t| t.name.clone()).collect();
    assert_eq!(request_tools[1], first_names, "the retained set is re-sent");

    let replayed = eventlog::replay(&dir.0.join("events.jsonl")).expect("replay");
    let retentions: Vec<_> = replayed
        .events
        .iter()
        .filter_map(|e| match &e.kind {
            EventKind::ToolRetention(r) => Some(r.clone()),
            _ => None,
        })
        .collect();
    assert_eq!(
        retentions.len(),
        1,
        "the retention is recorded exactly once"
    );
    assert_eq!(retentions[0].retained_tools, first_names);
    assert_ne!(retentions[0].retained_hash, retentions[0].live_hash);

    // The compaction kinds remain additive: every W05 event tag is present in
    // the tag vocabulary the log relies on.
    assert!(tags(&replayed.events).contains(&"tool_retention"));
}
