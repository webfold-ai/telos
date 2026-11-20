# W24 closure — time awareness

Status: **closed 2026-09-25** (merged as `612a4f2`). Clock triad at the append seam, the
comparison-protocol **task boundary**, honest estimates, and deterministic rebuild. Aeneas rows
are **owed, not claimed** (toolchain unavailable). Review exception recorded (MiMo dispatched
fire-and-forget; Gemini lane quota-dead).

## Merged commits

`6821fa6` triad + `clock_anchor` at the append seam · `298b2a8` `classify_gap` + resume/suspend ·
`a5af556` estimates + log-ratio calibration · `27c1ea8` timeview markers M1–M4 · `eb694f8` task
identity · `aa80670` deterministic durations/estimates rebuild · `6ef18bf` C-T1…C-T5 + task-close
controls and the `just controls` wiring.

## Task boundary (what the comparison needs)

- `Event.task_id: Option<TaskId>` as a **common field**, omitted when `None` — never task 0; the
  sampled triad (`mono_us`/`boot_us`/`wall_unix_ms`) is the second additive common group on
  schema v1 (absent ⇒ omitted, never `0`).
- `EventKind::TaskOpen { turn }` / `TaskClose { reason, active_us, wall_us, wall_uncertain }`;
  identity and instants come from the common fields.
- `TaskTracker` folds abstract task events → `{Opened, Extended, Closed, Truncated}`:
  user-on-quiescent opens; steer/child/switch/cancel/scheduled extend only; close at the
  `mono_us` of the last terminal turn/stream; abandonment is a truncated stratum;
  `completed_wall()` p50/p90 excludes `wall_uncertain` and truncated.
- Interface left for W27: `pub type TaskId = u64`; W27's `Started`/`Finished` payloads carry the
  same common `task_id`.

## Proof status (explicit)

Lean is present; **Aeneas/Charon are not** (`AENEAS_HOME` unset, no binaries on PATH).
`classify_gap` and the calibration counting/unknown rule are integer-encoded with C-T2/C-T3
mutation controls, and the `docs/PROOF.md` rows are marked **owed**. W15 MUST pin the toolchain
and close these rows before any proof claim; no `lake build` evidence is asserted.

## Controls and acceptance

C-T1 clock discipline · C-T2 suspend-vs-active · C-T3 unknown ≠ zero · C-T4 marker boundary ·
C-T5 rebuild determinism · task-close — all red-on-removal, wired into the justfile's `controls`.
On merged `main`: 295 tests / 0 failed; fmt, clippy, gates, gates-controls, W02 controls, W24
controls, and all design controls green.

## Deviations accepted (recorded)

1. **Files-owned extended** by necessity: `eventlog.rs`, `host.rs`, `telos-agent/tests/mock_loop.rs` for the
   append seam and deterministic-clock injection (default `OsClock`, `set_clock`/`anchor`,
   `open_with_clock`; the mock-loop property pins a `FakeClock`).
2. **serde-flatten collision:** `task_id`/`mono_us`/`wall_unix_ms` live only in the common
   `Event` fields — payloads omit them. This is the canonical shape.
3. `FakeClock` lives in `intent-core` so core and integration tests share one implementation;
   `domains/tiny/fixtures/clock/wall-step.json` is the C-T1 fixture.
4. **Loop wiring deferred to W27:** installing the tracker and stamping `task_id` at
   `TurnInput` admission is the loop's job; W24 froze the interface (no `orchestrate/**`, no
   `intent-tui`, no new stream kinds).

## Addendum (integration)

Under concurrent wave builds, cargo contention can make `w02-controls.py` report `restored tree
is not green` spuriously; a serialized re-run is green and this is recorded in the W02 closure
addendum. **W19 MUST serialize or lock control-harness execution.**

## Budget

Within the wave's ceiling; the five-run archive is unchanged.

## Fix-pass dispositions (MiMo block)

`3b6673f` close at max(terminal mono), non-positive/unknown ⇒ truncated · `9284941` close gated on
live turn identity · `c9a55fa` a late child dispatch defers the close · `f138511` wall strata with
p99/mean · `c462d66` true boot-relative `boot_us` (`CLOCK_BOOTTIME`, `/proc/uptime` fallback; a
process-relative fallback on non-Linux is a *named degradation*, never a fabricated 0) · `89cdb33`
fallible clock sample, no zero-substituted wall · `ac9aaf2` `clock_anchor` emitted first and
`clock_step` on violation · `11c7fb1` calibration doc + order-stable tie-break · `df6b18f`
tool-suffix placement enforced and `Cancelled` reachable · `2807abd` Aeneas wording owed.

**Interface obligations carried forward:**
- **W26/W27 MUST call `TaskTracker::finish()` at stream/session quiescence** — the one-step
  deferral means the last task of a session remains open otherwise (see W26's brief).
- Non-Linux hosts still need a true boot source; the fallback is named.
- API: `ClockSource::sample() -> Option<ClockTriad>`; `EventLog::triad/anchor` return `Option`.
