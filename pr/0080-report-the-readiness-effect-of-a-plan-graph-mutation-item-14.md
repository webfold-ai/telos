# PR #80: Report the readiness effect of a plan graph mutation (item 146)

- Author: yokoszn
- State: closed (merged)
- Created: 2026-12-04T16:38:29Z
- Merged: 2026-12-05T04:09:24Z
- Closed: 2026-12-05T04:09:24Z
- URL: https://github.com/webfold-ai/telos/pull/80
- Head: hubert/plan-effect-146 @ 97837c5ea2a663d7f5d5217519dda76f65ce7ac6
- Base: main

## Body

Upstream PlanDB (pinned ccc37155) returns a mutation effect next to every insert, split, pivot and what-if preview: which tasks became ready, which became blocked, which were accelerated or delayed, plus the project's longest blocking chain and its depth. The native plan graph had no such projection, so a caller of the managed Peregrine API could not see what a change did to the readiness of the rest of the plan.

This adds the projection to the native engine (item 146's "native equivalents inside the existing managed API and Telos engine"):

- `MutationEffect` in the plan-graph projection module, with the upstream field set: `delayed`, `accelerated`, `ready_now`, `blocked_now`, `critical_path`, `depth`.
- The native states are ranked onto the upstream ones (blocked 0, ready 1, claimed 2, running 3, completed 4, retired -1). A task that appears for the first time counts as accelerated.
- `Coordinator::plan_tasks_with_effect` returns the affected tasks and the effect of the operation under the same journal lock. Only a graph adaptation carries an effect; a read or a lifecycle change carries none.
- The what-if preview reports the same effect: its chain is the live project's, its readiness sets describe the simulated change, which is how upstream computes it.

Executed result (worktree `/home/ctown/orca/workspaces/telos/plan-effect-146`, target dir `/home/ctown/.cache/cargo-target/plan-effect-146`):

- `cargo test -p telos-harness --features plan-graph --tests` → **113 passed, 0 failed** (baseline at `origin/main` e2ea54d: 109 passed; +4 from `telos-harness/tests/plan_effect.rs`).
- The new cases: an insert that blocks a successor, a pivot that retires a child and creates new work, a preview that changes nothing on disk, a read that carries no effect, and a reopen that keeps the persisted state.
- `rustfmt --check` clean on every changed file.
- `cargo clippy -p telos-harness --features plan-graph --all-targets -- -D warnings` still reports the **10 pre-existing** findings in `read_floor.rs`, `session_io.rs` and `adaptations.rs`; none is in a changed file, and the base had 11 (this branch also removes the unused-import finding in `plan_graph/context.rs`).

Nothing in the managed service, the pinned Telos dependency, the ontology or the retired iotaDB task routes is touched by this PR; the managed API carries the effect in a follow-up that pins this commit.

Operately task: `orca-146-deliver-plandb-GO18WQhwnRSxvatFxxEnRV` (Orca item 146).
Terminal handle: this agent session (Hubert, Pi), worktree `hubert/plan-effect-146` in `webfold-ai/telos`.

## Reviews (0)

## Review comments (0)

## Issue comments (0)
