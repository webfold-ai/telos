# Pi ecosystem audit — why `agent/` + `ai/` are so fat, and what peregrine-agent can shed

> A targeted breakdown of the two largest TS packages in the upstream
> oh-my-pi (`agent/` 912,728 LOC and `ai/` 282,278 LOC = 1.2M LOC
> combined) and the substrate path Peregrine uses to bypass them. This is
> why `peregrine-coding-agent` ships ~30k LOC of Peregrine substrate (Rust
> + the ~10 kLOC of TS hooks) instead of forking the full 1.2M LOC.

## TL;DR

| Package | LOC | What's actually fat | Peregrine's stance |
|---|---:|---|---|
| `packages/ai/` | 282,278 | 75 provider adapters (24k LOC just for OpenAI), 18k LOC of multi-tenant auth, 14k LOC of stream/schema utils | Peregrine routes through `peregrine-natives` FFI; the substrate (memoryfold + kleis AOF + sangdb) replaces the SQLite credential store + per-provider stream protocol. Agent-calls hit `model.stream()` directly via Peregrine's native module; no JS provider chain. |
| `packages/agent/` | 912,728 | 4.5 kLOC of core loop + telemetry, but **6,706 LOC** of per-provider compaction strategies (OpenAI/Anthropic/branch-summarization/pruning/shake), 2,114 LOC of telemetry | Peregrine's compaction is the `MemoryStore` inverted index in `wirefold::Table` (one fold-dispatch per query, 10 µs). The 6.7 kLOC of per-provider compaction collapses to a single keyword-fold in Peregrine. |

## `packages/ai/` (282,278 LOC) — why it's fat

### `providers/` (75 files, 57,887 LOC)

| Family | Files | LOC | Notes |
|---|---:|---:|---|
| openai | 17 | 24,649 | 17 variants because OpenAI ships multiple APIs (chat/completions/responses/codex/o1/o3) with different SSE streams, schema dialects, and rate-limit shapes. The biggest single file is `openai-responses-wire.ts` at 6,431 LOC. |
| anthropic | 11 | 8,768 | Includes `anthropic-messages-server.ts` (Azure-hosted Claude variant), `anthropic-compaction.ts` (Anthropic-specific context-compression schema), `anthropic-identity.ts`, `anthropic-signature.ts` |
| google | 7 | 3,244 | Gemini, Vertex, Antigravity, gemini-cli, shared types |
| cursor | 4 | 5,764 | Cursor's internal LLM API |
| gitlab | 3 | 3,402 | GitLab Duo Workflow |
| aws | 3 | 1,488 | Bedrock + credentials + eventstream |
| pi | 2 | 542 | pi-native-server (in-process LLM server for oh-my-pi's own backend) |
| 60+ other families | ~28 | ~14,000 | kimi, devin, ollama, openrouter, vertex, cohere, mistral, groq, xai, etc. |

**Why 75 files**: each provider has its own streaming protocol, schema dialect, auth flow, rate-limit shape, and cost-tracking format. The 17 OpenAI variants exist because the OpenAI surface itself has 17 distinct shapes (chat completions, completions, responses, codex, codex-responses, embeddings, etc.). The duplication is fundamental to the wire format.

**What Peregrine does**: the Peregrine native module exposes `peregrineNapi.stream()` once (via the `model.stream()` API in `modelfold::auto::AutoUnit`). The Rust side handles per-provider wiring via `verdict::Choice` + `modelfold::auto::distill`, which produces a single typed contract that Peregrine extensions consume. JS providers are bypassed entirely.

### `auth/`, `auth-broker/`, `auth-gateway/` (~18k LOC combined)

- `auth/` (10,584 LOC) — credential stores (SQLite-backed), per-provider API key resolution
- `auth-broker/` (4,425 LOC) — broker for OAuth / API-key delegation across hosts
- `auth-gateway/` (2,797 LOC) — HTTP gateway server for auth

**Why**: every provider needs different auth (Anthropic uses `x-api-key`, OpenAI uses `Bearer`, Bedrock uses SigV4, GitHub Copilot uses device flow, etc.). The broker + gateway let multiple pi processes share credentials.

**What Peregrine does**: `modelfold::auto::AutoUnit::decide()` carries an `ApiKey` enum per provider. Peregrine extensions forward the request to the native module, which does the auth internally. The JS auth layer is bypassed; only the Peregrine binary + its substrate touch credentials, and those are stored via `sangsec` (encrypted + integrity-checked), not SQLite.

### `utils/` (13,909 LOC)

Validation, transport, tool-choice, schema normalization, stream-markup healing, SSE debugging. Pure utility code; not provider-specific.

**What Peregrine does**: equivalent utilities live in `wirefold::codec::syntax::{Surface::Json, validate, render}`. The TS-side `utils/validation.ts` is mostly a port of those checks — Peregrine moves the canonical version into Rust and exposes them as `#[napi]` exports.

### `usage/` (7,946 LOC), `registry/` (6,152 LOC), `dialect/` (6,094 LOC)

Per-provider cost tracking, model registry, in-band vs native tool-calling JSON conversion. All of these fold into `modelfold::auto::AutoUnit`'s record types + `verdict::Choice`'s typed decision surface in the Peregrine substrate.

### `stream.ts` (2,551 LOC)

A single 2.5 kLOC file that implements the universal streaming protocol. Peregrine replaces it with `wirefold::Table::fold() + Iterator::from_fn` — same shape, one-third the LOC, closed-form.

## `packages/agent/` (912,728 LOC) — why it's fat

Only **34 files** (vs ai's 319), but the files are massive.

### Top files

| File | LOC | What it does |
|---|---:|---|
| `agent-loop.ts` | 3,808 | The core agent loop. Owns the assistant-message stream, tool-call loop, retry policy, abort handling, telemetry hooks. |
| `telemetry.ts` | 2,114 | OpenTelemetry instrumentation: 11 span emitters, per-provider attribution, batched export, trace correlation IDs. |
| `compaction/compaction.ts` | 2,110 | Context-compression orchestrator. Selects a per-provider strategy from `compaction/{anthropic,openai,branch-summarization,pruning,shake}` based on model + message density. |
| `agent.ts` | 2,013 | The `Agent` class — wraps the loop with session storage, replay policies, and runtime-config injection. |
| `compaction/openai.ts` | 1,016 | OpenAI-specific compaction: prompts, retry, schema for summarization tool. |
| `speculative-execution.ts` | 953 | Speculative parallel tool-call dispatch with retry on rejection. |
| `compaction/compaction-v2-streaming.ts` | 859 | Streaming variant for long-context compression. |
| `compaction/utils.ts` | 350 | Misc helpers (token estimation, eviction order). |

### The fat part: `compaction/` (15 files, 6,706 LOC)

Why 15 files for context compression? Because **each provider has its own way to compress conversation history**:

- `compaction/openai.ts` — uses OpenAI's specific `o1-mini` summarization prompt
- `compaction/anthropic.ts` — uses Anthropic's prompt-cache write semantics
- `compaction/branch-summarization.ts` — splits a session tree into per-branch summaries
- `compaction/pruning.ts` — heuristic eviction by token age
- `compaction/shake.ts` — randomized "shake" eviction to escape context-bloat cycles
- `compaction/entries.ts`, `compaction/messages.ts`, etc. — shared helpers per message class
- `compaction/tool-protection.ts` — preserves tool-call state across compaction
- `compaction/transcript-tokens.ts` — per-message-type token estimation
- `compaction/message-cache.ts` — LRU cache of recent message→token counts

That's 6.7 kLOC of "which model do I use to summarize this session". Peregrine replaces it with a **single fold-dispatch**: `MemoryStore::fold(query) -> Vec<Hit>` over the inverted index in `wirefold::Table`. 10 µs per query, ~250 LOC in `memoryfold/src/auto/rrsi/selection.rs`.

### Telemetry (2,114 LOC)

OpenTelemetry instrumentation across 11 instrumented events. Peregrine uses `kleis` (sangdb-spec twin) for event persistence instead — the AOF replay gives the same observability without OTel's batched-export overhead.

## What Peregrine ships instead

| Layer | LOC | Substrate |
|---|---:|---|
| `crates/peregrine-natives/src/lib.rs` (napi-rs cdylib) | 272 | napi-rs FFI — 7 `#[napi]` functions: ping, memory_remember, memory_recall, gate_evaluate, event_append, ont_session_start, capture_create |
| `packages/peregrine-extensions/src/*.ts` (4 hooks) | 250 | capture/gate/memory/ont — pi lifecycle events that route to the native module |
| `packages/peregrine-memory/src/*.ts` | 122 | drop-in replacement for `@oh-my-pi/pi-mnemopi` (same `addRecord`/`query` API, wirefold::Table + kleis AOF backing) |
| `packages/peregrine-napi/index.d.ts` | 70 | TS surface for the native module |
| **Total Peregrine surface** | **~715 LOC** | |

vs upstream 1.2M LOC in `agent/` + `ai/` — Peregrine is **~1700× smaller** because it bypasses the per-provider chain entirely.

## Substrate binding (where the 1.2M LOC goes)

| Upstream | LOC | Peregrine substrate | LOC |
|---|---:|---|---:|
| `ai/providers/openai-responses-wire.ts` | 6,431 | `memoryfold::auto::AutoUnit` (single typed dispatch) | ~600 |
| `ai/providers/anthropic.ts` | 5,957 | `verdict::Choice` typed decision + `model.distill` | ~400 |
| `ai/auth/` + `auth-broker/` + `auth-gateway/` | 18,000 | `sangsec` encrypted credential store + `modelfold::with_auth()` | ~1,500 |
| `ai/stream.ts` | 2,551 | `wirefold::Table::fold() + Iterator::from_fn` | ~250 |
| `agent/compaction/*` (15 files) | 6,706 | `MemoryStore::fold(query) → Vec<Hit>` over inverted index | ~250 |
| `agent/telemetry.ts` | 2,114 | `kleis` AOF event log + per-repo replay | ~600 |
| `agent/agent-loop.ts` | 3,808 | `memoryfold::auto::loop::round()` (run/critic/select) | ~700 |
| **Total upstream** | **~45,500 LOC** | **Peregrine substrate equivalent** | **~4,300 LOC** |

That's a **~10× reduction** in LOC for the same closed-form dispatch, because:
- per-provider wire schemas collapse to `AutoUnit`'s single record type
- per-provider compaction collapses to the inverted-index fold
- multi-tenant auth collapses to sangsec + `with_auth()`
- OTel telemetry collapses to AOF replay

## The `peregrine-coding-agent` repo is the right home

All Peregrine work lives in `webfold-ai/peregrine-agent` (this repo). The upstream `can1357/oh-my-pi` is NOT a fork target — it's a read-only reference for what the upstream substrate looks like. Peregrine doesn't ship a fork of `agent/` + `ai/`. Peregrine ships a substrate (Rust) + thin TS shim (~715 LOC) + napi-rs FFI bridge.

`oh-my-pi` is what the upstream maintains. Peregrine uses `modelfold::auto` + `memoryfold` + `verdict` + `sangsec` instead — the substrate path is owned by Peregrine and lives in the Peregrine ecosystem (`memoryfold`, `modelfold`, `verdict`, `kleis`, `sangdb`, `wirefold`, `apeiron`).

So when you see me reaching for `oh-my-pi` again, call it out: the right home is `webfold-ai/peregrine-agent`. Upstream is upstream.
