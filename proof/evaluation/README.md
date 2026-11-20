# Evaluation decision proofs

This package extracts the executing Rust definitions from
`telos-agent/src/conversation.rs` and
`crates/intent-cli/src/evaluation/decision.rs` by absolute `#[path]`. It contains
no reimplementation of their decision bodies. Lean theorems in this package
state the contracts those extracted definitions satisfy.

## Arc

```text
SCOPE:      proof/evaluation/**; extract the five production functions and prove their registered integer/slice contracts; complete on fresh extraction, Lean build, source mutation red, and restoration green
REGISTER:   local obligation: algebra/refinement; excludes wire-scanner trust, string-ID scanning, serialization, OS behavior and performance
CORPUS:     docs/PROOF.md and docs/TRUST.md read; no matching registered theorem for these functions
REFERENCE:  /home/socol/Workspace/intent/telos-agent/src/conversation.rs::choose_suffix_cut and /home/socol/Workspace/intent/crates/intent-cli/src/evaluation/decision.rs::{terminal_code,score_step,selection_ready,fixed_score_micros}; derived from those definitions
GATE:      `proof/evaluation/run.sh`; 540-second whole invocation under bounded systemd scope and lane lock; initial red: MISSING (gate-first)
GRADE:     proved only after generated source builds and theorem links pass the closed Aeneas axiom cone; before: anchor
```

The extraction harness is a minimal Rust crate. Charon starts at each production
module in `src/lib.rs`; wrappers may select modules and names but do not restate
function bodies. Generated LLBC and Lean source are disposable outputs. The
reviewed proof source is kept beside the harness so extraction can be repeated.

## Contracts

- `choose_suffix_cut`: for the admitted domain, the returned index is in the
  allowed interval, is marked safe, and is the greatest safe index through the
  requested target. This proves the bitmap core only; the wire scanner that
  supplies the bitmap remains named trust.
- `terminal_code`: only a verified, untorn, single-finish, closed session maps
  the three recognized finish/outcome pairs to completed, ceiling, or cancelled;
  all other inputs map to infrastructure failure.
- `score_step`: every accepted transition increments the count; a graded trial
  adds its bounded reward and no missing count; an ungraded trial adds zero
  reward and increments missing. Invalid reward or arithmetic overflow returns
  `None`.
- `selection_ready`: true implies all five evidence flags are true.
- `fixed_score_micros`: a nonzero total and `passed <= total` produce the
  floor of the ratio in millionths; all other inputs return `None`.

The Lean development must use only the closed cone `{propext, Classical.choice,
Quot.sound}`. No new axioms, `sorry`, `admit`, unbounded reduction settings, or
theorems with invented premises are accepted. The mutation control edits a
throwaway copy of a production source file, requires the proof gate to fail for
the changed body, then restores the exact source digest and requires the gate to
pass.

## Tool identity and commands

Pinned tools: Charon `62585970fc75f61d83c7898ff8dfdd7edaa3c073`, Aeneas
`557f7a15f3b75e18ddae224fc65db0807b70acdf`, Lean `v4.31.0`, Mathlib
`fabf563a7c95a166b8d7b6efca11c8b4dc9d911f`. Source the local environment from
`/home/socol/.local/share/intent-toolchain/env.sh`. The extraction command and
bounded gate will be recorded after first execution; tool pins alone are not
evidence.
