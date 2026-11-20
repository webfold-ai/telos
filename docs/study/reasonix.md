# DeepSeek-Reasonix — architecture + prefix caching (evidence)

> Evidence — not normative (`docs/RFC-KEYWORDS.md` §4).

Extracted 2026-09-25 from `/home/socol/Workspace/DeepSeek-Reasonix` (Go, v1.39.0), all refs
`path:line` relative to that checkout; a ref whose first segment is also a directory in this
repository carries the upstream name `reasonix/` in front, so it is not read as a path here.
Feeds `docs/DIAGNOSTICS.md` §2.5 and `docs/ARCHITECTURE.md`. **License: MIT**
(`LICENSE:1-3`) — direct reuse is compatible with notice preservation; the port is a rewrite,
but patterns below are safe to adopt.

## 1. Prefix caching (priority)

### 1.1 Breakpoints / TTL
- `internal/provider/anthropic/session_context_cache.go:18-45 markPromptCacheBreakpoints` —
  at most 3 of Anthropic's 4: last system (or last tool if no system), latest valid
  session-context block scanned backwards, last block of last message.
- `anthropic.go:677 ephemeral()` — `cache_control: {ephemeral}`, **no TTL field ever
  serialized**; locked byte-stable by `anthropic_test.go:102-128`
  (`TestBuildRequestKeepsDefaultCacheControlBytesStable`, `TestCacheControlOmitsTTLByDefault`).
- `anthropic.go:375-381` — breakpoints only `if !c.deepseek`; DeepSeek endpoints are
  automatic-cache (no markers). `anthropic_test.go:680-687`,
  `session_context_cache_test.go:52-71` assert no `cache_control` for DeepSeek.
- Tail-marker move invariant: `agent/live_multiprovider_test.go:329-383
  equalAfterMovingTailCacheMarker` allows only the ephemeral marker on the old tail to move.
- `config/cache_policy.go:8-45 EffectiveCacheTTL` — DashScope 5m, Anthropic 5m,
  DeepSeek/unknown **24h** ("legacy main-v2 default deliberately preserved… measured ~4x miss
  cost"); explicit `cache_ttl_minutes` wins (`config.go:1431-1433`).
- Cold resume: `control/projection_bind.go:25-49 maybeColdResumePrune` — warm/cold/unknown
  notice, **never rewrites history**; `control/controller.go:3368-3398 cacheColdAfter`;
  persisted `LastCacheState` (`agent/projection.go:131`). Tests `resume_prune_test.go:46-140`.

### 1.2 Stable-prefix construction
- `boot/boot.go:619-666` — base prompt → `outputstyle.Apply` ("applied once, into the
  cache-stable prefix") → core policies → session-context policy block → `memory.Compose`.
- Memory split: **stable policy + standing instructions in the system prompt**
  (`memory/memory.go:220-233`); **dynamic fact bodies + index in the per-turn session-context
  snapshot** (`memory.go:143-176`, rationale `memory/doc.go:1-14`).
- Environment probes reuse a persisted snapshot (24h, `environment/snapshot.go:26`) with flap
  merge (`environment/probe.go:96-124`): "render the exact bytes the sessions on this machine
  were recorded with, so the provider prefix cache survives".
- Byte-stability tests: `boot/prompt_stability_test.go:25-120
  TestBuildComposesByteStableSystemPrompt` ("any byte of nondeterminism here … cold-starts the
  provider cache for the whole machine"); `boot/golden_baseline_test.go:161` +
  `testdata/golden/system_prompt.txt`.
- Runtime snapshot: `extension/snapshot.go:13-30,40-47,49-106,154-208` — immutable
  `RuntimeSnapshot` with `CacheHash`; generation advances, bytes preserved; live-only
  contributions deliberately do not change `CacheHash`. Rebuild plan
  `extension/runtimeplan.go:30-80` classifies subgraphs, `PrefixChanged` is observed
  post-build; only provider-only changes avoid prefix churn. `boot/runtime_plan.go:100`.
- Resume byte guard: `desktop/session_prompt_bytes_test.go:92-154
  TestRebindReproducesRequestBytes`; swap logs "invalidates the whole conversation's provider
  prefix cache (misses bill at 10x hits)" (`desktop/session_prompt.go:24-37`).

### 1.3 Session-context envelope (cache-stable tail)
- `sessioncontext/session_context.go:22-30` — sections in declaration order, **more stable
  sections first**; `:74-92 Build` is deterministic (length manifest + sha256 digest);
  `:141-191 SplitBlocks` restores a breakpoint boundary without changing model-visible text.
- Injection: `agent/session_context.go:95-187 AppendTurnContext/prepareTurnContext` — host
  message appended **exactly once per digest**, deduped from model-visible history;
  reasons `runtime_changed|memory_changed|skills_changed` (`:225-240`); prefix shape includes
  the snapshot digest (`:264-273`).
- Anthropic re-splits the snapshot so the breakpoint can sit inside it
  (`provider/anthropic/message_input.go:53-56`).

### 1.4 Tools, history, wire bytes
- `tool/tool.go:694-721 Registry.Schemas()` — filter + `sort.Strings(names)`, canonicalized
  **once at registration** (`registry_canon_test.go:25-53`: "calls == 1 … caching regressed").
  Hash-only normalization `agent/cache_shape.go:37-65` sorts a copy for hashing only.
- Plugins: `plugin/lazy.go:168-197 trySwap` — cache-hit placeholders never touch the registry
  ("swapping in the live tools would rewrite the request's tools array … 10x miss pricing").
- Browser tools registry-only, never in provider schema (`browser/doc.go:5-13`).
- `provider/projection.go:9-85` — `ModelMessages` (wire) vs `ProjectionMessages`
  (compaction); strips ~20 local-only fields with a zero-copy fast path.
- `agent/sampling_request.go:36-51` — zeroes `CreatedAt`, strips trailing policy:
  "wall-clock differences never invalidate the provider's prompt-cache prefix";
  `:225-282 freezeProviderRequest` deep-copies the request so retries replay identical bytes.
- `provider/provider.go:291-326` — healthy histories return the **same backing slice**
  ("keeps the prefix-cache key stable"); `:420-450` fast path.
- History repair: `provider/history_replay.go:8-39`, `provider/reasoning_replay.go:80-155`
  rewrite only unreplayable turns; `agent/session.go:330-385 Rewrite(msgs, reason)` queues a
  provider-visible reason for cache diagnostics (local metadata replaces deliberately silent).
- Tests: `cachehit_e2e_test.go:458-514 TestLargeToolOutputCachePrefixContract`,
  `openai_test.go:821` (absent `name` key keeps bytes stable).

### 1.5 Compaction vs cache
- `agent/context_manager.go:71-253` — single automatic entry, single-flight
  (`compactionRunMu`), ratio gate, prune-before-fold, blocked/failed receipts, ladder
  `fold_ladder.go:15-79`.
- **Cache-aligned summary request**: `agent/compact.go:395-423 summaryRequest` replays the real
  prefix + provider tool schemas + one host instruction. Input modes
  `agent/projection.go:54-60` (`SummaryInputCachePrefix` default, `_NonPrefix`,
  `_ExtensionRewritten`, `_Chunked`, `_Slim`).
- `compact_safe_prefix.go:18-58 maximumSafeSummaryPrefixEnd` keeps tool pairs intact.
- Every fold/prune is an explicit cache break with savings: `compact_commit.go:119-131`
  (`CacheBreak: true`, `SavedTokens`), `maintenance_commit.go:48-54`, receipt fields
  `projection.go:89-113`. **Tradeoff: no prefix-preserving/incremental fold**; a fold always
  declares a full break (trigger ablation 50% vs 80%: `ablation_test.go:30-41`).
- Projection validity keyed by transcript version + covered-prefix hash + lineage key +
  generation: `compact_projection.go:296-306`, `preflight.go:87-106`.

### 1.6 Cache identity / keys
- Local lineage key: `agent/preflight.go:44-56 currentPromptCacheKey` =
  `promptCacheKey(workspaceID, BranchID(path), modelRef)`; "deliberately excludes message
  counts, timestamps, and projection hashes" (`:315-324`). Persisted beside the projection
  (`projection.go:130-131`); legacy native-edit keys normalized `preflight.go:197-220`.
- **Naming trap:** it is never sent as OpenAI's `prompt_cache_key` parameter. Use
  `lineage_key` in Intent.
- Sidecar reuse gate `preflight.go:108-195 LoadProjectionSidecar` (key + content match);
  transport affinity `agent/cache_session.go:8-21 withProviderCacheSession` →
  `x-opencode-session` (`provider/opencode_headers.go:13-49`).
- Responses stateful continuation: `provider/responses/responses.go:357-367` (`previous_response_id`
  + last user content), `:404-416 conversationDigest` mirrors the exact wire input (vision/
  summary knobs), `stateful.go:5-14 canUseStatefulContinuation`; stale-ID one-shot retry with
  full history `:260-266,297-306`. Tests `responses_test.go:1046-1085`.
- DashScope opt-in header `responses.go:289-291`, capability `responses/vendor.go:26-28,77-87`.

### 1.7 Metrics, break attribution, guards
- `agent/cache_shape.go:13-23 PrefixShape` (SystemHash, ToolsHash, PrefixHash,
  LogRewriteVersion, ToolSchemaTokens, SessionContextDigest), `:36-50 CaptureShape`,
  `:67-103 CompareShape` → reasons `system|tools|session_context` + drained content reasons;
  `run_loop.go:187-227` captures before sampling, freezes for the attempt, compares after
  usage. **Limitation: operation-declared, not provider-observed** — a mutation path that
  forgets to declare a reason is invisible.
- Usage: `provider/anthropic/anthropic.go:485-502 mergeUsage`, `:621-639` →
  `provider.Usage{PromptTokens, CacheHitTokens, CacheMissTokens, CacheWriteTokens,
  CacheWriteBilledTokens}`; writes billed 1.25× only for native Anthropic (`:622-624,675`).
  OpenAI-compat normaliser folds DeepSeek `prompt_cache_{hit,miss}_tokens`, OpenAI/MiMo
  `prompt_tokens_details.cached_tokens`, Anthropic-style fields (`openai.go:1043-1096`).
  Canonical cost split `provider/provider.go:697-798`; fixed-point mirror
  `billing/quote.go:136-196`.
- Display: `agent/textsink.go:245-307` — absolute `(N cached / M new)`, not a percentage,
  plus "cache prefix changed: <reasons>". Session aggregate `agent.go:553-557,1507-1511`;
  telemetry buckets `telemetry/sink.go:148-152`; e2ebench `cmd/e2ebench/meter.go:272-302`,
  `trajectory.go:90-100,471-482`, cause histogram `report.go:326`.
- **Release cache guard**: `agent/cachehit_e2e_test.go:69-132` mock provider compares
  byte-identical shared prefixes ("PREFIX BROKEN at req %d"); `:353-456
  TestReleaseCacheGuard` — 8 scenarios, tail-average hit % vs `REASONIX_CACHE_GUARD_THRESHOLD`
  (90), strict knob; `reasonix/scripts/cache-guard.sh:8`; wired into all release workflows.
  Process guard `reasonix/scripts/check-cache-impact.sh:57-209` requires PR-body `Cache-impact:`,
  `Cache-guard:`, `System-prompt-review:` for cache-sensitive paths.

### 1.8 Vendor capability summary
Explicit `cache_control` (3 breakpoints, 5m, 1.25× writes): Anthropic native.
Automatic prefix cache, no markers: DeepSeek + Anthropic-compat. Stateful
`previous_response_id` + digest guard: OpenAI/MiMo Responses. Opt-in session-cache header +
`summaryRequired`, 5m: DashScope. Stateless: DeepSeek/StepFun Responses. Gateway affinity
header: OpenCode Go (`x-opencode-session`). Centralised in `responses/vendor.go:10-156` +
`config/cache_policy.go:47-63`.

## 2. Architecture (condensed)

- **One engine, many frontends**: `control/controller.go:1-11` — transport-agnostic session
  driver: commands in (Send/Cancel/Approve/Steer/Resume), typed event stream out; CLI, HTTP/SSE
  (`internal/serve`), ACP (`internal/acp`), SDK (`sdk/go`), desktop.
  `ErrTurnRunning :71-73` is the single-foreground-turn guard.
- **Loop**: `agent/agent.go:1133-1209 Run` → `run_loop.go:162-279 runToolLoop` →
  `sampling_attempt.go:14 runSamplingAttempt`; request frozen at
  `sampling_request.go:102-143`.
- **Events**: `event/event.go:26-510` Kind enum (Turn/Reasoning/Text/Message/ToolDispatch/
  ToolResult/Usage/Notice/ApprovalRequest/Ask/Compaction/Retrying/Steer/…), generated TS
  contract asserted in `eventwire/wire_test.go:202-203`.
- **Concurrency**: `agent/scheduler.go:36-133 SubagentScheduler` (maxTotal/maxWriters, FIFO,
  nested fail-fast `:104-107`, release fns) + writer-path claims
  `TryClaimWritePaths/Realize/MarkOpaque :135-180`; subagents
  `agent/task.go:1614-1664 RunSubAgentWithSession` (child context isolation, own temp,
  `RequireVisibleFinal`), store lifecycle `subagent_store.go:382-889` (fresh/continue/fork,
  per-ref locks, stale cleanup); fleets/parallel groups `agent/fleet.go`,
  `agent/parallel_tasks.go` (dependency graph, non-overlapping write-path preflight).
- **Session-scoped jobs + durable inbox**: `jobs/jobs.go:1-12` (lifetime = session, not turn;
  15s teardown); `sessioninbox/doc.go:1-6` (revisioned manifest + blobs, **never enters
  prompts**); admission `control/inbox_submission.go:14-18`.
- **Persistence**: `store/session.go:1-30` sidecar layout (transcript vs `.events.jsonl`,
  `.turns.jsonl`, `.guardian.jsonl`), context sidecar `:51-61`; `agent/save.go:29-330`
  (cross-process lock, CAS snapshot modes, fast path, DAG route `save_dag.go:87`); replay
  `turnevent/ledger.go:24-34`, `transcript/projection.go`.
- **Time**: durable `Message.CreatedAt` + `WorkDurationMs` are host-only, stripped at request
  build (`provider/provider.go:91-112`, `sampling_request.go:44-48`); run budget
  `agent/run_budget.go:13-122` (cost/wall/tokens, off by default); TUI 1s tick elapsed
  (`cli/chat_tui.go:528-530,2058-2066`) + subagent elapsed `:2612-2677`; turn latency buckets
  `turnevent/ledger_metrics.go:54-62`; stream idle timeout 300s, guardian 30s, teardown 15s.
- **Compaction**: prepare/fold/land (`context_manager.go`), token estimator
  `compact.go:141-183` (CJK-aware), learned context windows
  `output_budget.go:364-420 effectiveContextWindow/learnContextBudget`, output modes
  `projection.go:45-52` (summarized/chunked/degraded/snip).

## 3. Boons to adopt / anti-patterns to avoid

Adopt:
1. **Frozen runtime snapshot + prefix hash + rebuild plan** (`extension/snapshot.go:13-208`,
   `runtimeplan.go:30-80`) — one immutable value owns system prompt + tool schemas; cache-safe
   iff `CacheHash` matches; prefix changes are an observed, classified fact.
2. **Stable-first session-context envelope**, deterministic per-section digests, injected once
   per digest, splittable at the provider boundary.
3. **Boundary stripping with a zero-copy fast path** — separate wire vs storage message types.
4. **Cache diagnostics as first-class events** + absolute cached/new display.
5. **Executable cache budget** — mock provider compares byte-identical shared prefix; release
   gate at 90% tail-average; PR cache-impact checklist.
6. **Canonicalize + sort tool schemas once**; registry-only tools never enter the wire array.
7. **Defer freshness to protect the prefix** (lazy MCP placeholders, snapshot reuse).
8. **Lineage-keyed projection sidecars + content validation.**
9. **Explicit vendor capability tables.**
10. **Single-flight maintenance with ladder + durable receipts.**
11. **Session-scoped jobs + durable inbox separate from turn lifetime.**
12. **Host-only metadata split** (receipts, durations, citations) — the precondition for byte
    stability.

Avoid / improve:
1. `prompt_cache_key` naming collision → Intent uses `lineage_key`.
2. Declared-not-observed break attribution → Intent derives reasons from the projection diff.
3. Full prefix break per compaction, no incremental fold → open design question for Intent.
4. Duplicated canonicalisation/hash logic across layers → one canonicalizer.
5. Host-string provider detection in several layers → one capability table.
6. Monolithic files (`controller.go` >5k lines; repo ships `tools/repolint`) → Intent's
   1200-line budget gate already prevents this.
7. Byte stability by convention (strip lists) → separate Rust types.
8. Production toggles that change compaction behaviour (ablation flags) → keep out of shipping
   paths.
9. Mid-turn steer accepted as one cache miss → consider batching steers.
10. 24h TTL guess for unknown vendors → capability-driven, with provenance.
11. DeepSeek replay rules spread through the loop → adapter capabilities.
