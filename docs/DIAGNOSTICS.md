# Intent — diagnostics and economics

Status: design, normative (`docs/RFC-KEYWORDS.md` applies). §1–§6 land with W20/W21; §7 lands with
W36–W40 (`docs/ROADMAP.md` E8). This is the subsystem that must make every number in the TUI and
every Evolver decision auditable — and make the field's current "usage stats" look like a toy.

## 0. Principles

1. **One boundary.** Every measured quantity originates in the session event log; no component
   MAY invent its own counter.
2. **Raw first.** Aggregates MUST be recomputable from raw events. A number that cannot be
   recomputed MUST NOT be displayed.
3. **Provenance.** Every value MUST carry its source: `provider_reported`, `estimated`
   (pinned tokenizer), or `counterfactual`. Unlabelled numbers MUST NOT appear.
4. **Disjoint sums.** Each token and each cost belongs to exactly one bucket; aggregation
   MUST sum disjoint sets, and the sum of block buckets MUST equal the request total.
5. **Versioned rates.** Costs MUST be recomputable from raw token counts and a versioned
   price table; receipts MUST store the rate-table version.

## 1. Event model (schema v1.1, extending W01-T4's v0)

Common fields on every event: `seq` (monotonic), `ts` (display/ordering ONLY — MUST NOT feed
any duration), `mono_us`, `boot_us`, `run_id` (the clock triad of `ARCHITECTURE.md` §10),
`session`, `turn`, `harness_commit`, `provider`, `model`.

| Event | Fields |
|---|---|
| `clock_anchor` | run_id, boot_id, mono/boot/wall origins, mono source; first event of every run |
| `clock_step` | wall before/after, direction, at `mono_us` |
| `resume` | prev run_id, `wall_gap_ms`, `active_gap_ms?`, `suspend_ms?`, `offline_ms?`, idle class, detector |
| `request` | attempt, `request_hash` (ordered prompt blocks), `queue_ms`, `ttft_ms`, `stream_ms`, retries, abort reason |
| `prompt_block` | index, kind (`system\|tools\|instructions\|memory\|skill\|history\|tool_result\|summary`), tokens + source, bytes, `cache_status` (`write\|read\|miss`), `prefix_hash`, ttl |
| `response` | in/out/reasoning tokens + source, finish reason, tool-call count, cache read/write tokens, served model identity (`served_model`), usage-semantics provenance (`usage_semantics`), cost `{usd, aud, rate_version}` |
| `assistant_message.reasoning` | W27 T4 first-class `{lines, tokens?, body[]}` (the W03′ raw stopgap is superseded; a v1 line with the raw field still replays) |
| `tool` | name, args digest, duration (monotonic-sourced), output bytes, output tokens estimate, ok/error class |
| `tool_progress` | call_id, marker (`started\|heartbeat\|tick\|stdout`), bytes out, elapsed_us |
| `estimate` | scope, subject, `declared_us?`, `lo_us?`, `hi_us?`, confidence, source (`model_declared\|heuristic`), model |
| `actual` | subject, `elapsed_us`, outcome, truncated, `wall_uncertain` |
| `stream_dispatch` / `stream_state` / `stream_result` / `stream_cancel` | W26 stream lifecycle (kind, parent, model, budget, session) |
| `digest` / `steer` / `model_switch` | coalesced child summary; mid-turn steering; priced model change |
| `compaction` | trigger, boundary id, tokens before/after, saved, `cache_break` |
| `outcome` | generic `Started`/`Finished` pair for components without a specific row; paired by subject (`telos-runtime trace coverage`) |
| `feedback` | source, subject, signal, attribution, split (`Evolve\|HeldOut\|Ood\|None`) |
| `guard_trip` / `plan_proposed` | rule, target, `grant_window?` (W27 T5: `Queue` is no longer the only source) |
| `edit` / `eval` | Evolver round, variant, S/C, delta, verdict, receipt id (cross-link to `RECEIPTS.md`) |

## 2. What we compute

### Cost
- Per session, day, project, model, provider; USD and AUD (rate source + timestamp recorded).
- Cost per solved task; cost per accepted Evolver edit; cost per tool call; cost per 1k useful
  output tokens.
- **Cache economics:** cache-write premium vs cache-read savings, turns-to-amortize per prefix,
  cache ROI per session; the number is meaningless without both sides and MUST NOT be shown
  as "savings" alone.
- **Token efficiency:** useful tokens (final answers + necessary tool I/O) vs overhead
  (system, tools, instructions, memory, history re-sends); overhead ratio per turn.

### Cache (the part the field skips)
- **Prefix stability:** shared prefix length between consecutive requests; every cache break
  is an event with a cause (`tools_reordered`, `system_changed`, `instructions_changed`,
  `compaction`, `model_switch`) and a price (what the prompt would have cost with the prefix
  preserved at current rates — labelled counterfactual).
- Hit rate by block kind; TTL expiry waste; write amplification from compaction.
- "Burned by avoidable breaks": sum of priced breaks whose cause was an Intent-side change
  rather than a real content change.

### Prompt composition
- Stacked token attribution by section per turn; growth curve; compaction savings vs a
  no-compaction baseline (counterfactual, labelled).
- Top-N tool outputs by tokens; top files/commands by tokens; AGENTS.md/memory share.
- Bloat alerts (SHOULD): tool output > 40% of window, history > N turns since compaction,
  instructions > X tokens.

### Reliability
- TTFT p50/p95, stream rate, retry classes, failure taxonomy, quota events, fallback routes,
  tool error classes — per provider and model, so routing is evidence-based.

### Evolver unit economics
- S/C trajectory with floor and band shaded; delta per round; acceptance rate; novelty; prune
  churn; **cost per accepted edit**; held-out readout; wall time per round. This is the
  number that says whether self-improvement is worth its tokens.

### Session
- Turns, tools, errors, idle vs active wall time, tokens per turn distribution, context
  growth. No vanity metrics (MUST NOT show lines-of-code or raw message counts without a
  decision they inform).

## 2.5 Exact mechanisms (Intent's implementation, specified)

### Prefix hashing and cache attribution
- The prompt is an ordered `Vec<Block>`; `block_id = sha256(kind || 0x1f || canonical_bytes)`.
  Canonical serialization MUST NOT include timestamps, map iteration order, or pointer
  addresses; a shuffle of equivalent content MUST produce the same id (control).
- `prefix_hash(i) = sha256(block_id[0] || … || block_id[i])`. Shared prefix length `L(prev,
  cur)` = the first index whose `block_id` differs. Per-block `cache_status`:
  `read` for `i < L` when the provider reports cache-read tokens for that span, `write` on
  first sight, `miss` otherwise (so a break shows as a `write` where a `read` was expected).
- **Break cause classifier** (priority order): `model_switch` (provider/model id changed) →
  `tools_changed` (tools block id) → `system_changed` → `instructions_changed`
  (AGENTS.md/memory sources) → `compaction` (history replaced by a summary block) →
  `content_appended` (only the tail grew; explicitly *not* a break). Each cause carries the
  price below.
- **Causes MUST be derived, not declared**: a `PrefixShape` compare
  (`system_hash`, `tools_hash`, session-context digest, rewrite version) over the
  projection difference MUST produce the cause; a mutation path that forgets to declare a
  rewrite MUST still be detectable. The compare uses the **frozen prefix hash** — the
  tail-invariant hash over the stable-first blocks (`system`/`tools`/`instructions`/`memory`/
  `skill`/`summary`), excluding the append-only `history`/`tool_result` tail — so a tail
  append yields `content_appended`, never a break. The full ordered-block hash stays the
  snapshot's cache identity and MUST NOT be the classifier input. Free-text "reason" strings
  MUST NOT be the source of a cause.
- **`lineage_key`**: model reference + session/parent identity fold into a stable lineage key
  used to key projections and affinity headers. It MUST NOT be sent as a vendor
  `prompt_cache_key`, and it MUST exclude message counts, timestamps and projection hashes.
- **Vendor capability table**: explicit-breakpoint vendors (Anthropic-style `cache_control`),
  automatic-prefix vendors (DeepSeek et al.), stateful-continuation vendors
  (`previous_response_id` + digest guard), and opt-in session-cache headers MUST be one
  capability table, not branches in the loop; cache semantics derive from it. The capability table
  MUST declare, per provider and SDK, whether reported input tokens are cache-**inclusive** or
  cache-**exclusive**:
  - Anthropic-style: `input_tokens` is exclusive of cache (uncached prompt tokens only; total
    prompt = `input_tokens` + `cache_read_input_tokens` + `cache_creation_input_tokens`).
  - LangChain / deepagents: `usage_metadata` reported input tokens are cache-inclusive (already
    subsuming cached read and write tokens).
  - openai-codex: input tokens are cache-inclusive under a differently named key (`prompt_tokens`
    subsumes `prompt_tokens_details.cached_tokens`).
  The composition-sum fixture (`ctrl-w06-c-g5-cache-inclusive`) MUST NOT double count: a turn with
  1000 inclusive input, 900 cache read, 50 cache write MUST evaluate to 1000 total prompt tokens
  (50 uncached, 900 read, 50 write), never 1950. Unrecorded usage is `cost_unknown = true` (a
  pessimistic lower bound per `docs/EVOLVER.md` D2), never zero. Where billing is observable,
  reconcile ledger spend against billed spend and record the residual; otherwise the receipt labels
  the cost ratio `observed usage; billed ordering unresolved`.
- **Cache guard** (wave acceptance): a mock provider MUST compare shared-prefix bytes between
  consecutive requests and fail below the pre-registered tail-average hit rate; shuffling tool
  order MUST redden it (`ROADMAP.md` W20).
- **Priced break** (counterfactual, labelled): `break_cost = cost_write(changed_suffix) −
  cost_read(changed_suffix) at the previous rate_version`. `turns_to_amortize =
  cache_write_premium / per_turn_cache_read_saving`.

### Cost engine
- Rates are versioned JSON: `rates/<provider>/<model>.json` with `version`, `currency`,
  `input`, `output`, `reasoning`, `cache_read`, `cache_write`, `tiers[]`, `effective_from`.
- Money MUST be computed in **micro-USD integers** (`i64`), never f64; formatting happens only
  at the edge. Every response event and every receipt stores `rate_version`.
- Cost is a pure function `cost(tokens, rate_version)` and MUST be recomputable from raw
  events; a missing `rate_version` MUST refuse rather than approximate.
- Display currencies (AUD) record their conversion source and timestamp; the base is USD.
- `cost_per_accepted_edit = (eval jobs + proposal costs of the round) / accepted_count`.

### Stats store
- Raw JSONL per session; derived `stats.db` (SQLite, typed columns — no JSON in hot queries):
  `sessions`, `requests(session, turn, attempt, request_hash, queue_ms, ttft_ms, stream_ms)`,
  `blocks(request, idx, kind, tokens, source, bytes, cache_status, prefix_hash)`,
  `responses(request, in, out, reasoning, cache_read, cache_write, cost_micro_usd,
  rate_version, source, cost_disagrees)`, `tools`, `compactions`,
  `breaks(request, cause, shared_prefix_len, changed_suffix_tokens, cost_micro_usd,
  rate_version, provenance)`, `econ_rounds`, `receipts`.
- `telos-runtime stats rebuild` MUST be deterministic: two rebuilds from the same raw events are
  byte-identical; wall-clock and map iteration order MUST NOT enter aggregate keys.
- Queries: `telos-runtime stats {cost|cache|prompt|evolver|duration|calibrate} [--by day,model,session]
  [--json]`.
- TUI: `ECONOMICS` rail (cost/turn, cache %, TTFT); diagnostics overlay (stacked composition,
  break list with causes and prices); the glyph curve (W13) for the Evolver.

### Time and duration accounting
- Two typed tables join `stats.db`; both MUST be rebuildable from raw events:
  `durations(subject_kind, subject_key, model, outcome_class, n, sum_us, sumsq_us2, last_us,
  last_seq)` and `estimates(scope, subject_id, model, declared_us, lo_us, hi_us, confidence,
  declared_at_seq, actual_us, actual_source, wall_uncertain)`.
- Aggregate keys MUST NOT contain wall clock or map iteration order; the rebuild determinism
  control extends to these tables.
- Calibration is scored on log-ratio `ln(actual/predicted)`; `typical_factor =
  exp(mean_abs_log_err)`; interval estimates report empirical coverage. Only monotonic/boot
  intervals are scored; `wall_uncertain` intervals MUST form a separate stratum and MUST NOT
  mix. A missing estimate MUST NOT contribute n or error (unknown ≠ zero).
- Display: `telos-runtime stats duration [--by model,tool,task]`, `telos-runtime stats calibrate [--by
  model,scope]`; the TUI shows durations in winbars and the turn fence (W24).

## 3. Storage and interfaces

- Raw: `sessions/<id>/events.jsonl`, append-only, schema-versioned, never rewritten.
- Derived: SQLite `stats.db` with typed columns (no JSON in hot queries), rebuilt from raw;
  rebuild MUST be deterministic (byte-identical aggregates).
- CLI: `telos-runtime stats [--json] [session|day|model|cost|cache|prompt|evolver]`.
- TUI: an `ECONOMICS` rail (live cost, cache %, TTFT), a diagnostics overlay (stacked prompt
  composition, break list, cost breakdown), and the glyph improvement curve (W13).
- Receipts cross-link: each round receipt references its eval job and session ids.

## 4. Controls (falsifiable, W20)

| Control | Must fail when |
|---|---|
| hand-computed cost fixture (recorded session, rate table pinned) | rate table is perturbed |
| composition-sum property: Σ block tokens = request tokens | a block is dropped or double-counted |
| provenance: provider that reports no usage ⇒ `estimated` labels | a value is labelled `provider_reported` |
| cache counterfactual: replay with prefix preserved changes the savings number | cache accounting is disabled |
| cache-break pricing: a tools-reorder fixture shows a priced break with cause | cause detection is removed |
| rebuild determinism: two rebuilds byte-identical | any aggregation uses wall clock or map iteration order |
| canonical prefix hash: equivalent content shuffled ⇒ same block ids | serialization leaks order or map iteration |
| micro-USD rounding fixtures (0.1+0.2 class) | any money path uses f64 |
| rate version: absent or unknown version on a response | a cost is approximated instead of refused |
| clock discipline: `FakeClock` steps wall mid-tool; durations and `tool.duration` unchanged except the emitted `clock_step` | any duration path differences wall time |
| suspend distinction: fixture with wall gap 4h / active gap 12m | the marker claims 4h active or drops the suspend clause |
| calibration unknown ≠ zero: seeded estimator that never declares | a missing estimate scores as zero error |
| marker append-only: adding a time marker leaves `prefix_hash(i)` bit-identical | a marker enters the frozen prefix |
| cache guard: mock provider measures byte-identical shared prefixes against the tail-average bound | tool order is shuffled or prefix bytes drift |
| derived causes: `PrefixShape` compare over the projection difference | a mutation path forgets to declare a rewrite |
| stream digest coalescing: 100 child events in 1 s ⇒ one digest | each child event injects a line |
| loop pairing: drop one `Finished` | `telos-runtime trace coverage` shows the gap |
| cache-inclusive fixture (`ctrl-w06-c-g5-cache-inclusive`): 1000 inclusive, 900 read, 50 write | inclusive input is double-counted against cache tokens (double count reddens) |
| unrecorded usage labelled unresolved: missing usage record | treated as zero cost instead of `cost_unknown` / unresolved (a zero label reddens) |
| served-model drift (`ctrl-w06-c-g4-served-model-drift`): unpinned route or mismatched snapshot | score produced without gate refusal (score refused; removing the gate reddens) |

## 5. Non-goals (MUST NOT)

- Remote telemetry MUST NOT exist. Local-first; anything exported MUST be explicit and
  manifest-listed.
- Derived tables MUST NOT contain PII by default (digests, not contents; paths only on
  explicit opt-in).
- Estimates MUST NOT exist without a pinned tokenizer version; "approx" costs MUST NOT ship.

### 5.1 Pinned tokenizer (W20b, decided 2026-09-25)

**Decision.** Per-block prompt counts are estimated with **`tiktoken-rs` 0.12.0**, encoding
**`cl100k_base`**, pinned with `tiktoken-rs = "=0.12.0"` in `telos-agent/Cargo.toml`. The
crate is pure Rust and embeds every encoding at compile time (`include_str!` of
`assets/*.tiktoken`), so a **run never fetches** an encoding: the pin is build-time only. Every
estimated count is labelled `estimated (tokenizer cl100k_base @ 0.12.0)` and carries the wire tag
`cl100k_base@0.12.0`; the read side's `estimated`/`provider_reported` meanings are unchanged.

**Trade-off.** `cl100k_base` is not the vendor tokenizer for DeepSeek, Gemini or Xiaomi, so a
per-block number is an *estimate*: it is labelled `estimated` and MUST NOT be presented as a
provider total. Where a provider reports a total, that number is preferred and labelled
`provider_reported` (`response` in/out/reasoning/cache buckets). The documented alternative —
per-block counts **unknown** (never zero), provider totals only — was rejected because the
composition-sum property (§0 "Disjoint sums") and per-section attribution are W20 deliverables;
a pinned estimate keeps them auditable. The estimate version is part of the value: two runs whose
counts do not share the pinned version MUST NOT be summed (the W20b control seeds exactly that).


## 6. vs the field — exact comparison

Evidence for every cell is in `docs/study/*-usage.md` (extracted with file:line from the local
trees). Abbreviations: **cx** codex, **oc** opencode v2, **omp** oh-my-pi, **cc** claude-code
(unofficial mirror), **he** hermes, **ow** openclaw.

| Capability | cx | oc | omp | cc | he | ow | Intent |
|---|---|---|---|---|---|---|---|
| Usage model | `TokenUsage` incl. cached/cache-write (`protocol.rs:2238`) | `tokens()` buckets (`usage.ts:8`) | `Usage` + cttl 5m/1h (`catalog/types.ts:143`) | `BetaUsage` per delta (`claude.ts:2246`) | `CanonicalUsage` (`usage_pricing.py:65`) | `Usage` 4 cost components (`llm-core/types.ts:315`) | response + per-block events (`DIAGNOSTICS §1`) |
| Cost engine | none locally; backend poll, OTLP-only, default-off | `calculateCost` f64 + tiers (`usage.ts:21`) | `calculateUsageCost`, 1h=2x (`models.ts:138,176`) | `tokensToUSDCost`; **1h billed flat** (`modelCost.ts:131`) | `estimate_usage_cost`, actual/estimated/included (`usage_pricing.py:635`) | bucket pricing + tiers (`usage-cost.ts:71`) | **micro-USD integers, versioned rates** |
| Price versioning | none | snapshot, no version stamp (`models-dev.ts:16`) | frozen at record time | none | static snapshots + models.dev | USD assumed | **`rate_version` REQUIRED; receipt stores it** |
| Persistence | rollout `TokenUsageRecord` | `session_v2` aggregates, **never decremented on revert/fork** (`projector.ts:58,165`) | JSONL + idempotent stats DB (`db.ts:760`) | project config; tokens saved, **not restored** (`cost-tracker.ts:143`) | `session_model_usage` PK | rebuildable rollups + lock (`session-cost-usage-cache.sqlite.ts:24`) | raw JSONL → typed `stats.db`, deterministic rebuild |
| Per-block attribution | absent | absent | absent | absent | absent (per model/route/task) | absent (tool counts only) | **required** |
| Cache key / prefix | `prompt_cache_key` session/parent (`client.rs:585`) | positional breakpoints, cap 4 (`cache-policy.ts:17`) | StablePrefix per-tool, 32-bit hash + append-only (`append-only-context.ts:39,476`) | message-level marker + sys-prefix split (`claude.ts:3063,3213`) | 4 breakpoints + declared boundary (`prompt_caching.py:84`) | prefix/suffix digests + 8-code taxonomy (`prompt-cache-observability.ts:14`) | **sha256 block ids + `prefix_hash` + shared-prefix length** |
| Break detection | absent | TUI heuristic `cacheReuseDrop` (`rows.ts:336`) | absent (by construction) | **yes, log-only** (`promptCacheBreakDetection.ts:469,590`) | free-text log (`turn_usage.py:190`) | heuristic + 8 codes | classifier with priority cause |
| Break pricing ($) | absent | absent | absent | absent | absent | absent (codes only) | **priced counterfactual** |
| TTL accounting | absent | hint pass-through | cttl tracked | eligibility only | 5m/1h | retention policy | TTL per block + amortization |
| Counterfactuals | absent | absent | partial `cacheSavings` (`db.ts:842`) | absent | absent | absent | **labelled only** |
| Recompute from raw | partial (totals replay) | **absent** (stale aggregates) | yes (JSONL→DB) | `costUSD: 0` in stats (`utils/stats.ts:294`) | no (`raw_usage` dropped) | rollups yes, no checksum | **MUST, byte-identical** |
| Currency | USD | USD (`money.ts:6`) | USD | USD | USD | unit field, no FX | USD base + AUD with source/time |
| Per-section composition | absent | absent | tokens only (`session-stats.ts:304`) | absent | bytes/estimates (`prompt_size.py:233`) | digest only | **tokens + cost per section** |
| Evolver unit economics | absent | absent | absent | absent | absent | absent | **cost per accepted edit + receipts** |
| Surfaces | TUI status, exec JSON | stats CLI/API/TUI | stats CLI/HTTP | `/cost`, SDK frame | usage/insights/dashboard | usage page/export | stats CLI + economics rail + overlay |

Where Intent is strictly beyond all six: priced cache breaks with a cause, per-block
attribution, per-section cost, deterministic recompute-from-raw, versioned rates with refusal
on absence, micro-USD arithmetic, and Evolver unit economics tied to receipts. Where the field
is genuinely strong and we borrow: codex's exact-response `TokenUsageRecord` and replay test;
omp's append-only prefix with a bench; openclaw's rebuildable rollups + break taxonomy;
hermes's `actual|estimated|included` provenance labels.

## 7. Resource and budget admission (owner contract, frozen)

Status: the owner's direction, frozen here. Waves W36–W40 (`docs/ROADMAP.md` E8). It extends §0
and §2.5 rather than replacing them: money stays micro-USD integers under a versioned rate table,
every field carries §0.3 provenance, and a forecast is an `estimate`-labelled value under §1,
never permission.

### 7.1 The principle

The AI proposes priorities and execution choices; Rust enforces the limits. A forecast MUST NOT
become permission to exceed the budget (control: two supervisors compete for the last affordable
allowance and exactly one reservation succeeds, §7.9).

Two substrates already exist and are extended, not replaced: the versioned rate tables in
`telos-core/src/stats/rates.rs` (`RateTable`, `RateRegistry`, integer micro-USD cost), and
the durable fleet reservations in `telos-runtime/src/fleet.rs` — the per-workstream
scratch reservation, its collector and its settlement in
`telos-runtime/src/fleet/scratch.rs`, and the lease the launch path reserves under
`flock` in `telos-runtime/src/fleet/tick.rs:31-38` (a refused launch keeps no lease).

### 7.2 Three shared views, one admission path

| view | fields |
|---|---|
| Host | available memory, effective CPU capacity, memory/IO pressure, disk and tmpfs bytes and inodes, known build-lock holders |
| Work | ready tasks, dependencies, leases, running processes, resource reservations, completed receipts |
| Economics | settled spend, outstanding reservations, credits/quotas, versioned prices, historical outcomes, forecasts |

One typed snapshot set serves the agent tool, the TUI and the supervisor, so one number cannot
differ per surface. Every field carries provenance (§0.3), its sampling time, and a completeness
class. A field the probe could not read stays `Unknown`; it MUST NOT be displayed as zero and MUST
NOT be averaged as zero (control: an unreadable field rendered as 0 reddens).

### 7.3 Host probe

- Effective cgroup limits are reported next to host totals, never instead of them. The effective
  limit is the admission number; the host total is context.
- Memory and IO pressure are read from PSI (`/proc/pressure/memory`, `/proc/pressure/io` on
  Linux). Load average alone is too coarse to admit against.
- A process scan is an observation, not a reservation. A `/proc` snapshot cannot stop the process
  that appears after it, so build-lane ownership is the supervisor's durable record
  (`docs/SWARM.md` §8) and the probe reports only what it saw.
- The probe is read-only. Observation and the authority to reserve stay separate: the probe can
  report a busy host, only the reservation path can refuse a launch on it.

### 7.4 The monthly budget is an enforceable envelope

- Default **$100 USD per calendar month**. The timezone and what the window covers are recorded
  with the account, so a month boundary is an event with a receipt rather than a local assumption.
- Pacing is balanced across the window: the allowance drawn per period follows the remaining
  window, and a projected overspend warns before the spend.
- The limit MUST NOT auto-increase. Raising it is an operator action on the account.
- `spendable = monthly_limit − settled − outstanding_commitments − protected_reserve`, in
  micro-USD integers (§2.5).

**Outstanding commitments are load-bearing.** Fifty agents that each read the same remainder are
fifty agents that each spend it (control: one affordable allowance, two supervisors, one winner).

Reservation lifecycle:

1. A bounded task allowance is reserved atomically before the launch, with the fleet's discipline:
   reserve, then launch.
2. Every provider request allocates from that allowance before the request is sent.
3. Actuals settle after the request and the unused part is released.
4. A reservation survives crash, retry, cancellation and compaction. It is released by settlement
   or by an explicit operator release, never by silence.
5. Cancellation does not establish that a request was free. A cancelled turn keeps its
   outstanding commitment until usage reconciles.
6. Unknown usage keeps an unresolved commitment until it reconciles, under the §2.5 unresolved
   label and never zero.

One accounting authority per budget account, shared across sessions. Instance registry files exist
for discovery; a second file that could be spent from would be a second authority and MUST NOT
exist (control: two registry files naming one account cannot both settle).

### 7.5 Admission checks, then planning

Hard admission. Each of the six is a refusal with a named cause, never silence.

| check | refuses when |
|---|---|
| authorization | the task is not authorized for this profile |
| dependencies | an unsatisfied dependency or a held lease blocks the task |
| path and build lane | another live lease owns an owned path or the build lane |
| host capacity | effective memory, CPU, memory/IO pressure, disk or inode bytes is short |
| budget and quota | spendable is below the bounded allowance, or the provider quota is exhausted |
| price and request bound | the model has no versioned rate table, or the request has no enforceable output bound |

Economic planning runs only among admitted alternatives: which task, which model, how many agents,
escalate, batch or defer. Historical estimates are grouped by task class, model, context size and
conditions, and MUST include failures, retries, reviews and integration costs, not only the
accepted run. The metric is **cost per verified outcome**, reported with completion time and
reliability, not dollars per token. Forecasting starts empirical: an estimate with an uncertainty
interval, conservative when history is sparse. A more sophisticated planner is gated on a measured
improvement, not assumed.

### 7.6 Pacing

The envelope is flexible: unused money accumulates, and deadline work may borrow from it within the
monthly cap. Defaults, in the order they are applied:

1. Retain money for verification, integration and recovery.
2. Reduce speculative breadth before a required check.
3. Escalate when the completion cost or the deadline risk justifies it.
4. Defer low-value work.

A gate MUST NOT be silently weakened, credits MUST NOT be bought, and an unauthorized paid route
MUST NOT be selected to make a budget work.

Fifty agents is a capacity target, not a floor. Budget or host constraints may reduce the width.
The keep-alive invariant extends the fleet's `Silence is a defect`
(`telos-runtime/src/fleet/tick.rs:43`): eligible, **affordable** work with available resources
receives a bounded dispatch decision. A refusal with a cause is the decision; silence is not.

### 7.7 The enforcement gap

`TurnRequest` (`telos-agent/src/providers/mod.rs:564`) carries a model, messages and tools,
and one bound every construction names: `pub bound: RequestBound` (`:568`), an output-token and a
reasoning-token ceiling in `u64`, each of which is zero-is-a-refusal rather than "unbounded"
(`:414-430`). The gap W38 closed was that no output-spend bound reached the request boundary at all,
so supervisor admission alone gave no hard financial cap: one admitted turn could exceed its
allowance after the check had passed. A declared bound is not an enforced one, so
`BoundCapable::Enforceable` carries the financial-control label HARD and `Declined` carries ADVISORY
(`:553-554`) and §7.5 refuses a request whose output bound no adapter can enforce.

A reservation prices a cache miss conservatively and applies the pricing tier for the expected
request size (`telos-core/src/stats/rates.rs:91`). A forecast of cache savings is recorded
separately as a counterfactual (§2.5) and is never debited against the reservation.

External OpenCode workers carry the financial-control label **ADVISORY** until their billable
requests face equivalent enforcement. A reservation for such a worker records that label.

### 7.8 Slices, proof and trust boundary

| slice | wave | content |
|---|---|---|
| 1 | W36 | host snapshots |
| 2 | W37 | budget reservations |
| 3 | W38 | provider enforcement at the request boundary |
| 4 | W39 | admission integration: the one path over Host, Work and Economics |
| 5 | W40 | forecasting and surfaces |

The order is fixed; a slice that depends on an earlier one is not started before it. The decision
cores are small and pure, so they are extracted and refined through Charon/Aeneas/Lean and
registered in `proof/register.toml` (`docs/PROOF.md`). The trust boundary is named: `/proc` reads,
filesystem locking, provider billing and IO are tested, not proved. Forecast accuracy stays a
measurement under §0.3, never a proved property.

### 7.9 Controls

| control | must fail when |
|---|---|
| two supervisors, last affordable allowance (first economic control) | both reservations succeed, or neither does |
| reservation lifecycle under crash, retry, cancel and compaction | a reservation is lost, double-settled, or released by silence |
| unknown usage on a cancelled turn | the commitment is released as though the request were free |
| two registry files on one account | both can be spent from |
| host pressure: a saturated fixture above the bound | the pressure check is disabled and the fixture is admitted |
| host probe unreadable (`/proc/pressure` absent) | the field is admitted as zero instead of `Unknown` |
| cgroup limit below host total | the effective limit is ignored and the host total is used |
| request bound: a mock provider that ignores the output cap | a turn exceeds its allowance with no refusal |
| retry exhaustion under the bounded retry account | the loop retries past the bound |
| rate table re-versioned between reservation and settlement | the settlement re-prices at the new version, and the reservation's `rate_version` is not the one recorded (§0.5) |
| tier selection at the expected request size | the baseline rate is applied above the tier threshold |
| keep-alive: eligible, affordable work with free capacity | no bounded decision is recorded |

The host control is a saturation or unreadability fixture, never a zero-load fixture. Zero load is
a legitimate reading and is admitted; what reddens is a saturated or unreadable fixture passing
because its check is off.
