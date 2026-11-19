# W26 closure — non-blocking streams

Status: **closed 2026-09-25** (merged as `dd1a947` + integration fixes `98a4c73`). Dispatch is
now a first-class, never-blocking stream operation; the last task of a session closes; cancel is
accepted-then-settled. Review exception recorded (MiMo dispatched fire-and-forget).

## Merged commits

`9096a97` `DispatchSpec` + `task_start` through the seam (C-O1) · `2a10cf5` pure
`schedule_ready`/`admit_dispatch` with `StreamCaps{4,16}`, depth cap, typed `QueueFull`/
`DepthExceeded` (C-O2) · `786c2b0` accepted-then-settled cancel, exactly one terminal per stream
(C-O3) · `dd1b09e` total `classify_notification` + `DigestCoalescer` (C-O4) · `1a0f7f0`
`task_status`/`task_result`/`task_wait` with D8 deadline charging (C-O5) · `02c9f2c`
reconstruct/recover Orphaned exactly once + **W24 `finish()` wiring** (C-O6) · `40564da` fork under
children with fold identity (C-O7) · `1909489` serialization round-trip + `scripts/w26-controls.py` ·
`02d6927` test work dirs off `/tmp` · `98a4c73` integration (overlay arms, register rule, W24
residuals).

## Deliverables

- `orchestrate/{mod,engine,schedule,notify}.rs`: `task_start` builds the existing `spawn` tool call
  through `seam::dispatch` and returns the receipt immediately; `schedule_ready`/`admit_dispatch`
  are pure, integer-encoded `#[pure_core]` functions with caps/depth and typed refusals;
  notifications classify totally (unknown ⇒ `Silent`) and coalesce into digests;
  `task_wait` is the only blocking primitive and charges the parent's deadline.
- Cancel: `settle_requested_cancelled` + `cancel_stream`, exactly one terminal event per stream,
  never-orphan across cancel.
- Lifecycle: `reconstruct`/`recover_orphans` exactly once; **`engine::finish_task()` calls
  `TaskTracker::finish()` at quiescence** (W24 obligation); fork reconstructs derived streams and
  the fold hash stays exactly-once.
- Six additive event kinds (`stream_dispatch/state/result/cancel/wait`, `digest`) on schema v1;
  `StreamDispatch` boxed to keep `Event` small; W04 replay unchanged.

## Controls and acceptance

Eight `ctrl-w26-*` controls red-on-removal with attributable diagnostics; the full battery on
merged `main`: 473 tests / 0 failed; fmt, clippy, gates, gates-controls, W02/W15/W24/W30/W26/W30
overlay controls, W03 control test and all design controls green.

## Decisions and obligations

1. **Register rows are owed, not borrowed**: `schedule_ready`/`admit_dispatch`/
   `classify_notification` carry `artifact_sha256 = "owed"` and `proofs = []`; `proof-register.py`
   now distinguishes *extracted-but-unproved* (real hash) from *not extracted* (`owed`).
2. **Module placement**: the brief owns `intent-agent/orchestrate` while `TRUST.md` #13 names
   `intent-core::orchestrate` — the brief was followed; W15b's Charon `start_from` must reach
   `intent_agent::orchestrate` (recorded).
3. `task_start` reuses the registered `spawn` tool rather than adding a wire tool name.
4. Extra additive kinds beyond the four named: `stream_wait` (D8) and `digest` (§1).
5. **The `finish()` obligation is now recorded in ROADMAP W27 and the W26 brief**, so a future
   harness that never flushes the final task reddens by review, not by accident.

## Residuals

- W15b must extract the three owed cores; until then no proof is claimed.
- Overlay interaction with programmatic cut-in arrival (queue is caller-fed) stays W27's.

## Fix pass (2026-09-25, merge `7a31acb`)

The review's four majors and two moderates were fixed forward, one commit per finding:

- `46a9c35` `terminate` is the single drain site for mid-flight child `tool_use` (never-orphan on
  completion and cancel, exactly once); `cancel_stream` records acceptance and delegates.
- `327c251` one lifecycle per content-addressed id (`DispatchError::Duplicate`).
- `b0ff144` `reconstruct` MUST NOT override a terminal state (`Cancelled` survives).
- `1463fbe` recovery requeue exactly-once across processes from the log.
- `103ab56` disjoint `schedule_ready.queued` + `promote_ready` (Queued→Running when a slot frees);
  the boot/quiescence driver call site stays W27's.
- `9d2e0d7` D8: `StreamBudget{deadline_mono_us, turn_budget_us}`, a wait grant of
  `min(timeout, remaining allowance, deadline_remaining)`; the caller (W27) parks.
- `418bb99` C-O5 widened plus a structural no-async-runtime check; a named residual stays W19's.

`python3 scripts/w26-controls.py` → **14 controls, all red-on-removal** with attributable
diagnostics, green after restore. Integrator verification on merged `main`: 553 tests, gates,
`--controls`, every control family and the design controls green. Recheck (MiMo,
`ses_f28b24915fferL7Cb2DZiObpqs`) dispatched fire-and-forget; the no-wait exception stands.

**Recheck verdict: unblock (2026-09-25).** All seven findings verified fixed on `main` with a
command and evidence each (drain at `engine.rs:419-430`, `Duplicate` at `engine.rs:281-283`,
terminal reconstruct at `engine.rs:724-733`, cross-process requeue, promotion at `engine.rs:449`,
D8 clamping + `MAX_WAIT_FRACTION_PERCENT = 10`, the widened C-O5 plus the no-runtime manifest
check, and the W02 ledger addendum); 14/14 controls red-on-removal, gates green. Residuals are
the documented W27 backlog/parking items and the W19 lexical-scan limit.

Fix-pass residuals: the W02 seam extension `settle_requested_cancelled` is recorded in the W02
closure; `MAX_WAIT_FRACTION_PERCENT = 10` is transcribed into `docs/EVOLVER.md` D8; the
over-cap-after-crash promotion backlog and the real parking/spent-time feedback stay W27's; the
`openai_compat` split-TCP flake stays W19's.
