# W15b closure — owed universal theorems

Status: **closed 2026-09-25** (merge `8b7238f`, branch commits `fbd3dfe`…`de3a06e`). Both
`owed` rows are discharged with real theorems, the artifact is re-frozen, and the register carries
no `owed` on them. Reviews follow the no-wait policy (`docs/DIRECTION.md`).

## Deliverables

- **Re-extraction** (`fbd3dfe`): `crate::cores` extracted with Charon → Aeneas → Lean at the
  current `main`; the definitions are byte-identical to W15's artifact (the delta is `Source:`
  references that now match the committed sources). Re-frozen `Extract.lean` sha256
  `2c9979dc14e81394372a0acd83c8547e85ddebc92e912d84a8b339546be86e03`; the fragment is exactly
  `crate::cores::**`, so W20/W25/W26 merges cannot invalidate it.
- **`novelty_count`** (`e7b3023`): `novelty_count_spec` (exact model: the number of
  first-occurrence edits `j < n` with `structural[j] ∧ counts[j] = 0`, proved through both loops
  with `loop.spec_decr_nat` invariants), `novelty_count_nonneg`, `novelty_count_le_len`,
  `novelty_count_le_distinct`.
- **`stays_inside`**: `stays_inside_spec` (`r = true ↔ contained`: at every prefix
  `#PARENT ≤ #NORMAL` and no `ABSOLUTE` reset), `stays_inside_contained`,
  `stays_inside_admits_inside`. The preconditions (`n ≤ i64::MAX`, `len(kinds) ≤ i64::MAX`) are
  explicit in the theorems and the register `algebra`.
- **Statement honesty**: three seeded mutants (overcounting `+2`, dedup scan disabled,
  `..`-above-root admitted) each make `lake build` red — the statements are false of the mutants.
- **Controls** (`e9a789d`): `ctrl-w15-novelty-core` and `ctrl-w15-stays-inside-core` seed a defect
  in the **frozen artifact**, require `lake build` red, and restore in `finally`; the family is
  12/12 red-on-removal.
- **Re-freeze** (`bff52fd`): rows carry the new hash and `proofs = [...]`;
  `proof_repo_commit = 03b8e7fac65159d0327118d0f9d152a040aabc59` with the history in
  `proof/intent-proofs.bundle` (verified complete from a fresh clone). Also fixed the W15 residual:
  the `clamp_budget_mono` table-shape claim is reworded to "tested at the encoding boundary, not
  proved".

## Verification (merged `main`)

```
python3 scripts/proof-register.py   green (no owed on the two rows)
python3 scripts/gates.py            green
python3 scripts/w15-controls.py     12/12 red as required
cd proof && lake build              Build completed (1,710 jobs)
```

## Review

Dispatched to MiMo (session `ses_f28336466ffemrkjBNj1Ahkz7S`) fire-and-forget at merge; the no-wait exception is
recorded. Proof work is reviewed by statement-honesty and artifact-truth probes, not by trust.

## Residuals and hazards

- **Shared-HOME toolchain incident**: a concurrent `cargo miri` session populated
  `~/.cache/miri/lib/rustlib` mid-wave and a second extraction run failed (E0514: `std` resolved
  from the miri sysroot under Charon's pinned nightly). The recorded first run is authoritative;
  the artifact was restored from its `proof/tools/_gen` output and re-verified by hash and build.
  Re-extraction should be re-run when `~/.cache/miri` is quiescent; it cannot affect the frozen
  artifact's definitions (byte-identical to W15's).
- W25/W26 rows remain `owed`/not extracted (their own future extraction slice); their stale
  "(W15b extracts)" wording was corrected.
- `ctrl-w15-register-missing-hash` anchors the full clamp row (brittle across re-freezes);
  redesign noted for the next proof slice.

## Recheck (unblock, 2026-09-25)

MiMo (`ses_f28336466ffemrkjBNj1Ahkz7S`, `design/reviews/w15b-xiaomi.md`) verified the merge on
`main`: `lake build` 1,710 jobs; 12/12 controls red; register and gates green; three independent
mutations (first-occurrence condition destroyed, `NORMAL` depth +2, over-strict `PARENT`) each
redden the right theorem; `novelty_count_spec` traced branch-for-branch as an exact model;
`stays_inside_spec` is a real iff with both directions falsifiable; the preconditions are required
and stated; the artifact hash matches all five extracted rows and a fresh bundle clone honors the
registered commit; the re-freeze is byte-verified against W15's artifact (definitions identical).
The shared-HOME miri hazard does not weaken the artifact's authority.

Minor residuals: no shipped control reddens the `←` direction of `stays_inside_spec`
(`ctrl-w15-stays-inside-strict` for the next proof slice); `ctrl-w15-register-missing-hash`
anchors the whole clamp row (brittle across re-freezes); the W10 `stale_ratio_permille` register
comment wording is fixed with this closure.
