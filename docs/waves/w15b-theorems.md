# W15b — Owed universal theorems (novelty_count, stays_inside)

Status: filed, dispatchable. Parent: W15 closure "Next bounded task"; register in `docs/PROOF.md`.
RFC 2119/8174 (`docs/RFC-KEYWORDS.md`).

## Goal

Discharge the two `owed` rows in `proof/register.toml` (`novelty_count`, `stays_inside`) with real
Lean theorems — loop invariants where the functions loop — against a re-frozen artifact at the
current `main`, and update the register, the artifact hash, and the control family. No `owed`
remains on these two rows.

## Entry

W15 merged (in-repo `proof/`, artifact sha256 `d57234c1…`, three clamp/stall proofs green).
W20/W25/W26-fix/… may merge during the wave, but the proof fragment covers
`telos-core/src/cores/**` only; if that is true (verify with the Charon invocation), their
merges cannot invalidate the extracted fragment.

## Files owned

`proof/**` (Extract.lean, `IntentProofs/**`, `register.toml`, `README.md`,
`intent-proofs.bundle`), a new control script or the W15 one (`scripts/w15-controls.py`),
`docs/PROOF.md` status rows and the W15 closure addendum. No behavior changes under `crates/**`;
a comment-level `#[pure_core]` annotation is the only allowed edit there (flag it).

## Environment

`source ~/.local/share/intent-toolchain/env.sh` (Charon `62585970`, Aeneas `557f7a15`,
Lean v4.31 + mathlib). The main workspace's `proof/.lake` is fully built; in a fresh worktree
seed the cache before editing — e.g. hardlink it
(`cp -al /home/socol/Workspace/intent/proof/.lake <worktree>/proof/.lake`) and confirm
`cd proof && lake build` completes in seconds, or run `lake exe cache get`. Keep targets and
temps off `/tmp`.

## Tasks

- **T1 Reconnaissance.** Confirm both functions in the frozen `Extract.lean` and in the current
  sources; determine whether re-extraction is required and record the Charon/Aeneas command line
  used. If the frozen artifact already carries the functions unchanged, prove against it.
- **T2 `novelty_count`.** Prove meaningful bounds, not a trivial one: nonnegativity and an upper
  bound that fails on an overcounting mutant (e.g. `ν ≤ n`, and if the function counts distinct
  items, `ν ≤ distinct_count`). Use the Aeneas loop-invariant idiom (`loop.spec_decr_nat` /
  `loop.spec_decr`) for any loop; if the function is a fold, prove the accumulator invariant.
- **T3 `stays_inside`.** Prove containment under its stated precondition; make the precondition
  explicit in the theorem and in the register `algebra` string. The statement MUST fail on a
  mutant that lets an out-of-band value pass.
- **T4 Re-freeze.** Record the new `artifact_sha256`, the `proof_repo_commit` for the commit that
  contains the new `Extract.lean` + proofs (update the bundle per `proof/README.md`), and fill
  `proofs = [...]` on both rows.
- **T5 Controls.** Add mutation controls (`ctrl-w15-novelty-core`, `ctrl-w15-stays-inside-core`)
  that seed an implementation or statement defect and require the proof/differential test to
  redden, attributable by name; extend the W15 control script; all controls red-on-removal.
- **T6 Regressions.** Keep the three existing W15 proofs and the W15 controls green.

## Acceptance

```
python3 scripts/proof-register.py        # no owed on the two rows, hashes real
python3 scripts/gates.py                 # green (proof_register included)
python3 scripts/w15-controls.py          # all controls red as required
cd proof && lake build                   # green
```

`docs/PROOF.md` status table updated (three statuses only, no new category).

## Proof boundary

This is the proof work W15 deferred; a theorem stated so weakly it cannot fail on a mutant is not
acceptance. If proof search stalls, report the goal state rather than weakening the statement.

## Out of scope

W24's Aeneas rows (a separate slice); any fragment beyond these two functions; `crates/**` behavior.
