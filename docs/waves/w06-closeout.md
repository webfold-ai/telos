# W06-closeout — the evaluation runner's contract, cores and group

Owner priority: M3 (the Evolver runs) is second only to M1. W06's pure cores and receipt fields
are built but disconnected; four acceptance items are unmet. This batch closes them, then the
closure record states honestly what W06 did and did not establish.

## I-W06-T10 — emit the eval.json contract fields

Goal: `eval.json` populates `m_candidates`, `delta_family`, `fired`, `unexercised`,
`endpoints.correctness_rate`, `ceiling_hits`, `p90_wall_us`, `tool_calls_median`, `censored`,
`served_model`, `usage_semantics`, `paired_seeds`; a missing input refuses rather than defaults
(`docs/TRUST.md` #15).
Files owned: `crates/intent-cli/src/suite_cmd.rs` (writer), `telos-core/src/eval/mod.rs`,
`crates/intent-cli/src/evaluation/suite.rs`.
TDD/control: drop `usage_semantics` from the writer with the value computed — the missing-field
refuses assertion reddens (recipe `ctrl-w06-c-evaljson-missing-field`, registered by the integrator).
Gate: `cargo test -p intent-cli --lib evaluation` (tests stay in `src/`; the frozen
the `evaluation_runner` target under `crates/intent-cli/tests/` must not change).

## I-W06-T11 — reconnect the eval cores to the build path

Goal: the runner constructs trials from real evidence and calls `aggregate`,
`classify_terminals`, `classify_censored`, `correctness_rate`, `verify_served_model`,
`compose_input_tokens`, `admit_exposure`, `admit_partition`, `admit_round_ratchet`,
`evaluate_primary_significance`, `delta_family_clamped` — the W06 safeguards become enforced
code (`AGENTS.md` §4.7).
Files owned: `telos-core/src/eval/mod.rs`, `crates/intent-cli/src/suite_cmd.rs`,
`crates/intent-cli/src/evaluation/decision.rs`.
Control: `ctrl-w06-c-g3-ceiling-pass` re-graded from library-only to path-exercised.
Serializes on `eval/mod.rs` with T10 — after it, before W08-T1.

## I-W06-T12 — the W06 group on the Rust runner

Goal: the nine `ctrl-w06-c-*` recipes execute in the disposable-shard runner; the live-tree
mutation hazard of the retired w06 Python consumer retires.
Files owned: `justfile`, `crates/intent-cli/src/tooling/control_catalog.json`,
`crates/intent-cli/src/tooling/route/registration.rs`.
Integrator-only (shared files). Control: removing one anchor pair turns the group run red.

## I-W06-T13 — decide the five owed proof rows

Goal: a recorded decision on `aggregate` (non-fragment types) and the `decision.rs` four: either
refactor `Trial` so `aggregate` extracts, or register them `Named trust` with the reason in
`docs/TRUST.md`. A grade change — the independent verifier or owner decides; the lane records.
Files owned: `docs/PROOF.md` §2 row, `proof/register.toml`, `telos-core/src/eval/mod.rs`
(only under the split-`Trial` answer).

## W06-CLOSURE

Goal: a closure record under `docs/waves/` records merged work, the nine controls, proof status, review
disposition, budget actuals and residual obligations — and MUST NOT claim W06 acceptance while
any of T10–T13 is open.
