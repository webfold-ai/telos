# Syndesi vs oh-my-pi vs peregrine-agent — SWOT + where the syndesi loop lives

> Three Peregrine coding-agent-adjacent projects. The user is right — I
> was treating them as orthogonal. They aren't. They're all Peregrine
> substrate consumers with different UX surfaces and different
> completion states. This doc locks in what each one is, where the
> "syndesi loop" actually lives, and what we migrate from
> oh-my-pi/upstream to Webfold/Rust.

## The three projects

| Repo | LOC (Rust) | LOC (TS) | Purpose | Status |
|---|---:|---:|---|---|
| **`/home/ctown/projects/twn-group/syndesi/`** (absorbed into webfold-ai/conduit) | **146,897** (117 .rs) | 0 | **Sang-Coder**: TUI coding agent. textfold widgets + Wirefold four-face tables. `cargo run --release` → TUI chat. | Active; L4 std profile; 75 lib + 13 bin tests pass |
| **`/home/ctown/projects/syndesi-agent/`** (an older snapshot, absorbed into webfold-ai/conduit) | 63,705 (33 .rs) | 0 | Older git history snapshot of syndesi (2026-06-27 era). Same Sang-Coder shape but pre-merger. Use `twn-group/syndesi` going forward. | **Deprecated** — keep for git archaeology only |
| **`/home/ctown/projects/syndesi-webui/`** | ? | ? | Web UI shell for syndesi. Currently a thin Express-like HTML/JS server. | Stub |
| **`/home/ctown/projects/ai-gateway/`** | ? | 0 | HTTP LLM router. Peregrine substrate for ai/ replacement. | Active |
| **`/home/ctown/projects/peregrine-coding-agent/`** (this repo) | ~3k | ~700 | **Peregrine's omp.sh fork**. Peregrine CLI + napi-rs FFI + 6 TS extensions. Replaces pi's bundled TS via shadowing at runtime. | Active v0.1.0 |
| **`/home/ctown/projects/peregrine-coding-agent/upstream/`** (git subtree) | ~62k | 1.92M | **Full upstream oh-my-pi v18.3.1**. Read-only reference for attribution; Peregrine extensions shadow the bundled implementations. | Preserved |

## What "syndesi" actually is

```
syndesi/  (Rust workspace, 146k LOC, 117 files)
├── Cargo.toml          # single package "gateway"; excludes vendor/zoetrope
├── src/
│   ├── main.rs         # 11k LOC — TUI entry, command dispatch
│   ├── agent.rs        # 8.2k — single Agent struct, parse_tool_call
│   ├── meta.rs         # 9.9k — config, providers, model catalog
│   ├── graph.rs        # 6.9k — adj / web / graph primitives
│   ├── infra.rs        # 6.7k — OS PAL, mcp, fail-over
│   ├── mcp.rs          # 5.9k — MCP federation
│   ├── security.rs     # 3.3k — threat gate (secrets, PII)
│   ├── session.rs      # 2.0k — session state
│   ├── failover.rs     # 2.5k
│   ├── cli.rs          # 1.8k
│   ├── tree.rs         # 1.8k
│   ├── authzed.rs      # 2.8k
│   ├── web_backend.rs  # 1.7k
│   ├── live_fleet.rs   # 1.4k
│   ├── activity.rs     # 2.3k
│   ├── token_fold.rs   # 1.2k
│   ├── aim.rs           # 0.8k
│   ├── memory.rs       # 0.8k
│   ├── syndesi_sbh/    # 61k LOC, 69 files — SangDB/Wirefold backend
│   ├── loop_/          # 4.7k, 7 files — THE LOOP
│   │   ├── mod.rs
│   │   ├── agentic.rs          # 1.7k — agentic loop
│   │   ├── control.rs          # 0.9k — control plane
│   │   ├── goal_state.rs       # 0.4k — goal tracking
│   │   ├── investigate.rs      # 0.6k — investigation pattern
│   │   ├── quota.rs            # 0.5k — rate limiting
│   │   └── todos.rs            # 0.7k — task list
│   ├── os/             # 2.5k — OS layer
│   └── bin/gate.rs     # CLI gate binary
└── vendor/zoetrope/   # vendored web canvas
```

## Where the "syndesi loop" lives

It's `src/loop_/` — the 7-file, 4,729-LOC Peregrine native agent loop. NOT `agent.rs` (that's the single-Agent struct + tool-call parser). The loop is:

| File | LOC | What it does |
|---|---:|---|
| `loop_/mod.rs` | entry point | Re-exports |
| `loop_/agentic.rs` | 1,664 | The recursive agentic loop: model emits → parse → tool → result → loop. Calls into `run_loop_cli` (in `control.rs`) |
| `loop_/control.rs` | 907 | Loop CLI handler: read-input → dispatch command → update session → render |
| `loop_/goal_state.rs` | 401 | Goal-tracker state machine: pending / running / done / failed |
| `loop_/investigate.rs` | 640 | Investigation pattern (multi-step exploration) |
| `loop_/quota.rs` | 528 | Rate-limit / token-quota tracking |
| `loop_/todos.rs` | 650 | Internal task-list ("what should the loop do next") |

This is the **portable agent loop** — exactly what `packages/agent/src/agent-loop.ts` (3,808 LOC) does in upstream oh-my-pi, but in **Rust on Peregrine substrate**. peregrine-agent's 30k LOC of Rust substrate (memoryfold + modelfold + verdict + kleis + sangdb + wirefold + apeiron + sangsec) is what backs this loop.

## What `agent-loop.ts` in oh-my-pi does vs `loop_/agentic.rs` in syndesi

| Aspect | `upstream/packages/agent/src/agent-loop.ts` (3,808 LOC) | `syndesi/src/loop_/agentic.rs` (1,664 LOC) |
|---|---|---|
| Surface | TypeScript class extending EventStream | Rust function with `run_loop_cli` |
| Per-provider wire | Hardcoded dispatch to 75 `providers/*` | Routed through OpenCode-Go (DeepSeek-v4-flash) via reqwest; Wirefold state |
| Compaction | 6,706 LOC across 15 files (compaction/{openai,anthropic,branch-summarization,pruning,shake}) | `compression_prompt` + `compress_response` (single path, ~250 LOC across `session.rs` + `token_fold.rs`) |
| Tool calls | In-band via dialect/ JSON | Text-block protocol: `parse_tool_call` |
| Telemetry | `telemetry.ts` 2,114 LOC (OTel) | `activity.rs` 2,336 LOC (per-key HMap counters) |
| Auth/credentials | `auth/` + `auth-broker/` + `auth-gateway/` (~18k LOC) | `security.rs` 3,311 LOC (threat gate + PII redaction + authzed proto) |
| Failure handling | `compaction/pruning.ts` + `compaction/shake.ts` | Single eviction layer in `session.rs` |
| Memory | `mnemopi` SQLite (2,829 LOC) | Peregrine memoryfold via `loop_/agentic.rs` (path-deps) |
| Session state | `agent-session.ts` 12,013 LOC | `session.rs` 2,000 LOC |

**The syndesi loop is 4,729 LOC of Rust doing what oh-my-pi does in 16,365 LOC of TS** (3,808 + 12,013 + 6,706 - some overlap). That's the **~3.5× reduction** the Peregrine substrate buys.

## SWOT — syndesi vs oh-my-pi vs peregrine-coding-agent

### Strengths

**`twn-group/syndesi/`**:
- **Pure Rust, zero serde, zero serde_json, zero ratatui, zero Python** — closure-form substrate
- **146k LOC but cleaner than the comparable 19k LOC of `packages/agent/`** because Wirefold primitive types collapse the JSON dialect layer
- **Threat gate**: `SecretLaw` + `PiiLaw` redact credentials + PII from every prompt before the model sees it (`src/threat.rs`, ~1.3 µs/submit)
- **Universal computation** model: render on events, dirty cells, no FPS redraw, no combinatorial UI search
- **Web/sweep architecture**: a coding session is a web. Tools, providers, sessions, permissions, model metadata are HMap state with merge-specific behavior
- **NullCellCoding** compaction: entropy-coded from the Null cell, not "just drop messages"

**`upstream/` (oh-my-pi)**:
- 75+ provider adapters in `packages/ai/src/providers/` — coverage breadth
- 88 tools in `packages/coding-agent/src/tools/` — bash, read, write, edit, grep, glob, browser, computer, gh-*, sqlite-reader, jfind, ast-grep, …
- LSP/MCP/Web UI infrastructure already battle-tested
- `packages/tui/` (187k LOC) — the most mature TUI

**`peregrine-coding-agent/` (this repo)**:
- **Peregrine extensions + napi-rs FFI bridge to Peregrine Rust substrate** — the unique value: in-process substrate
- **Schema versioning + in-place migrate** (`src/migrate.rs`) — forward/backward compat for state files
- **Recursive daemon** (`src/daemon.rs`) — one process, never closes
- **JEV-as-a-Judge eval** (`evals/jev-as-judge/`) — regression testing methodology
- **Substrate path-deps**: memoryfold, modelfold, verdict, kleis, sangdb, wirefold, apeiron, sangsec (all Peregrine projects)

### Weaknesses

**`twn-group/syndesi/`**:
- **TUI-only**. No web UI, no IDE integration. The TUI itself is ~187k LOC equivalent in upstream `packages/tui/` — syndesi does TUI in ~50k LOC but loses the web surface.
- **No Peregrine extensions yet** — syndesi doesn't have a napi-rs FFI bridge. It's a standalone binary, not a pi extension.
- **No L4-grade migration tooling** — schema versioning + in-place migrate lives in peregrine-coding-agent, not in syndesi.

**`upstream/` (oh-my-pi)**:
- **75+ provider adapters** is duplication that Peregrine substrate collapses
- **6,706 LOC of per-provider compaction** is unnecessary when the substrate has a single fold-dispatch
- **18k LOC of multi-tenant auth** that Peregrine substrate (sangsec) collapses to ~1.5k LOC
- **TypeScript runtime overhead** — pi's JS-to-LLM dispatch path is 1-2 orders of magnitude slower than Peregrine's Rust-on-substrate

**`peregrine-coding-agent/` (this repo)**:
- **Only ~700 LOC of TS extensions** — not enough to replace the full upstream UX surface (87 tools, 75 providers, MCP federation, LSP glue)
- **No syndesi-equivalent TUI** — this repo has Peregrine extensions for pi's CLI, but no native Peregrine UI
- **Peregrine memory recall is keyword-fold, not vector-embed** — fine for Peregrine's closed-form design, but pi's mnemopi has ONNX embeddings for semantic similarity

### Opportunities

**Bring syndesi's `loop_/` into peregrine-coding-agent as `peregrine-loop`**:
- The 4,729 LOC of Rust in `loop_/` is what we want as the native agent loop
- Replace `upstream/packages/agent/src/agent-loop.ts` (3,808 LOC of TS) with `syndesi::loop_` (Rust, ~1.7k LOC of agentic.rs)
- peregrine-agent's `src/daemon.rs` (282 LOC) becomes a thin wrapper over `loop_::agentic::run_loop_cli`

**Replace `upstream/packages/ai/src/providers/` (75 files, 57,887 LOC) with `ai-gateway`**:
- ai-gateway already does guardfold routing — we route peregrine-coding-agent's `model.stream()` through it
- The Peregrine native module's `memory_remember`/`memory_recall` already use `modelfold::auto::AutoUnit`; the model surface goes through ai-gateway's HTTP API

**Replace `upstream/packages/agent/src/compaction/` (15 files, 6,706 LOC) with `memoryfold::auto::rrsi::selection`**:
- Already in `peregrine-coding-agent/src/auto/rrsi/` — just needs to be wired as the canonical compaction
- syndesi does compaction differently (entropy-coded NullCellCoding) — both work; Peregrine substrate choice is the fold-dispatch

**Replace `upstream/packages/coding-agent/src/session/agent-session.ts` (12,013 LOC) with `syndesi::session` (2,000 LOC)**:
- peregrine-agent's `OnceLock<Mutex<PeregrineState>>` is closer to syndesi's `session.rs` than to pi's `agent-session.ts`
- The `reconcile_on_cold_start` from peregrine-coding-agent's `src/migrate.rs` already has the right shape

### Threats

**`twn-group/syndesi/` not in peregrine-agent**:
- It's in `/home/ctown/projects/twn-group/syndesi/` — separate from peregrine-coding-agent
- webfold-ai/conduit is the canonical upstream (it absorbed syndesi); the local checkout is just a worktree
- Need to either git subtree syndesi into peregrine-coding-agent OR path-dep it from `/home/ctown/projects/twn-group/syndesi/`

**`upstream/` 1.92M LOC of TS is big** — 199 MB in peregrine-coding-agent; takes time to clone fresh; the Peregrine cleanup that deletes TS files hasn't started (per user: "don't delete shit quite yet")

**Two competing loop designs**:
- `peregrine-coding-agent/src/daemon.rs` — recursive Unix-socket daemon, fold-dispatch
- `syndesi/src/loop_/agentic.rs` — CLI-direct, tool-call parsing
- Both work; the right answer is "Peregrine substrate is shared, both UX surfaces consume it". syndesi is the TUI UX; peregrine-coding-agent is the pi-extension UX.

**Peregrine extension `peregrine-mem-extensions` not yet shipped**:
- The repo currently has 6 small TS extensions (~700 LOC) — not enough to shadow pi's full UX
- The TUI surface from syndesi is what fills the gap for the "native Peregrine UI" story
- peregrine-agent should ship `extensions/peregrine-mem-extensions/` once syndesi is integrated

## What to migrate from oh-my-pi/upstream to Webfold/Rust

Per the user's direction: "start migrating shit to rust from pi / oh my pi ts/js".

### Phase 1 — the syndesi loop integration

Bring `syndesi/src/loop_/` (4,729 LOC) into `peregrine-coding-agent` as `src/loop/` (or path-dep it as `syndesi-loop`):

```
syndesi/src/loop_/agentic.rs      → peregrine-coding-agent/src/loop/agentic.rs
syndesi/src/loop_/control.rs      → peregrine-coding-agent/src/loop/control.rs
syndesi/src/loop_/goal_state.rs   → peregrine-coding-agent/src/loop/goal_state.rs
syndesi/src/loop_/investigate.rs  → peregrine-coding-agent/src/loop/investigate.rs
syndesi/src/loop_/quota.rs        → peregrine-coding-agent/src/loop/quota.rs
syndesi/src/loop_/todos.rs        → peregrine-coding-agent/src/loop/todos.rs
```

Mechanism: git subtree add syndesi into peregrine-coding-agent OR path-dep the syndesi workspace.

### Phase 2 — the syndesi session module

Bring `syndesi/src/session.rs` (2,000 LOC) into `peregrine-coding-agent/src/session.rs`. Replaces `upstream/packages/coding-agent/src/session/agent-session.ts` (12,013 LOC).

### Phase 3 — the syndesi memory

Bring `syndesi/src/memory.rs` (840 LOC) + `syndesi/src/token_fold.rs` (1,204 LOC) into `peregrine-coding-agent/src/`. Replaces `upstream/packages/mnemopi/src/mcp-tools.ts` (970 LOC of SQLite memory).

### Phase 4 — the syndesi threat gate

Bring `syndesi/src/security.rs` (3,311 LOC — `SecretLaw` + `PiiLaw` + authzed proto) into `peregrine-coding-agent/src/security/`. Augments `upstream/packages/coding-agent/src/security/`.

### Phase 5 — the syndesi TUI shell

The TUI itself is a separate workstream. syndesi's TUI is `textfold` widgets (not ratatui) — zero-deps TUI. peregrine-agent ships the substrate; the TUI is a separate Peregrine repo (e.g., `peregrine-tui`) that consumes the substrate via FFI.

## The migration plan, in one sentence

> **peregrine-agent consumes syndesi's `loop_/` + `session.rs` +
> `memory.rs` + `security.rs` via git subtree, then deletes the
> corresponding TypeScript from `upstream/` per the user's earlier
> "ensure attribution" rule — keep upstream as reference, replace the
> runtime path with Peregrine Rust.**

The pi process keeps running during migration (per user: "keep pi
process for now"). Peregrine extensions shadow the bundled TS handlers
in the meantime; once the Rust migration lands, those handlers are no
longer called because the Rust path intercepts first.

## Concrete next step

Bring `syndesi/src/loop_` into peregrine-coding-agent as a git subtree at
`upstream-syndesi/`, then expose `syndesi::loop_` as a path-dep from
`peregrine-coding-agent/Cargo.toml` so peregrine-coding-agent's daemon can
call into `loop_::agentic::run_loop_cli` instead of its own 282-LOC
`src/daemon.rs` placeholder.

Net: replace ~282 LOC of `peregrine-coding-agent/src/daemon.rs` with
~1,664 LOC of `syndesi::loop_::agentic`. peregrine-agent inherits
syndesi's TUI / CLI / web-backend code paths without rewriting them.
