# agent-loop

The reusable core of a Rust agent's decision-and-execution loop: the action vocabulary and its
native executor, turn planning, the policy-gate seam and the tool-dispatch seam a host plugs its own
enforcement and MCP federation into.

## Provenance

Extracted on 2026-09-21 from the owner's own `syndesi` agent loop (a private project of the same
organisation and the same author as this repository), per part 4.6, task T9 of `conduit/TIM-SPEC.md`
in this tree. It is the project's own code under this repository's licence (Apache-2.0, see the root
`LICENSE`); it is not a third-party vendoring. `telos-agent` depends on it by path
(`telos-agent/Cargo.toml`), which is why it sits under `telos-agent/vendor/` and is excluded from the
workspace member list while still being compiled as a path dependency.

The crate used to carry an unrelated earlier experiment under `legacy/` (a hand-written x86-64 ELF
loop, its emitter and notes, with no live dependents). It was removed from the published tree on
2026-12-08; the repository history keeps it.

## What's here

- **`action`** — the `CodeAction` tool vocabulary (`Read`/`Write`/`Edit`/`Glob`/`Grep`/`Bash`/`Think`),
  `ActionResult`, and `ToolRunner`, the native executor that touches the filesystem and shell. No
  coupling to any host's session or TUI state.
- **`turn`** — `plan_turn`, a pure scheduling decision function (repair > monitor > queue > quiet),
  and the value types it reads.
- **`gate`** — the `PolicyGate` trait and `dispatch_action`: the local-check, full-check, run
  sequencing a host's enforcement stack plugs into.
- **`tool_loop`** — the `ToolLoopHost` trait and `run_tool_batch`: sequential dispatch of a model's
  resolved tool calls, pausing for a permission prompt when one is needed.
- **`dispatch`** — `McpDispatch`, the documented seam for federated MCP tool calls, shaped to match
  `conduit::federation` (see the module doc for its wiring status).
- **`process_deadline`** — the deadline handling a host uses to bound a native tool process.

## Local patches recorded against the syndesi original

1. **Trait futures carry `Send`** (`5f4cdae`, cherry-picked to syndesi `main` as `6c10f48`):
   `McpDispatch::call` and `PolicyGate::check_full` return `impl Future<…> + Send` instead of using
   `async fn` in the trait, so the workspace passes `clippy -D warnings` (`async_fn_in_trait`) and
   callers can require `Send`. Behaviour-preserving.
2. **`run_tool_batch` no longer panics** (`9d3afc4`): the two `expect(…)` sites are explicit
   `match … None => return` branches; the single-threaded invariant returns instead of panicking.

No other divergence from the syndesi original is recorded.
