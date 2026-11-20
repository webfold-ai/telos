# W08 — attribution + readjudicate

Programme: `docs/ROADMAP.md` §6 W08 + §7 M3 ("readjudicate reproduces"). W07's exit gate depends
on T1 here; the lead sequences W08/T1 before W07's exit when the two collide on `eval/mod.rs`.

## I-W08-T1 — `readjudicate` recomputes `S`/`C` and refuses

Goal: the round receipt carries `S`, `C`, `S_star`, `delta_S`, `delta_C`, `floor`, `delta_band`,
`rule_fired`, `guards`, `k`, `n_expected`, `missing`, `paired_seeds`, `decided_at`, `eval_job`,
`incumbent`; `readjudicate(receipt, raw_samples)` recomputes `S`/`C` **and** `correctness_rate`
from raw per-trial rewards/verdicts and returns a typed refusal on any mismatch of input,
sample, token count or chain (`docs/RECEIPTS.md`). Today raw samples are only hashed, so nothing
can be recomputed — this makes the hash binding load-bearing.
Files owned: `telos-agent/src/orchestrate/receipt.rs`; a new `raw.rs` under
`telos-core/src/eval/` (`RawSample { task, trial, reward_micros, weight, tokens }` with a
canonical order); `telos-core/src/eval/mod.rs` (the integer weighted-`S` recompute kernel,
`missing = 0`, full denominator).
Control: mutate one raw reward in the sample array → `Err(Mismatch)`; per `docs/ROADMAP.md` §6,
mutating only `inputs_hash` is not sufficient — a raw-reward **and** a token-count mutation must
both redden. Tests stay in `src/` modules (the `telos-agent/tests/` targets are frozen).
Additive-fields rule: existing `receipt_hash` values stay byte-stable
(`presentation_fields_do_not_change_the_receipt_hash`).

## I-W08/T2 — `predicted_affected` attribution scoreboard

Goal: rank candidates by their `predicted_affected` hypothesis against measured per-component
deltas. The data already exists (`EditRecord.predicted_affected`, `telos-core/src/history.rs`)
with no consumer.
Files owned: `telos-core/src/attribution.rs` (pre-declared empty by W07/T1),
`telos-core/src/history.rs`.
Control: remove the `predicted_affected` term from the ranking → a candidate that predicted
nothing but moved `S` ranks top and the test reddens. Reporting-only in round v0: if it ever
feeds selection it is a new selection signal and needs a `docs/EVOLVER.md` decision.

## I-W08/T3 — the `readjudicate` CLI surface

Goal: `intent readjudicate --receipt <path> --raw <path>` re-decides a stored round from raw
samples and exits non-zero on refusal; schema-version pinned; a missing field refuses rather
than defaulting (`docs/TRUST.md` #15).
Files owned: a new `readjudicate_cmd.rs` under `crates/intent-cli/src/`, one `main.rs` arm
(**serializes with W07/T4** — one writer per file; the lead picks the order).
Control: a mismatch branch that logs and continues → the exit-non-zero test reddens.

Each task: ≤90 min, gates ≤540 s under `build-slot --mem 3 --timeout 540 -- systemd-run --user
--scope -p MemoryMax=3G -p MemorySwapMax=0`; one writer per file.
