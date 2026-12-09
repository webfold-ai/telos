# PR #86: plan-graph sweeper: claimed leases, lapse policy, claim TTL, expiry, sweep op (item 270)

- Author: yokoszn
- State: closed (merged)
- Created: 2026-12-07T00:05:54Z
- Merged: 2026-12-07T00:50:51Z
- Closed: 2026-12-07T00:50:51Z
- URL: https://github.com/webfold-ai/telos/pull/86
- Head: yokoszn/feat-rust-native-rrsi @ 2a34094f3b9d9c632046863b7faed8ea5be038e1
- Base: main

## Body

Orca item 270 · terminal handle `structworker_28bcb7df-5295-4e96-84ed-1ed1d4d04be7`

## What this closes

`docs/NATIVE-WORKSPACE.md` said: "PlanDB also has a background sweeper for retry delays, heartbeats and expirations." That line was partly out of date. At base, `maintenance::sweep` already ran inside every locked `run_plan`, and Peregrine's `start_plan_maintenance` already called `Coordinator::maintain_plan_graphs` every 250 ms. That sweep handled:

- retry delays with fixed, linear or exponential backoff;
- heartbeat reclaim, for **running** tasks only;
- `timeout` failures;
- parent roll-up.

This PR adds what was missing and corrects the doc.

| Gap at base | This PR |
| --- | --- |
| A claimed (not started) task never lapsed | Claimed and running tasks lapse after three missed heartbeats |
| A lapse always released the task and recorded nothing | `recovery.on_lease_lapse`: `release` (default) or `fail`. The reason is recorded in `work.sweep_reason` (`heartbeat_lapsed`, `claim_expired`, `timeout`, `retry_due`, `expired`); `fail` also sets `failure` |
| Claims had no expiry | `recovery.claim_ttl_ms`: a claim lapses after its TTL even while heartbeats continue (`work.claimed_ms`) |
| Tasks had no expiry | `recovery.expires_at_ms`: an unfinished task enters the terminal `expired` phase and drops its claim. It leaves ready/next/go and file-conflict reports, cannot be claimed or cancelled, and counts as retired in projections |
| One transition per task per sweep, so a re-sweep at the same clock could change state again | The sweep repeats passes until nothing is due and journals them as one frame (a timeout, then its retry). A second sweep at the same clock writes nothing |
| No sweep op, and the clock was read inside `run_plan` | `{"action":"sweep"}` returns the swept tasks; the adapter owns the clock, and a request carrying `now_ms` is rejected. Internally, `run_plan_at(now)` makes the sweep deterministic |

**Upgrade effect:** claims always recorded a heartbeat time. A claimed but unstarted task with `heartbeat_interval_ms` that has not heartbeated within three intervals is released on the first sweep after the upgrade.

Journal schema is now 8. Frames of schema 1 to 7 still replay, and a test reopens a schema-7 frame. Earlier binaries refuse schema 8, as they already refused any newer schema.

**Expiry and "GC":** the journal is append-only, and dependants, parents and replayed request IDs still refer to an expired task. So an expired task is collected (its claim is dropped and it is left out of selection and conflict reports) but not deleted. Bounded log compaction is still listed as not done in the doc.

**Licence:** Agent-Field/PlanDB is Apache-2.0. Its sweeper (`src/db/sweeper.rs` at `ccc37155`) was read for semantics only. The behaviour is reimplemented and no code was copied. Claimed-task leases, the fail-on-lapse policy, claim TTLs, task expiry and the recorded reasons have no PlanDB counterpart.

**Interval loop:** the in-repo entry point stays `Coordinator::maintain_plan_graphs`, which every new rule goes through. A test drives it directly. The interval caller is Peregrine (`peregrine-agent-api` `service/src/server.rs`, 250 ms), which needs no code change. Its `PlanCommand` match falls through to `_ => true`, so `sweep` is treated as a write. But it pins telos `5cd081e` in `service/Cargo.toml`, so the new rules reach the 250 ms loop only after that rev is bumped to this PR’s merge commit. Until then, a store that a newer `telos-workspace` has written at schema 8 is refused by the service. `telos-runtime` does not depend on `telos-harness`, and the standalone `telos-workspace` CLI has no loop of its own; the doc says so.

## Tests (`telos-harness/src/workspace/plan_graph/sweeper_tests.rs`, plus one adapter test)

- The retry becomes ready only when its delay is due.
- A claimed task whose owner stops heartbeating is released with a reason; the lapsed owner is then fenced out and another actor can claim it.
- `on_lease_lapse: fail` fails a lapsed running task and keeps its owner.
- The claim TTL lapses even while heartbeats continue.
- Expiry: a claimed task and an idle task both expire, their files stop showing as conflicts, `go` skips them, and claiming one fails.
- Re-sweeping at the same clock writes no new frame, and the timeout-then-retry pair lands in a single frame.
- Crash between sweep and write: the sweep frame is torn 3 bytes short in a copy of the journal. Reopening and sweeping at the same clock yields a byte-identical journal and identical task views.
- `maintain_plan_graphs` (the service loop's entry point) applies expiry.
- An expired child fails its parent as a permanent child failure, and its dependant stays blocked.
- An expired parent retires its unfinished descendants (`parent_expired`, claims dropped), so `go` and `next` hand out nothing beneath it; a completed child keeps its result.
- `on_lease_lapse: fail` with no `max_retries` and no expiry cannot strand a task: the lapsed owner is dropped (kept as `previous_owner`), and any actor can `retry` or `cancel` it, or `cancel_cascade` it. A claimed task that never started is released, not failed.
- A schema-7 running task reopens and lapses.
- `{"action":"sweep"}` through the `telos-workspace` binary works, and a request that carries a clock is rejected.
- **Negative control:** a test-only switch turns the sweep off, and every scenario above returns `Err`.

**Sign-off:** commits on main carry no `Signed-off-by`, and CONTRIBUTING says never to auto-sign AI-assisted work, so these commits are unsigned. A maintainer can add a sign-off if required.

Head: `aebbfa4`.

## Gates (build box the build box via box-run, `-p telos-harness --features plan-graph`)

| Gate | base `f7d0971` | head |
| --- | --- | --- |
| `cargo test` | 151 passed, 0 failed | 165 passed, 0 failed (14 new) |
| `cargo clippy --all-targets -D warnings` | red: 15 lints in `owner_floor.rs`, `read_floor.rs`, `session_io.rs` and `adaptations.rs` | red with the **same 15 lints**. The only difference is the byte size reported for the existing `adaptations.rs` enum-size lint (352 → 384), because `RecoveryPolicy` grew. No new lint |
| `cargo fmt --all -- --check` | red: pre-existing diffs across conduit, margin, telos-runtime and telos-harness | still red from the same pre-existing files. Every file this PR touches passes `rustfmt --check` |

The base clippy and fmt failures come from the box toolchain and code outside this change. Fixing them belongs in a separate PR, not this one.

🤖 Generated with [Claude Code](https://claude.com/claude-code)

### Review follow-up (review 6214341800)

The two new tests were committed first in `5feb668` and run red at `2a34094` on the box: 11 passed, 2 failed. The fixes are in `aebbfa4`.

- (a) Expiry is inherited, so an expired composite parent retires its open descendants.
- (b) A fail-on-lapse task stays retryable, cancellable and cascadable. A lapse now always drops the lapsed owner, and only a running attempt fails.
- Nits addressed:
  - claim lapses under `fail` are released, as explicit `fail` requires;
  - `debug_assert!` fires if the sweep does not settle within `MAX_PASSES`;
  - the upgrade note says that claims written before schema 8 get `claim_ttl_ms` only from their next claim.

Behaviour change in this round: a lapsed-failed task no longer keeps its owner.

## Reviews (1)

### Review by yokoszn - COMMENTED - 2026-12-07T00:56:14Z

## Independent review (item 270) at head `2a34094`: merge-ready. No gating findings.

**Gating findings: none.** Every claim in the description is borne out by the code and by the gates I ran myself, listed below. The non-gating items further down are follow-ups, not blockers.

### Gates (build box the build box via `~/.claude/bin/box-run`; box `df -m /` showed 30334 MB free before the run; clean `git archive` trees for each rev)

| Gate | base `f7d0971` | head `2a34094` |
| --- | --- | --- |
| `cargo test -p telos-harness --features plan-graph` | **151 passed, 0 failed** (13 test binaries) | **163 passed, 0 failed** (13 binaries, 12 new) |

These match the author's 151/0 → 163/0. I did not rerun clippy or fmt.

### Mutation check: each sweeper rule disabled in turn (in `maintenance.rs` at head, same command)

| Mutant | Change | Tests that go red |
| --- | --- | --- |
| m1 expiry off | `expires_at_ms` never due | `expired_tasks_and_their_claims_are_collected`, `expired_child_fails_its_parent…`, `service_maintenance_loop_runs_the_sweep`, `second_sweep…no_op`, `crash_between_sweep_and_write…` (5) |
| m2 heartbeat lapse off | lease check never due | `claimed_task_whose_owner_stops_heartbeating…`, `lapsed_running_task_fails…`, `schema_seven_running_task_reopens_and_lapses`, `second_sweep…`, `crash…` (5) |
| m3 claimed lease off | `leased` covers only `Running` | `claimed_task_whose_owner_stops_heartbeating…`, `claim_ttl_expires…`, `second_sweep…`, `crash…` (4) |
| m4 fail policy off | `Fail` treated as `Release` | `lapsed_running_task_fails_when_its_policy_says_fail` (1) |
| m5 claim TTL off | `claim_ttl_ms` never due | `claim_ttl_expires_a_claim_even_while_it_heartbeats` (1) |
| m6 timeout off | timeout never due | `second_sweep…`, `crash…` (2) |
| m7 auto-retry off | retry never due | `failed_task_with_retry_delay…`, `maintenance::tests::retry_delays_and_budget_are_applied_once`, `second_sweep…` (3) |
| m8 no fixpoint | `MAX_PASSES = 1` | `second_sweep_at_the_same_clock_is_a_no_op` (1) |
| m9 expired child does not fail its parent | roll-up line removed | `expired_child_fails_its_parent_and_blocks_its_dependants` (1) |
| m10 no `sweep_reason` from lapse | reason not recorded | `claimed_task_whose_owner_stops_heartbeating…`, `claim_ttl_expires…`, `schema_seven…` (3) |
| m11 retired guard off | `advance` re-expires expired tasks | `second_sweep_at_the_same_clock_is_a_no_op` (1) |

All 11 mutants are killed. These runs stopped at the first failing binary (the lib), so I reran m1 with `--no-fail-fast`. It also turns `tests/plan_graph.rs::sweep_action_expires_due_work_through_the_adapter_clock` red (lib 85/5, plan_graph 4/1).

The built-in negative control (`SWEEP_OFF`) passes at head. Precisely, it covers the 9 entries in `SCENARIOS`, not the schema-7 test or the adapter test. It also switches off the pre-existing roll-up, so the per-rule mutants above are the sharper evidence.

### Claims checked against the code

- Claimed and running leases lapse after `3 × heartbeat_interval_ms`. `on_lease_lapse` takes `release` (the default) or `fail`, and `work.sweep_reason` records the cause: `maintenance.rs` `lapse`/`advance`.
- `claim_ttl_ms` is measured from `claimed_ms`. `assign` sets it, and `assign` is the only place ownership is taken (`lifecycle.rs` 110, reached from claim at 313 and from go/start at 133). Pause, retry and release clear it. Zero is rejected by `validate`.
- `expires_at_ms` sets the terminal `Expired` phase. `retired()` covers it in `advance`, `cascade` and `open_nodes`. `ready` requires `Open`, `cancel` refuses an expired task, and roll-up treats an expired child as a permanent child failure.
- The fixpoint sweep journals one frame and is idempotent at the same clock (m8 and m11 confirm this). Roll-up runs once after the fixpoint. That is sufficient, because roll-up only produces completed tasks or permanent child failures, and `advance` does nothing further to either.
- The torn tail (3 bytes short) replays to a byte-identical journal and identical views.
- Schemas 1 to 8 are accepted in both `apply_plan_frame` and `events.rs`. Tests reopen schema 7 (`sweeper_tests.rs`), schema 2 (`plan_graph.rs:722`) and schema 1 (`plan_graph.rs:764`). `{"action":"sweep","now_ms":9}` is rejected through `deny_unknown_fields` on `PlanCommand`.

### Non-gating findings (follow-ups)

1. **An expired composite parent does not retire its descendants.** `lifecycle::ready` checks only the task's own phase and its blockers, not its ancestors' phase. So `go` and `next` keep handing out children of an expired parent whose result can never roll up. Cancel behaves the same way at base, but cancel has an explicit `cancel_cascade`, while expiry has no automatic counterpart. Suggest either retiring the open descendants on expiry or documenting it next to the "dependants stay blocked" sentence. (Found by reading the code; not exercised by a test.)
2. **`on_lease_lapse: fail` with no `max_retries` and no `expires_at_ms` can strand a task permanently.** The lapsed owner is kept, and four paths are then closed:
   - only the owner may `retry` (`require_owner`);
   - `cancel` of an owned task needs that owner;
   - `cancel_cascade` refuses an assigned task;
   - the sweeper never auto-retries without `max_retries`.

   The owner is usually the agent that stopped heartbeating, so no one can retry, cancel or cascade the task, and its parent waits forever. This does not gate: the policy is opt-in, the default is `release`, and the doc states it. Still, consider releasing the owner on the fail path, letting an administrator retry, or rejecting `fail` without `max_retries` in `validate`.
3. Nit: the fail-on-lapse path fails a claimed task that never started, which explicit `fail` refuses ("only a running task may fail"). This is harmless, because `retry` accepts `Failed`, but the two paths now disagree.
4. Nit: running out of `MAX_PASSES` is silent. If a future rule ever cycles, idempotency would break without any error. A `debug_assert!` or an error on the last pass would make that visible.
5. Nit: claims written before schema 8 have `claimed_ms = None`, so `claim_ttl_ms` never applies to them until they are claimed again. The heartbeat lease still applies, as the upgrade note says. This is worth one clause in the upgrade paragraph.

Not done in this review: no push, approval or merge; clippy and fmt not rerun; Peregrine's pin bump (`5cd081e`) is outside this PR.

## Review comments (0)

## Issue comments (0)
