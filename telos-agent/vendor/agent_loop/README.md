# agent-loop

The reusable core of a Rust agent's decision-and-execution loop — extracted
2026-09-21 from `github.com/Ptyktos/syndesi`'s real, production agent loop
(TIM-SPEC.md T9, see `github.com/Ptyktos/conduit`'s `TIM-SPEC.md`).

This repo used to hold a different, unrelated experiment: a hand-written
x86-64 ELF agent loop with no Rust and no `Cargo.toml`. That work is kept,
unmodified, under `legacy/` — it has zero live dependents and is a completed
experiment, not a foundation this crate builds on. See `legacy/SUPERSEDED.md`.

## What's here

- **`action`** — the `CodeAction` tool vocabulary (`Read`/`Write`/`Edit`/
  `Glob`/`Grep`/`Bash`/`Think`), `ActionResult`, and `ToolRunner`, the native
  executor that actually touches the filesystem/shell. Zero coupling to any
  host's session/TUI state.
- **`turn`** — `plan_turn`, a genuinely pure scheduling decision function
  (repair > monitor > queue > quiet), plus the small value types it reads
  (`RepairDecision`, `MonitorTick`, `AttentionQueue`, `PrimaryAction`).
- **`gate`** — the `PolicyGate` trait and `dispatch_action`, the exact
  local-check-then-full-check-then-run sequencing a host's enforcement stack
  (AIM/ACL/guardrail/Telos in syndesi's case) plugs into.
- **`tool_loop`** — the `ToolLoopHost` trait and `run_tool_batch`, sequential
  one-at-a-time dispatch of a model's resolved tool calls, pausing for a
  permission prompt when one is needed.
- **`dispatch`** — `McpDispatch`, a documented (not-yet-wired) seam for
  federated/MCP tool calls, shaped to match
  `conduit::federation::call_federated`. See the module doc for why this one
  isn't wired into syndesi yet — MCP federation is already conduit's job.

## Who uses this

`github.com/Ptyktos/syndesi` depends on this crate for its turn-planning and
tool-dispatch orchestration (its `Gate`/`Guardrail`/Telos stack implements
`PolicyGate`; its TUI `State` implements `ToolLoopHost` via a small adapter).
T10 (a `telos`/`conduit`-native host) is the next intended consumer of the
same two traits.

## Local patches (Intent)

Intent vendors this crate with a small, listed divergence — kept minimal and
recorded here for upstreaming (original authorship: Clay Townsend
<clay@twn.systems>; see `CONTRIBUTORS.md` and `docs/LINEAGE.md`):

1. **Trait futures carry `Send`** (`5f4cdae`, cherry-picked to `main` as
   `6c10f48`): `McpDispatch::call` and `PolicyGate::check_full` return
   `impl Future<…> + Send` instead of using `async fn` in the trait, so the
   workspace passes `clippy -D warnings` (`async_fn_in_trait`) and callers can
   require `Send`. Behaviour-preserving; upstream candidate.
2. **`run_tool_batch` no longer panics** (`9d3afc4`, W01): the two `expect(…)`
   sites became explicit `match … None => return` branches; the single-threaded
   invariant returns instead of panicking. Upstream candidate.

No other divergence as of the W01 closure.
