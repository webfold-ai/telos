# W45 closure — context plane, first slice

Evidence — not normative. Brief: `docs/waves/w45-context-plane.md`. Inventory:
`docs/waves/w45-context-plane-inventory.md`. Parent: Operately task
`context-plane-reconcile-HG42rsyx9uztkEq92ShG7w`.

## Merged work on `yokoszn/context-plane`

| Commit | Content |
|---|---|
| `d0efc3d` | `crates/intent-context` (Retriever, MCP client of memoryfold-mcp, fusion, headroom sizer, pack, Claude Code hook output, LoCoMo eval) + `intent context` CLI + Pi adapter line + this wave's brief |
| `c2b174a` | rustfmt; `md-5` 0.10.6 locked for `intent-context` |
| `33fc4c7` | advisory live `memoryfold-mcp` round-trip test (skips with a printed reason when the binary is absent) |

PR: https://github.com/Ptyktos/intent/pull/2 (draft).

## Deliverable status against the owner order

| Deliverable | State | Evidence |
|---|---|---|
| (1) inventory of every context mechanism, file:line, live vs dead | done | `docs/waves/w45-context-plane-inventory.md` (19 mechanisms; dead: Pi compaction, Pi distill, Pi memory writer) |
| (2) ONE design, intent owns the context plane | done | brief §Goal table and §Adapters: retrieval = memoryfold `memory_recall` + `doc_search`, pruning = headroom `compute_optimal_k`, injection = one adapter per runtime calling `intent context`; duplicates named R1–R5 for deletion, not wrapping |
| (3a) `intent context` returns a pruned, retrieved pack | done | `crates/intent-context/src/lib.rs` `build_pack`; `crates/intent-cli/src/context_cmd.rs` |
| (3b) Pi adapter at `before_agent_start` | done | `crates/intent-harness-adapters/pi/intent-governance.ts:70`, `:154` |
| (3c) Claude Code `UserPromptSubmit` hook | live (project-scoped registration) | `intent context --hook claude-code` → `hookSpecificOutput.additionalContext`; `~/.claude/settings.json` registration is an install step outside the repo |
| (3d) tests | green: 46 passed, 0 failed | `crates/intent-context/tests/pack.rs` (11 tests incl. the negative control), `tests/live_mcp.rs` (advisory), `eval::tests::locomo_parse_orders_sessions_and_drops_adversarial`, carried sizer parity tests |
| (3e) measured before/after, named baseline | measured; the sizer is a NO-OP at defaults (R8) | see below |

## Measurements (2026-10-05 22:0x-22:4x, re-run on the main-based branch)

Branch under test: `yokoszn/w45-main-based` (W45 rebased on `main`; the stacked base
37e232d cannot compile `intent-cli`: `fleet_cmd.rs:103` imports
`intent_runtime::fleet::{check, Verdict}`, which exists on `main` only via `fold`).
Binary: `CARGO_TARGET_DIR=/home/ctown/.cache/cargo-target-context-plane`, `debug/intent`.

### Gate

```text
$ cargo-slot test -j2 -p intent-context --all-targets
test result: ok. 36 passed; ... (src/lib.rs)
test result: ok. 1 passed;  ... (tests/live_mcp.rs, live memoryfold-mcp)
test result: ok. 9 passed;  ... (tests/pack.rs)
```

46 passed, 0 failed. Baseline named: 37e232d (merge-base with `main`). `git ls-tree
37e232d crates/` has no `intent-context`, so the same command has no package and the scoped
baseline is 0 tests; this scope adds 46. The wider `-p intent-cli --all-targets` run fails on
intent-cli's own fleet test (`reservation: None` at `tests/fleet/supervisor_ledger.rs:283`
and `:378`), present verbatim at 37e232d — pre-existing, not this scope.

### LoCoMo, held out

Set: snap-research/locomo `data/locomo10.json`, sha256
`79fa87e90f04081343b8c8debecb80a9a6842b76a7aa537dc9fdf651ea698ff4`, 2 805 274 bytes,
10 conversations, 1 536 answerable questions after category 5 is excluded. Real public
benchmark, NOT synthetic, and not used for any tuning: the arms differ only in `PackPolicy`.

```text
$ intent context eval --locomo /home/ctown/.cache/locomo/locomo10.json --store-dir <fresh>
baseline_fixed_top8   recall 0.4998  items  8.00  tokens 331.5  ms/pack  8.7
headroom_sized        recall 0.5947  items 23.89  tokens 966.3  ms/pack 59.4
unsized_pool_control  recall 0.5947  items 23.89  tokens 966.3  ms/pack  8.8
```

FINDING, not a win: `headroom_sized` is byte-identical to `unsized_pool_control`, so at the
default `bias = 1.0`, `pool = 24` the adaptive sizer selected the whole pool on every
question of this set and pruned nothing, while costing 6.8x the time per pack. The same
holds on the live store (`intent context --task "cargo-slot lane and disk floor rules"
--pool 64 --format json`: `pool 13, sized 13`). Pruning is only observed on synthetic
near-duplicate pools (`tests/pack.rs`). Residual R8: the bias/min_k defaults need
re-registration against a measured pool before the pruning claim can be made.

### Live runtimes

Pi, print mode, project-local extension (the repo adapter copied verbatim, cwd
`/home/ctown/.cache/w45-pi-proj`, `INTENT_HARNESS_BIN` = the built binary):

```text
$ pi -ne -e ./.pi/extensions/w45-context/index.ts -p --tools "" "<ask about the pack>"
W45-PROBE before_agent_start injected_pack=true pack_bytes=4790
[memory fleet] Orca CLI gotchas: `orca-ide` (never bare `orca`).   <- the model quoting the pack
```

Claude Code, project `UserPromptSubmit` hook in `/home/ctown/.cache/w45-claude-proj/.claude/settings.json`
pointing at `intent context --hook claude-code`:

```text
$ claude -p "<ask about the pack>"
Yes. The first item in the pack is: "[memory fleet] Orca CLI gotchas: ..."
```

The `~/.claude/settings.json` global registration is still not installed (R6); the live run
above uses a project-scoped registration.

## Negative controls

Five source mutations, each run through the scoped suite, source restored afterwards
(`/home/ctown/.cache/w45-m{1..5}-*.log`):

| # | Mutation | Red test |
|---|---|---|
| M1 | `sizer::compute_optimal_k(...)` replaced by `pool` | `negative_control_without_the_sizer_every_duplicate_is_kept`, `adaptive_pack_keeps_the_distinct_items_and_spends_fewer_tokens_than_the_baseline` (7 passed, 2 failed) |
| M2 | token-budget check disabled | `token_budget_is_a_hard_cap` (8 passed, 1 failed) |
| M3 | fusion exact-duplicate drop disabled | `fuse_interleaves_by_rank_and_drops_exact_duplicates` (8 passed, 1 failed) |
| M4 | empty pack renders a heading anyway | `an_empty_pack_injects_nothing` (8 passed, 1 failed) |
| M5 | hook drops `additionalContext` | `claude_code_hook_output_shape` (8 passed, 1 failed) |

Two runtime controls on the injection path: with `INTENT_HARNESS_BIN` pointing at an absent
binary the Pi run prints `intent-governance: no context pack (... ENOENT)` and
`injected_pack=false pack_bytes=0`, and the Claude Code run answers `NONE` — the same two
commands with the real binary inject the pack.

## Residual obligations carried forward

R1–R5 in the brief stand (delete the Pi recall/writer path, delete the fork sizer copy, memoryfold
fusion weights, the `intent-core` memory home decision, and an unmeasured `doc_search`). Added
here: **R6** — register `intent context --hook claude-code` in `~/.claude/settings.json` once the
binary is installed; the hook code is live but unregistered, so the DoD's "live in Claude Code" is
not yet met. **R7** — the W45 measurement above, and the test run, both pending the disk floor.