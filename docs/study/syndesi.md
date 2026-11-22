# syndesi — reusable-machinery map

> Evidence — not normative (`docs/RFC-KEYWORDS.md` §4).

Source: `~/Workspace/syndesi` (single crate `gateway`, workspace members = `["."]`),
plus sibling checkouts `~/Workspace/agent-loop`, `~/Workspace/guardfold`.
Digest by exploration subagent, 2026-09-25; unverified items marked.

Scope note: `agent-loop` and `guardfold` are **not vendored** in syndesi — they are
sibling checkouts. Syndesi pins `agent-loop` at git rev `59ea740…` and does not
depend on `guardfold` at all.

## 1. Agent loop wiring

- `src/main.rs`: `State` (706-793) holds session/config/usage/identity + `pending_tools:
  Option<PendingToolLoop>`; event loop `run` 2480 coalesces queued events per frame;
  model call `spawn_llm` 6879 → `run_llm_request` 6913 (POST + SSE); `handle_llm_event` 7933
  turns native `tool_calls` into `Vec<(String, Option<CodeAction>)>` → `run_tool_batch` 8023;
  `parse_tool_call` 8030 as text fallback; `StateWithUi::on_batch_complete` 7745 re-spawns.
- Adapters: `State` implements `agent_loop::gate::PolicyGate` (7587-7606);
  `StateWithUi` implements `agent_loop::tool_loop::ToolLoopHost` (7714-7763).
- `src/agent.rs::coder` re-exports the extracted vocabulary; real definitions live in
  `agent-loop/src/action.rs` (`CodeAction` 33, `Permissions` 234, `ToolRunner` 327/334,
  `ToolSchema` 79, `tool_call_prompt` 359, `parse_tool_call` 373, `action_from_native` 423).
- `agent_loop::gate::{PolicyGate 24, LocalDecision 17, dispatch_action 47}`;
  `tool_loop::{PendingToolLoop 26, ToolLoopHost 35, run_tool_batch 58}`;
  pure `turn::{TurnInputs 98, plan_turn 112}`; `dispatch::McpDispatch 40` is an **unwired** seam.
- Honest gap: syndesi still calls its own I/O-reading `loop_::control::plan_turn`
  (`src/loop_/control.rs:516`, invoked `main.rs:2539`), not `agent_loop::turn::plan_turn`.
  Two planners coexist.

## 2. Tool surface / MCP federation

- 7 `CodeAction` variants; `Permissions` allow-lists are **not** the enforcement point —
  `agent_loop::gate::dispatch_action` runs `ToolRunner` with `Permissions::allow_all()`
  (agent-loop `gate.rs:69`). Permission policy lives in config/TUI (`needs_permission_prompt`
  7627, `tool_allowed_by_config` 7901).
- MCP server: `src/mcp.rs` `pub mod server`; re-exports `conduit::client::{McpStdioClient,
  McpTool}` and `conduit::federation::{build_catalog, prefixed_name, spawn_upstreams, ...}`.
  `serve` 5048 builds the catalog once; dispatch `call_tool` 3923 → `call_tool_inner` 4005,
  a giant per-prefix switchboard (session, memory/zoetrope, artifact_, company_, verify, room_,
  run_, librarian_, federation_, os_, sandbox_, skill_, app_, fleet, tree_delta, codegraph_*,
  loop_, live-fleet, review/browser). Native tools 5006-5021; federated fallthrough 5023-5043.
  Token-fold cache layer 3933-4002. `MCP_ONLY_TOOLS` 92; fixed identity `agent:mcp-server` 2759.

## 3. Provider / model layer

- One OpenAI-compatible streaming path: `run_llm_request` main.rs:6913 (wallet preflight,
  candidate chain, per-attempt timeout, SSE parse, usage, `SpendEvent`, Meteroid projection).
- Helpers in `meta::json`: `encode_request_with_tools`, `parse_chunk`, `parse_reasoning`,
  `parse_usage`, `ToolCallAccum`.
- Failover `src/failover.rs`: `FailKind`, `classify_failure_text`, `classify_attempt`,
  `FailoverPolicy`, breaker `ProviderBreaker`, external-opencode driver, `ModelRouter`;
  admission hook `modelfold::auto::switchyard::Switchyard`.
- Cost/token accounting `meta::usage`: `Usage`, `Entry`, `collect`, `aggregate_by`, `blocks`,
  `cost_of`, `SpendEvent`, `SpendLedger`, `wallet_preflight`.
- Auth/config: `AppConfig` (`ProviderConfig`, `ModelConfig`, `PermissionConfig`, `Posture`);
  encrypted vault `infra::keystore::{KeyVault, KeyId, KeyRef}`; AIM `aim.rs`.
- Siblings: `guardfold::guard::{Sketch, jaccard_distance, Guard, calibrate, admits}`,
  `switchyard::{Tier, Endpoint, Destination, Need, Switchyard, route}`.

## 4. Context management

- `src/session.rs`: `BudgetConfig`/`OverflowStrategy`, `CompressionLevel` (caveman
  Off/Lite/Full/Ultra/Wenyan), `SessionState`, `append_message`, `prune_before`, `token_count`,
  `check_budget`, `auto_prune`, `compact_to_seed` (seed summary), `context_system_message`,
  `compression_prompt`/`compress_response`, binary serialize. TUI auto-compact at 95%.
- Memory: `src/memory.rs` Markdown vault + hcom edges; `src/room.rs` channel backends only;
  Room/Run/Drawer storage moved to `memoryfold` (pinned to a branch commit).
- Content-addressed tool-result spillover: `src/handles.rs` (`HandleStore::spill`, `replay`,
  `render_for_history`) — **written but unwired** (no use outside the file).

## 5. Enforcement stack and call sites

- `gate.rs::{Action, Resource, Identity, check_local, decide}`; full `Gate::{check,
  check_action}` (AIM revocation + iotadb ACL, fail closed).
- `guardrail.rs::{Guardrail, GuardrailError, CedarGuardrail, AllowedToolGuardrail,
  ChainGuardrail}`; Cedar parses shell via `dcg::parse_shell`.
- `aim.rs`: `Caller`, `AimClient`, `RemoteAimClient`, embedded, `RevokingAimClient`.
- Telos: engine built at 7499, cached, called **only** in `gate_and_guardrail_check`
  7569-7578 (TUI). MCP and web tool calls are not Telos-checked.
- Three dispatch paths: TUI (`execute_action_ext` 7439 → `dispatch_action`), web
  (`web_run_tool_batch` hand-rolled), MCP (`call_tool_inner` per-branch). Different stacks
  enforced on each: Telos only TUI, posture only MCP, session grants only web.

## 6. Persistence / ledger

- `src/infra.rs:3929` re-exports `bedrock::iotadb::client::{IotadbClient, ...}`.
- hcom event bus re-exported from `conduit::hcom`; session store is a hand-rolled append-only
  kvlog (`~/.syndesi/sessions.kvlog`).
- Artifacts: `artifact.rs` Lorelake chunks + versioned JSON + hcom publish.
- Activity/zoetrope graph: `activity.rs` adapters over vendored `vendor/zoetrope`;
  `graph.rs` (query, space_store, codegraph_ontology, ontology, graphprov, fleet_graph, auto_index).

## 7. TUI / render / Void

- Backend is Bedrock textfold, not crossterm; `zoetrope_backend.rs:29 BedrockBackend`
  implements `ratatui::backend::Backend` with O(delta) flush.
- Rendering: `render_frame` 2714 → `render` 2738 → per-area renderers; `Overlay` enum 549.
- Zoetrope mode `run_zoetrope_cli` 1482, fork 1698, link 1793; vendored `vendor/zoetrope`
  as its own nested workspace.
- Void native GPU shell: `[[bin]] syndesi-void`, eframe/wgpu; `AgentPanel`,
  spatial canvas modules, PTY panels.

## 8. Testing / gates

- 1,848 `#[test]`/`#[tokio::test]` under `src/` (≈808 in gateway proper; 1,040 in vendored sbh);
  integration tests: 13. `agent-loop` 29 tests; `guardfold` 34.
- e2e: `../syndesi/tests/gate_e2e.rs` (Cedar corpus), `../syndesi/tests/agentic_tests.rs`, Telos-denial integration.
- CI: `.github/workflows/ci.yml` sets `-D warnings` but its lanes target crates that are
  **not members** of the workspace; only `workspace-check` (push-only) touches this crate.
  No `Cargo.lock` checked in.

## 9. Reusable pieces, and worst coupling

Copy/depend on:
1. `agent_loop::action::{CodeAction, ActionResult, ToolRunner, ToolSchema, Permissions, action_from_native}`.
2. `agent_loop::tool_loop::{ToolLoopHost, PendingToolLoop, run_tool_batch}`.
3. `agent_loop::gate::{PolicyGate, LocalDecision, dispatch_action}`.
4. `agent_loop::turn::{TurnInputs, plan_turn, TurnResult}`.
5. `guardrail::{Guardrail, GuardrailDecision, ChainGuardrail, CedarGuardrail}`.
6. `gate::{Identity, Action, Resource, Acl, decide}` + `aim::{Caller, AimClient, RevokingAimClient}`.
7. `session::{BudgetConfig, CompressionLevel, SessionState, compact_to_seed}` + `handles::HandleStore`.
8. `failover::{FailoverPolicy, FailKind, classify_attempt}` + `meta::usage::{SpendEvent,
   SpendLedger, wallet_preflight}` + `guardfold::{Guard, Switchyard}` for admission.
9. `activity::{ActivitySession, WorkspaceSessionMeta}` + zoetrope `state/{session,timeline}`.

Avoid:
1. The `State` monolith (TUI + identity + usage + config in one struct).
2. Three divergent dispatch paths that enforce different stacks.
3. Process-global/config-string seams (OnceLock Telos, env vars, static posture store,
   `Permissions::allow_all` at the gate), duplicate `plan_turn`s, unwired `HandleStore`/`McpDispatch`.
