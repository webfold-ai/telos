# codex — usage / cost / cache internals (evidence)

> Evidence — not normative (`docs/RFC-KEYWORDS.md` §4).

Evidence, not normative (`docs/RFC-KEYWORDS.md` §4). Extracted 2026-09-25 from
`/home/socol/Workspace/codex/codex-rs` with file:line. Feeds `docs/DIAGNOSTICS.md` §6.

## 1. Token usage
- `protocol/src/protocol.rs:2238` `struct TokenUsage { input_tokens, cached_input_tokens, cache_write_input_tokens, output_tokens, reasoning_output_tokens, total_tokens, codex_rollout_budget_units }`.
- `protocol/src/protocol.rs:2273` `TokenUsageInfo { total_token_usage, last_token_usage, model_context_window }`; `new_or_append :2283`, `append_last_usage :2309`.
- `protocol/src/protocol.rs:2261` `TokenUsageRecord { thread_id, turn_id, session_id, root_turn_id, response_id, usage, turn_token_usage, thread_token_usage }`; exact per-response record (`RawResponseCompletedEvent :1927`).
- Parse: `codex-api/src/sse/responses.rs:140-168` (`cached_tokens`, `cache_write_tokens`, `reasoning_tokens`).
- Accumulate: `core/src/state/session.rs:224 record_token_usage`; rollout write `core/src/session/mod.rs:4744`; session totals `:4702-4772`; per-turn delta snapshot `core/src/tasks/mod.rs:308`, subtraction `:722-742`, span record `:744-771`; per-model histogram `core/src/state/turn_token_usage.rs:24-47`.
- Replay: `app-server/src/request_processors/token_usage_replay.rs:35-56`; test `core/tests/suite/token_usage_rollout.rs:32`.
- **Gap:** aggregate only; no per-block, per-tool, or per-section attribution.

## 2. Cost
- **No local price table** (grep price/pricing finds none in core/model-provider/protocol). USD only.
- `app-server/src/turn_cost_worker.rs:101-114` spawns only when an OTLP log/metrics exporter is configured and provider ≠ Bedrock; poll 150 s (`:25`); settles then emits `codex.turn.cost_microusd` (`otel/src/events/session_telemetry.rs:318-374`, `otel/src/metrics/names.rs:37`).
- Sources: `backend-client/src/client/turn_usage.rs:46-76` POST `/v1/analytics/codex/turn-costs` (API key); `chatgpt_turn_cost.rs:46-76` thread-estimates query (`estimated_usage_usd_micros`).
- **Gaps:** default config computes nothing (`config/src/types.rs:646-656`); no cache-read/write price differentiation; pending costs dropped after 5 polls (`turn_cost_worker.rs:519-527`); CLI/exec never show cost.

## 3. Telemetry
- Turn span `core/src/tasks/mod.rs:348-362` (token attrs `:744-771`); response span `core/src/session/turn.rs:2551-2564`; `otel/src/events/session_telemetry.rs:559-598 record_responses` sets `gen_ai.usage.{input,cache_read,cache_write,output}_tokens`, `codex.usage.reasoning_output_tokens`.
- Tool span `core/src/tools/parallel.rs:184-191`; metrics `codex.tool.call`, `.duration_ms` (`names.rs:1-2`).
- **Gaps:** no cache-key/hit/miss span attribute, no prompt-section sizes, no cost attribute; OTLP is opt-in.

## 4. Prompt caching
- Key: `core/src/client.rs:585-597 prompt_cache_key()` = override, else `"{source}:{parent_thread_id}"`, else session id; applied `:986`; wire fields `codex-api/src/common.rs:296` (HTTP), `:321/:351` (WS).
- Cached parsing `codex-api/src/sse/responses.rs:129-168`.
- Deterministic fragment ids for responses-lite: `core/src/client.rs:912-942` (`Uuid::new_v5`); WS continuation reuse requires equal key etc. `:337-392`; warmup `:2016`; continuation metric `codex.websocket.continuation` (`names.rs:15`, reasons `client.rs:424-436`).
- Tests: `core/tests/suite/prompt_caching.rs:384-463, 479, 556-560, 752, 826-830, 882`; `prompt_cache_key.rs`; guardian reuse `core/src/guardian/tests.rs:2439`.
- **Gaps:** no cache-hit-rate, no break-cause detection, no read/write price split; cached tokens are server-reported only.

## 5. Rate limits
- Parser `codex-api/src/rate_limits.rs:23-57` (`x-{limit}-primary|secondary-used-percent`, window minutes, reset-at); credits `:219`; SSE `codex.rate_limits` `:135`.
- Types `protocol/src/protocol.rs:2346-2409`; surface `TokenCountEvent :2340`; app-server `account/rateLimits/*`; TUI `tui/src/status/rate_limits.rs:54-70,235-359`.
- **Gap:** `codex exec --json` does not emit rate limits.

## 6. Surfaces
- TUI status line `tui/src/chatwidget.rs:1117-1140`; context % `tui/src/token_usage.rs:43-53` (BASELINE_TOKENS=12000); `/status` card `tui/src/status/card.rs:360-375,797,885`; display `tui/src/token_usage.rs:63-88`.
- exec JSON `exec/src/exec_events.rs:50-73` `turn.completed.usage` (no total; cumulative semantics `event_processor_with_jsonl_output.rs:533-535,118-129`).
- app-server v2 `app-server-protocol/src/protocol/v2/thread.rs:1892-1943 ThreadTokenUsage{total,last,model_context_window}`.

## 7. Explicit gaps (vs Intent's DIAGNOSTICS §2.5)
Per-block attribution absent · cache-break causes/pricing absent · local cost tables absent ·
currency absent (USD only) · counterfactuals absent · deterministic rebuild limited to token
totals and response items · per-section composition absent · cost worker default-off.
