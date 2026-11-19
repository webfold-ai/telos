# W27 closure — loop visibility

Status: **closed 2026-09-25** (merge `962ca77`). The loop now closes its last task at quiescence,
pairs outcomes with named gaps, refuses held-out→Evolve feedback by construction, carries
first-class reasoning, and renders guard/plan/estimate payloads from events. Reviews follow the
no-wait policy (`docs/DIRECTION.md`).

## Merged commits

- `a519c69` additive payloads + first-class reasoning (`payloads.rs` with `pub use` in `types.rs`,
  `providers::TurnResponse.reasoning`, SSE `reasoning_content`).
- `7c4b52f` task fold, outcome coverage, the `SplitTag` invariant, receipts core (T0/T1/T2/T3/T6).
- `38d8c55` `intent trace coverage --json` (T2).
- `db2f343` quiescence task close, outcome pair, cut-in/estimate rendering (T0/T1/T4/T5/T6).
- `7eb0f44` seeded controls, docs, `just controls` wiring.

## Deliverables

- **T0 task close**: `model_loop` stamps `task_open`/`task_close` via `TaskTracker::finish()` at
  quiescence, seeding the fold from the durable prefix (`tracker_from_log`) so a resumed/forked
  log closes exactly once; `Orchestrator::{quiesce,from_log}` expose the same for the stream engine.
- **T1 outcome/feedback**: the generic `Started`/`Finished` pair for components without a specific
  row; `feedback` with `source`/`subject`/`signal`/`attribution`/`split`. `SplitTag` is a const
  pure predicate and `FeedbackEvent::new` is the only public constructor; fields are private and
  `Deserialize` routes through the same check, so `(HeldOut, Evolve)` returns
  `Err(SplitViolation)` on every path (a hand-written line is a decode error) and W17 can depend
  on it.
- **T2 `intent trace coverage --json`**: every outcome keyed by subject; unpaired rows become named
  `CoverageGap`s; an empty log is `coverage: null` (unknown, not 100%); a gap exits non-zero.
- **T3 receipts core**: hashed core defined with slice/predicted/actual/feedback additive fields
  and the byte-stability rule (adding a presentation field leaves the core hash unchanged).
- **T4 reasoning**: first-class wire payload with legacy replay of the W03′ stopgap; survives the
  resume/fork fold.
- **T5 guard/plan cut-ins**: `guard_trip`/`plan_proposed` payloads rendered from their events
  (rule/target/grant_window), consumed by the TUI queue.
- **T6 `expect_us`**: estimates pair with `actual`; a missing estimate is unknown, never zero.

## Controls (quoted)

```
controls: all W27 controls red as required
```

`ctrl-w27-c-l1-last-task-close` (the quiescence finish flushes nothing ⇒ the last task stays
open), `ctrl-w27-c-l2-coverage-gap` (a dropped `Finished` becomes a silent 100%),
`ctrl-w27-c-l3-split-tag` (held-out-derived feedback tagged `Evolve`), `ctrl-w27-c-l4-receipt-hash`
(an additive field enters the hashed core), `ctrl-w27-c-l4-reasoning-fold` (reasoning skipped on
the wire), `ctrl-w27-c-l5-guard-source` (a fabricated guard rule instead of the payload).

## Integrator verification (merged `main`)

```
cargo fmt/clippy                    ok
cargo test --workspace              passed: 592 failed: 0
python3 scripts/gates.py            green; --controls all red as required
all control families                red as required (W02/W05/W15/W20/W24/W25/W26/W27/W30 + overlays)
design controls                     calm / language / keymap green (no key added)
```

## Review

Dispatched to MiMo (session `ses_f289cc219ffemwnq1NmPMobx2b`) fire-and-forget at merge; the
no-wait exception is recorded. A blocking finding becomes a dedicated fix pass plus recheck.

## Deviations and judgment calls

- `TurnResponse.reasoning` and the SSE `reasoning_content` delta are additive fields on the
  provider boundary (a necessary extension); old v1 logs replay through a legacy fallback.
- Additive payloads moved to `crate::payloads` (with `pub use` in `types.rs`) to keep the frozen
  interface file inside the 1200-line budget; every `intent_agent::types::*` path is unchanged.
- Integration hygiene: a W27 reviewer probe was briefly captured by an integrator `git add -A`;
  the affected local merges were rewritten before push so no seeded state entered the history, and
  the rewritten tree was verified byte-identical to the verified content.

## Residuals (non-blocking, owned)

- `feedback`, `guard_trip` and `plan_proposed` are schema + predicate + rendering; their emitter
  call sites (approvals/Evolver paths) belong to W02/W21.
- `Orchestrator::quiesce` has no live stream-driver caller yet; the production session path
  (`model_loop`) does close its tasks.
- The receipts core has no producer yet; W11/W21 are the consumers.
- **Discharged**: the `prompt_block`/`response` emitter wiring recorded in W20's closure. W20b
  (merge `37320da`) emits those rows on the production loop path —
  `telos-agent/src/model_loop.rs:371-386`, plus the typed abort-row `emit_request` at
  `:423` — and `docs/waves/w20b-closure.md` carries the end-to-end receipt. INT-W27-R1 re-verified
  it: gates green, `python3 scripts/w20-controls.py` exit 0, `cargo test -p intent-core` green, and
  `ctrl-w20b-dt1-emission-omitted` reddens as the mutation control when emission is removed. The
  other rows in this section stay open.

## Review and fix pass (block → recheck)

MiMo's review (`design/reviews/w27-xiaomi.md`) blocked on two findings, both fixed in `2e8e619`
and `eead0f0` (merge `45c0360`):

- **F1 `SplitTag` bypass**: `FeedbackEvent`'s fields are now private with accessors and the only
  public constructor is `new`; `Deserialize` routes through a wire shadow plus `TryFrom` that calls
  `new`, so a JSON line tagging held-out-derived feedback `Evolve` is a typed decode error that
  fails replay closed (probed: exit 1 with the `inadmissible split` message). A compile-fail
  doctest pins the privacy.
- **F2 unmatched-finished gap**: a stray `finished` now has a fixture (`coverage` arithmetic,
  named `unmatched_finished` gap, exit 1) and a seeded control (`ctrl-w27-c-l2b-unmatched-gap`)
  that reddens when the gap loop is dropped.

Controls grew to eight, all red-on-removal; verification on merged `main`: 609 tests / 0 failed,
gates green. The reviewer's process note about the integrator's local-history rewrite is accurate
and already recorded above; the final reachable tree is correct and no seeded state was pushed.
A recheck is dispatched fire-and-forget.

**Recheck (unblock, 2026-09-25).** MiMo (`ses_f28824cd2ffepQlXiivbfOR3jc`,
`design/reviews/w27-xiaomi-recheck.md`) closed both findings: the compile-fail direction was shown
with an external probe (`E0451: fields … are private`) and the doctest, a replica with `pub`
fields accepted the literal as the negative control, and decode/`eventlog::replay` both refuse the
inadmissible line with the typed message while an admissible old v1 log re-serializes
byte-identical; a stray `finished` yields the named `unmatched_finished` gap with correct
arithmetic and exit 1, and the reviewer's own seed reddens the new test. 8/8 controls
red-as-required, gates green, T0/T2–T6 probes all hold. Residuals: `coverage:1.0` can sit beside a
named gap (low, recorded); the compile-fail negative direction is a replica probe rather than an
in-tree `pub` seed (read-only constraint).
