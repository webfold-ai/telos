# FORALL-LEAN-AGENT — digest-bound acceptance and the fresh reviewer

> Evidence — not normative (`docs/RFC-KEYWORDS.md` §4). Source: arXiv:2610.00885, archived under
> `docs/study/papers/2610.00885/` (provenance there). Read with `docs/PROOF.md` (claim grades) and
> `docs/TRUST.md` (boundaries).

## 0. What it is

FORALL-LEAN-AGENT (2026-10-01): a frontend-agnostic framework for auditable reasoning in formal
maths and software verification. Compilation alone does **not** establish that a candidate proves
the intended statement under acceptable assumptions, so acceptance is bound to an immutable
artifact and checked by an independent reviewer.

## 1. Findings that bear on Intent

| # | Finding | What it means here |
|---|---|---|
| L1 | Acceptance binds **verifier result + reviewer approval + stored artifact to one digest**; a mismatch invalidates acceptance | The `identity` axis of the claim-admission rule. A proof is not accepted unless the digest the reviewer compiled is the digest on disk and in the submission. |
| L2 | **Stored and submitted proofs differed in 5 of 97 cases** (control: candidate digests + single-use sample directories) | The `measured ∧ ¬installed` / `StaleArtifact` debt state, in the wild. A reused sample directory silently swaps the artifact. |
| L3 | A **fresh reviewer with no access to the actor's transcript** recompiles and checks | The separate-adjudicator primitive: a resolver that cannot see the claim's provenance. |
| L4 | The verifier rejects statement weakening, name shadowing that changes resolution, disallowed axioms/imports, `native_decide`/`implemented_by`/`extern`, vacuous or circular constructions | The identity-and-vacuity rejection list; kin to Intent's "a check that cannot fail has no weight". |
| L5 | **229 false-failure records** from authentication errors (control: interruption status + resumable tasks) | An infrastructure failure must be a distinct terminal state, never a scored failure — the same rule as `EmptyCompletion`/`NoMovement`. |

## 2. What Intent takes

- **Digest-bound acceptance** into the claim-admission rule: a claim is admissible only if its
  resolver runs on the claimed identity and the artifact digest matches the live tree
  (`StaleArtifact` is the refusal). Mutating an approved candidate, replaying a stale receipt, or
  substituting another task's evidence MUST each be rejected.
- **The fresh reviewer** as the separate-adjudicator primitive already used for Sol reviews.

## 3. Caveats (stated, not assumed away)

The harness is unreleased and lacks repeated-run/component ablations, so its numbers are a design
reference, not a measured effect. Read it for the threats table and the acceptance shape, not for
an effect size.
