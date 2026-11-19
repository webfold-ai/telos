# W25 closure — model switching + role registry

Status: **closed 2026-09-25** (merge `72d5d3b`). Roles resolve from the W30 config
registry; a switch is admitted through one seam, priced through a `BreakPricer`, and refused
while an evaluation job is active. Reviews follow the no-wait policy (`docs/DIRECTION.md`).

## Merged commits

- `e1487d9` role registry with typed unknown-role errors (`telos-core/src/settings/roles.rs`,
  `resolve_role`, `RoleError::Unknown`/`Unset`, `ROLE_NAMES`, `POLICY_ROLE`, re-exports, owed
  `#[pure_core]` register row).
- `6bb634e` model switch: one admission seam, eval freeze, priced break (`model_switch.rs`,
  additive `EventKind::ModelSwitch` payload, `seam::admit_model_switch` + `check_eval_freeze`,
  loop arm, additive `log_overlay` rendering arm, `telos-agent/tests/w25_model_switch.rs`).
- `46084af` `intent model list|switch` CLI (`main.rs`, `crates/intent-cli/tests/w25_cli.rs`).
- `06838bf` falsifiable controls (`scripts/w25-controls.py`, `just controls`).
- Merge kept both the W20 `stats` and the W25 `model` dispatch arms and usage lines.

## Deliverables

- **Role registry**: roles (including `policy`) resolve to `provider/model` from the layered
  config; an unknown role is a typed error naming the known list; an unset role is distinct from
  unknown.
- **One admission path**: `TurnInput::ModelSwitch { model }` (frozen union respected) enters
  through `seam::admit_model_switch`; the "old" model comes from the session record, not the
  caller; the event carries old/new/reason/role; `reason`/`role` are admission context, not input
  fields.
- **Eval freeze**: while an evaluation job is active, a policy switch is refused at the dispatch
  seam with a typed error naming the job (the trust boundary in `docs/TRUST.md`).
- **Priced switch**: `BreakPricer::price_model_switch(old, new) -> Option<BreakPrice>`; `None`
  means no prefix change (unknown is never zero), `BreakPrice::micro_usd()` is integer
  (write − read) and recomputable from the event including `rate_version`. `LocalPricer` is the
  minimal local implementation this wave first shipped, so the switch was testable without W20;
  it was replaced by `RegistryPricer` after the closure — see the residual and
  "Post-closure merge" below.
- **CLI**: `intent model list|switch` operating on a session log; `--to` or role resolution;
  missing session is a usage error.
- **TUI**: exactly one additive 17-line rendering arm in `log_overlay.rs` (W26 precedent).

## Controls (quoted)

```
controls: all W25 controls red as required
```

`ctrl-w25-freeze` (remove the freeze ⇒ policy switch during an eval is admitted; refusal test
reddens), `ctrl-w25-break-pricing` (remove pricing ⇒ changed reference reports no price),
`ctrl-w25-unknown-role` (drop the finite map ⇒ unknown role falls through),
`ctrl-w25-switch-reason` (drop the reason from the event payload).

## Integrator verification (merged `main`)

```
cargo fmt --all -- --check        ok
cargo clippy -D warnings          Finished (no warnings)
cargo test --workspace            passed: 514 failed: 0
python3 scripts/gates.py          green
python3 scripts/w25-controls.py   all red as required
python3 scripts/w20-controls.py   all red as required
python3 scripts/cache_guard.py    98.7% >= 90.0% bound
```

## Review

Dispatched to MiMo (session `ses_f28c8e94effejuMJAGbmI8ruY0`) fire-and-forget at merge; the
no-wait exception is recorded. A blocking finding becomes a dedicated fix pass plus recheck.

## Residuals (non-blocking, owned)

- **Real `BreakPricer`**: **closed by `b47c000`** (see "Post-closure merge" below). As recorded
  at the closure: `LocalPricer` was a minimal integer implementation; the W20 versioned
  rate tables (`intent-core::stats::rates`) should implement the trait and the switch event gain
  its `rate_version` from them. Owner: the next diagnostics slice (W20b) or W27 when the loop
  emits request rows; recorded here so the merge point is not lost.
- **Register row** `resolve_role` (and the W20 integer cost math) still owe extraction into the
  frozen artifact; W15b owns the next extraction/re-freeze.
- **Flake observed**: `providers::openai_compat::tests::streams_over_http_with_split_tcp_segments`
  failed once under a full parallel `cargo test --workspace`; passes in isolation and on rerun.
  Unrelated to W25; W19 owns flake remediation.
- T2/T3/T4 share one commit because they are one coherent admission slice; noted as a judgment
  call.

## Fix pass (block, 2026-09-25, merge `64e512e`)

- `f452b9d`+`4bb184b` real process-owned eval state (`EvalGuard` + `static EVAL_STATE`; `SwitchCtx`
  no longer carries `active_job`; `run_suite` opens the guard and asserts its own policy freeze)
  and a consumed switch (the loop dials the per-request model from the record).
- `adf41ba` per-role current model from the session record; `old` is never caller-supplied.
- `d8ee0f1` role validation first on every admission path (`polciy --to …` exits 2, typed, no event).
- `a899798` a real `session_started` is required; a dangling-`model_switch`-only log is refused.
- `edef25e` price honesty: `LocalPricer::new -> Result`, negative/overflow refused, and the event
  carries cause/suffix/write/read/rate_version so micro-USD is recomputable from JSON.
- `e60bfa3` `ModelSwitch` documented as additive schema v1.1; `31bfd92` controls extended to 8.
- `30a0831` comment-only trim keeping `types.rs` inside the 1200-line budget.

Verification on merged `main`: 592 tests / 0 failed; gates; every control family green. Recheck
dispatched (`ses_f28941415ffepsXNROuJPhBjgy`). Judgment calls: the `log_overlay.rs` arm stays
(exhaustive match; rendering-only; accepted ownership exception); the eval guard is process-owned
and the cross-process boundary is the recheck's open question. Residuals: the intermediate fix
commits are not independently bisectable (hunks interleave; the tip is green); at this pass the
real `BreakPricer` remained the W20b merge point, closed later by `b47c000`.

## Recheck (unblock, 2026-09-25)

MiMo's recheck (`ses_f28941415ffepsXNROuJPhBjgy`, `design/reviews/w25-xiaomi-recheck.md`) verified
all five findings on merged `main`: the suite run opens the guard and prints
`eval job suite:… opened; policy model frozen`; a job-holding policy switch is refused naming the
job, and seeding `if false` in the seam reddens the real `intent run --suite` path; a critic
switch leaves `policy` at `mock/recorded` with `old` from the record; `polciy --to …` exits 2 with
the typed known-list error and an unchanged log; a dangling switch is refused (file byte-identical);
and the price JSON recomputes (`270−27=243`) from the event. 8/8 controls red-on-removal,
gates 10/10, `--controls` all red (the old missing `proof_register` control closed by `a2d184a`).

**Boundary decision.** The process-owned freeze is accepted for W25: the suite runs in-process
over fresh per-trial logs, a foreign tail-append breaks the `EventLog` seq chain and fails the
trial closed under the fixed denominator (it can only lower `S`), and every enforcement point is
inside the guarding process. The persisted pid+job-id marker is the named prerequisite before an
evaluation measures a long-lived shared record (recorded here, not a W25 block).

Residual: `admit_switch` still takes `current` — provenance is now a call-site convention (both
sites are record-derived); recorded as a minor for the next model-switching slice.

## Resolution note — persisted pid + job-id marker prerequisite (2026-09-30)

The boundary decision's named prerequisite landed:
- `EvalGuard::begin_record` persists `{pid, job_id, opened_at}` (`EventKind::EvalMarker`)
  to the append-only event log when measuring a long-lived shared record.
- A live foreign holder refuses with `SwitchError::ForeignEvalHolder` naming the live PID and job ID;
  `admit_model_switch` similarly respects active foreign holders on the record for policy switches.
- A stale holder (dead PID detected via POSIX liveness) is reclaimed with a receipted event
  (`EventKind::EvalReclaim`), and a clean release appends `EventKind::EvalClosed`.
- Control `ctrl-w25-live-holder` added to `scripts/w25-controls.py` (9/9 controls red as required).
- Unit tests: `marker_round_trip`, `live_holder_refusal`, `stale_holder_reclaim`, and
  `ctrl_w25_live_foreign_holder_refuses_and_stale_is_reclaimed` in `crates/intent-agent`.

## Post-closure merge — the W20 rate registry prices the break (`b47c000`, 2026-10-02)

This closes the "real `BreakPricer`" residual above. `RegistryPricer`
(`telos-agent/src/model_switch.rs`), backed by `intent_core::stats::rates::RateRegistry`,
replaces `LocalPricer::default()` at both production call sites —
`telos-agent/src/model_loop.rs` and `crates/intent-cli/src/main.rs` — and supplies the
`rate_version` the switch event records. `LocalPricer` remains as the minimal integer
implementation the tests build directly; it is no longer what a shipped switch is priced with.

- **Price**: `cost_write − cost_read` over the table of the model switched *away from* — the
  previous rate version — at that table's own `version`, with `suffix_tokens` recorded so the
  price recomputes from the event alone. `RateRegistry::versions()` enumeration per call,
  `O(#tables)`, on a one-switch operator path.
- **Delivery**: a rate-table directory of `rates/<provider>/<model>.json`, named by
  `--rates DIR` on `intent model switch` or by `INTENT_RATES_DIR`; the loop takes the environment
  only. A named directory that cannot be read or parsed REFUSES (the CLI prints `intent: load rate
  tables from <dir>: …` and exits failure); naming no directory leaves the registry empty, so
  every switch is unpriced.
- **Unpriced, never zero**: a model with no table — or a table whose `cache_write` is below its
  `cache_read` — is admitted with no price. `intent model switch` prints
  `price=unpriced (no rate table for <provider>/<model> …)`, or `price=none (no prefix change)`
  when the reference did not change.
- **Residual, still open**: no rate tables ship in-repo, so a switch is unpriced until a directory
  is given; `DEFAULT_BREAK_SUFFIX_TOKENS = 1_000` is a configured estimate that W27 replaces with
  the loop's measured prefix length.

`b47c000` records its own gate: `scripts/w25-controls.py` all controls red as required,
`cargo test -p intent-agent` 211 lib tests passed, `cargo test -p intent-cli --test w25_cli` 6
passed.
