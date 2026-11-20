# W15 closure — Aeneas I: the first refined cores

Status: **closed 2026-09-25** (merged as `20cb346`). The pipeline is real, three properties are
proved on a frozen artifact, two are extracted with proofs owed, and the register is machine-gated.
Review exception recorded (MiMo dispatched fire-and-forget).

## Commits and artifact

Code: `ec58426` fragment cores + wiring · `605a91b` register + static gate + controls · `50c74c9`
docs · `c1aec5b` rrsi differential + proof-repo bundle. Proof history preserved in
`proof/intent-proofs.bundle` (`main@5cf5d13`). Frozen artifact: `proof/IntentProofs/Extract.lean`,
sha256 `d57234c1c77672f6b6fec0ab0621b7bedd9b7420a23e1d7db6241058104260c7` (matches every register
row). `lake build`: 1,708 jobs green on Charon `62585970` / Aeneas `557f7a15` / Lean `v4.31.0`.

## Task status

- **T1 pipeline smoke — done.** Charon → Aeneas → Lean commands frozen in `proof/README.md` and
  `proof/tools/extract.sh`; a float in the fragment refuses typed (`Invalid inputs for binop`).
- **T2 `edit_budget` — done (scoped).** `clamp_budget` proved: band, endpoints, monotonicity. The
  fallible table lookup moved to the boundary (`budget_table`); the fragment core is the clamp.
- **T3 `novelty` — extracted, proof owed.** `novelty_count` builds; the universal `0 ≤ ν ≤ n` +
  dedup theorem needs hand-written `loop.spec_decr_nat` invariants (Aeneas ships no loop exemplar).
  Differential fixture + control green.
- **T4 `path_jail` — extracted, proof owed.** `stays_inside` builds; the universal
  admitted ⇒ contained theorem awaits the same loop-invariant work. Escape fixtures differentially
  test the predicate against `resolve_within`.
- **T5 `prune_set`/stall — done.** `stall_at_spec`, `in_window_mono` proved.
- **T6 register + gate — done.** `proof/register.toml`, inert `#[pure_core]` macro crate,
  toolchain-independent `scripts/proof-register.py`, one authorized check line in `gates.py`, a
  `proof` recipe in the justfile.
- **T7 controls — done.** `scripts/w15-controls.py` (9 controls, all red); wired into the justfile
  by the integrator.
- **T8 W02 handoffs — done.** Dispatch funnel recorded as **Named trust** in `TRUST.md` #1 with the
  reason (gate is structural beyond counting; dynamic aliasing is not statically decidable);
  `resolve_within` is the single containment owner and the vendored `Permissions::allows_path` is a
  lexical backstop on already-jailed absolute paths (the ownership/order text lives in
  `path_jail.rs`; `TRUST.md` #2 records the conclusion).

## One-repo correction and hazard

The W15 agent's brief predated the owner's one-workspace decision and instructed an external proof
repo; it also **detected the integrator's symlink pointing into the active worktree and refused to
write through it** (good behaviour). Integration therefore folded the proof project into `proof/`
in-repo, removed `~/Workspace/intent-proofs`, preserved history in the bundle, and kept `.lake/`
untracked (7.3 GB local build cache, ignored by the copied `.gitignore`). Lesson recorded: after a
direction change, integrator MUST sync affected worktrees before dispatch.

## Next bounded task (owner: W16 or a W15b slice)

Prove the two owed universal theorems with explicit loop invariants and re-freeze the artifact
(hash changes → register + controls update). Also: R1 from the W02 recheck (`new_string` optional
in parse vs required in the schema), and decide whether `budget_at` returns to the fragment or
stays a boundary function.

## Recheck (2026-09-25)

MiMo's recheck (`ses_f28cfc6f5ffeA3vKj6fDuPDLQN`, `design/reviews/w15-xiaomi-recheck.md`) returned
**unblock**: the lakefile resolves in-repo (`cd proof && lake build` → 1,708 jobs), no external
repo references remain, the endpoints wording is "clamp identity at the band endpoints", the
stall-core control reddens the differential test, quantization saturates in the difference-safe
band, `raw_budget`/`edit_budget` boundary tests pass; `scripts/w15-controls.py` 10/10 red as
required and gates green.

Residuals recorded at recheck (all non-blocking, owned by W15b unless noted):

- `Spec.lean`'s `clamp_budget_mono` parenthetical ("the table is non-increasing along `t`") is a
  tested-not-proved claim; prove the table shape or reword it at the W15b re-freeze.
- ROADMAP's "frozen outside the code repo" wording is fixed (this commit).
- The `stall_at` register row now records the difference precondition (this commit).

## W15b addendum (2026-09-25) — the owed theorems are proved

The "Next bounded task" above is done (`docs/waves/w15b-theorems.md`, T1–T6):

- **Re-freeze:** `proof/IntentProofs/Extract.lean` re-extracted at `main` — the definitions are
  byte-identical to W15 (the whole delta is the `Source:` doc references; the W15 extraction ran
  against a pre-final draft of `components.rs`), new sha256
  `2c9979dc14e81394372a0acd83c8547e85ddebc92e912d84a8b339546be86e03`. The exact Charon/Aeneas
  command line is recorded in `proof/README.md`; the fragment is exactly `crate::cores::**`.
- **`novelty_count`:** `novelty_count_spec` (the exact first-occurrence count — both loops carry
  hand-written `loop.spec_decr_nat` invariants), `novelty_count_nonneg`, `novelty_count_le_len`
  (`ν ≤ n`), `novelty_count_le_distinct` (`ν ≤ |{distinct ids}|`). Explicit precondition
  `n = min(len ids, len counts, len structural) ≤ i64::MAX`.
- **`stays_inside`:** `stays_inside_spec` (`r = true ↔ contained`: at every prefix
  `#PARENT ≤ #NORMAL` — no `..` above the root — and no absolute reset),
  `stays_inside_contained`, `stays_inside_admits_inside`. Explicit precondition
  `len(kinds) ≤ i64::MAX`.
- **Controls:** `ctrl-w15-novelty-core` / `ctrl-w15-stays-inside-core` seed an overcounting /
  out-of-band mutant in the frozen artifact and redden `lake build` (the statements are false of
  the mutants, so no proof can exist — a seeded-defect check, not a vacuous one).
- **Residual fixed:** the `clamp_budget_mono` parenthetical now says the table shape is tested at
  the encoding boundary, not proved.
- Proof-repo history extended in `proof/intent-proofs.bundle` (head
  `03b8e7fac65159d0327118d0f9d152a040aabc59`, containing `Extract.lean` + the hand-written
  proofs); `proof/register.toml` records it per row along with the new artifact hash.
