# codex (openai/codex @ 2026-09-25) — harness study

> Evidence — not normative (`docs/RFC-KEYWORDS.md` §4).

Source: `~/Workspace/codex` (`codex-rs/` workspace, ~150 crates, edition 2024). The closest
reference for Intent (Rust + terminal). Digest by exploration subagent; citations are
`codex-rs/...`.

## Layout / binaries

- `codex` CLI (`cli/src/main.rs:143`) forwards to TUI; `codex-tui` (`tui/src/lib.rs:1086`),
  `codex-exec` (non-interactive), `codex-app-server` daemon (stdio/unix/ws), `exec-server`,
  `linux-sandbox`, `windows-sandbox-service`, `responses-api-proxy`.
- Ownership: `core` loop/tools/sandbox/compaction; `protocol` `Op`/`EventMsg`; `tools` schemas;
  `sandboxing|linux-sandbox|bwrap|mxc-sandbox`; `rollout|history|thread-store|state` persistence;
  `model-provider|codex-api|login|models-manager` providers; `app-server*` JSON-RPC;
  `code-mode*` JS/TS execution.
- Arg0 multiplexing: one binary also acts as `apply_patch`, `codex-linux-sandbox`,
  `codex-execve-wrapper` (`arg0/src/lib.rs:21-24,60,99-117`).
- TUI drives the agent over app-server JSON-RPC, in-process or shared daemon
  (`tui/src/app_server_session.rs:312`).

## Agent loop (actor model)

- `Session` + `SessionIo` fed by `Op`s over `async_channel`; `submission_loop` dispatch
  (`core/src/session/handlers.rs:418-657`); events out `Event{id,msg:EventMsg}`.
- Turn = `SessionTask` (`core/src/tasks/mod.rs:178`): Regular/Review/Compact/UserShell; explicit
  `TaskKind`/`RunningTask`/`ActiveTurn`/`TurnState` (`core/src/state/turn.rs:32-89`).
- `run_turn` (`session/turn.rs:163-813`) → per-step `StepContext` → `run_sampling_request` →
  `try_run_sampling_request`; `ResponseEvent` stream handling; terminal `SamplingRequestResult`.
- Tool calls pushed into `FuturesOrdered`, drained before the next request; parallel vs serial
  via `ToolCallRuntime` RwLock + per-tool `supports_parallel` (`core/src/tools/parallel.rs:138`).
- Interrupt: `Op::Interrupt` → `interrupt_task`; `CancellationToken` + `AbortOnDropHandle`,
  100 ms graceful timeout; model-visible aborted marker (`tasks/mod.rs:100-116`).
- Steering: `InputQueue`/`TurnInputQueue`, `TurnInputMode::{StartOrSteer,StartIfIdle,ContinueIfIdle,Steer}`,
  `NotSubmittedReason`, mailbox phases, wake-on-idle (`tasks/mod.rs:436`).

## Tools

- `ToolRegistry`/`CoreToolRuntime`/`ToolRouter` (`core/src/tools/registry.rs:56,294`,
  `tools/router.rs:74`); schemas in `codex-tools` (`ToolSpec`/`ToolPayload`); router built per
  step by `build_tool_router` (`tools/spec_plan.rs:123`).
- Built-ins: `exec_command`/`write_stdin`, `apply_patch`, `view_image`, `update_plan`,
  `request_user_input`, `request_permissions`, `sleep`, `new_context_window`,
  `get_context_remaining`, `tool_search`, MCP resources, multi-agent
  (`spawn_agent/send_message/followup_task/resume_agent/wait_agent/list_agents/interrupt_agent/close_agent`),
  code-mode `exec/wait`, hosted web_search/imagegen.
- Approval: `AskForApproval` + `SandboxPolicy` (`protocol/src/protocol.rs:985-1100`);
  `ExecApprovalRequirement`/`ApprovalStore` (`tools/sandboxing.rs:46-195`).
- Sandboxing: `SandboxManager::transform` (`sandboxing/src/manager.rs:268`); seatbelt sbpl,
  Landlock, bubblewrap, Windows restricted-token/WFP, MXC; `execpolicy` layer.
- Persistent PTY-ish processes `UnifiedExecProcessManager` (`core/src/unified_exec/mod.rs:175`).
- `apply-patch` crate: parser + streaming parser + verified invocation + arg0 binary.
- MCP: `codex-mcp` client/manager, `rmcp-client` transports/OAuth; TUI hosts a dynamic-tools
  MCP server. **No standalone `codex mcp-server` product surface in this revision.**

## Providers

- `ModelProvider` trait + `create_model_provider`; Bedrock, workspace routing.
- `codex-api`: `ResponsesClient` + `ResponsesWebsocketClient` (60-min connection-limit handling),
  SSE parser, `ResponseEvent`, rate limits; retries/fallback (`responses_retry.rs:52`, 5→60s,
  WS→HTTPS).
- `ModelClient` turn-scoped WebSocket + request-equality reuse + prompt cache key (session id or
  `internal:parent_thread`) + `try_switch_fallback_transport`.
- Auth via `codex-login` (OAuth/PKCE/device code, keyring). Token usage → turn deltas + OTel spans;
  API-key cost polling worker.

## Context / persistence

- `ContextManager` with `Arc<Vec<ResponseItemEnvelope>>` snapshots, reference context item, token
  info; `record_conversation_items`, `clone_history`.
- Compaction: pre/mid/post-turn + auto + remote (`compact_remote_v2`), token-budget resets.
- `AGENTS.md`/`AGENTS.override.md` ancestor discovery + session instructions manager.
- `TurnDiffTracker`, shell snapshots, file watcher.
- Rollout JSONL: `RolloutLine{timestamp, ordinal, item}` + `RolloutItem` variants
  (SessionMeta, ResponseItem, Compacted, TurnContext, TokenUsageRecord, WorldState, ...).
  `SessionMeta` carries fork lineage (`forked_from_id`, `parent_thread_id`, agent nickname/role).
  Cold zstd; SQLite index/state; `thread-store` typed create/resume/fork params.
- Resume/fork: `InitialHistory::{New,Cleared,Resumed,Forked}`, `ForkSnapshot`, `ForkPersistence`.
  App-server surfaces `thread/start|resume|fork|read`, `thread/turns/list`, `thread/items/list`.

## TUI

- ratatui 0.30 + forked crossterm; custom inline-viewport terminal with scrollback insertion
  (`tui/src/custom_terminal.rs:133`).
- `App` ↔ `ChatWidget` ↔ `AppServerSession`; `HistoryCell` transcript cells incl. streaming agent
  tail; overlays, custom TextArea, command/file search popups, keymaps, vim search, clipboard.
- Markdown: table pipeline, syntect/two-face highlighting, **incremental streaming renderer**
  (code fences, math, mermaid holdback).
- Diff: `diff_render.rs` (`DiffSummary`, `create_diff_summary`).
- **No 3D graph view**; closest are the software-rendered onboarding "blossom"
  (`empty_state_animation/{geometry,lighting,rasterizer}.rs`), ambient pet images, and inline HTML
  visualizations.

## Protocol surfaces / tests

- app-server JSON-RPC 2.0 with typed method tables and ts-rs/schemars export; exec JSONL
  (`ThreadEvent`); TS/Python SDKs spawn the CLI and exchange JSONL.
- `just test` → cargo nextest; ~200 integration suites with mock Responses + WebSocket test server
  + context snapshots; TUI insta/vt100 snapshot tests; divan benches. No model-quality eval harness
  in-repo.

## Take for Intent

1. `codex-protocol` actor design: `Op` inbox + `EventMsg` outbox + `submission_loop`.
2. `SessionTask` trait + `TurnContext`/`StepContext` capture (explicit turn state).
3. `ToolRegistry`/`CoreToolRuntime`/`ToolRouter` + `ToolSpec`/`ToolPayload`.
4. `ToolCallRuntime` parallel gate + cancellation.
5. `apply-patch` crate (streaming parser + verified invocation).
6. Permissions: `PermissionProfile`/`FileSystemSandboxPolicy` + approval requirements +
   `SandboxManager::transform`.
7. Rollout `Recorder` + typed `thread-store` create/resume/fork.
8. Declarative app-server protocol tables + in-process transport.
9. `ResponsesClient`/WebSocket + retry classification.
10. TUI: `HistoryCell`, incremental markdown renderer, custom viewport/scrollback.

Avoid:
1. God modules (`session/mod.rs` ~5k lines, `turn.rs` >3k) and ~150-crate sprawl with deprecated
   alias layers.
2. ~150 `Feature` variants with `Stage` gating threaded through core loops.
3. Vendor coupling in the core (ChatGPT auth headers, guardian/cyber programs, attestation,
   prompt-cache-key semantics) and the in-process JSON-RPC hop adding serialization overhead.
