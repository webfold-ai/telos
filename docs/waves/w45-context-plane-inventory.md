# W45 inventory — every context mechanism, with live/dead evidence

Evidence — not normative. Parent brief: `docs/waves/w45-context-plane.md`. Read on 2026-10-05 from
the deployed sources on this host; every row was read, not recalled. "live" means a deployed
runtime reaches the code path on an ordinary run; "dead" names the exact reason.

## A · Retrieval

| # | Mechanism | Where | State | Evidence |
|---|---|---|---|---|
| A1 | `memory_recall` / `memory_record` / `memory_forget` over one append-only journal at `$MEMORYFOLD_STORE` | `memoryfold/mcp-server/src/bin/memoryfold_mcp.rs:274`, `:327`, `:59` | live (server); uncommitted upstream | binary installed at `~/.local/bin/memoryfold-mcp` (1.5 MB, built 14:32 today) |
| A2 | `doc_search` / `doc_index` — PageIndex tree walk over an indexed doc set | `memoryfold/mcp-server/src/bin/memoryfold_mcp.rs:213`, `:293` | live | `doc_search` is dispatched at `:330` |
| A3 | fusion weights — `Weights::default()` is lexical 1.0, semantic/entity/temporal 0.0 | `memoryfold/w1-memoryfold-doctree/src/lib.rs:301-310` | live, and R3: recall is pure BM25 despite the docstring at `memoryfold_mcp.rs:9` | source read |
| A4 | Pi native recall (`napi.memoryRecall`) | `~/.pi/agent/extensions/ptyktos-memory.ts:79`, `:235` | live, operator-facing only: the session_start branch notifies the human, it does not inject into the prompt | `session_start` handlers at `:48`, `:63` |
| A5 | intent memory store (`intent-core`): load/append/add/supersede/retract/promote | `telos-core/src/memory/store.rs:93`, `:116`, `:136`, `:200`, `:245`, `:281` | live, tool-addressable | reached only through `telos-agent/src/tools/memory.rs:275` (`run`) / `:421` (`search`) — a model-callable tool, not prompt injection |
| A6 | the context pack the W45 slice adds | `crates/intent-context/src/lib.rs` (`build_pack`), `crates/intent-context/src/mcp.rs` | live in this branch | retrieval through A1 + A2, sized by C1 |

## B · Memory write

| # | Mechanism | Where | State | Evidence |
|---|---|---|---|---|
| B1 | memoryfold journal (the store process owns the format) | `memoryfold/mcp-server/src/bin/memoryfold_mcp.rs:18`, `:59` | live | one owner, no second reader in intent by design (`crates/intent-context/src/lib.rs:1-13`) |
| B2 | Pi `.ptyktos/memory.kvlog` writer | `~/.pi/agent/extensions/ptyktos-memory.ts:93-96` | **dead**: the handler reads `event.tool`, and pi emits `toolName` (`pi-coding-agent/dist/core/agent-session.js:240`), so every row is written with the tool name `undefined` | source and emitted event read |
| B3 | `intent-core` memory store writer | `telos-core/src/memory/store.rs:116` | live, and R4: a second memory home | owner order 2026-10-05 names memoryfold for retrieval |
| B4 | Claude Code memory notes (`MEMORY.md` per project) | `~/.claude/hooks/session-rules.sh:61-64` | live as a grep of a hand-maintained markdown file, not a store | read |

## C · Pruning / compression

| # | Mechanism | Where | State | Evidence |
|---|---|---|---|---|
| C1 | headroom information-saturation sizer, `compute_optimal_k` | fork: `headroom/crates/headroom-core/src/transforms/adaptive_sizer.rs:57`; intent: `crates/intent-context/src/sizer.rs:59` | live in intent (W45); the fork copy is the duplicate to delete (R2) | the two files diff clean except the md5 import (`wirefold::crypto::md5` → `md5::Md5`) and rustfmt: 6 diff lines, verified this session |
| C2 | headroom fork wiring (does the fork build or call the sizer on a prompt?) | `/home/ctown/projects/ptyktos-coding-agent/headroom` | unbuilt on this host; no runtime reaches it | fork is a source tree only, and the order names the W39 Rust port as the merged home |
| C3 | intent prefix compaction / prune-set | `telos-agent/src/model_loop.rs:888` (`compact_and_curate`), `telos-core/src/history.rs:210` (`prune_set`) | live, in-loop | the loop's own history pruning, not retrieved context |
| C4 | Pi compaction dispatch via `napi.compactionSelect` | `~/.pi/agent/extensions/ptyktos-compact.ts:21` (`pi.on("session_end", …)`), `:31` | **dead**: `session_end` is emitted nowhere in pi 0.86 (`grep -rn session_end dist` → 0 hits, non-map files) | grep over `@earendil-works/pi-coding-agent/dist` |
| C5 | Pi distillation via `napi.distill` | `~/.pi/agent/extensions/ptyktos-distill.ts:22` | **dead**: the deployed `ptyktos.node` exports `ping, eventList, eventAppend, sessionEnd, gateEvaluate, memoryRecall, captureCreate, memoryRemember, ontSessionStart, compactionSelect` — no `distill` | `Object.keys(require('~/.pi/agent/native/ptyktos.node'))` |
| C6 | Claude Code upstream compaction | `dist/core/tools/...` provider compaction in pi; Claude Code's own | live, out of scope | not an intent-owned mechanism |

## D · Injection

| # | Mechanism | Where | State | Evidence |
|---|---|---|---|---|
| D1 | Pi: `intent-governance` appends `intent context --task <prompt>` at `before_agent_start` | `crates/intent-harness-adapters/pi/intent-governance.ts:70` (`contextPack`), called at `:154` | live in this branch | `before_agent_start` is emitted by pi (`dist/core/extensions/runner.js:920`, `dist/core/agent-session.js:1023`) |
| D2 | Claude Code: `intent context --hook claude-code` prints `hookSpecificOutput.additionalContext` | `crates/intent-context/src/lib.rs` (`claude_code_hook_output`), `crates/intent-cli/src/context_cmd.rs` (`--hook claude-code`) | implemented; **not yet registered** in `~/.claude/settings.json` (install step outside the repo; `UserPromptSubmit` currently carries `syndesi-claude-hook` and `user-prompt-stale-context.sh`) | settings read this session |
| D3 | Claude Code SessionStart rules + memory grep | `~/.claude/hooks/session-rules.sh:24`, `:61-64` | live — the only pre-W45 injection of retrieved text into a model prompt | read |
| D4 | Claude Code stale-context reminder | `~/.claude/hooks/user-prompt-stale-context.sh` | live, non-blocking, injects a reminder, not context | read |
| D5 | Codex / Orca launch brief | T2, not started | n/a | brief §Adapters |

## Summary for the design

- Four memory write paths (B1–B4) into three incompatible stores; one reader path that matters (A1).
- Compaction implemented five times (C1–C4 plus upstream); two of the four are dead code on this host.
- Before W45 exactly one prompt injection of retrieved text (D3); it greps a markdown file.
- The reconciliation is: retrieval = A1/A2, pruning = C1, memory write = B1, injection = D1/D2 —
  one entrypoint, `intent context`, called by one adapter per runtime. Duplicates are deleted, not
  wrapped: R1 (B2, A4), R2 (C1 fork copy), R4 (B3).