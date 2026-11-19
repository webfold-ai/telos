# W27 — Loop-visibility contract

Status: filed, dispatchable after W05 and the W26 fix pass merge (both own files this wave needs).
Parent: `docs/ROADMAP.md` W27. RFC 2119/8174 (`docs/RFC-KEYWORDS.md`).

## Goal

Make the loop legible end-to-end: the `outcome`/`feedback` rows, first-class reasoning metadata,
guard/plan cut-in events, per-slice scores with additive receipt fields, `intent trace coverage
--json`, and the seeded-defect law — and discharge the W24 obligation that the **last task of a
session closes** (`TaskTracker::finish()` at stream/session quiescence).

## Entry

W04 (resume/fork fold), W24 (task boundary + tracker), W26 (streams + task fold), W05 (prompt
events), W26 fix pass (orchestrate lifecycle). Contract sources: `docs/DIAGNOSTICS.md` §1 (`outcome`,
`feedback`, `request`, `prompt_block`), §4 (loop pairing, calibration, seeded fixtures),
`docs/RECEIPTS.md`, `docs/study/comparison-protocol.md` §2.1, and the W03′ closure's payload list.

## Files owned

`telos-agent/src/model_loop.rs`, `telos-agent/src/orchestrate/**`,
additive `telos-agent/src/types.rs` payload fields, additive
`telos-core/src/clock/task.rs`, a new `trace_cmd.rs` under `crates/intent-cli/src/`,
`crates/intent-tui/**` rendering arms, tests, a new `w27-controls.py` under `scripts/`, and
additive rows in `docs/DIAGNOSTICS.md`/`docs/RECEIPTS.md` where already specified.

## Tasks

- **T0 Task closure (obligation).** Call `TaskTracker::finish()` at stream/session quiescence so
  the final task closes; record the close event once and only once across resume/fork folds.
- **T1 `outcome` / `feedback`.** Emit the generic `Started`/`Finished` pair for components without
  a specific row, and `feedback` with `source`, `subject`, `signal`, `attribution`, `split`
  (`Evolve|HeldOut|Ood|None`). Define the `SplitTag` predicate as a tested data invariant: a
  held-out-derived feedback tagged `Evolve` MUST be impossible (this is W17's dependency).
- **T2 `intent trace coverage --json`.** Pair every `Started` with its `Finished`; report coverage
  and name each gap by subject. A dropped `Finished` MUST appear as a named gap, never as silent
  100%.
- **T3 Per-slice scores + additive receipt fields.** Slices and scores attach additively; the
  hashed core of an existing receipt MUST be byte-stable when an additive field is added (the
  hash covers commit/inputs/raw rewards/tokens, not presentation fields).
- **T4 Reasoning first-class.** Replace the W03′ stopgap `reasoning:{lines,tokens,body}` payload
  with a first-class field (assistant payload or a `TraceEvent` subject); folded rendering stays
  unchanged; reasoning survives the resume/fork fold.
- **T5 Guard/plan cut-ins.** `guard_trip` / plan events carrying `rule`, `target`, `grant_window`
  (rendered `—` until now in the TUI); `Queue` is no longer the only source; no new keybindings.
- **T6 `expect_us`.** Tool estimates pair with `actual` rows; a missing estimate is unknown, never
  zero (the W20 calibration-note rule).

## Controls (C-L1…C-L5 and the seeded-defect law)

1. Remove the quiescence `finish()` ⇒ the last task stays open on the fixture (red).
2. Drop one `Finished` ⇒ `intent trace coverage --json` names the gap (red).
3. Tag a held-out-derived feedback `Evolve` ⇒ `SplitTag` control reddens.
4. Add an additive receipt field ⇒ the existing receipt hash changes (red); and reasoning payload
   survives a resume/fork fold (its removal reddens the fold test).
5. Quote a seeded defect per visibility class (a known injected defect the checks catch) —
   automation of the two-reviewer protocol itself stays W19 after seeded-defect validation.

## Acceptance

`intent trace coverage --json` is 100% on a clean run and names a seeded gap; every opened task
has a close at quiescence; old event logs replay unchanged (events additive on schema v1);
`cargo fmt/clippy/test --workspace`, `python3 scripts/gates.py`, and `python3 scripts/w27-controls.py`
green with every control red-on-removal.

## Proof

`SplitTag` is a data invariant (tested; `docs/PROOF.md` W27 row). The task fold is W24's integer
core; no new Aeneas claim in this wave.

## Out of scope

W19's review automation; Evolver economics (W21); any new key or overlay surface (calm law).
