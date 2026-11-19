# hermes / openclaw — usage / cost / cache internals (evidence)

> Evidence — not normative (`docs/RFC-KEYWORDS.md` §4).

Evidence, not normative (`docs/RFC-KEYWORDS.md` §4). Extracted 2026-09-25 with file:line.
Feeds `docs/DIAGNOSTICS.md` §6.

## hermes-agent (`/home/socol/Workspace/hermes-agent`)

Usage/cost:
- `agent/usage_pricing.py:65-92` `CanonicalUsage` (in/out/cache_read/cache_write/reasoning/
  request_count/raw_usage; `__add__` drops `raw_usage`); `normalize_usage :550-628` for three
  provider shapes; call sites `turn_usage.py:101`, `aux_accounting.py:69`, `codex_runtime.py:203`.
- `usage_pricing.py:635-695 estimate_usage_cost` — statuses `actual|estimated|included|unknown`,
  whole-request tiers `:661-677`, request fee `:678`; static official rate snapshots `:165-315`
  plus models.dev direct-host gate (`_MODELS_DEV_DIRECT_HOSTS :24`, `get_pricing_entry :524-545`).
- `actual` is runtime-unreachable: only writer takes `actual_cost_usd`
  (`hermes_state_usage.py:275-337`) and no caller passes it; provider hook is a no-op
  (`providers/base.py:261`).
- `agent/usage_anchor.py:26-165` fingerprint-bound prompt/completion totals; capture
  `turn_usage.py:133-137`. Persistence `hermes_state_usage.py:20-50,108-391`; stored columns
  `hermes_state_common.py:338-400`; `session_model_usage` PK
  `(session_id, model, billing_provider, billing_base_url, billing_mode, task) :431-451`.
- Derived at read: `agent/insights.py:29-41`, totals prefer actual else estimated
  `hermes_state_usage.py:422-435`, analytics SQL `hermes_cli/web_routers/analytics.py:85-127`.

Prompt caching:
- `agent/prompt_caching.py:84-142` 4 breakpoints, static-prefix split, 5m/1h/auto TTL, Qwen
  clamp, idempotent strip.
- `agent/prompt_cache_boundary.py:17-58` builder-declared stable boundary (LRU 32/4MB, no
  delimiter parsing); `prompt_cache_scope.py:22-169` rotation-stable scope (compression-lineage
  root or `gwk_<sha256[:24]>`, `/new` generation, cache-parity fork inheritance).
- Frozen system prompt/tool schemas rebuilt only on compression/model switch
  (`system_prompt.py:113-167`; model switch nulls the hash `hermes_state_usage.py:85-106`).
- Measured: cache hit % and `write=` per call (`turn_usage.py:190-209`); micro-compaction
  tokens-before/after/outcome (`micro_compaction.py:210-241`).

Surfaces: `hermes usage [--json]` (`hermes_cli/subcommands/usage.py:15-57`); `hermes insights`
(`main_agent_cmds.py:109-120`); dashboard `/api/analytics/usage` (daily, by_model, by_task,
totals, skills, tools — `analytics.py:79-153`); `hermes prompt-size --json` (bytes by
system/skills/memory/user/tool-schema — `prompt_size.py:233`); evals
`evals/token_accounting/{worktree_prompt_prefix,replay_gates,display_provenance,ab_image_cost_calibration}.py`.

Gaps: per-block attribution absent (rows are per model/provider/route/task); cache-break causes
free-text only, unpriced (`turn_usage.py:190-209`); counterfactuals absent; **no recompute from
raw** (`__add__` drops `raw_usage`; anchor keeps totals only); USD-only; deterministic rebuild
limited to PK heal/seed/import; prompt composition estimated, "not exact tokenizer counts"
(`context_breakdown.py:1-6`); cost per accepted self-edit absent.

## openclaw (`/home/socol/Workspace/openclaw`)

Usage/cost:
- `packages/llm-core/src/types.ts:315-338` `Usage` (input/output/cacheRead/cacheWrite/
  cacheTelemetry/cacheWrite1h/contextUsage/totalTokens/cost{4 components+total+origin}).
- `packages/llm-core/src/usage-cost.ts:71-114 calculateUsageCost` (bucket pricing, whole-request
  tier select, 1h writes at 2x input); `src/agents/usage.ts:70-415 normalizeUsage` (aliases,
  cache subtraction, zero-vs-evidence).
- `src/agents/embedded-agent-runner/usage-accumulator.ts:7-145` reported flags; cost becomes
  `"unavailable"` if any call is unpriced; `provider-billed` origin.
- Call sites: `run/attempt-normalization.ts:191`, `run/settled-turn-finalization.ts:219`,
  `run/compaction-runtime.ts:247`, `run-orchestrator.ts:662`, worker turns
  `worker-turn-payload.ts:304-312`, cron `isolated-agent/run-usage.ts:28-36`.
- Provider quota facades `src/plugin-sdk/provider-usage.ts:17-46` (+ `infra/provider-usage.fetch.*`),
  types `infra/provider-usage.types.ts:2-92`.

Prompt caching:
- `prompt-cache-retention.ts:15-73` retention policy; **break taxonomy** of 8 codes
  (`model|cacheRetention|transport|streamStrategy|systemPrompt|systemPromptSuffix|tools|aggregateToolResultTruncation`)
  `prompt-cache-observability.ts:14-22`; digest of stable prefix vs suffix/tools `:297-311`;
  break = cacheRead drop ≥1000 tokens and <95% of prior, or complete miss with unchanged
  snapshot `:83-84,380-398`; observer logs `prompt-cache-request-observer.ts:24-73`; truncation
  hook `run/attempt-prompt-submit.ts:143`.
- Anthropic markers/TTL `packages/ai/src/transports/anthropic-payload-policy.ts:160-229`;
  OpenAI `prompt_cache_key` `openai-responses-params-internal.ts:242-254`; Google explicit
  `cachedContent` manager with refresh windows (`google-prompt-cache.ts:38-44`).

Persistence: raw `.jsonl` transcripts + parsed entries (`src/infra/session-cost-usage.types.ts:11-38`);
**rebuildable per-session rollups** in SQLite with a refresh lock
(`session-cost-usage-cache.sqlite.ts:24-29`); dimensions totals/daily/quarter-hour/model/latency/
tool (`:40-172`); cache status `fresh|partial|stale|refreshing` `:66-72`.

Surfaces: Control UI usage page (date range, instance/family, tokens-vs-cost charts, per-turn
series — `ui/src/pages/usage/usage-page.ts:55-120`); JSON export `{totals,sessions,daily,aggregates}`
(`ui/src/pages/usage/export.ts:19-62`); gateway `sessions.usage`; CLI `status` usage.

Gaps: per-block attribution absent (tool-name counts only); break codes **without a dollar figure**
per break; counterfactuals absent; recompute-from-raw only for rollups (raw provider payload not
persisted beyond normalized fields); `calculateUsageCost` assumes USD (unit field exists but no FX);
deterministic rebuild not surfaced/checksummed; per-section composition is a stable-vs-suffix digest
only (`prompt-cache-observability.ts:304-307`); cost per accepted self-edit absent.
