# Comparison protocol — Intent vs the measured incumbents

Status: **evidence — not normative**. Study documents are evidence and MUST NOT be cited as
requirements (`docs/RFC-KEYWORDS.md` §4). This file closes the two gaps named in
`docs/study/operator-usage.md` §5 — the Intent **task/turn boundary mapping** and **TTFT** — and
turns that baseline into a protocol one script could run against both sides.

Companion baseline: `docs/study/operator-usage-baseline.json` and `docs/study/operator-usage.md`.
Normative inputs read (not restated): `docs/ARCHITECTURE.md` §10–§13,
`docs/DIAGNOSTICS.md` §1–§2.5, `docs/RFC-KEYWORDS.md` §4. Raw aids:
`/tmp/opencode/operator-usage/` (not committed).

## 0. Why a task unit is needed

Every incumbent store exposes a *turn* (user prompt → assistant idle) and a *session*. Neither is
the operator's unit of work: a task can span several prompts, a resumed session, and one or more
delegated children whose results the operator is waiting for. Wall-clock-per-task is the headline
metric of the baseline, so the unit must be defined once, mapped to every store, and computed from
monotonic time — otherwise the comparison is between four different quantities.

## 1. Units

### 1.1 Task (the operator's mental unit)

> **A Task is one thing the operator asked for and now considers done: the interval on one
> session's main stream opened by a `TurnInput::User` admitted while that stream is quiescent, and
> closed when the resulting turn is terminal **and** every stream it dispatched (transitively,
> depth cap 1 per `docs/ARCHITECTURE.md` §11) is terminal.**

Rules that make it testable:

- **Open.** First `TurnInput::User` admitted when the main stream has no active turn and no
  open/queued streams. That event begins task `t`.
- **Continuation, not a new task.** A `TurnInput::User` admitted *before* quiescence (the operator
  typed while work was in flight, or answered a mid-task question) extends task `t` and increments
  its turn count. It does not open task `t+1`.
- **Steer / ChildEvent / ModelSwitch / Cancel / Scheduled** (`docs/ARCHITECTURE.md` §11 union)
  never open a task; they extend the open one.
- **Close.** `task_quiescent(t)` = the turn-terminal `outcome` for the opening turn has fired AND
  no stream whose `parent` chain roots at that turn has state `running` or `queued`
  (`stream_state`). The close instant is `mono_us` of the last such terminal event, not of the
  first quiescent observation.
- **Abandonment.** Session end, explicit `Cancel` with no resumption, or crash leaves a task with
  no close. Such tasks are a separate `wall_uncertain`/`truncated` stratum and MUST NOT enter the
  completed-task p50/p90 (mirrors `DIAGNOSTICS.md` §2 `unknown ≠ zero`).
- **Operator-visible only.** Child streams are *inside* a task; they are never tasks themselves.

### 1.2 Turn and Step

- **Step** = one provider attempt: `request` → `response` (retries are separate steps; a retry
  carries the same `turn`, higher `attempt`). This is the atomic loop iteration.
- **Turn** = admission of one `TurnInput` to that turn's terminal `outcome`, i.e. the typed state
  machine's iteration to quiescence (`docs/ARCHITECTURE.md` §1.2). A task contains one or more
  turns; a turn contains one or more steps.
- **User turn** = a Turn opened by `TurnInput::User`. Only user turns count toward the operator's
  turn totals; steer/child/scheduled turns are internal and reported under stream accounting.

### 1.3 Mapping onto each store

| Intent unit | OpenCode (`session_message` / `part`) | Claude Code (`*.jsonl`) | Codex (`rollout-*.jsonl`) | Antigravity (`conversations/*.db`) | Bias if used as Task |
|---|---|---|---|---|---|
| **Task** | top-level *turn*: user `session_message` → last assistant `time.completed` in that parent session, plus its `task`-tool children (already folded in, see caveat) | main *turn*: non-tool user entry → last assistant timestamp; `Agent` blocks the main turn so child time is inside it | *turn*: `task_started` → `task_complete.duration_ms` (or `turn_aborted.duration_ms`) | no task unit; closest is a conversation or a user-input interval, not delimitable (protobuf) | — |
| **Turn** | top-level turn (above) | main turn (above) | turn (above) | — | — |
| **Step** | one assistant `session_message` (its `time_created`→`time.completed`) | one assistant entry with `message.usage` | one `token_count` event (`last_token_usage`) | one `steps` row (opaque payload) | — |
| **Child stream** | child session (session with `parent_id`); its turn = child turn | `isSidechain` turn set | spawned-agent trajectory (`spawn_agent`/`wait_agent`) | nested conversation (`nesting_depth > 0`) | — |

Bias directions:

- **OpenCode as Task — approximate, mildly optimistic on scope / pessimistic on wall.**
  Optimistic on scope because a child session is only discoverable via `parent_id` and the store
  also holds orphan children; pessimistic on wall because the parent step duration folds the tool
  round-trip in and the store has no monotonic clock, so a host suspend mid-turn inflates it.
  OpenCode does fold delegated time into the step, so its turn wall is closer to Intent's Task wall
  than Claude Code's would be if its children were separate.
- **Claude Code as Task — approximate.** The blocking `Agent` call is inside the main turn, so
  child wall is included; but compaction/summary entries and rotated files can create or hide turn
  boundaries.
- **Codex as Task — approximate.** `duration_ms` is host wall (not monotonic) and `turn_aborted`
  yields a truncated duration; counting aborts as tasks is optimistic for the completed-task bar.
- **OpenCode child turn as Task — optimistic.** It excludes parent orchestration and is never the
  operator-visible unit; use it only as a child-stream datapoint.
- **Antigravity as Task — directional only.** Step payloads are schemaless protobuf; no reliable
  turn boundary or timestamp survives, so only conversation/step counts are usable.

## 2. Boundaries

### 2.1 Event boundaries

| Boundary | Opens with | Closes with | Notes |
|---|---|---|---|
| Step | `request` | `response` (same `turn`, `attempt`) or typed abort reason | `request.queue_ms + request.ttft_ms + request.stream_ms` SHOULD equal `response.mono_us − request.mono_us` within tolerance; a mismatch emits a diagnostic |
| Turn | `TurnInput` admission (typed: `User|Steer|ChildEvent|ModelSwitch|Cancel|Scheduled`) | turn-terminal `outcome` (`Finished` pair) | requires an explicit `turn_open`/`outcome` pair to be emitted; see §5 |
| Task | `TurnInput::User` on a quiescent main stream | last terminal `outcome`/`stream_result`/`stream_cancel` of the turn **or** its descendants | close instant = `mono_us` of the last terminal event |
| Stream | `stream_dispatch` | `stream_result` / `stream_cancel` | `parent` + `session` fields (W26) give the attribution edge |
| Child work | W27 `Started` for the child | W27 `Finished { outcome, duration_us, usage, artifacts }` | parent task identity and `session` tie it back |

The event names above are `docs/DIAGNOSTICS.md` §1 (`request`, `response`, `prompt_block`,
`stream_dispatch|stream_state|stream_result|stream_cancel`, `outcome`, `compaction`, `resume`,
`clock_step`, `actual`). `turn_open` is the one event not yet in the schema; §5 lists it as a
missing field rather than pretending it exists.

### 2.2 Child/stream attribution to the parent task

- Every child carries the dispatch edge from `stream_dispatch.parent` and its own `session`
  (`docs/ARCHITECTURE.md` §11: a stream is owned by exactly one session; depth cap 1).
- **Task wall is measured on the parent's clock** (`mono_us` at task open/close). It MUST NOT be
  the sum of child durations: children run concurrently, so summing double-counts.
- Two derived quantities are reported *alongside* task wall, never inside it:
  `child_busy_us` = union of child `[Started.duration_us]` intervals (overlap merged), and
  `child_blocked_us` = time the parent spent inside the only blocking primitive (`task_wait`),
  which is the operator-visible stall.
- `stream_concurrency` derives from `stream_state` transitions: count streams in state `running`
  over time; report max and time-weighted mean over the task window (§3.6).

### 2.3 Wall-clock from the clock triad

Every event carries `mono_us`, `boot_us`, `wall_unix_ms` (`docs/ARCHITECTURE.md` §10;
`docs/DIAGNOSTICS.md` §1). For a task `t` opened at event `o` and closed at event `c` in run `r`:

```
active_us(t)   = c.mono_us − o.mono_us                    # same run; the ONLY headline duration
wall_ms(t)     = c.wall_unix_ms − o.wall_unix_ms          # display + offline reconstruction only
wall_us(t)     = wall_ms(t) × 1000
```

Cross-run (resume) and suspend handling:

```
if ∃ resume(prev_run_id=r) with r ≠ run(c):
    offline_ms = Σ resume.wall_gap_ms
    suspend_ms = Σ resume.suspend_ms        # present only when the detector fired
    active_us  = Σ over runs of (last.mono_us − first.mono_us)      # monotonic within each run
    wall_us    = wall_us  # possibly >> active
    wall_uncertain = true
idle_us(t) = wall_us(t) − active_us(t)      # only when a trusted monotonic source exists
```

Reporting rules (inherit `docs/ARCHITECTURE.md` §10):

- p50/p90 wall per **completed** task are computed on `wall_us` for monotonic-only tasks and on
  `active_us` for resumed tasks; the two MUST be separate strata, and a `wall_uncertain` task MUST
  NOT be scored as zero idle.
- `clock_step` inside a task invalidates its `wall_us` for calibration and MUST be surfaced.
- When the platform monotonic mapping is an unverified trust boundary, `active_us` MUST NOT be
  displayed (`docs/ARCHITECTURE.md` §10, `docs/TRUST.md`); only step-level `request`/`response`
  gaps remain quotable.

## 3. Metric formulas

Notation: `Σ_task` sums the task's steps (all `response` events in its turns and their child
turns, deduplicated by `(session, turn, attempt)`); `T` is a task window.

### 3.1 Wall-clock per completed task

- **Intent.** `wall_us(T)` / `active_us(T)` as in §2.3; `task_open` = first `TurnInput::User`
  admitted at quiescence, `task_close` = last terminal event of the task. Report
  `{n, p50, p90, p99, mean, total_hours}` over completed tasks, split `monotonic | resumed`.
- **Incumbents.**
  - OpenCode: `(max(assistant.completed) − user.time_created)/1000` over a top-level session's
    turn; top-level = `session_v2.parent_id IS NULL`.
  - Claude Code: `assistant.timestamp_max − user.timestamp_min` per main (`isSidechain=false`)
    turn; sidechain turns are child streams.
  - Codex: `duration_ms/1000` of `task_complete`; `turn_aborted` is a separate truncated stratum.
- **Level.** approximate for all three (see §4).

### 3.2 TTFT per request

- **Intent.** `request.ttft_ms` (already a field, `docs/DIAGNOSTICS.md` §1). Report per step, then
  p50/p90 per model/provider; never a session average.
- **Incumbents.** Codex: `time_to_first_token_ms` from `task_complete`. OpenCode: not recorded;
  proxy = `assistant.time.completed − time.created` of the step (includes full generation, so
  up-biased and unusable as TTFT). Claude Code: not recorded.
- **Level.** exact (Intent vs Codex); unavailable vs OpenCode/Claude Code.

### 3.3 Tokens by class

- **Intent.** `response.{in_tokens, out_tokens, reasoning_tokens, cache_read_tokens,
  cache_write_tokens}` with a `source` label (`provider_reported|estimated`) per
  `docs/DIAGNOSTICS.md` §0.3; per-block attribution from `prompt_block.{index, kind, tokens,
  source, bytes, cache_status, prefix_hash}`. Invariant: `Σ block.tokens = request total`.
- **Vendor normalisation (mandatory).** Define
  `prompt_tokens = Σ_block prompt_block.tokens` and derive cache ratios from block
  `cache_status`, never from a vendor "input" field. The incumbent stores disagree:
  OpenCode/Claude Code `input` excludes cache; Codex `input_tokens` includes it as
  `cached_input_tokens`.
- **Incumbents.** OpenCode: sum `tokens.{input,output,reasoning,cache.read,cache.write}` over
  assistant messages. Claude Code: `message.usage.{input_tokens, output_tokens,
  cache_read_input_tokens, cache_creation_input_tokens}`. Codex: sum `last_token_usage` from each
  `token_count` event `{input_tokens, cached_input_tokens, output_tokens,
  reasoning_output_tokens}`; `uncached = input_tokens − cached_input_tokens`.
- **Level.** exact per class as stored; approximate when normalised across vendors (semantics).

### 3.4 Cost per task

- **Intent.** `cost_micro_usd(T) = Σ_task response.cost.usd_micro`, integer micro-USD, each summand
  carrying the `rate_version` used; recompute from raw tokens + versioned rate table; a response
  without `rate_version` MUST refuse, not approximate. Report USD (base) and AUD with conversion
  source/time.
- **Incumbents.** OpenCode only: sum `message.cost` (float, snapshot rates, no version). Claude
  Code: `costUSD` is always 0 — unavailable. Codex: subscription plans — unavailable.
- **Level.** approximate (only against OpenCode, which lacks versioning); exact for Intent's own
  recompute; unavailable against the other two.

### 3.5 Cache hit and priced breaks

- **Cache hit.** `hit(T) = Σ_task cache_read_tokens / Σ_task prompt_tokens`, where
  `prompt_tokens = Σ_block prompt_block.tokens` (equivalently `cache_read + cache_write + miss`).
  Per-block: `hit_kind(k) = Σ_{blocks of kind k, cache_status=read} tokens / Σ_{blocks of kind k} tokens`.
- **Priced break** (counterfactual, labelled):
  `break_cost = cost_write(changed_suffix) − cost_read(changed_suffix)` at the previous
  `rate_version`; cause derived from `PrefixShape` compare (priority
  `model_switch → tools_changed → system_changed → instructions_changed → compaction →
  content_appended`; `content_appended` is explicitly not a break).
  `turns_to_amortize = cache_write_premium / per_step_cache_read_saving`.
  Emitted by the `compaction` event's `cache_break` field and by `model_switch`/`tools_changed`
  rewrites (`docs/DIAGNOSTICS.md` §2.5).
- **Incumbents.** OpenCode: `cache_read/(cache_read+input+cache_write)` per session — no break
  pricing. Claude Code: same ratio. Codex: `cached/input_tokens`. None attribute a break or price
  one; OpenCode's TUI has a heuristic drop indicator only.
- **Level.** hit = approximate (denominator semantics); priced breaks = directional (baseline has
  no break accounting at all).

### 3.6 Stream concurrency

- **Intent.** From `stream_state` transitions within task `T`:
  `running_count(u) = |{s : s.state=Running at mono_us u}|`;
  `max_concurrency = max_u running_count(u)`;
  `mean_concurrency = (1/active_us(T)) ∫ running_count(u) du` (trapezoid over transitions);
  `queue_max = max queued`, `queue_full_events = |QueueFull|`. Report alongside
  `child_busy_us` union and `child_blocked_us` (§2.2).
- **Incumbents.** OpenCode: session overlap — `max` simultaneous `[min time_created,
  max assistant.completed]` intervals, and fraction of span with ≥2 sessions. This is a proxy:
  one session ≈ one stream, so child counts are recoverable but intra-session parallelism is not.
  Claude Code: sidechain turn count / `Agent` tool calls (counts only, no timeline). Codex:
  `spawn_agent`/`wait_agent`/`send_message` counts (no timeline).
- **Level.** directional for all incumbents (no per-stream running timeline); exact for Intent.

### 3.7 Active vs idle wall

- **Intent.** §2.3: `active_us`, `idle_us`, and the resumed stratum. Idle classification from
  `resume` (`idle class`, `detector`) plus `TurnInput` gaps: `operator_think = next
  TurnInput::User.mono_us − previous task_close.mono_us` for monotonic runs.
- **Incumbents.** OpenCode: `user_gap` = next `user.time_created` − previous assistant
  `time.completed`; `idle` events only exist from 2026-09-23. Claude Code: `history.jsonl`
  timestamp gaps. Codex: `started_at` gaps. All are wall deltas with no suspend separation.
- **Level.** directional (incumbent idle conflates away/suspend with think time).

### 3.8 Compaction

- **Intent.** Per `compaction` event: `{trigger, boundary_id, tokens_before, tokens_after, saved,
  cache_break}`; `saved_ratio = (tokens_before − tokens_after)/tokens_before`;
  `cache_burn += priced_break(cache_break)`; count per session and per task.
- **Incumbents.** OpenCode: count only (`part.type='compaction'`, 130 events / 18 sessions);
  `session_v2.time_compacting` marks the moment but records no tokens before/after. Claude Code:
  compaction appears as summary entries, not counted. Codex: not recorded.
- **Level.** approximate (event count), directional for tokens/cost (absent).

### 3.9 Interruption and resume

- **Intent.** `interrupt_rate = |turn outcome ∈ {cancelled, aborted}| / |turns opened|`;
  `resume_count = |resume|`; `orphan_rate = |streams left Orphaned| / |streams dispatched|`;
  `recovery_us = task_close.mono_us − resume.mono_us` for resumed tasks.
- **Incumbents.** Codex: `turn_aborted / task_started` (exact: 56/1047 = 5.3 %). OpenCode:
  unfinished assistant messages (proxy, 13) and `idle` events (recent only). Claude Code: no abort
  marker.
- **Level.** exact for Codex; approximate for OpenCode; unavailable for Claude Code.

## 4. Comparability levels

| Metric | OpenCode | Claude Code | Codex | Antigravity |
|---|---|---|---|---|
| wall per task | approximate | approximate | approximate | **directional** |
| TTFT | unavailable | unavailable | exact | unavailable |
| tokens by class | exact (stored) / approximate (normalised) | exact / approximate | exact / approximate | unavailable |
| cost per task | approximate | unavailable | unavailable | unavailable |
| cache hit | approximate | approximate | approximate | unavailable |
| priced breaks | **directional** | **directional** | **directional** | **directional** |
| stream concurrency | **directional** | **directional** | **directional** | unavailable |
| active vs idle wall | **directional** | **directional** | **directional** | unavailable |
| compaction before/after | approximate (count) | **directional** | unavailable | unavailable |
| interruption / resume | approximate | unavailable | exact | **directional** |

**Directional comparisons** (use as a shape, never as a ratio): priced cache breaks, stream
concurrency, active-vs-idle wall, Antigravity as a whole, and compaction token/cost for Claude
Code. The common cause is that every incumbent can count events but cannot reconstruct a
monotonic, per-stream timeline — precisely what the clock triad and W26/W27 exist to fix.

## 5. Report shape and missing fields

### 5.1 `intent compare` layout (proposal)

```
$ intent compare --baseline docs/study/operator-usage-baseline.json [--task <id> | --session <id>] [--json]
```

Headline table (one row per metric; `Level` is §4, `n` shows the sample both sides agree on):

```
metric                 intent      baseline(OpenCode)   delta      level        provenance
wall/task p50 (s)      <v>         118.4                <d>        approximate  mono_us; baseline wall_ms
wall/task p90 (s)      <v>         1520.8               <d>        approximate  "
TTFT p50 (s)           <v>         5.09 [codex]         <d>        exact/unavail provider_reported
out/task p50 (tok)     <v>         2611                 <d>        approximate  provider_reported
cache hit (%)          <v>         97.7                 <d>        approximate  per-block cache_status
cost/task mean (USD)   <v>         1.02                 <d>        approximate  micro-USD; rate_version
priced breaks (USD)    <v>         —                    —          directional  counterfactual
max concurrency        <v>         11 [sessions]        <d>        directional  stream_state vs session overlap
interrupt rate (%)     <v>         —                    —          exact/unavail outcome=cancelled
compaction before/after<v>         count only           —          directional  compaction.tokens_*
```

Provenance notes below the table MUST state, per row: the Intent source events and clock class
(`monotonic | wall_uncertain`), the baseline extraction recipe, the comparability level, and the
excluded strata (truncated tasks, `wall_uncertain`, absent `rate_version`). A number MUST NOT be
shown without this line (`docs/DIAGNOSTICS.md` §0.3).

### 5.2 Minimum Intent fields still missing (proposals, not edits)

| Field / event | What it closes | Owes it (proposal) |
|---|---|---|
| `task_id` on every event + `task_open`/`task_close` (or `outcome` with `subject=task`) | the unit itself; wall-per-task | **W24** (time) emits it; **W27** pairs it |
| `turn_open` with `TurnInput` kind | turn boundaries without inferring from `request` | **W27** loop visibility |
| `request.ttft_ms` actually emitted by every provider | TTFT row | **W01** provider loop; field is already in `docs/DIAGNOSTICS.md` §1 |
| `stream_state` transitions carrying `mono_us` and state, with `parent`+`session` | stream concurrency timeline | **W26** streams |
| `child_busy_us` / `child_blocked_us` (or `task_wait` span) | separating stall from work | **W24** (span) / **W26** (`task_wait`) |
| `compaction.tokens_before` / `tokens_after` / `cache_break` price | compaction + priced break | **W20** diagnostics |
| `response.cost.rate_version` (already schema, must be populated) | cost comparability | **W20** cost engine |
| `resume.{active_gap_ms, suspend_ms, offline_ms}` and `actual.wall_uncertain` | resumed-task strata | **W24** |
| `outcome.outcome ∈ {completed, cancelled, aborted}` on the turn terminal | interrupt rate | **W27** (emitter) with **W24** timing |

### 5.3 Wave requirement I believe should change

**W24 should own an explicit Task boundary as a first-class measured subject, not leave task
identity to be inferred from turns.** Every headline in the baseline is per-task wall-clock, and
the current event model carries only `session`/`turn`; without a `task_id` and a paired
`task_open`/`task_close`, the first Intent-vs-OpenCode comparison cannot be on the same unit and
will silently compare Intent's turn against OpenCode's task. Concretely: add `task_id` to the
common event fields and emit the open/close pair; then W27's `Started`/`Finished` pairing must
carry the same `task_id` so coverage can be asserted per task. This is a wave-scope proposal for
review, not a change to any normative document in this pass.
