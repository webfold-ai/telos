//! W10 T4 — the compaction boundary walk: compact a prompt over the threshold
//! toward half of it, then curate memory and report hygiene at the boundary.
//!
//! Four things live here and nothing else: when the walk runs at all
//! ([`compact_and_curate`]), how one ladder rung rewrites the wire conversation
//! ([`WireCompactStep`]), the wall clock the curation receipts are stamped from
//! ([`now_ms`]), and the drift observation the hygiene verdict reads
//! ([`scan_drift`]). The threshold it is driven against is DERIVED in
//! [`super::window`] from the routed model's declared context window, and the
//! two step boundaries that call the walk are the loop's wiring and stay in
//! `model_loop.rs`, which imports [`compact_and_curate`] from this module.
//! Nothing here is public API: the loop's own surface is unchanged by the split.

use super::window;
use crate::emission::projection::project_with_memory;
use crate::memory::events::{MemoryCuratedEvent, MemoryHygieneEvent};
use crate::prompt::{CompactStep, CompactionStrategy, StepResult};
use crate::providers::WireMessage;
use crate::types::{AgentError, EventKind, Host};

/// W10 T4 — compact the prompt toward the threshold and run the memory-curation
/// pass at the boundary. The compaction walk is the W05 ladder (cheapest first,
/// bounded by the circuit breaker); the curation pass is
/// [`crate::memory::MemoryCurationPass`]. A missing store is reported as
/// `memory_curation_skipped` (absent) by [`run_curation_and_record`], never a
/// silent ignore; an over-budget pass is a skip too. The hygiene summary is
/// appended after the pass, so a compaction leaving the stale ratio above the
/// pre-registered bound is visible (and a red control in the integration test).
pub(super) fn compact_and_curate(
    host: &mut impl Host,
    stable: &crate::prompt::StablePrefix,
    messages: &mut Vec<WireMessage>,
    protected_prefix_len: usize,
    turn: u64,
    session: &str,
    routed: &crate::providers::ModelRef,
) -> Result<(), AgentError> {
    use crate::prompt::{
        run_curation_and_record, BoundaryLineage, BreakerPolicy, CompactionBreaker,
        CompactionLadder, CompactionTrigger, CurationContext, CurationOutcome, LadderRequest,
    };

    let memory = host.memory_block();
    let first = project_with_memory(stable, messages, memory.as_deref());
    let Some(tokens_before) = first.prompt_tokens else {
        // An unknown total is never a zero: do not compact on a fabricated count.
        return Ok(());
    };
    // The threshold is DERIVED from the window `routed` declares, with the
    // output ceiling the request itself declares held back inside it. An adapter
    // that declares no window is refused by name and the walk does not compact —
    // the same shape as the unknown total above, and never the retired constant.
    let reserved_output = crate::providers::LOOP_REQUEST_BOUND.output_tokens;
    let budget = match window::budget_for(routed, reserved_output) {
        Ok(budget) => budget,
        Err(_) => return Ok(()),
    };
    if tokens_before <= budget.threshold_tokens {
        return Ok(());
    }
    let target = budget.target_tokens;
    let model = crate::model_switch::current_model(host.events()).unwrap_or_default();
    let context = crate::prompt::context_digest(session, None);
    let model_hash = crate::prompt::model_hash(&model);
    let prev_shape = first.shape(&model_hash, &context, 0);
    let mut lineage = BoundaryLineage::from_events(host.events())
        .map_err(|e| AgentError::Usage(format!("boundary lineage: {e}")))?;
    let mut ladder = CompactionLadder::standard();
    let mut breaker = CompactionBreaker::new(BreakerPolicy::default());
    let outcome = {
        let mut step = WireCompactStep {
            stable,
            messages,
            protected_prefix_len,
            memory: memory.clone(),
            prev_shape,
            model_hash,
            context_digest: context,
            last_tokens: tokens_before,
        };
        crate::prompt::run_ladder(
            &mut lineage,
            &mut step,
            &mut ladder,
            &mut breaker,
            LadderRequest {
                turn,
                trigger: CompactionTrigger::Auto,
                tokens_before,
                target,
            },
        )
        .map_err(|e| AgentError::Usage(format!("compaction: {e}")))?
    };
    let Some(boundary) = outcome.boundary else {
        return Ok(());
    };
    let cause = outcome.attempts.last().and_then(|a| a.cache_break);
    host.append(boundary.to_event(cause))?;

    // Memory curation at the boundary. The store, the budget and the session are
    // the only inputs; the pass derives every class from its write path.
    let budget = crate::memory::curation_budget();
    let now = now_ms();
    let memory_ids: Vec<String> = host
        .memory_store()
        .and_then(|store| store.load().ok())
        .map(|records| records.into_iter().map(|r| r.memory_id).collect())
        .unwrap_or_default();
    let ctx = CurationContext {
        turn,
        boundary_id: &boundary.boundary_id,
        memory_ids: &memory_ids,
    };
    let store = host.memory_store();
    let mut pass = store
        .clone()
        .map(|store| crate::memory::MemoryCurationPass::new(store, session, now));
    if let Some(pass) = pass.as_mut() {
        let outcome = run_curation_and_record(
            host,
            Some(pass as &mut dyn crate::prompt::CurationPass),
            &budget,
            &ctx,
        )?;
        if let CurationOutcome::Ran(_) = &outcome {
            for receipt in &pass.receipts {
                host.append(EventKind::MemoryCurated(Box::new(MemoryCuratedEvent {
                    session: session.to_string(),
                    turn,
                    boundary_id: boundary.boundary_id.clone(),
                    op: receipt.op.clone(),
                    from: receipt.from.clone(),
                    to: receipt.to.clone(),
                    reason: receipt.reason.clone(),
                    evidence: receipt.evidence.clone(),
                    receipt_id: receipt.receipt_id.clone(),
                })))?;
            }
        }
    } else {
        run_curation_and_record(host, None, &budget, &ctx)?;
    }

    // Hygiene summary (T5): the stale ratio against the pre-registered bound,
    // read over the drift the boundary observes. `hygiene` observes nothing, so
    // a fact whose supporting file moved would stay review-only for ever and the
    // `Expiry::FileSupport` rule would fire on no path; the drift-aware entry
    // makes it fire here.
    if let Some(store) = &store {
        if let Ok(records) = store.load() {
            let drift = scan_drift(store, records.as_slice());
            let h = telos_core::memory::hygiene::hygiene_with_drift(
                records.as_slice(),
                &drift,
                now,
                telos_core::memory::MEMORY_RETENTION_MS,
            );
            host.append(EventKind::MemoryHygiene(Box::new(MemoryHygieneEvent {
                session: session.to_string(),
                turn,
                boundary_id: boundary.boundary_id.clone(),
                live: h.live,
                stale: h.stale,
                stale_ratio_permille: h.stale_ratio_permille(),
                bound_permille: telos_core::memory::STALE_RATIO_BOUND_PERMILLE,
                orphans: h.orphans,
                max_chain_depth: h.max_chain_depth,
                within_bound: h.within_bound(),
            })))?;
        }
    }
    Ok(())
}

/// The drift the hygiene verdict reads at the boundary: the state on disk of
/// every supporting file this snapshot names, scanned under the project root.
/// One [`FileDrift::scan`] per boundary, which is one `verify_baseline` read
/// per distinct path — named trust (`docs/TRUST.md` #4) like every other file
/// read in this crate.
///
/// The root is the store's own path with [`PROJECT_STORE`] stripped — the
/// project dir the store was opened over — so the scan resolves the same
/// project-relative references the memory tool wrote them against. A store not
/// rooted at that suffix (a global store, a hand-built path) has no root to
/// resolve under and yields no observation: a wrong root would report every
/// support file missing and stale every fact naming one, which is worse than the
/// review-only reading an empty observation gives.
fn scan_drift(
    store: &telos_core::memory::MemoryStore,
    records: &[telos_core::memory::MemoryRecord],
) -> telos_core::memory::hygiene::FileDrift {
    let path = store.path();
    // `PROJECT_STORE` is two components (`.intent/memory.jsonl`), so the root is
    // the second ancestor once the whole suffix matches component-wise.
    let root = if path.ends_with(telos_core::memory::PROJECT_STORE) {
        path.ancestors().nth(2)
    } else {
        None
    };
    match root {
        Some(root) => telos_core::memory::hygiene::FileDrift::scan(root, records),
        None => telos_core::memory::hygiene::FileDrift::new(),
    }
}

/// The wire-level compaction rewrite engine the ladder drives. Each rung
/// rewrites `messages`, re-projects with the pinned tokenizer, and **derives**
/// the cache break by comparing prefix shapes (never a declared cause).
struct WireCompactStep<'a> {
    stable: &'a crate::prompt::StablePrefix,
    messages: &'a mut Vec<WireMessage>,
    protected_prefix_len: usize,
    memory: Option<Vec<u8>>,
    prev_shape: telos_core::cache::PrefixShape,
    model_hash: String,
    context_digest: String,
    last_tokens: u64,
}

impl CompactStep for WireCompactStep<'_> {
    fn apply(&mut self, strategy: CompactionStrategy) -> StepResult {
        match strategy {
            CompactionStrategy::DropToolResults => drop_tool_results(self.messages),
            CompactionStrategy::DigestOldest => {
                let keep = (self.messages.len() / 2).max(1);
                self.digest_oldest(keep);
            }
            CompactionStrategy::SummarizeOldest => {
                self.digest_oldest(1);
            }
        }
        let projection = project_with_memory(self.stable, self.messages, self.memory.as_deref());
        let next = projection.shape(&self.model_hash, &self.context_digest, 0);
        let cause = telos_core::cache::diff(&self.prev_shape, &next).cause;
        self.prev_shape = next;
        let tokens_after = projection.prompt_tokens.unwrap_or(self.last_tokens);
        self.last_tokens = tokens_after;
        StepResult {
            tokens_after,
            cache_break: cause,
        }
    }
}

/// A dropped tool result MUST keep an evidence reference, never a bare
/// placeholder: a bounded prefix, the byte length and a content digest, so the
/// agent knows WHAT it already learned and re-reads only deliberately. Replacing
/// the content with an empty placeholder is the wheel — the agent re-reads the
/// same file, the result is dropped again, forever (measured 2026-10-05: 15
/// compactions of `drop_tool_results`, zero landings; `docs/ARCHITECTURE.md` §17).
fn digest_dropped_result(content: &str) -> String {
    const KEEP_CHARS: usize = 240;
    let digest = telos_core::store::sha256_hex(content.as_bytes());
    let head: String = content.chars().take(KEEP_CHARS).collect();
    format!(
        "[tool result compacted: {} bytes, sha256:{digest}; first {KEEP_CHARS} chars kept]\n{head}",
        content.len()
    )
}

/// The `DropToolResults` rung: replace every tool result with its evidence
/// reference. Free — so the rewrite is testable without a whole wire step, and so
/// a mutation that reverts it to a bare placeholder reddens the test instead of
/// hiding behind a helper it no longer calls.
fn drop_tool_results(messages: &mut [WireMessage]) {
    for message in messages.iter_mut() {
        if message.role == "tool" {
            message.content = digest_dropped_result(&message.content);
        }
    }
}

impl WireCompactStep<'_> {
    /// Remove the oldest complete tool-call exchanges after the immutable
    /// initial prefix. The scan is over wire strings and IDs, so it is a named
    /// trust boundary; the integer cut choice is in `conversation`. For n
    /// messages and batches of sizes b_j, this costs O(n + sum(b_j²)) string-ID
    /// comparisons and allocates n+1 boundary bits; the scan stops at the
    /// first malformed batch.
    fn digest_oldest(&mut self, keep: usize) {
        let total = self.messages.len();
        let mut safe = vec![false; total.saturating_add(1)];
        let prefix = self.protected_prefix_len.min(total);
        safe[prefix] = true;
        let mut index = prefix;
        while index < total {
            let message = &self.messages[index];
            if message.role == "user" {
                index += 1;
                continue;
            }
            if message.role != "assistant" || message.tool_calls.is_empty() {
                break;
            }

            let Some(end) = index
                .checked_add(1)
                .and_then(|n| n.checked_add(message.tool_calls.len()))
            else {
                break;
            };
            if end > total || !self.batch_is_closed(index, end) {
                break;
            }
            safe[end] = true;
            index = end;
        }
        let cut =
            crate::conversation::choose_suffix_cut(total, prefix, keep, &safe).unwrap_or(prefix);
        let drained = cut.saturating_sub(prefix);
        if drained > 0 {
            self.messages.drain(prefix..cut);
            self.messages.insert(
                prefix,
                WireMessage {
                    role: "user".into(),
                    content: format!("[compacted: {drained} earlier exchange messages coalesced]"),
                    tool_calls: Vec::new(),
                    tool_call_id: None,
                },
            );
        }
    }

    /// Validate one assistant batch and its immediately following results.
    /// Calls and results must form the same unique ID set, independent of
    /// result ordering.
    fn batch_is_closed(&self, start: usize, end: usize) -> bool {
        let calls = &self.messages[start].tool_calls;
        for (offset, call) in calls.iter().enumerate() {
            if calls[..offset]
                .iter()
                .any(|prior| prior.call_id == call.call_id)
            {
                return false;
            }
        }
        for result_index in start + 1..end {
            let result = &self.messages[result_index];
            if result.role != "tool" {
                return false;
            }
            let Some(id) = result.tool_call_id.as_deref() else {
                return false;
            };
            if !calls.iter().any(|call| call.call_id == id)
                || self.messages[start + 1..result_index]
                    .iter()
                    .any(|prior| prior.tool_call_id.as_deref() == Some(id))
            {
                return false;
            }
        }
        true
    }
}

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::{digest_dropped_result, drop_tool_results};
    use crate::providers::WireMessage;

    fn tool_result(content: String) -> WireMessage {
        WireMessage {
            role: "tool".into(),
            content,
            tool_calls: Vec::new(),
            tool_call_id: Some("call_0".into()),
        }
    }

    /// The rung MUST keep an evidence reference. CONTROL: revert `drop_tool_results`
    /// to the bare `"[tool result dropped by compaction]"` placeholder and this
    /// reddens on every assertion — the wheel that produced 15 compactions and zero
    /// landings on 2026-10-05. This drives the RUNG (the rewrite the ladder calls),
    /// not the helper in isolation, so a mutation of the rung is caught.
    #[test]
    fn the_drop_rung_keeps_an_evidence_reference() {
        let content = "fn main() {}\n".repeat(500);
        let mut messages = vec![
            tool_result(content.clone()),
            WireMessage {
                role: "user".into(),
                content: "keep me".into(),
                tool_calls: Vec::new(),
                tool_call_id: None,
            },
        ];
        drop_tool_results(&mut messages);

        let kept = &messages[0].content;
        assert!(
            kept.contains(&format!("{} bytes", content.len())),
            "byte length kept: {kept}"
        );
        assert!(kept.contains("sha256:"), "content digest kept: {kept}");
        assert!(
            kept.contains("first 240 chars kept"),
            "bounded prefix named: {kept}"
        );
        let digest = telos_core::store::sha256_hex(content.as_bytes());
        assert!(kept.contains(&digest), "the digest covers the whole result");
        assert_eq!(
            messages[1].content, "keep me",
            "a non-tool message is untouched"
        );
    }

    /// Two results that share a prefix but differ later must digest apart — a
    /// kept-prefix-only scheme would collide and lose the distinction.
    #[test]
    fn prefixes_that_match_still_digest_apart() {
        let a = format!("{}ALPHA", "p".repeat(400));
        let b = format!("{}BETA", "p".repeat(400));
        assert_ne!(
            digest_dropped_result(&a),
            digest_dropped_result(&b),
            "equal prefixes must still digest apart"
        );
    }

    // ------------------------------------------------------------ spike
    //
    // `SummarizeOldest` is `digest_oldest(1)` (the rung match arm at
    // `WireCompactStep::apply`), so it removes every message from the protected
    // prefix to the last safe cut and writes ONE `user` marker naming a COUNT.
    // These drive the real rung — the same `CompactStep::apply` the ladder calls
    // and read what survives.

    use crate::prompt::{CompactStep, CompactionStrategy, StablePrefix};
    use crate::providers::WireToolCall;
    use telos_core::cache::PrefixShape;

    const FINDING: &str = "FINDING-0 the decisive answer is 42";

    // ------------------------------------------------------- P0b: standing directives
    //
    // The frozen prefix (system prompt + instructions block) and the mid-conversation
    // directive (a steer admitted at a step boundary) are the two standing
    // directives. Both are read from the REAL loop through `run_session`, over a
    // REAL `Host` and a REAL `ChatProvider`, so what is asserted is the wire
    // conversation the model is handed and the `prompt_block` rows the record
    // carries — never a hand-built stand-in for either.

    use crate::emission::projection::project_with_instructions_and_memory;
    use crate::model_loop::{LoopLimits, RunConfig};
    use crate::providers::retry::ProviderError;
    use crate::providers::{ChatProvider, TurnRequest, TurnResponse};
    use crate::types::{
        AgentError, Event, EventKind, Host, ToolCall, ToolResult, ToolSpec, Toolset, TurnInput,
    };
    use telos_core::stats::prefix::BlockKind;

    const SYSTEM_MARKER: &str = "STANDING-DIRECTIVE-MARKER";
    const INSTRUCTIONS_MARKER: &str = "AGENTS-DIRECTIVE-MARKER";

    /// Filler that pushes a wire conversation over the DERIVED threshold
    /// (`model_loop::window`) with room to spare, so the boundary fires
    /// rather than sitting under the threshold.
    fn bulk(repeats: usize) -> String {
        "compaction filler line that the pinned tokenizer must actually count. ".repeat(repeats)
    }

    /// One tool result per call, each carrying `bulk` bytes. The result is
    /// dispatched through the ONE seam, so the wire `tool` message is the frozen
    /// append format and not a hand-written string.
    fn big_call(call_id: &str, repeats: usize) -> ToolCall {
        ToolCall {
            call_id: call_id.into(),
            name: "read".into(),
            args: serde_json::json!({ "paths": ["bulk.txt"], "repeats": repeats }),
        }
    }

    /// A host that answers the tools itself (so the seam needs no operator and no
    /// on-disk fixture), declares one read-only spec so the name validates, and
    /// carries the two directive blocks. It records every event, so the test can
    /// read the `prompt_block` rows the emitter wrote.
    struct DirectiveHost {
        events: Vec<Event>,
        specs: Vec<ToolSpec>,
        steers: Vec<String>,
        repeats: usize,
        deployment: (
            crate::host::CurrentDeployment,
            crate::host::DeploymentAuthority,
        ),
    }

    /// The one read-only spec, so `seam::dispatch_core`'s validate stage admits
    /// the name this fixture calls.
    fn read_spec() -> Vec<ToolSpec> {
        vec![ToolSpec {
            name: "read".into(),
            description: "read a file".into(),
            params: serde_json::json!({ "type": "object", "properties": {} }),
            toolset: Toolset::Coding,
        }]
    }

    fn directive_host(repeats: usize, steers: Vec<&str>) -> DirectiveHost {
        DirectiveHost {
            events: Vec::new(),
            specs: read_spec(),
            steers: steers.into_iter().map(str::to_string).collect(),
            repeats,
            deployment: crate::host::stub_deployment(7, "compaction-directive-fixture"),
        }
    }

    /// The run configuration whose system prompt carries the first standing
    /// directive.
    fn directive_config() -> RunConfig {
        RunConfig {
            model: crate::providers::ModelRef::parse("mock/recorded")
                .expect("the model label parses"),
            system_prompt: Some(format!(
                "you are the session. {SYSTEM_MARKER}: never widen the scope."
            )),
        }
    }

    impl Host for DirectiveHost {
        fn approval_mode(&self) -> crate::types::ApprovalMode {
            crate::types::ApprovalMode::Sovereign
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
            let seq = self.events.len() as u64;
            let event = Event::new(seq, kind);
            self.events.push(event.clone());
            Ok(event)
        }
        fn execute(&mut self, call: &ToolCall) -> ToolResult {
            ToolResult {
                call_id: call.call_id.clone(),
                ok: true,
                output: bulk(self.repeats),
                error: None,
            }
        }
        fn events(&self) -> &[Event] {
            &self.events
        }
        /// The instructions block: the second standing directive, discovered from
        /// `AGENTS.md` on a real host and a fixture here.
        fn instructions_block(&self) -> Option<Vec<u8>> {
            Some(format!("# project\n\n{INSTRUCTIONS_MARKER}\n").into_bytes())
        }
        /// The steer queue: the mid-conversation standing directive, admitted at
        /// the step boundary exactly as `SessionHost::poll_steer` admits it.
        fn poll_steer(&mut self) -> Option<String> {
            if self.steers.is_empty() {
                None
            } else {
                Some(self.steers.remove(0))
            }
        }
        // INTENT-W44: the seam's authority gate is mandatory in every mode, so
        // this host names a current deployment and the authority that admits it —
        // the same fixture pair the loop tests install.
        fn current_deployment(&self) -> Option<crate::host::CurrentDeployment> {
            Some(self.deployment.0.clone())
        }
        fn deployment_authority(&self) -> Option<&crate::host::DeploymentAuthority> {
            Some(&self.deployment.1)
        }
    }

    /// A provider that answers `tool_calls` exchanges with one big tool call
    /// each, then a plain text answer. It keeps every request, so the test reads
    /// the wire the loop actually built rather than a reconstruction.
    struct BulkProvider {
        requests: Vec<TurnRequest>,
        exchanges: usize,
        calls: usize,
        repeats: usize,
    }

    impl ChatProvider for BulkProvider {
        fn stream_turn(&mut self, request: &TurnRequest) -> Result<TurnResponse, ProviderError> {
            self.requests.push(request.clone());
            self.calls += 1;
            if self.calls <= self.exchanges {
                Ok(TurnResponse {
                    content: format!("working {}", self.calls),
                    tool_calls: vec![big_call(&format!("call_{}", self.calls), self.repeats)],
                    finish: "tool_calls".into(),
                    ..TurnResponse::default()
                })
            } else {
                Ok(TurnResponse {
                    content: "done".into(),
                    finish: "stop".into(),
                    ..TurnResponse::default()
                })
            }
        }
    }

    fn plain(role: &str, content: String) -> WireMessage {
        WireMessage {
            role: role.into(),
            content,
            tool_calls: Vec::new(),
            tool_call_id: None,
        }
    }

    /// One closed exchange: an assistant batch of one call, then its result.
    fn batch(tag: &str, result: String) -> Vec<WireMessage> {
        vec![
            WireMessage {
                role: "assistant".into(),
                content: format!("batch {tag}"),
                tool_calls: vec![WireToolCall {
                    call_id: format!("call_{tag}"),
                    name: "read".into(),
                    args: "{}".into(),
                    provider_extra: None,
                }],
                tool_call_id: None,
            },
            WireMessage {
                role: "tool".into(),
                content: result,
                tool_calls: Vec::new(),
                tool_call_id: Some(format!("call_{tag}")),
            },
        ]
    }

    /// The rung under test, bound to `messages`, with the frozen prefix the
    /// loop builds at the first step boundary.
    fn rung<'a>(
        stable: &'a StablePrefix,
        messages: &'a mut Vec<WireMessage>,
        protected_prefix_len: usize,
    ) -> super::WireCompactStep<'a> {
        super::WireCompactStep {
            stable,
            messages,
            protected_prefix_len,
            memory: None,
            prev_shape: PrefixShape::new("model", "ctx", 0, Vec::new()),
            model_hash: "model".into(),
            context_digest: "ctx".into(),
            last_tokens: 10_000,
        }
    }

    /// Everything the surviving prompt still says about the destroyed span.
    fn survivors(messages: &[WireMessage]) -> String {
        messages
            .iter()
            .map(|m| m.content.as_str())
            .collect::<Vec<_>>()
            .join("\n")
    }

    /// SPIKE a decisive finding in the OLDEST exchange is gone from the
    /// prompt after one `SummarizeOldest`, and the marker that names the loss
    /// names only a COUNT: no turn, no boundary id, no digest, no record path.
    #[test]
    fn spike_summarize_oldest_removes_the_span_and_leaves_a_count() {
        let stable = StablePrefix::new("system", &[]);
        let mut messages = vec![plain("system", "SYS".into()), plain("user", "TASK".into())];
        for i in 0..3 {
            let result = if i == 0 {
                FINDING.to_string()
            } else {
                format!("result {i}")
            };
            messages.extend(batch(&format!("b{i}"), result));
        }
        assert_eq!(messages.len(), 8);

        let before = messages.len();
        let mut step = rung(&stable, &mut messages, 2);
        let _ = step.apply(CompactionStrategy::SummarizeOldest);

        let text = survivors(&messages);
        assert!(
            !text.contains(FINDING),
            "the decisive finding survives in the prompt: {text}"
        );
        assert!(!text.contains("sha256:"), "no digest survives: {text}");
        assert_eq!(messages[2].role, "user");
        assert_eq!(
            messages[2].content, "[compacted: 4 earlier exchange messages coalesced]",
            "the marker is a count and nothing else"
        );
        assert!(
            messages.len() < before,
            "the rung removed messages: {} -> {}",
            before,
            messages.len()
        );
        // What survives is the protected prefix, the marker, and the newest batch.
        assert_eq!(messages[0].content, "SYS");
        assert_eq!(messages[1].content, "TASK");
        assert!(messages.last().expect("a tail").role == "tool");
    }

    /// SPIKE TWO compactions. The second drain takes the FIRST marker's
    /// own index (it sits at `protected_prefix_len`, inside the drained range),
    /// so the prompt's only record of loss is the LAST compaction's count: 11
    /// messages are gone and the prompt says 7.
    #[test]
    fn spike_two_compactions_lose_the_first_marker_and_its_count() {
        let stable = StablePrefix::new("system", &[]);
        let mut messages = vec![plain("system", "SYS".into()), plain("user", "TASK".into())];
        for i in 0..3 {
            let result = if i == 0 {
                FINDING.to_string()
            } else {
                format!("result {i}")
            };
            messages.extend(batch(&format!("a{i}"), result));
        }

        // Compaction 1.
        let mut step = rung(&stable, &mut messages, 2);
        let _ = step.apply(CompactionStrategy::SummarizeOldest);
        let marker_one = messages[2].content.clone();
        assert_eq!(
            marker_one,
            "[compacted: 4 earlier exchange messages coalesced]"
        );

        // The loop keeps working between boundaries (assistant body at
        // `model_loop.rs:686`, tool result at `:824`), then compacts again.
        for i in 3..6 {
            messages.extend(batch(&format!("a{i}"), format!("result {i}")));
        }

        // Compaction 2.
        let mut step = rung(&stable, &mut messages, 2);
        let _ = step.apply(CompactionStrategy::SummarizeOldest);

        let text = survivors(&messages);
        assert!(
            !text.contains(FINDING),
            "the decisive finding is recoverable from the prompt: {text}"
        );
        assert!(
            !text.contains("4 earlier exchange messages coalesced"),
            "the first marker's count survives: {text}"
        );
        assert_eq!(
            messages[2].content, "[compacted: 7 earlier exchange messages coalesced]",
            "only the LAST compaction's count is readable, not the total"
        );
        assert_eq!(
            messages
                .iter()
                .filter(|m| m.content.starts_with("[compacted:"))
                .count(),
            1,
            "exactly one marker, so one count, after two compactions"
        );
    }

    /// SPIKE rung 1's evidence reference does not survive rung 3 in the
    /// SAME walk. `drop_tool_results` writes bytes + sha256 + a 240-char head
    /// into the tool message; `digest_oldest` then drains that very message when
    /// it falls inside the cut, taking the reference with it.
    #[test]
    fn spike_summarize_oldest_destroys_rung_ones_evidence_reference() {
        let stable = StablePrefix::new("system", &[]);
        let mut messages = vec![plain("system", "SYS".into()), plain("user", "TASK".into())];
        for i in 0..3 {
            let result = if i == 0 {
                format!("{FINDING} {}", "detail ".repeat(200))
            } else {
                format!("result {i}")
            };
            messages.extend(batch(&format!("c{i}"), result));
        }

        // Rung 1 of the standard ladder: every tool result becomes a reference.
        let mut step = rung(&stable, &mut messages, 2);
        let _ = step.apply(CompactionStrategy::DropToolResults);
        let rung_one = survivors(&messages);
        let digests = rung_one.matches("sha256:").count();
        assert_eq!(digests, 3, "rung 1 references all 3 results: {rung_one}");
        let finding_digest = telos_core::store::sha256_hex(
            format!("{FINDING} {}", "detail ".repeat(200)).as_bytes(),
        );
        assert!(
            rung_one.contains(&finding_digest),
            "the decisive result is referenced before rung 3"
        );

        // Rung 3 of the same walk.
        let mut step = rung(&stable, &mut messages, 2);
        let _ = step.apply(CompactionStrategy::SummarizeOldest);
        let text = survivors(&messages);
        assert!(
            !text.contains(&finding_digest),
            "rung 3 kept the reference rung 1 wrote for a drained result: {text}"
        );
        assert!(
            !text.contains(FINDING),
            "rung 3 kept the digested content: {text}"
        );
        assert_eq!(
            text.matches("sha256:").count(),
            1,
            "only the reference past the cut survives: {text}"
        );
    }

    // ------------------------------------------------------------- P0b: STEP 1
    //
    // Helpers first. Every assertion below reads the RECORD (the `prompt_block`
    // and `compaction` rows the loop emitted) or the WIRE (the request the
    // provider received), so a passing test says what the model was actually
    // handed.

    /// The `(bytes, block_id, tokens)` a `prompt_block` row carries for `kind`,
    /// in emission order. Absent kind reads as `None` rather than an empty row.
    fn block_rows(events: &[Event], kind: BlockKind) -> Vec<(u64, String, Option<u64>)> {
        events
            .iter()
            .filter_map(|event| match &event.kind {
                EventKind::PromptBlock(block) if block.kind == kind => {
                    Some((block.bytes, block.block_id.clone(), block.tokens))
                }
                _ => None,
            })
            .collect()
    }

    /// The `compaction` rows on the record, in log order.
    fn compactions(events: &[Event]) -> Vec<(String, String)> {
        events
            .iter()
            .filter_map(|event| match &event.kind {
                EventKind::Compaction(row) => {
                    Some((row.boundary_id.clone(), row.strategy.as_str().to_string()))
                }
                _ => None,
            })
            .collect()
    }

    /// Every wire message body the provider was handed, joined: what the model
    /// could read on that request.
    fn wire_text(request: &TurnRequest) -> String {
        request
            .messages
            .iter()
            .map(|m| m.content.as_str())
            .collect::<Vec<_>>()
            .join("\n")
    }

    /// The frozen prefix blocks of one request, recomputed through the SAME
    /// projection the loop emits from. The system block is the stable prefix and
    /// the instructions block is the host's, so a compaction that touched either
    /// would move these bytes.
    fn frozen_blocks(
        stable: &StablePrefix,
        request: &TurnRequest,
        instructions: &[u8],
    ) -> (u64, u64) {
        let projection = project_with_instructions_and_memory(
            stable,
            &request.messages,
            Some(instructions),
            None,
        );
        let bytes = |kind: BlockKind| -> u64 {
            projection
                .blocks
                .iter()
                .find(|b| b.kind == kind)
                .map(|b| b.bytes)
                .unwrap_or_else(|| panic!("the projection carries no {kind:?} block"))
        };
        (bytes(BlockKind::System), bytes(BlockKind::Instructions))
    }

    /// The loop's own stable prefix for this fixture, so a test recomputes the
    /// frozen blocks from the same source the loop used.
    fn directive_stable() -> StablePrefix {
        StablePrefix::new(
            directive_config().system_prompt.clone().unwrap_or_default(),
            &read_spec(),
        )
    }

    /// STEP 1 — the INVARIANT: a compaction rewrites the pruneable suffix and
    /// NOTHING else. The `System` and `Instructions` block bytes are byte-identical
    /// before and after the boundary that fired.
    ///
    /// Driven through the real loop (`run_session`), the real seam (the tool call
    /// is dispatched, not simulated) and the real emitter, so the `prompt_block`
    /// rows compared here are the rows the record carries.
    #[test]
    fn prefix_bytes_survive_a_compaction() {
        // Enough filler that the conversation crosses the DERIVED threshold
        // (16_000 for the `mock/recorded` row) twice over, so the boundary is
        // unambiguous rather than marginal.
        const REPEATS: usize = 400;
        let mut host = directive_host(REPEATS, Vec::new());
        let mut provider = BulkProvider {
            requests: Vec::new(),
            exchanges: 4,
            calls: 0,
            repeats: REPEATS,
        };

        let result = crate::model_loop::run_session(
            &mut host,
            &mut provider,
            TurnInput::User {
                text: "read the bulk file four times".into(),
            },
            &directive_config(),
            &LoopLimits::default(),
        )
        .expect("the session runs");

        // Precondition, on the record: a `compaction` row was actually appended,
        // so the invariance below is measured across a boundary rather than
        // across nothing.
        let boundaries = compactions(&host.events);
        assert!(
            !boundaries.is_empty(),
            "CONTROL: the fixture must over-run the threshold, else nothing compacted"
        );

        // The frozen blocks, from the record's own `prompt_block` rows: the first
        // emission and the last, which straddle the boundary.
        let system = block_rows(&host.events, BlockKind::System);
        let instructions = block_rows(&host.events, BlockKind::Instructions);
        assert!(
            system.len() >= 2 && instructions.len() >= 2,
            "the fixture must emit the frozen blocks on both sides of the boundary: \
             {} system rows, {} instructions rows",
            system.len(),
            instructions.len()
        );
        assert_eq!(
            system.first(),
            system.last(),
            "the System block bytes moved across a compaction"
        );
        assert_eq!(
            instructions.first(),
            instructions.last(),
            "the Instructions block bytes moved across a compaction"
        );

        // The same two blocks recomputed from the WIRE, per request: identical
        // across every request the run issued, and carrying the markers, so the
        // blocks are the real directive blocks and not two empty ones.
        let stable = directive_stable();
        let instructions_bytes = host
            .instructions_block()
            .expect("this host carries an instructions block");
        assert!(
            String::from_utf8_lossy(&instructions_bytes).contains(INSTRUCTIONS_MARKER),
            "the instructions block carries its marker"
        );
        let first = frozen_blocks(&stable, &provider.requests[0], &instructions_bytes);
        assert!(first.0 > 0 && first.1 > 0, "both frozen blocks carry bytes");
        for (index, request) in provider.requests.iter().enumerate() {
            assert_eq!(
                frozen_blocks(&stable, request, &instructions_bytes),
                first,
                "request {index}: the frozen prefix blocks moved"
            );
        }

        // The system prompt's standing directive is in the wire on every request,
        // not only the first: it is the frozen prefix, so it cannot be compacted
        // away by construction, and this is the assertion that would redden if the
        // prefix stopped being protected.
        for (index, request) in provider.requests.iter().enumerate() {
            assert!(
                wire_text(request).contains(SYSTEM_MARKER),
                "request {index} lost the system-prompt standing directive"
            );
            assert!(
                wire_text(request).contains(INSTRUCTIONS_MARKER),
                "request {index} lost the instructions-block standing directive"
            );
        }
        assert_eq!(result.turns, 1, "one turn ran");
    }

    // ------------------------------------------------------- the drift rule
    //
    // `Expiry::FileSupport` — "a source-derived fact is stale when its supporting
    // file drifts" — is implemented in `telos_core::memory::hygiene`, and nothing
    // on the build path observed a file, so the rule fired on no call site
    // (`docs/DIRECTION.md` #10, a disconnected path). These drive the BOUNDARY:
    // one real file, one real store over it, and the `memory_hygiene` row the
    // boundary appends read off the record.

    /// A host carrying one real memory store, so `Host::memory_store` hands the
    /// boundary the store the drift scan reads through. Nothing else about the
    /// host is exercised: no tool is dispatched, so no seam and no operator.
    struct DriftHost {
        events: Vec<Event>,
        store: telos_core::memory::MemoryStore,
    }

    impl Host for DriftHost {
        fn approval_mode(&self) -> crate::types::ApprovalMode {
            crate::types::ApprovalMode::Sovereign
        }
        fn toolset(&self) -> Toolset {
            Toolset::Coding
        }
        fn tool_specs(&self) -> &[ToolSpec] {
            &[]
        }
        fn cancelled(&self) -> bool {
            false
        }
        fn append(&mut self, kind: EventKind) -> Result<Event, AgentError> {
            let seq = self.events.len() as u64;
            let event = Event::new(seq, kind);
            self.events.push(event.clone());
            Ok(event)
        }
        fn execute(&mut self, call: &ToolCall) -> ToolResult {
            ToolResult {
                call_id: call.call_id.clone(),
                ok: true,
                output: String::new(),
                error: None,
            }
        }
        fn events(&self) -> &[Event] {
            &self.events
        }
        /// The one thing this host adds over the fixtures above: the live store.
        /// Its default is `None` (curation absent), which is why no earlier test
        /// in this module ever reached the drift scan.
        fn memory_store(&self) -> Option<telos_core::memory::MemoryStore> {
            Some(self.store.clone())
        }
    }

    /// A work dir removed when it goes out of scope, so a panicking assertion
    /// leaves nothing behind in `/tmp`.
    struct Root(std::path::PathBuf);
    impl Drop for Root {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn wall_now() -> i64 {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis() as i64)
            .unwrap_or(0)
    }

    /// A prompt well over the threshold `model_loop::window` derives for the
    /// `mock/recorded` row the boundary runs at, so the boundary runs rather than
    /// sitting under it. A racy assertion ("nothing happened") is not a control.
    fn over_threshold_prompt() -> String {
        "compaction filler the pinned tokenizer must actually count. ".repeat(2000)
    }

    /// Run one compaction boundary over `host` and return the `stale` count the
    /// hygiene row it appended carries. The boundary is the production function
    /// `model_loop.rs` calls at both step boundaries, with a production-shaped
    /// `StablePrefix` and a conversation over the threshold.
    fn stale_at_boundary(host: &mut DriftHost, turn: u64) -> u64 {
        let stable = StablePrefix::new(over_threshold_prompt(), &[]);
        let mut messages = vec![plain("user", "TASK".into())];
        super::compact_and_curate(
            host,
            &stable,
            &mut messages,
            1,
            turn,
            "ses_drift",
            &crate::providers::ModelRef::parse("mock/recorded")
                .expect("the routed model label parses"),
        )
        .expect("the compaction boundary runs");
        let rows: Vec<&Event> = host
            .events
            .iter()
            .filter(|e| matches!(e.kind, EventKind::MemoryHygiene(_)))
            .collect();
        let last = rows
            .last()
            .copied()
            .expect("CONTROL: the boundary appends a memory_hygiene row");
        match &last.kind {
            EventKind::MemoryHygiene(row) => row.stale,
            other => panic!("expected a memory_hygiene row, got {other:?}"),
        }
    }

    /// CONTROL — the drift rule fires at the compaction boundary.
    ///
    /// (1) a fact whose `File` evidence names a REAL file under the store's
    /// project root, recorded with that file's digest; (2) a boundary runs and
    /// the row reports it NOT stale — the file is as recorded, and the fact is
    /// fresh, so neither age nor drift stales it; (3) the supporting file is
    /// rewritten; (4) a second boundary runs and the row reports it STALE. The
    /// verdict FLIPS on the rewrite.
    ///
    /// MUTATION: pass the empty `FileDrift` again (`scan_drift` → `FileDrift::new()`,
    /// or the call site back to `hygiene`) and step (4) reports `stale == 0` on
    /// this assertion — the control has no other way to fail.
    #[test]
    fn ctrl_drift_at_the_boundary_flips_a_file_supported_fact_stale() {
        let root = Root(std::env::temp_dir().join(format!(
            "intent-ctx49-drift-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        )));
        std::fs::create_dir_all(&root.0).expect("the work dir exists");

        // (1) The real supporting file, and the fact that cites it with its digest.
        let rel = "support.md";
        std::fs::write(root.0.join(rel), b"the build uses cargo\n").expect("write support file");
        let digest = telos_core::memory::content_hash(b"the build uses cargo\n");
        let store = telos_core::memory::MemoryStore::project(&root.0);
        store
            .add(
                &telos_core::memory::WritePath::agent("ses_seed", "rcpt_seed"),
                telos_core::memory::NewMemory::fact(
                    telos_core::memory::Scope::Global,
                    "the build uses cargo",
                )
                .with_evidence(vec![telos_core::memory::Evidence::new(
                    telos_core::memory::EvidenceKind::File,
                    rel,
                )
                .with_digest(digest)]),
                telos_core::memory::LabeledWall::from_system(wall_now()),
            )
            .expect("record the file-supported fact");

        let mut host = DriftHost {
            events: Vec::new(),
            store: store.clone(),
        };

        // (2) Unchanged file: the fact is fresh and its support resolves as
        // recorded, so the boundary reports zero stale.
        assert_eq!(
            stale_at_boundary(&mut host, 1),
            0,
            "an unrewritten supporting file must not stale its fact"
        );

        // (3) The supporting file moves.
        std::fs::write(root.0.join(rel), b"the build uses just\n").expect("rewrite support file");

        // (4) The same fact, same store, same fresh clock: the only change is the
        // bytes on disk, and the verdict flips.
        assert_eq!(
            stale_at_boundary(&mut host, 2),
            1,
            "CONTROL: a moved supporting file MUST stale its fact at the boundary"
        );
    }
}
