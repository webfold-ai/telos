# Provenance — arXiv:2610.00885

Third-party preprint, retrieved as evidence. **Not project IP, not normative**
(`docs/RFC-KEYWORDS.md` §4). Do not cite as a requirement; cite the study note
`docs/study/forall-lean-agent.md` that summarises it.

| Field | Value |
|---|---|
| Title | Forall-Lean-Agent for Auditable Reasoning in Formal Mathematics and Software Verification |
| Authors | (per the arXiv abstract page; see the PDF) |
| arXiv | [2610.00885](https://arxiv.org/abs/2610.00885) (cs.AI; cs.LO; cs.SE) |
| Submitted | 2026-10-01 |
| Retrieved | 2026-10-05 |
| Licence | arXiv non-exclusive licence (per the abstract page) |

## Archived artefacts

| File | sha256 |
|---|---|
| `2610.00885.pdf` | `b0fbc8e5cf1c53157cf57ac0512a80f73ba8565356dff640f7d17bf54ddcf028` |

Retrieved with:

```sh
curl -sSL -o 2610.00885.pdf https://arxiv.org/pdf/2610.00885
```

Regenerate the sha256 row with `sha256sum` if this copy is refreshed; a changed digest is a
different paper and the study note MUST be re-derived.

## What Intent takes

Ideas only, no code. The **digest-bound acceptance** rule (verifier result + reviewer approval +
stored artifact bound to one digest; a mismatch invalidates acceptance) is the citation for
Intent's claim-admission rule and the `StaleArtifact` refusal;
its **fresh reviewer with no access to the actor's transcript** is the citation for the
separate-adjudicator primitive. The threats table (stored vs submitted proofs differed in 5 of 97
cases; 229 false-failure records from auth errors) is the failure catalogue for the same controls.
