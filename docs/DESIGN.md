# Intent — design synthesis from the three studies

> **Historical, non-normative.** Superseded by `docs/ARCHITECTURE.md` (design law), `docs/ROADMAP.md`
> (delivery), `docs/AESTHETIC.md` (surface). Binding content that only lived here has been
> migrated into waves: single retry layer (W01), last-step cache behaviour (W05), MCP catalog
> and namespacing (W02), content-hash edit anchors (W02), git-tree snapshots (W04). Kept as
> the study synthesis, not as an authority.

Sources: `docs/study/{oh-my-pi,opencode,syndesi}.md`, RRSI (`~/Workspace/rrsi`), apeiron
(`~/Workspace/apeiron`). Status: working notes for M1+, not a frozen spec.

## What Intent is

A Rust-native agentic harness that is itself evolved by RRSI, on an apeiron substrate, with a
ratatui/Bevy 3D operator console. The harness must stay *small enough to edit attributably*
(RRSI's `b_t` anneal assumes single-edit candidates), *deterministic enough to pair trials*
(so `delta` contracts), and *honest enough to audit* (every accept/reject has inputs + rule).

## Layers

| Layer | Crate | Borrowed spine |
|---|---|---|
| RRSI method | `intent-core` | Python rrsi as executable spec |
| Evolvable harness | `intent-agent` | `agent-loop` seams + omp tool descriptors + opencode permission-at-execution |
| Evaluation/runner | `intent-cli` (+ `intent-run` later) | RRSI `evaluate`, metaharness-style run store |
| Console | `intent-tui` | ratatui + bevy_ratatui_camera |
| Substrate | `apeiron` (behind `HistoryStore`) | `Table` faces for L_t/T_t/g_t/B_t |

## Decisions taken

### Session model — event-sourced, typed, tree
- Append-only log, `id`/`parentId` + leaf pointer, deterministic rebuild (omp `session.md`,
  `buildSessionContext`). Branch navigation without rewriting history.
- Durable per-session inbox with explicit **steer vs queue** and write-ahead execution claims
  (opencode `session/inbox.ts`, `execution.ts:79-89`). Crash recovery is a property of the log.
- One drain fiber per session with a wake doorbell; **accepted-vs-settled** interrupt semantics
  (opencode `run-coordinator.ts`). In Rust: one tokio task per session + cancellation token.
- Keep rows typed; no JSON-in-DB hot paths (opencode weakness).

### Loop
- `agent-loop`'s `ToolLoopHost`/`run_tool_batch` is the FSM (already vendored; 36KB, 29 tests).
- Provider quirks do **not** live in the loop (omp's mistake): a `ProviderAdapter` normalizes
  streaming/stop reasons/retries; the loop only sees normalized events.
- Exactly one retry layer, with classification (opencode `runner/retry.ts`) + continuation recovery.
  No auth-retry ∧ turn-recovery ∧ fallback-chains stacking (omp, syndesi weaknesses).
- Last-step behavior: append reminder, `tool_choice: none`, **keep tool definitions** so the
  provider cache prefix survives (opencode `llm.ts:227-246`).

### Tools
- Descriptor is a policy surface: approval, concurrency `shared|exclusive`, interruptible,
  load mode, arg stream, renderers (omp `AgentTool`).
- One dispatch path, period (syndesi runs three that enforce different stacks).
- Permissions asserted **at the execution boundary** by every tool (opencode `permission.assert`),
  not only at the gate — syndesi's `dispatch_action` hands `ToolRunner` `allow_all`.
- Output truncation to a spill store with retention (opencode `tool-output.ts`, syndesi
  `handles.rs` — wire it, unlike syndesi).
- MCP: one catalog, namespaced `server_tool`, stdio+HTTP, permission-gated like native tools.
- Edit tool: content-hash anchored, stale-anchor rejection (omp `pi-edit`); RRSI's proposer
  protocol (`old`/`new` exact-once) maps cleanly onto it.

### Providers
- One OpenAI-compatible client (already live against deepseek via OpenCode credentials).
- Cache-aware cost: input/output/reasoning/cache-read/cache-write separately (opencode
  `usage.ts`); feeds RRSI's `C` and the `beta0 + beta1·dS` token budget rule directly.
- Model roles for the search: proposer / analyst / critic / frozen policy (config, not code).

### Context
- `StablePrefix` + `AppendOnlyLog` discipline: frozen system prompt + tool-spec fingerprint,
  append-only history, to maximize prefix-cache hits (omp `append-only-context.ts` + bench).
  This is also what makes paired trials cheap.
- Compaction with an explicit summary boundary and a fixed template (opencode's 7 headings);
  summary messages are a *continuation seed*, not deleted history (syndesi/NullCell discipline).
- Snapshots = content-addressed git trees for revert/diff by message boundary (opencode).

### RRSI integration (the point)
- `K` maps onto the harness: `prompt` (system prompt files), `control_flow` (loop/planning),
  `config`, `output_plumbing` (rendering/serialization), `context_mgmt` (compaction/prefix policy),
  `client_tool` (tool registry/MCP), `skill`, `memory`, `subagent`.
- `evaluate` = tasks × k trials, missing trial = 0 with full denominator; `C` = cache-aware
  tokens per trial; paired seeds once the harness is deterministic.
- `delta`: conformal quantile over repeated base evaluations (guardfold's rule, not its text
  sketch); floor `S* - delta` + `beta0/beta1` cost rule unchanged from the paper.
- `L_t` on apeiron `Table` faces: Map (latest edit), accumulator (attempts/ΔS), graph
  (edit↔task attribution), ordered build fold (g_t). `T_t`/`B_t`/`ν` become face queries.
- Receipts: every decision persists inputs + fired rule (telos-style), so `readjudicate` is a
  pure replay.

### TUI
- ratatui for structure; **bevy 0.17 + bevy_ratatui 0.10 + bevy_ratatui_camera 0.16** renders the
  search space as a real 3D scene into terminal cells (`bevy3d` feature). Software-3D canvas is the
  always-available fallback (shipped in M0).
- Scenes: edit-space constellation (components × edits × gain), score trajectory as a helix, candidate
  races per round. Semantic theme tokens; event-driven redraw.

## Anti-goals (explicit)

1. No god files: the harness under evolution must fit in reviewable modules.
2. No provider quirks in the core loop; no overlapping retry stacks.
3. No second dispatch path; no permission logic outside the execution boundary.
4. No process-global seams (OnceLock engines, env-var config) in the harness.
5. No unverifiable claims: if there is no syscall sandbox, say so and gate on path/command rules.
6. No custom schema runtime or custom TUI framework — std `serde` + ratatui.
7. No dependence on `fold`-monorepo floating branches; pin everything, commit the lockfile.

## Milestones

- **M0 (done)**: workspace, RRSI core port (schedule/history/components/selection/config/llm),
  agent-loop host, scripted policy, tiny suite, `intent run/status/tui`, live model call.
- **M1**: HTTP policy in `intent-agent` (real frozen-model tool loop), system prompt + tool schema
  rendering, event-complete transcripts; run the tiny suite with a real model.
- **M2**: session log + typed store; git worktree candidate isolation; `intent baseline` / `round`
  with `select_round` and frontier JSON; first RRSI round against the tiny suite.
- **M3**: paired-trial calibration (conformal `delta`), attribution scoreboard, `readjudicate`.
- **M4**: `bevy3d` console; search-space scene from the real history.
- **M5**: apeiron `HistoryStore` backend; receipts; component signals for the Rust harness; OOD suite.
