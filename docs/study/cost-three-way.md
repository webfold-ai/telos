# cost efficiency, three-way — OpenCode vs Codex vs intent (analysis)

> Evidence — not normative (`docs/RFC-KEYWORDS.md` §4).

Source read at 2026-10-05. OpenCode at `/home/socol/Workspace/opencode` (+ `opencode-v2`); Codex at
`/home/socol/Workspace/codex`; intent at HEAD. Every claim carries a path.

## The levers, and where each harness stands

| cost lever | OpenCode | Codex | intent |
|---|---|---|---|
| **cache capability model** | — | — | **six vendor classes** + TTL + write multiplier (`telos-core/src/stats/capability.rs:17-47`) |
| **cache parameters emitted** | **yes**: `cache_control: {type: ephemeral}` on system + tools + last user message, `ttl: "1h"` on the system block, ≤4 breakpoints (Anthropic's limit), **skipped for OpenAI**; `prompt_cache_key` for xAI/Mistral/OpenRouter (`packages/llm/src/cache-policy.ts`, `packages/llm/test/cache-policy.test.ts:43-250`) | **yes**: `prompt_cache_key` scoped per thread/session (`core/src/client.rs:268`, `guardian/review_session.rs:273`) | **none** |
| **model-visible budget** | no | **yes**: `token_budget.context_window` + `context_window_guidance` + `remaining_tokens` + a reminder, injected as `developer`-role fragments (`core/src/context/token_budget_context.rs:41-192`) | no |
| **compaction trigger** | **overflow** — the model's real window (`session/overflow.ts`) | a configured **token budget** threshold with `auto_compact_fallback_buffer_tokens`, plus a one-shot reminder claim (`core/src/config/token_budget_startup.rs`, `state/auto_compact_window.rs:82-88`) | **a hard-coded constant**: `COMPACTION_THRESHOLD_TOKENS: u64 = 6_000` (`model_loop.rs:133`), with **no env or config override** |
| **compaction target** | — | the budget | **threshold / 2 = 3,000 tokens** (`model_loop/compaction.rs:50`) |
| **compaction output** | summary (`session/summary.ts`) | summary **plus `InitialContextInjection`** — the world state is re-injected before the last user message (`core/src/compact.rs:70-109`, `compact_token_budget.rs:46-50`) | the ladder: `DropToolResults` (a digest) → **`SummarizeOldest` (delete the exchanges, insert a count marker)** (`prompt/compaction.rs:310-312`) |
| **tool output** | — | `TruncationPolicy::Bytes(..).token_budget()` | **spill store + retrieval** (`tools/spill.rs`) ✓ |
| **per-call accounting** | full stats/console, `cache_read`/`cache_write` per model (`packages/stats/core/src/domain/*`) | per-turn usage | per-call buckets + rate-versioned cost |

## Finding 1 — intent has the best cache *theory* in the field, and emits nothing

`telos-core/src/stats/capability.rs` models **six** cache classes: `ExplicitBreakpoints`
(Anthropic), `AutomaticPrefix` (DeepSeek/Moonshot), `StatefulContinuation`
(OpenAI/MiMo — `previous_response_id` + a digest guard), `OptInSessionCache` (DashScope),
`GatewayAffinity` (OpenCode Go), `Stateless`. It carries per-vendor TTLs and write multipliers, and it
has a parameter builder that inserts `previous_response_id` for the stateful class
(`capability.rs:130-149`).

**Nothing calls it.** A search for `CacheCapability`, `requires_stable_prefix`,
`accepts_cache_key_param` and `previous_response_id` across `crates/` returns **38 matches, every one
of them inside `capability.rs` itself** (plus its tests). No request path mentions `cache_control` at
all (`telos-agent/src/`, `crates/intent-cli/src/` — zero hits). So intent knows Anthropic wants
explicit breakpoints at 1.25× writes and OpenAI wants `previous_response_id`, writes both down, and
sends neither.

On providers with **implicit** caching (DeepSeek, and OpenAI's automatic prefix cache) the byte-stable
prefix does the work and the loss is smaller. On **explicit** ones — Anthropic above all — intent pays
full input price for a prefix that OpenCode pays a tenth for.

## Finding 2 — intent's window is 6,000 tokens, hard-coded, and it compacts at step boundaries

`model_loop/compaction.rs:47` returns immediately when `tokens_before <= 6_000`, and otherwise compacts
**toward half — 3,000 tokens** — and the walk is called at step boundaries, not once per turn.

The field runs at **~99,500 tokens per request** (the 30-harness board). Intent compacts from a
threshold an order of magnitude below the working set of every harness measured, and its compaction is
a **deletion**. That is a test-sized default of exactly the family as the old `max_model_calls: 50`
replaced in this repo — and unlike that one it has no override.

## The cost model, and why this is the expensive kind of cheap

Cost per task is `tokens/request × requests/task`, not `tokens/request`. A 6k window makes the first
factor small and the second factor large: an agent that cannot hold the task re-reads, re-derives and
re-explores. Measured live on 2026-10-05, a single intent run with no orientation burned **150 tool
calls** guessing one path. Starvation *causes* requests.

So intent is currently **cheap per request and expensive per task**, and it declines the one lever that
makes a large window affordable — cache markers — because the parameter builder is never called. The
two findings compound: it forgets aggressively *and* pays list price for what it keeps.

## What to do, in cost order

1. **Emit the cache parameters the capability table already describes.** The builder exists and nothing
   calls it. `cache_control` breakpoints for Anthropic, `previous_response_id` for the stateful class,
   the affinity and opt-in headers for the rest — behind the existing `CacheCapability` dispatch, so one
   place decides. This is the single highest-value cost change in the tree and it needs no new design.
2. **Make the compaction threshold a function of the model's real context window**, at a declared
   fraction with a declared target and a fallback buffer — the shape Codex and OpenCode both use —
   instead of a hard-coded 6,000 with no override.
3. **Compaction must not delete.** Codex compacts and then re-injects the world state; intent's
   `SummarizeOldest` removes the exchanges and leaves a marker. Keep the record and keep a receipt
   (`CTX/3.2`; the frame's `Δ|record = id`).
4. Only then is a large window affordable: cache reads run at a fraction of input, so the prefix that
   is reused every call is the cheapest token in the request. `tokens/request` can rise while
   `cost/task` falls — which is the whole point.

**The horizon:** every number here is per-call. The board cannot see `tokens/landing`, so `CTX/5.2`
remains the only row that can prove the cost actually fell.
