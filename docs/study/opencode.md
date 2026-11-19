# opencode — harness study (v1 1.18.29 + v2 2.0.14)

> Evidence — not normative (`docs/RFC-KEYWORDS.md` §4).

Sources: `~/Workspace/opencode` (v1), `~/Workspace/opencode-v2` (v2.0.14). Digest by
exploration subagent, 2026-09-25; unverified items marked.

## 1. Architecture

- v2 layering: `Schema → Core/Protocol → Server`; client may depend on Schema/Protocol but never
  Core/Server; `sdk` composes all (`AGENTS.md:2-3`).
- Packages: `schema` (Effect Schema contracts), `core` (domain services: session, tool, provider,
  permission, snapshot), `protocol` (HttpApi, openapi.json = 139 endpoints), `server` (thin HTTP host),
  `client` (generated), `sdk` (embedded in-process host reusing the same HTTP router), `ai`, `tui`
  (SolidJS + `@opentui/core`), plus web/desktop/console.
- Transport: HTTP + SSE (`server/src/event-feed.ts:29`, `GET /api/event`).
- v1: monolith `packages/opencode/src` (session/, tool/, provider/, server/); TUI via generated SDK.

## 2. Agent loop / streaming / abort

- v2: one drain fiber per session. `SessionRunCoordinator` (`core/src/session/run-coordinator.ts:60`)
  serializes per key with run/wake/interrupt/awaitIdle. `SessionExecution` writes a durable "claim" row
  in the same tx as the started event (`execution.ts:79-89`) — DB, not shutdown hooks, is recovery truth.
- `SessionRunner.drain` (`session/runner/llm.ts:53`) → `advanceToStep` under `uninterruptibleMask`
  drains inbox (`steer` vs `queue`) → `runStep` → `SessionStep.attempt` (`runner/step.ts:72`).
- Max steps: append `MAX_STEPS_PROMPT` + `toolChoice: "none"` while **keeping tool defs** for provider
  cache prefix (`llm.ts:227-246`).
- Tool calls execute concurrently with the rest of the stream (`step.ts:117-129`); settlement is
  uninterruptible; cancel tools on stream interrupt, then `Fiber.awaitAll`.
- Interrupt: `SessionExecution.interrupt(...)` accepted immediately, cleanup settles on the fiber;
  terminal maps to succeeded/interrupted/failed.
- Retry: `runner/retry.ts` — 2–10s, 10 retries, honors `x-should-retry`/`retryAfterMs`.
- v1: single `while(true)` in `session/prompt.ts:1081`; AI SDK executes tools; `session/processor.ts`
  consumes `LLMEvent`s and asks permission for `doom_loop`.

## 3. Tools / permissions / plugins / MCP

- v2 built-ins are plugin transforms: read/write/edit/patch/glob/grep/shell/webfetch/websearch/
  skill/subagent/question + `opencode` namespace tools (`core/src/tool/plugin/opencode.ts:82-139`);
  MCP tools namespaced `server_tool`.
- Schema: Effect Schema | Zod | raw JSON Schema; `validateInput` handles all three; errors formatted
  with first 5 issues + "call the tool again" (`tool/runtime.ts:62-99`).
- Permission asserted by every tool at the execution boundary: `permission.assert({action, resources,
  save, ...})`; `Permission.evaluate` = last matching wildcard wins, default `ask`;
  "always" approvals persist per project in SQLite; events `permission.asked/replied`.
- Plugins: typed domains (agent/session/tool/permission/provider/mcp/vcs/shell/skill/command/storage),
  hook dispatch; local discovery `.opencode/plugin|plugins`.
- MCP: servers/tools/prompts/resources/elicitations; Streamable HTTP + stdio + OAuth; per-server
  latches + `KeyedMutex` for shared endpoints.
- v1 extras: apply_patch, lsp, plan, task, todowrite, code-mode.

## 4. Providers

- Registry of dynamic provider modules; catalog from models.dev with bundled snapshot fallback;
  `ModelResolver` builds a `LanguageModel` from provider + credential + variant.
- Auth: credentials/integrations (OAuth/key/command) stored in SQLite.
- **No cross-provider failover in the open-source harness** (only hosted console); core retries
  transport/rate-limit + continuation recovery for interrupted streams.
- Cost: `session/usage.ts:22 calculateCost` separates input/output/reasoning/cache read+write with
  context tiers; persisted on session + assistant messages.

## 5. Context / sessions

- SQLite (Drizzle) tables: `session_v2`, `session_message` (unique `(session_id, seq)`, JSON data),
  `session_pending`, `session_inbox`, permission, credential; `SessionProjector` projects durable
  events into rows.
- Message model: tagged union `agent-switched | model-switched | location-switched | user | synthetic |
  system | skill | shell | assistant | compaction | idle`; assistant holds content parts with
  `streaming|running|completed|error`; `idle` rows delimit turns.
- Compaction: auto `{buffer: 20_000, tokens: 15_000}`, output cap 32k; native provider compaction path
  when available; strict summary template with 7 headings.
- Snapshots: content-addressed Git trees under global `snapshot/<project>/<hash>`; revert/diff by
  message-boundary tree comparisons.
- Tool output: truncated 2000 lines / 50 KiB, full output under global `tool-output/`, 7-day retention.

## 6. Config / permissions

- `Config.Info`: model, default_agent, permissions, agents, commands, skills, instructions, mcp,
  plugins, providers, compaction, snapshot, lsp, formatter, websearch, experimental.
- Discovery: `opencode.json(c)`, upward project walk incl. `.opencode`, `.claude`, `.agents`;
  `OPENCODE_CONFIG_DIR` override; JSONC editing preserving comments.
- Rules: `{action, resource, effect: allow|ask|deny}`, merge agent+session+config+saved, last match
  wins; managed enterprise policy from console. v1→v2 rename breaks old configs.

## 7. Extensibility

- Skills (`.opencode/skills`, config paths/URLs, built-ins), commands (markdown/template with
  `$ARGUMENTS`, MCP prompts as slash commands), agents (`Agent.Info`: model/request/system/mode/
  hidden/color/steps/permissions) with subagents as child sessions, optionally background jobs.
- Custom tools/hooks via plugin API. Instructions = AGENTS.md aggregate with mid-conversation updates.

## 8. UI

- TUI: Solid components, semantic theme token system, merman Mermaid→terminal renderer, latex, braille
  sparkline. **No 3D/WebGL/canvas.**
- Editor: `$EDITOR` spawn, Zed SQLite integration, ACP server. **v2 has no LSP runtime** (config only,
  TODOs in `file-mutation.ts:131`, `tool/plugin/edit.ts:107`); v1 had a full LSP stack + `lsp` tool.
- `packages/simulation` records/replays a WebSocket UI/backend protocol for deterministic TUI tests.

## 9. Take

Copy:
- Durable DB-backed inbox with explicit `steer` vs `queue`, write-ahead execution claims, `idle` turn
  markers: crash recovery from the log.
- One per-session drain fiber with doorbell; accepted-vs-settled interrupt semantics; resume joining.
- Tools as ordered transforms over a typed registry; validation + permission at the execution boundary;
  output truncation to files with retention.
- Snapshot = content-addressed git tree; revert/diff at message boundaries.
- Event-sourced rows + projector + SSE (client can be simulated/replayed).
- Provider-cache-aware prompting (keep tool defs on the last step; tail reminders).
- Cache-aware cost accounting with context tiers.

Avoid:
- Heavy Effect-style type machinery; port semantics, not abstraction style.
- JSON blobs queried with `json_extract` in hot paths — use typed columns in Rust.
- Schema multiplicity (Effect/Zod/raw) and permission vocabulary churn — freeze one.
- Legacy table/name baggage; plugin activation gating every drain.
- v2 LSP regression: keep diagnostics in the loop.
