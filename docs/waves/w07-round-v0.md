# W07 — round v0 (the Evolver's first executable round)

Programme: `docs/ROADMAP.md` §6 W07 + `docs/EVOLVER.md`. A round that rejects every candidate
still exits green; acceptance to *accept* is gated on W06-T11/T5 and is not this wave's claim.

## I-W07-T0 — file the W07 brief (this file) — done at filing

## I-W07-T1 — round skeleton + history-conditioned analyst

Goal: `RoundState`, the stage enum in declaration order, and `analyst::diagnose(history, panel)`
proposing only components absent from `history.tried()`.
Files owned: new files under `telos-core/src/round/` (a mod that declares all six stage
submodules up front, and the analyst), `telos-core/src/lib.rs`
(add `pub mod round;` and, for W08-T2, `pub mod attribution;`).
Control: replace the `!tried.contains(component)` conjunct with `true` — the
"already-tried not re-proposed" test reddens (`ctrl-w07-c-history-conditioning-off`).
Gate: `cargo test -p intent-core --lib w07_analyst`.

## I-W07-T2 — proposer + critic

Goal: `proposer::propose(seeds, profile) -> Vec<Proposal>`, `critic::review(&Proposal) ->
Review` with a load-bearing veto; stage prompts as data (`round/prompts.rs`).
Files owned: new files under `telos-core/src/round/` (proposer, critic, prompts).
Control: `Review::veto` always false — "a vetoed proposal never reaches evaluate" reddens.

## I-W07-T3 — evaluate + selection stages

Goal: selection = floor → family-wise `delta_family` → completion guard → exposure →
partition bar → cost rule, each refusal named; evaluate maps W06 trial evidence onto the stage.
This gives the sixteen eval cores their caller.
Files owned: new files under `telos-core/src/round/` (selection, evaluate), `telos-core/src/eval/mod.rs` (pub widening only).
Control: reuse `ctrl-w06-c-g2-unexercised-edit` through the stage, not only the library.

## I-W07-T4 — the executable round (`intent round`)

Goal: one command runs analyst→…→selection on `domains/tiny`, writes one receipt per evaluated
candidate, and a held-out readout that is reporting-only.
Files owned: a new `round_cmd.rs` in `crates/intent-cli/src/`, one `main.rs` arm.
Control: feeding held-out into selection reddens `ctrl-w07-c-held-out-in-selection`.
Blocker (lead): `readjudicate` is W08 — the wave exit needs either W08-T1 first or a re-sequencing.

## I-W07-T5 — price the baseline (`B_eval`, `C_incumbent`)

Goal: `B_eval = r_eval · C_incumbent`, `r_eval = 1.0` in the calibration record.
Control: missing per-trial usage treated as zero instead of `cost_unknown` reddens (
`ctrl-w07-c-cost-lower-bound`).
Blocker (owner): the calibration record needs N≥30 paired base runs — a paid measurement.

Each task: ≤90 min, gates ≤540 s under `systemd-run --user --scope -p MemoryMax=3G
-p MemorySwapMax=0`; one writer per file.
