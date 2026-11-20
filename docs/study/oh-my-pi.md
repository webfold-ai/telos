# oh-my-pi (`omp`) — harness study

> Evidence — not normative (`docs/RFC-KEYWORDS.md` §4).

Source: `~/Workspace/oh-my-pi` (fork of pi-mono, v18.3.0, Bun monorepo + Cargo workspace).
Digest by exploration subagent, 2026-09-25. Unverified claims are marked.

## Architecture map

- Bun monorepo (`packages/*`) + Cargo workspace (`crates/*`); Bazel only cross-builds native addons.
- TS packages: `agent` (loop), `ai` (providers), `coding-agent` (`omp` CLI), `tui`, `catalog`, `natives`,
  `omptype` (schema runtime), `wire`, `snapcompact`, `metaharness`, `mnemopi`, `collab-web`, ...
- Rust crates: `pi-natives` (N-API cdylib), `pi-shell`, `pi-builtins`, `pi-ast`, `pi-edit`, `pi-diff`,
  `pi-iso`, `pi-walker`, `pi-vcs`, `pi-voice`. TS↔Rust only through `.node` addons; no agent loop in Rust.
- Entry: `bun run dev` → `packages/coding-agent/src/cli.ts`; workers re-enter via hidden argv selectors.

## Agent loop (`packages/agent/src/agent-loop.ts`)

- No state machine: nested `while(true)` + `while(hasMoreToolCalls || pendingMessages)`; booleans
  `turnOpen`, `directiveResolvedForTurn`, `hasMoreToolCalls`, `pausedTurnContinuations`.
- Per turn: drain steering/asides → `prepareProviderCall()` → `beforeModelCall` gate →
  `streamAssistantResponse()` → tools if `stopReason` is `toolUse`/`stop` (`executeToolCalls`) →
  append results + additional context → `emitTurnEnd()`.
- `AgentEvent` union: start/turn/message/tool/end events (`types.ts:1183`).
- `Agent` class wraps queues: `prompt/continue/steer/followUp/abort/waitForIdle`; `AgentSession`
  adds sessions/compaction/retry.
- Provider quirks handled in-loop (Harmony-leak recovery, `pause_turn` capped at 8, soft tool
  requirements, speculative execution) — flagged as a mistake to copy.

## Tools

- `AgentTool` descriptor is a policy surface: `approval`, `concurrency shared|exclusive`,
  `interruptible`, `loadMode essential|discoverable`, `openArgStream`, matchers, renderers.
- Registry: `BUILTIN_TOOLS` + `HIDDEN_TOOLS` + `ToolFactory` → per-session `toolRegistry`.
- Args validated during streaming (before `message_end`) against `toolWireSchema`.
- Batch execution honors concurrency, `Promise.allSettled`, order-preserving synthetic results.
- MCP: stdio/SSE/HTTP transports, `tool-bridge` → `mcp__<server>_<tool>`, reconnect/retry/OAuth,
  resources/prompts, list-changed notifications.

## Providers

- `stream()` switches on `model.api` (anthropic-messages, openai-*, codex, google, bedrock, ollama,
  cursor-agent, devin...).
- Catalog `models.json` + compiled auth-policy `rules/auth/<id>.kdl`; user config `~/.omp/agent/models.yml`;
  roles: default/smol/slow/plan/commit/vision/task/advisor/tiny.
- Retry layers at three levels (auth retry in `streamSimpleRequest`, turn-level fallback chains,
  `turn-recovery`) — flagged as overlapping.
- Usage/cost per assistant message; session stats + 25 provider-specific quota modules.

## Context management

- Compaction subsystem (`compaction/`): provider-native summarization + local fallback; branch
  summarization for tree navigation; auto-maintenance orchestration.
- **StablePrefix + AppendOnlyLog** to maximize provider prefix-cache hits (`append-only-context.ts`,
  with bench); tool/wire fingerprinting.
- `snapcompact`: renders discarded history to PNG pixel-font frames for vision models (no LLM call).
- File-state tracking with mutation versions + deferred LSP diagnostics.

## Permissions / isolation

- Per-tool approval metadata; modes `always-ask | write | yolo`; fail-closed with no context.
- **No syscall sandbox** (no seatbelt/landlock/bwrap): "sandbox" = OS-denied write fallbacks +
  copy-on-write task isolation (`pi-iso`: APFS/btrfs/overlayfs/ProjFS) + host permission gates.

## Sessions

- Append-only JSONL tree (`id`/`parentId` + leaf pointer); `~/.omp/agent/sessions/<cwd>/<ts>_<id>.jsonl`,
  blobs by SHA-256.
- `SessionEntry` union, versioned, migration paths; `buildSessionContext` rebuilds deterministically.
- Storage backends: file/memory/indexed/Redis/SQL.

## UI / IDE

- Custom non-React TUI: two-channel renderer (immutable history + diffed viewport), kitty/sixel
  graphics, markdown, editor, per-tool renderers.
- IDE wiring: ACP for Zed, Cursor bridge, LSP+DAP clients, internal URL schemes
  (`agent:// memory:// skill:// mcp:// ...`), JSON-RPC mode, collab relay.
- **No WebGL/three.js anywhere**; graph-like views are 2D (Mermaid→ASCII in Rust, tree views).

## Tests / evaluation

- `bun test` chunked into buckets (workaround for Bun GC aborts); `omp --smoke-test`.
- Rust: `cargo nextest` + doctests + clippy -D warnings.
- `packages/metaharness`: SQLite run store + REST/SSE dashboard + Harbor adapters;
  `typescript-edit-benchmark` (mutation-based edit tasks); `omp if-bench`; session-stats analysis.

## Take

Copy:
- Event-sourced JSONL tree sessions with deterministic context rebuild and branch navigation.
- StablePrefix/AppendOnlyLog for prefix-cache discipline (directly useful to Intent's C metric).
- Tool descriptor as policy surface (tiers, concurrency, interruptibility, arg streams, discoverable loads).
- Soft tool requirements (remind before forcing `tool_choice`) to preserve cache.
- Content-hash anchored edits with stale-anchor rejection (relevant to RRSI's `edit_file` protocol).
- In-process native tooling via N-API; COW task isolation; typed subagent contracts with
  path-addressed results; OpenTelemetry spans + cost/token telemetry feeding tool optimization.

Avoid:
- God files (10k-line session, 3.6k-line loop, 4k-line sdk) — keep Intent's harness small and evolvable.
- Provider quirks leaking into the core loop — normalize in a provider layer.
- Overlapping retry layers; custom schema/TUI frameworks; overlapping isolation mechanisms;
  settings-surface sprawl.
