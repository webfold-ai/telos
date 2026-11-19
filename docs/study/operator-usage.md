# Operator usage baseline (Intent)

Status: **evidence — not normative**. Study documents are evidence and MUST NOT be cited as
requirements (`docs/RFC-KEYWORDS.md` §4). This file records how the operator actually used four
assistant harnesses, measured from their own local stores on 2026-09-25, to give Intent a
wall-clock, token and cost baseline to beat. Companion machine-readable aggregates:
`docs/study/operator-usage-baseline.json`.

All stores were read in place, read-only. No store was modified or locked; OpenCode was queried
through `mode=ro` and JSONL stores were streamed. Extracts and scripts live in
`/tmp/opencode/operator-usage/` and are not committed.

## 1. Data inventory and method

| Harness (incumbent) | Store / disk | Format discovered | Sessions | Span parsed | Parseable |
|---|---|---|---|---|---|
| OpenCode | `~/.local/share/opencode` (23.7 GB) | SQLite (WAL) `session_v2` + `session_message` + `part`; per-message cost/token JSON | 1188 (94% child) | 2026-06-25 → 09-25 | full |
| Claude Code | `~/.claude` (0.98 GB) | per-project `<session>.jsonl` transcripts; `history.jsonl`; `stats-cache.json` | 38 session ids / 369 files (transcripts), 348 (history) | transcripts 07-26 → 09-24; history 05-21 → 09-24 | full except cost |
| Codex | `~/.codex` (1.79 GB) | `sessions/**/rollout-*.jsonl` event stream; `history.jsonl`; side SQLite | 117 | 2026-06-24 → 09-23 | full (TTFT + abort) |
| Antigravity | `~/.gemini/antigravity` (1.60 GB) | per-conversation SQLite with protobuf `step_payload`; `*.pb`; `conversation_summaries.db` | 166 conversations, 92 812 steps | 2026-05-13 → 09-23 | metadata only |

Method notes:

- **Turn definition.** OpenCode: one user `session_message` → last following assistant
  `time.completed`. Claude Code: one non-tool user entry → last assistant timestamp. Codex:
  `task_started` → `task_complete` (or `turn_aborted`). These are comparable but not identical;
  the protocol in §5 names the mapping Intent needs.
- **Token convention differs per vendor.** OpenCode and Claude Code report uncached input with
  cache read/write separately; Codex reports total prompt tokens with `cached_input_tokens` a
  subset. Cache hit is `cache_read / (cache_read + input + cache_write)` for the first two and
  `cached / input` for Codex. All three land at 97–98 %.
- **Cost.** Only OpenCode records USD cost, computed by its own snapshot rate logic and with no
  rate version. Claude Code's `costUSD` is always 0; Codex is on subscription plans
  (free/plus/prolite). No baseline cost is independently recomputable, which is precisely the
  gap `DIAGNOSTICS.md` §0.5 exists to close.
- **Caveats.** (a) OpenCode records an assistant *step* duration that already spans the tool /
  subagent call issued in that step, so "model time" and "delegated time" cannot be separated
  inside a step; tool-part durations are the reliable blocking measure. (b) Claude Code rotated
  transcripts older than 2026-07-26; only aggregate counters survive for May–June. (c) Antigravity
  stores step bodies as schemaless protobuf: conversation counts, step counts, nesting and kill
  flags are recoverable, tokens and per-step durations are not.
- Time-of-day buckets are Australia/Melbourne (AEST, UTC+10).

## 2. How the operator actually works

- **Sustained, multi-session, no rest day.** OpenCode spans 92 days with turns on essentially
  every calendar day; Claude Code history spans 126 days with 10 242 prompts across 348 sessions.
  Activity runs roughly 08:00–24:00, peaking 11:00–14:00 and 20:00–22:00, and weekends are only
  modestly lighter than weekdays (Claude Code: 1 202–1 604 prompts per weekday bucket, no day off).
- **Sessions run concurrently and resume across days.** OpenCode had up to **11 sessions active
  at once**; 9.6 % of the 92-day span (212 h) had ≥2 sessions live. Top-level session span is
  median 875 s, p90 40 h, max 11.4 days — a session is a long-lived workspace, not a sitting.
- **Delegation is the dominant mode.** 94 % of OpenCode sessions are child sessions (1122 of
  1188) spawned through the `task` tool (985 calls). Claude Code's `Agent` tool fired 347 times
  with 440 sidechain turns totalling 316 h. Codex used `wait_agent` 1625 times, `send_message`
  1564, `spawn_agent` 71. All three workflows are orchestrator-plus-workers.
- **Task mix (coarse).** OpenCode tool mix is implementation-heavy: `bash` 40.0 k, `read` 23.2 k,
  `edit` 8.8 k, `grep` 5.4 k, `apply_patch` 3.1 k, `write` 1.1 k; MCP/Aseprite/arxiv calls are
  marginal (<0.2 %). Claude Code: `Bash` 39.7 k, `Edit` 5.6 k, `Read` 5.4 k, plus browser-MCP and
  web tools. Codex: `exec`/`exec_command` 15.5 k, patching 474, plus studio-tool MCP. Broadly:
  edit-and-test coding with a research/tooling tail, not chat.
- **Model choice is mostly set-and-forget.** OpenCode recorded only **6 model-switch events** in
  1188 sessions; models are pinned per session/agent. OpenCode by message volume is dominated by
  a cheap flash model (37.0 k of 76.6 k assistant messages) but by **cost** by two premium
  families ($1306 + $1107 of $3067). Claude Code is 87.6 k/98 k `claude-opus-5`. Codex splits
  across `gpt-5.6-sol`/`-terra`.
- **Where he waits.** Local tools are not the bottleneck: median `bash` 0.47 s, `read` 0.09 s,
  `edit` 0.62 s, `grep` 0.05 s. The waits are (i) model step latency, which by the recorded step
  timestamps is ~92 % of turn wall (the store folds tool round-trips into that step, see caveat),
  and (ii) explicit blocking on delegated work — OpenCode `task` calls alone total **138.8 h**,
  ≈27 % of all measured turn wall, and `question` (asking the operator) adds 6.8 h across 56 calls
  (median 123 s, p90 1 228 s).
- **Interruptions are real.** Codex aborted **56 of 1047 turns (5.3 %)** with an explicit
  `turn_aborted` reason. OpenCode left 13 unfinished assistant messages and only began recording
  `idle` events on 2026-09-23 (540 since). Claude Code records no abort marker.
- **Context pressure is concentrated.** OpenCode logged 130 compaction events in only 18 sessions,
  one session compacting 47 times. Claude Code and Codex record no compaction event.

## 3. Baseline tables

Wall-clock per turn and per session (AEST; `top` = operator-visible parent session).

| Harness / scope | n | median | p90 | mean | total |
|---|---|---|---|---|---|
| OpenCode turn, all sessions | 2682 | 212 s | 1 472 s | 685 s | 510 h |
| OpenCode turn, top-level | 1469 | 118 s | 1 521 s | 731 s | 298 h |
| OpenCode turn, child | 1213 | 297 s | 1 366 s | 629 s | 212 h |
| Claude Code turn, main | 2589 | 131 s | 956 s | 444 s | 260 h |
| Claude Code turn, sidechain | 440 | 710 s | 3 232 s | 2 718 s | 316 h |
| Codex turn | 959 | 162 s | 816 s | 421 s | 112 h |

Tokens and cost (totals over each parsed span).

| Harness | input (uncached) | output | reasoning | cache read | cache write | cache hit | cost |
|---|---|---|---|---|---|---|---|
| OpenCode | 262.1 M | 24.2 M | 45.0 M | 14.62 B | 81.1 M | 97.7 % | **$3067** |
| Claude Code | 1.40 M | 74.8 M | (in output) | 28.21 B | 515.8 M | 98.2 % | not recorded |
| Codex | 89.7 M uncached / 2.90 B prompt | 8.1 M | 2.8 M | 2.81 B | 0 | 96.9 % | not recorded |

Per-turn token medians (top-level where separable).

| Metric | OpenCode top | OpenCode all | Claude Code main | Codex |
|---|---|---|---|---|
| output tokens | 2 611 | 5 403 | 10 295 | 4 258 |
| uncached input | 7 770 | 16 818 | — | 38 758 |
| cache read | 1.44 M | 1.94 M | — | 1.05 M |
| cost (USD) | mean 1.02 / median 0.025 | mean 1.13 / median 0.056 | — | — |

Friction signals.

| Signal | Value |
|---|---|
| OpenCode `task` blocking | 985 calls, median 283 s, p90 1 038 s, **138.8 h total (27 % of turn wall)** |
| OpenCode `question` blocking | 56 calls, median 123 s, p90 1 228 s, 6.8 h total |
| OpenCode tool error ratio | 637 / 84 989 = 0.75 % |
| OpenCode tool payload | 1.09 GB; `read` alone 706 MB (median 11.9 kB, p90 66 kB) |
| OpenCode inter-turn gap | median 143 s, p90 1 692 s, max 28.6 h |
| Codex TTFT | median 5.1 s, p90 14.3 s |
| Codex interrupts | 5.3 % of turns aborted |
| Claude Code prompt gap (126 d) | median 175 s, p90 1 107 s |
| OpenCode store bloat | 23.7 GB file, 4.94 M free pages ≈ 20.2 GB (**~85 %**) unreclaimed |

Antigravity (metadata only): 166 conversations, 92 812 steps, 11 nested child conversations,
3 killed; 13 conversations ran past 2 000 steps. Tokens and durations are inside protobuf blobs
without a recovered schema.

## 4. Friction and stall points, quantified

1. **The measured wall is model-and-delegation time, not shell time.** Aggregate local tool time
   is dominated by a handful of `task` calls; everything else is sub-second. Any improvement must
   target step latency and stream concurrency, not tool micro-optimisation.
2. **The orchestrator blocks on its workers.** OpenCode's parent turn sits inside a `task` call
   for 27 % of measured wall time; Claude Code sidechain work (316 h) exceeds its main-thread wall
   (260 h); Codex averages 3.1 `wait_agent`/`send_message` calls per turn. This is the
   `design-synthesis` "OpenCode blocking limitation" seen in production numbers.
3. **Cache hit rate is saturated, so hit rate is not the wedge.** Every incumbent is at 97–98 %.
   The remaining money is in *avoidable breaks and unpriced writes*: Claude Code wrote 515.8 M
   cache tokens and OpenCode 81.1 M, none of it cost-attributed per break.
4. **Cost is nearly invisible.** Only OpenCode exposes a number, it has no rate version, and two
   model families account for 79 % of its $3067 over 3 months. Claude Code and Codex expose none.
5. **Interruption and resume are under-recorded.** Codex's 5.3 % abort rate is the only hard
   signal; the other stores silently leave unfinished turns and idle events.
6. **Storage itself is friction.** OpenCode's SQLite is ~85 % free pages and holds >1 GB of tool
   output inline, plus a separate 457 MB `tool-output/` tree.

## 5. What Intent must beat, and the comparison protocol

Baseline to beat = **OpenCode as the daily driver**: top-level turn median **118 s** / p90
1 521 s, output median **2 611** tokens at **97.7 %** cache hit, **$1.02** mean cost per top-level
turn, with **985** blocking `task` calls and 138.8 h of blocked wall. Codex adds a TTFT bar
(median 5.1 s) and an abort rate (5.3 %); Claude Code adds a delegation bar (440 sidechain turns,
316 h).

| Metric Intent reports | Intent source (`DIAGNOSTICS.md`) | Baseline value | Gap Intent must close |
|---|---|---|---|
| wall-clock per completed task | `actual.elapsed_us`, `durations` table; monotonic only | OpenCode top median 118 s / p90 1 521 s | Intent has no first-class *task* distinct from *turn*; must define the mapping before comparing |
| TTFT per request | `request.ttft_ms` | Codex median 5.1 s / p90 14.3 s; others absent | record it at all; then beat 5 s |
| tokens by class | `response` + per-block `prompt_block.cache_status` | 24–75 M output per harness over 3 months | normalise vendor input semantics; keep provenance labels |
| cost per task | `response.cost` micro-USD + `rate_version` | only OpenCode, $3067, unversioned | strictly beyond the field **if** version + refusal are enforced |
| cache hit / break cost | `cache_status`, prefix hash, priced break | 97–98 % hit everywhere | priced avoidable breaks, not hit % |
| stream concurrency | `stream_dispatch`/`stream_state`/`stream_result` (W26) | OpenCode peak 11 sessions; blocking `task` | never-block invariant is the measured differentiator |
| active vs idle wall | `clock_anchor`/`clock_step`/`resume` | OpenCode idle events only since 09-23; gaps from wall | monotonic suspend/active split is beyond all baselines |
| compaction | `compaction` + tokens before/after + `cache_break` | OpenCode count only (130 in 18 sessions) | price the break and record before/after tokens |
| interruption / resume | `resume`, outcome pairs | Codex abort 5.3 %; OpenCode 13 unfinished | make interruption and recovery first-class |

Fields Intent currently lacks relative to this baseline: **a task/turn boundary definition** that
matches the operator's mental unit of work; **TTFT capture** to compare with Codex; and
**child/stream wall attribution** (which incumbent store only approximates, and which W26/W27
specify). Everything else in the table Intent already specifies more strictly than any baseline.

## 6. Implications for dispatch order

1. **Measure step time before optimising it (W24/W27).** The operator's wall is 92 % step time in
   the one store that records it; Intent must ship the clock triad, duration table and
   loop-visibility pairing to attribute model vs delegated time before any latency claim.
2. **W26 non-blocking streams is the highest operator-visible lever.** Delegation is used in every
   harness and blocks the main thread in all three; OpenCode spent 138.8 h there in 92 days.
3. **W20′/W27 cache economics, not cache hit rate.** Incumbents already sit at 97–98 % hit;
   priced avoidable breaks and per-block attribution are the only cache wedge left.
4. **Versioned micro-USD cost is a cheap, strict win.** One of four stores records cost, none
   stamps a rate version; Intent's refusal-on-unknown makes its number trustworthy where the
   incumbents' are not.
5. **Instrument interruption and resume early.** Codex's 5.3 % abort rate and OpenCode's
   unfinished turns say recovery is a normal path, not an edge case.
