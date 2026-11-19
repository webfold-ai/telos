# Evaluation integrity repair

Status: consolidation; epic acceptance OPEN. Historical dispatch records are
preserved in `artifacts/w06-consolidation/history/`. Current results and residuals
are in [the acceptance table](w06-acceptance-table.md).

## Intent

Repair compaction, timeout-as-rejection grading, uncontained trials and unchecked
archive summaries. Rust owns the evaluator coordinator and evidence accounting.
Python remains the frozen workload interpreter. Historical paid runs, task
membership, canonical corpus pins and the selection policy remain unchanged.
The owner authorizes consolidation into main; no push or new paid run is included.

## Contract

- Compaction retains the system/task prefix and complete tool exchanges.
- Oracle faults and incomplete observations cannot become measured zeros.
- Model-call ceilings preserve patch correctness with a fixed denominator.
- Corrupt terminal evidence and missing identities refuse acceptance.
- Missing namespace support refuses measurement rather than skipping isolation.
- Selection remains refused while authentication, calibration or exposure
  evidence is missing.
- Pure integer and bitmap cores use actual-source Aeneas extraction and Lean
  refinements. OS, process, IO, Python, compiler and wire-scanner behavior remain
  outside those proofs.

## Consolidation plan and executed arcs

Owner: root integrator. Base: `f0096e0a712b0dfcb6244d0758f4ea247c0f196f`.
All workers stop before final gates. Shared Cargo products use
`flock /tmp/intent-eval-cargo.lock`; controls mutate disposable copies only.

| Scope | Register and reference | Gate and control | Budget |
|---|---|---|---|
| `tooling/controls_route.rs`, `tooling/route/registration.rs`: frozen table relocation | planning/test; no canonical theorem; existing registration digest | `tooling_route_contract`: seven executed tests; altered registration/path/argv refusals; digest unchanged | 180 s |
| `evaluation/archive.rs`, `evaluation/tests/archive_censor.rs`: retain censor diagnostic and test parser | state/test; no IO theorem; `read_events` | direct valid/duplicate/stale/mismatched cases; private binding-guard removal fails, restore passes | 120 s |
| `providers/openai_compat.rs`: consume HTTP fixture body before close | test; no production provider change | workspace run exposed connection reset; actual stream/status tests after fixture repair | 540 s |
| `tooling_catalogue_native.rs`: private builds on workspace storage | test; no acceptance-population change | workspace run exposed tmpfs exhaustion; same five native catalogue tests, private source and targets retained | 540 s |
| formatting: disjoint batches of at most three Rust files | test; no theorem/domain changes | workspace fmt and clippy; no lint suppression | 60 s |

The initial registry relocation raced with an already-completed worker move;
its failed invocation has no acceptance weight. Recovery used the existing
native emitter and retained the exact frozen registration digest. The named
route tests check the recovered records. Earlier piped exit captures, primary
source mutation controls, premature dispatches and reconstructed pre-images
remain rejected; successor receipts do not erase those process failures.

## Verification boundary

The acceptance table records the actual final command exits. No timeout,
compiler failure, missing tool or zero-test filter counts as a successful control.
The 151-control campaign and complete `just ci` acceptance remain separate open
obligations. This commit consolidates usable implementation and scoped evidence;
it does not close the epic.

## Next bounded work

1. Establish production Cargo artifact/source binding and persist control witnesses.
2. Wire one production deadline through provider, tool host and loop; capture a
   stable partial patch before grading. Preserve four-case terminal attribution.
3. Execute the four Lean recipes in private pinned caches, repair the w09
   zero-test route, accept the complete 151 population within one campaign budget,
   then replace the twelve remaining Python control consumers.
4. Establish hostile oracle authentication and calibrated headroom before selection.
