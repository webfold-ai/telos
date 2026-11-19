# oh-my-pi / claude-code — usage / cost / cache internals (evidence)

> Evidence — not normative (`docs/RFC-KEYWORDS.md` §4).

Evidence, not normative (`docs/RFC-KEYWORDS.md` §4). Extracted 2026-09-25 with file:line.
Feeds `docs/DIAGNOSTICS.md` §6. `claude-code` is an unofficial leaked mirror (tests stripped).

## oh-my-pi (`/home/socol/Workspace/oh-my-pi`)

Usage/cost:
- `packages/catalog/src/types.ts:143-208` `Usage` {input, output, cacheRead, cacheWrite,
  totalTokens, contextTokens, orchestration, premiumRequests, reasoningTokens,
  cttl{ephemeral5m,ephemeral1h}, server, credits, `cost{input,output,cacheRead,cacheWrite,total}`}.
- Lands on `AssistantMessage.usage` (`packages/ai/src/types.ts:1091`); wire parsing
  `packages/ai/src/providers/anthropic.ts:2266`, merge `:1748-1761`; `openai-completions.ts:1207`.
- Pricing `packages/catalog/src/models.ts:138-157 calculateUsageCost` — TTL-aware cache write
  (`:176-184`, 1h = 2x input), time-of-day pricing `:120-144`; provider reconcile
  `packages/ai/src/providers/openai-shared.ts:406-430`.
- Accumulation `packages/coding-agent/src/session/session-manager.ts:361-382` (assistant +
  `model_usage` entries), `session-stats.ts:112-202`; assistant snapshot
  `packages/agent/src/agent-loop.ts:395-406`.

Cache:
- `packages/agent/src/append-only-context.ts`: `StablePrefix` per-tool key `:39-55`,
  `build` fast path `:139-182`, `invalidate` `:194-201`, `computeFingerprint :476-495`
  (32-bit char hash → base36); `AppendOnlyLog :224-267`; `syncMessages :347-377`, longest
  byte-stable prefix `#longestStablePrefix :417-425`, `#messageDigest :432-455` (memoized);
  model-change invalidate `:380`.
- Bench `packages/agent/bench/stable-prefix.bench.ts`; Anthropic max-4 breakpoints
  `providers/anthropic.ts:3841`.
- **No cache-miss/break detection** — append-only prevents breaks by construction.

Persistence/surfaces: session JSONL usage inline + `model_usage` entries
(`session/session-entries.ts:80`, `session-manager.ts:2816-2837`); derived stats DB
`packages/stats/src/parser.ts:72-96`, upsert `db.ts:760-790` (dedup), recompute
`scripts/session-stats/audit.ts`; `cli/stats-cli.ts:74-159` summary (requests, errors, tokens,
cacheRate, `cacheSavings`, cost, TTFT, tok-s, byModel, byFolder) + `--json`; HTTP API
`packages/stats/src/server.ts:212-237`; per-section token breakdown `session-stats.ts:304-313`
(systemPrompt, tools, systemContext, skills, messages — tokens only, no cost).
Quota: 20 providers `packages/ai/src/usage/registry.ts:27-48`, 7 ranking strategies `:59-67`,
schema `packages/ai/src/usage.ts:9-207`.

Gaps: per-block attribution absent · break detection absent by construction · counterfactual
partial (`cacheSavings` no-cache vs cached, `db.ts:842`; no TTL/breakpoint what-if) · rebuild
from raw yes (JSONL→DB idempotent) · USD only · fingerprints are 32-bit non-crypto · per-section
cost absent.

## claude-code (leaked mirror, `/home/socol/Workspace/claude-code`)

Usage/cost:
- `src/services/api/claude.ts:2246` writes provider `BetaUsage` onto the message (per
  `message_delta`), fallback `:2821-2829`.
- `src/utils/modelCost.ts:177-180 calculateUSDCost` / `tokensToUSDCost :131-142` (input/output/
  cache_read/cache_creation/web_search × `ModelCosts :27-33`, tiers `:36-88`, unknown-model
  default + flag `:144-172`). **1h cache writes are billed at the flat write rate** — the 2x 1h
  premium is ignored (`:131-142`).
- Accumulation `src/cost-tracker.ts:290-334 addToTotalSessionCost` → `addToTotalModelUsage
  :262-288` → `src/bootstrap/state.ts:557-564`; OTel counters `:303-313`; classifier tokens
  priced but deliberately excluded (`src/utils/permissions/permissions.ts:728,788,807`).
- Counters in module `STATE`; saved to project config `cost-tracker.ts:143-175`, restored
  `:130-137` — **token `lastTotal*` fields are saved but never restored**.
- SDK result frame `src/QueryEngine.ts:618-637` (`total_cost_usd`, `usage`, `modelUsage`).

Cache:
- `getCacheControl` `claude.ts:358-374`; `should1hCacheTTL :393-434` (eligibility latches).
- `buildSystemPromptBlocks :3213-3237` + `splitSysPromptPrefix src/utils/api.ts:321-399`;
  `addCacheBreakpoints :3063-3211` (one message-level marker; `cache_edits` pin/dedup;
  `cache_reference` on pre-marker tool_results).
- **Break detection** `src/services/api/promptCacheBreakDetection.ts`: hashed snapshot fields
  `:28-69`; detection = cacheRead <95% of prev AND drop ≥ `MIN_CACHE_MISS_TOKENS` 2000 `:120`;
  suppressors `cacheDeletionsPending :473-481` (microcompact `:366`), `notifyCompaction :689`;
  cause list `:494-588` (model/system/tools/fast/global strategy/cache_control/1h betas/auto/
  overage/cachedMC/effort/extraBody + TTL expiry vs server-side). **Action = log event
  `:590-644`, write diff `:646-655,713-723`, warn `:660`; no behavior change and no price.**
- Microcompact cached path `microCompact.ts:305-399` (cache_edits, no local mutation);
  time-based content-clear `:402-498` (mutates → cold cache).

Persistence: transcripts carry usage (stale usage zeroed after compaction
`sessionStorage.ts:1920-1939`); read-only aggregation `utils/stats.ts:294-345` re-derives tokens
from transcripts but leaves `costUSD: 0` (never calls `calculateUSDCost`).
Surfaces: `/cost` (`src/commands/cost/cost.ts:1-24`, `cost-tracker.ts:228-256` — total, API/wall
duration, lines, per-model tokens + USD); no JSON export; SDK frame is the machine surface.
Quota absent.

Gaps: per-block attribution absent (per-response + per-model only) · break causes yes but **no
dollar impact** and threshold-heuristic · counterfactuals absent · recompute-from-raw partial
(`costUSD: 0` in stats) · USD only · no deterministic rebuild (mutable cumulative STATE;
compaction zeroes usage; tokens saved but not restored) · per-section cost absent; 1h premium
unbilled.
