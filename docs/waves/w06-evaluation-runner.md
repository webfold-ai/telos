# W06 — Evaluation runner + paired seeds (RRSI protocol subsumed)

Status: filed, dispatchable. Parent: `docs/ROADMAP.md` W06. RFC 2119/8174 (`docs/RFC-KEYWORDS.md`).

## Goal
A paired-seed evaluation runner that subsumes the RRSI evaluation protocol under the harness-effect
safeguards (arXiv:2609.11987): task-clustered paired significance, family-wise delta thresholding,
two-endpoint grading with non-compensatory completion guards, treatment exposure tracking,
served-model drift pre-flight, and pre-declared stratum floors.

## Entry
W01 (`intent agent -p` loop with provider adapters), W02 (tools and pipeline), and W04/W05 (store
and stable prefix) merged. Depends on decisions D10–D14 of `docs/EVOLVER.md`. W25's boundary
decision (`docs/waves/w25-closure.md`) records the persisted pid+job-id marker as the prerequisite
before an evaluation measures a long-lived shared record; until that marker exists the runner MUST
measure only in-process fresh per-trial logs (the basis on which W25's process-owned freeze was
accepted).

## Files owned
`telos-core/src/eval/**` (new), a new `eval_cmd.rs` under `crates/intent-cli/src/`,
the controls harness (now the `w06` recipes in `crates/intent-cli/src/tooling/control_catalog.json`).

## Tasks
- **T1 Suite registry.** `Suite` registry defining smoke, evolve, held-out, and OOD splits per
  interaction mode and user class (runner, scorer, weights, guards, baseline δ); suite task
  membership MUST be frozen by content hash at round start, and the selection rule MUST be
  recorded in the round manifest.
- **T2 Paired schedule and task clustering.** Paired task/seed schedule shared by incumbent and
  candidate across k trials; destroyed or crashed trials MUST score as `missing = 0` with the full
  denominator (a candidate cannot gain by destroying difficult trials); round-level significance
  statements MUST use task-clustered paired tests (bootstrap over tasks) as the primary statement,
  with naive run-pair counts recorded as supplementary only (D10, G7).
- **T3 Family-wise delta.** Candidate family threshold adjustment `delta_family = a(m_t) * delta_1`,
  with `a(m) = sqrt(2 * ln m)` for `m >= 2` and `a(1) = 1`, clamped to the empirical max-quantile
  from the calibration record when present; candidate count `m_candidates` and `delta_family` MUST
  be recorded in the evaluation receipt (D10, G1).
- **T4 Two-endpoint grading and censoring.** Offline oracle grades the patch present at cancellation;
  the evaluator MUST report two distinct endpoints: `correctness` (scored from the patch against the
  test suite) and `completion` (terminal mix: `completed`, `ceiling`, `agent_error`, `infra`);
  time-censored trials enter their own stratum and MUST NOT be scored as zero correctness; candidate
  selection MUST enforce a non-compensatory completion guard bounding ceiling-hit rate, p90 wall-clock
  duration, and median tool calls; an evaluation round halted by `eval_budget_exceeded` (D5) is
  report-only and MUST NOT update the ratchet `M_t` or historical state (D12, G3).
- **T5 Treatment exposure.** Per-component `fired` counters tracked across all trials of the round;
  any candidate edit whose touched components never fired in any trial (`fired == 0`) is marked
  `unexercised` and MUST NOT feed candidate selection (D11, G2).
- **T6 Served-model drift gate.** Pre-flight gate verifying served model identity (normalized dated
  snapshot) and pinned route/quantization before any scored evaluation phase; any mismatch MUST
  refuse execution and abort scoring; gate verdict and `served_model` string MUST be recorded in the
  receipt (D13, G4).
- **T7 Usage semantics and cost reconciliation.** Provider usage capability declared as
  cache-inclusive or cache-exclusive; composition fixture asserts that inclusive input tokens are not
  double-counted against cache read/write tokens; missing or unrecorded usage MUST be recorded as
  `cost_unknown = true` and bounded pessimistically (D2), never treated as zero; when billing APIs
  are absent, cost ratios MUST be labelled `observed usage; billed ordering unresolved` (D14, G5).
- **T8 Declared strata and post-hoc partition guard.** Evaluation strata (user class and workload
  type) MUST be declared in the constitution `Φ` before the round begins; partitions formed after
  inspecting the evaluation panel are labelled `post-hoc` and MUST NOT feed candidate selection;
  the evaluation receipt MUST record `strata` and the count of partitions considered (G6).
- **T9 Controls harness.** Fixtures and harness (now the `w06` recipes in the catalogue) implementing
  falsifiable negative controls for all nine harness-effect failure modes (`ctrl-w06-c-g1-family-delta`
  through `ctrl-w06-c-g8-claim-level`).

## Controls
- `ctrl-w06-c-g1-family-delta`: must fail when `delta_family` factor `a(m_t)` is dropped or single-candidate `delta_1` is used for `m >= 2` candidates.
- `ctrl-w06-c-g2-unexercised-edit`: must fail when a candidate whose edit never fired (`fired == 0`, `unexercised`) is admitted to selection.
- `ctrl-w06-c-g3-ceiling-pass`: must fail when a ceiling-cancelled run with an oracle-passing patch is scored as zero correctness or missing.
- `ctrl-w06-c-g3b-truncated-round-no-ratchet`: must fail when a round halted by `eval_budget_exceeded` updates the ratchet `M_t` or historical state.
- `ctrl-w06-c-g4-served-model-drift`: must fail when an eval run executes against an unpinned or drifted served model route without the pre-flight gate refusing.
- `ctrl-w06-c-g5-cache-inclusive`: must fail when cache-inclusive input tokens are double-counted against read/write cache token counts in usage composition.
- `ctrl-w06-c-g6-post-hoc-partition`: must fail when a stratum partition defined post-hoc feeds candidate selection or overrides a pre-registered floor.
- `ctrl-w06-c-g7-task-clustered`: must fail when significance is computed from naive pooled run pairs instead of task-clustered bootstrap intervals.
- `ctrl-w06-c-g8-claim-level`: must fail when an aggregate-only solve rate report is emitted without completion endpoints and observed-usage cost labelling.

## Acceptance
Every displayed evaluation metric and receipt field recomputable from raw per-trial samples; runner
executes paired task/seed schedules in isolated worktrees with zero worktrees left behind and no git
lock contention under parallel k trials; denominator for destroyed or crashed trials remains the full
scheduled trial count (`missing = 0`); evaluation receipt `eval.json` populates all contract fields
(`m_candidates`, `delta_family`, `fired`, `unexercised`, `endpoints` including `correctness_rate`,
`terminal_mix{completed,ceiling,agent_error,infra}`, `ceiling_hits`, `p90_wall_us`,
`tool_calls_median`, `censored`, `served_model`, `usage_semantics`, `strata`); calibration record
verifies N≥30 paired base re-runs and detects injected noise at known σ; all nine controls
(`ctrl-w06-c-g1-family-delta` through `ctrl-w06-c-g8-claim-level`) red-on-removal. The evaluation
artifact carries a versioned `schema` field; every external consumer (`docs/TRUST.md` #15) MUST pin
that version and refuse on mismatch, and a missing field MUST refuse rather than default to zero.

## Proof
`evaluate::aggregate` (weighted `S`, missing = 0 full denominator, fixed-point/integer moments) is
an Aeneas proof candidate per `docs/ROADMAP.md` §4; a new pure core MUST get a `docs/PROOF.md` row
before merging. Task-level bootstrap resampling and float summaries are named trust with property
tests.

## Out of scope
Proposer, critic, and round loop mechanics (W07); attribution scoreboard and trace ranking (W08);
multi-host distributed evaluation runners.
