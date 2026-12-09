# PR #87: plan-graph sweeper: an expired parent retires its descendants; a lapsed fail lease ends the owner's hold (Orca item 270)

- Author: yokoszn
- State: closed (merged)
- Created: 2026-12-07T23:04:42Z
- Merged: 2026-12-08T02:18:45Z
- Closed: 2026-12-08T02:18:46Z
- URL: https://github.com/webfold-ai/telos/pull/87
- Head: hubert/sweeper-closeout-270 @ 43494dba6a501cdadd3366b5971ba77138ecddf8
- Base: main

## Body

Fixes the two defects the independent review of #86 found, which were not fixed before that PR merged.

## (a) An expired composite parent now retires its descendants

`retire_below_expired` walks the graph in durable creation order and retires every unfinished
descendant of an expired task **in the same sweep**, with `parent_expired` as the reason. Any claim
is dropped and recorded as `previous_owner`; a completed child keeps its result. Because parents
precede their children in creation order, one ascending pass reaches the whole subtree, including a
child decomposed *after* the parent expired — so `go`, `next` and `ready` hand out nothing beneath an
expired parent, and retired claims no longer report file conflicts.

## (b) A lapsed lease ends the owner's hold under either policy

Chosen option: **the lapse path ends the owner's hold and records a named reason** (`heartbeat_lapsed`
/ `claim_expired`), rather than refusing the policy at task creation.

Why: the parity target is PlanDB `src/db/sweeper.rs` at `ccc37155`, whose sweeper *reclaims* — it
releases ownership after three missed heartbeats. PlanDB has no `on_lease_lapse` policy and no
creation-time validation of recovery policies, so refusing `on_lease_lapse: fail` at creation would
be a Telos-only rule with no PlanDB counterpart, and it would forbid a legitimate policy combination
instead of fixing the strand. Reclaiming ownership on a lapse is the behaviour PlanDB actually has.

Concretely, `on_lease_lapse: fail` now records `previous_owner` and drops the owner. With no owner
left to ask, `retry` and `cancel` accept any actor that presents the claim's generation, and an
editor can `cancel_cascade` the task — so a task with neither `max_retries` nor `expires_at_ms` is no
longer stranded. `release()` no longer clears a recorded `previous_owner` when there is no owner to
take, so a sweeper retry after a lapse keeps the lapsed owner on the record.

This changes one existing assertion: `running_task_fails_on_lapse_by_policy` asserted the lapsed
owner was kept, which is the defect. It now asserts the owner is released and recorded as
`previous_owner`.

## Tests

Two new scenarios, red at the first commit and green at the second:

- `expired_parent_retires_its_open_descendants` — an expired composite parent retires its open
  descendants, a late child, and a claimed grandchild; `go`/`ready` hand out none; a second sweep
  changes nothing and writes no frame.
- `lapsed_failure_without_retries_is_not_stranded` — after a fail-policy lapse another actor can
  retry (stale generation refused) and cancel, a third actor can claim, and an editor can cascade.

Both are in `SCENARIOS`, so the existing negative control requires them to fail with the sweeper off.

## Box gates

`cargo test --locked --offline -p telos-harness --features plan-graph` on the build box
(`-p` one package, own `CARGO_TARGET_DIR`, `--locked --offline`):

| | passed | failed |
| --- | --- | --- |
| before (main `92854ec` + the two new tests) | 163 | 2 |
| after | 165 | 0 |

The before figure is the review's 163/0 at the #86 head plus the two new tests.

Revert checks, one per fix, each run once:

- removing the `retire_below_expired` call from `sweep` → lib 91 passed / 1 failed, the only failure
  being `expired_parent_retires_its_open_descendants_so_go_hands_out_none`.
- restoring the #86 `lapse` branch (owner kept) → lib 90 passed / 2 failed, the failures being
  `lapsed_fail_policy_task_without_retries_or_expiry_is_not_stranded` and the updated
  `lapsed_running_task_fails_when_its_policy_says_fail`.

`cargo clippy --locked --offline -p telos-harness --features plan-graph --lib` reports the same 15
warnings as main, all in untouched files (`owner_floor.rs`, `read_floor.rs`, `session_io.rs`,
`adaptations.rs`); none added. `cargo fmt --check` drift elsewhere is pre-existing; the files this PR
touches are fmt-clean.

## Docs

`docs/NATIVE-WORKSPACE.md`: the `on_lease_lapse` table row and the expiry paragraph now describe the
new behaviour, and the PlanDB comparison notes that ownership is reclaimed on a lapse under either
policy. **The sweeper was not on that file's "missing" list** — the "Verification and deliberate
gaps" section never listed it, so nothing was removed; only the behavioural description changed.

Orca item 270.

## Reviews (0)

## Review comments (0)

## Issue comments (0)
