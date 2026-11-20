# I-W24 — Time awareness (wave brief)

Status: filed, not dispatched. Parent: `docs/ROADMAP.md` W24. Normative language: RFC 2119/8174
(`docs/RFC-KEYWORDS.md`). Entry dependency: W04 (schema v1 with recovery fields).

## Goal

Every event carries the clock triad; durations and estimates are honest (unknown ≠ zero);
markers M1–M4 reach the model only at turn tails and tool suffixes; and a task — a
`TurnInput::User` admitted on a quiescent main stream — is a first-class measured subject via
`task_id` + `task_open`/`task_close`.

## Entry condition (MUST be merged before T1)

- W04: event schema v1, the claim-aware append path, and the `resume` recovery fields
  (`docs/waves/w04-store-resume-fork.md`; `docs/DIAGNOSTICS.md` §1 `resume`).
- `docs/ARCHITECTURE.md` §10 time discipline (triad, anchor, marker boundaries) is the normative
  source; `docs/DIAGNOSTICS.md` §1 and §2.5 define the fields and the two typed tables.
- The task unit is defined by `docs/study/comparison-protocol.md` §1.1/§2 (evidence) and
  ROADMAP W24 (requirement); TTFT is already emitted by W01.

## Files owned

- `telos-core/src/clock/**` — triad sampling, `clock_anchor`/`clock_step`, `classify_gap`.
- `telos-core/src/timeview/**` — `format_dur`, markers M1–M4, calibration notes.
- `telos-core/src/calibration/**` — log-ratio scoring, counting/unknown rule.
- `telos-agent/src/types.rs` — additive common clock fields + `task_id`, and the additive
  `clock_anchor`/`clock_step`/`task_open`/`task_close` event kinds, coordinated with W04's v1.
- `domains/tiny/**` — `FakeClock` fixtures.
- MUST NOT touch `intent-tui` (W03′ renders), `telos-agent/src/tools/**` (W02),
  `telos-agent/src/orchestrate/**` (W26), or any normative doc.

## Tasks

- **I-W24-T1 — clock triad + anchor.** `mono_us`/`boot_us`/`wall_unix_ms` sampled together at
  every append; `clock_anchor` opens every run; `mono_us` non-decreasing, and a violation emits
  `clock_step` without silently reordering the log (`docs/ARCHITECTURE.md` §10). TDD: `FakeClock`,
  monotonicity, wall-step-mid-tool leaves `duration` unchanged. Control **C-T1** clock discipline
  (wall-step fixture) — `docs/study/design-synthesis-2026-09-25.md` §6.
- **I-W24-T2 — `classify_gap` + resume/suspend.** Total map to
  `{Active,Idle,Suspended,NotRunning,Unknown}`; suspend = wall advances > boot by >60 s; wall MUST
  NOT be differenced except cross-boot/offline intervals, which carry `wall_uncertain` and MUST
  NOT be scored (`docs/ARCHITECTURE.md` §10). TDD: wall gap 4 h / active gap 12 m. Control **C-T2**
  suspend vs active gap.
- **I-W24-T3 — durations/estimates + calibration.** Optional `expect_us` (`bash`/`task_start`);
  log-ratio `ln(actual/predicted)`, `typical_factor = exp(mean_abs_log_err)`, interval coverage;
  an unknown estimate MUST NOT score as zero error; `wall_uncertain` is a separate stratum
  (`docs/ARCHITECTURE.md` §10; `docs/DIAGNOSTICS.md` §2.5). TDD: unknown-exclusion, coverage.
  Control **C-T3** unknown ≠ zero calibration.
- **I-W24-T4 — markers M1–M4 (`timeview`).** M1 turn gap, M2 tool duration, M3 in-flight digest,
  M4 child completion; markers MUST append to turn tails/tool suffixes only and MUST NOT enter the
  frozen prefix; the calibration note appears only when `n ≥ 10`, throttled
  (`docs/ARCHITECTURE.md` §10; design-synthesis §2). TDD: golden per marker at fixed `mono_us`.
  Control **C-T4** marker goldens + append-only boundary.
- **I-W24-T5 — task identity.** `task_id` on every event plus paired `task_open`/`task_close`; a
  task is open on the first `TurnInput::User` admitted while the main stream is quiescent and
  closed when the turn and all transitively dispatched streams are terminal; continuations (steer,
  child, scheduled) MUST NOT open a new task; abandonment is a truncated stratum
  (`docs/study/comparison-protocol.md` §1.1/§2; `docs/ROADMAP.md` W24). TDD: open/close pairing,
  continuation, abandonment. Control: removing the close event breaks the per-task wall report
  (red) — `docs/ROADMAP.md` W24.
- **I-W24-T6 — rebuild determinism.** `durations`/`estimates` aggregates MUST be rebuildable from
  raw events, byte-identical across two rebuilds; aggregate keys MUST NOT contain wall clock or map
  iteration order (`docs/DIAGNOSTICS.md` §2.5). TDD: two rebuilds byte-compare. Control **C-T5**
  duration rebuild determinism.

## Falsifiable controls

C-T1…C-T5 from `docs/study/design-synthesis-2026-09-25.md` §6, plus the ROADMAP W24 per-task
close-event control — one per task, all MUST be red-on-removal.

## Acceptance

- Every displayed duration is recomputable from raw events; wall and monotonic strata never mix;
  `wall_uncertain` intervals are excluded from calibration.
- A per-task wall report (`task_open` → `task_close`) exists for completed tasks and excludes
  truncated tasks (`docs/study/comparison-protocol.md` §1.1).
- Every control red-on-removal; `just controls` runs all of them.
- `cargo fmt` + `clippy -D warnings` + tests green; `python3 scripts/gates.py` green.

## Proof

Resolved by the integrator 2026-09-25: `classify_gap` and the calibration counting/unknown rule
are **Aeneas (W24)** per `docs/PROOF.md` (with the `lake build` + refinement-mutation control);
`ln`/`exp` scoring, `format_dur` and markers M1–M4 are **Named trust** and owe no proof. The
earlier ROADMAP line (“Proof: none”) is superseded by the register, which is authoritative.

## Out of scope

Stream scheduling/cancel/digests and the `stream_state` timeline (W26); the `Started`/`Finished`
pairing contract (W27); the clock fields' display in the TUI (W03′ renders `timeview` output);
duration stat commands beyond the tables (`intent stats` is W20/W21); wall-clock UI (W29).
