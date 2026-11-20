# W09 closure — daemon + scheduler

Status: **closed 2026-09-25** (merge `038bc2c`, branch commits `474835a`…`88ae568`). The companion
daemon is a long-lived session on the same loop; scheduled jobs and external events enter through
the same dispatch seam; a restart never loses or duplicates a job. Reviews follow the no-wait
policy (`docs/DIRECTION.md`).

## Deliverables

- **T1 `ModeProfile` as data** (`474835a`): a new `intent-runtime` crate with
  `{ModeProfile, Mode, ContextPolicy, Surface}`; `workspace | companion` select
  toolset/approval/sandbox/context/scheduler/surface, and the loop branches only on that data (a
  test runs both modes through the same `run_session` and compares record-kind sequences).
- **T2 one loop + durable inbox** (`5b2d4a8`): a single `run_session` invocation site
  (`Daemon::run_input`), `TurnInput::Scheduled`/`ChildEvent`/`Steer` consumed at step boundaries,
  a durable `inbox` claim/drain, no thread or async runtime (seeded `std::thread::spawn` reddens
  the structural test).
- **T3 pure scheduler** (`f4000f4`): `schedule_due` over integer views/caps with the fixed
  priority `Main > steered > Subagent > Task > EvalTrial`, disjoint admitted/deferred sets, typed
  `ScheduleError::QueueFull`, cron/heartbeat/one-shot parsing and due arithmetic, content-addressed
  job identity folded from additive `job` events (schema v1, legacy replay tested); a `schedule`
  tool adds/removes through the single dispatch seam.
- **T4 wake-on-event** (`5e8c435`, `88ae568`): `wake::wait_bounded` with a named
  `WAKE_POLL_INTERVAL_MS` and an injectable `Sleeper`; deterministic file-change and inbox-claim
  wakes.
- **T5 restart safety**: the running-job decision is made from the log; `requeue(reason="restart")`
  fires once and redelivery is a no-op. Evidence:
  `Submit → Start → (restart) Requeue reason=Some("restart")`, a second restart requeues nothing,
  `total_requeue_rows=1`.
- **T6 CLI**: `intent daemon run|status|jobs` (status/jobs read-only); the only TUI change is the
  additive `EventKind::Job` rendering arm; no chrome.

## Controls (quoted)

```
controls: all W09 controls red as required
```

`ctrl-w09-second-loop`, `ctrl-w09-lost-job`, `ctrl-w09-double-requeue`,
`ctrl-w09-priority-inversion`, `ctrl-w09-untyped-overflow`, and `ctrl-w09-busy-poll`
(the last reddens with `error[E0080]: evaluation panicked: a 0ms poll slice is a busy loop`).
All seeded, attributable, restored in `finally`.

## Verification (merged `main`)

```
cargo fmt/clippy                    ok
cargo test --workspace              passed: 745 failed: 0
python3 scripts/gates.py            green; --controls all red as required
python3 scripts/w09-controls.py     all red as required
```

## Review

Dispatched to MiMo (session `ses_f282fa800ffeFY1Q6VkciCdiCZ`) fire-and-forget at merge; the
no-wait exception is recorded. A blocking finding becomes a dedicated fix pass plus recheck.

## Residuals and notes

- `schedule_due` is pure and reuses the W26-registered `Priority` ranks but carries no
  `#[pure_core]` marker and no register row (no extraction available in this wave); no proof claim
  is made. Candidate for a future extraction slice alongside the W26 cores.
- `TurnInput::Scheduled` was implemented against the frozen W01 union (no field addition); the job
  definition lives in the additive `job` event, and old v1 logs replay.
- Per-tick turn numbering remains the W27 loop-driver concern (unchanged); cron uses a bounded
  4-year minute search, so an impossible expression resolves to the horizon rather than panicking.
- The pre-existing `openai_compat` split-TCP flake appeared once under parallel load and passed in
  isolation and on re-runs (W19's item).

## Review and fix pass (block, 2026-09-25)

MiMo's review (`design/reviews/w09-xiaomi.md`) blocked on two must-fix findings: cron fired once
per **tick** rather than per occurrence (8 runs of one minute in the reviewer's probe), and a
single poison-pill job aborted the whole tick (the `schedule` tool accepted an unparsable spelling
and `Daemon::tick` returned `Err`, so a due heartbeat never ran). Moderates: the wake path has no
production consumer, `SchedulePlan::deferred` is unreachable (vacuous disjointness), `due_at_us`
doc drift plus a missing `start` row on drain, and execution is at-least-once while the requeue row
is exactly-once. One loop, the fixed priority order, typed overflow, the horizon fallback, the
additive event kinds and ownership all checked out. The fix pass is dispatched
(`ses_f27b932b9ffeqcXLT0h39YhQHz`); a recheck follows.
