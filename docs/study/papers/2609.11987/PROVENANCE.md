# Provenance — arXiv:2609.11987

Third-party preprint, retrieved as evidence. **Not project IP, not normative**
(`docs/RFC-KEYWORDS.md` §4). Do not cite as a requirement; cite the study note
`docs/study/harness-effect.md` that summarises it.

| Field | Value |
|---|---|
| Title | Harness or Model? Isolating the Harness Effect in Agentic Coding with a Contamination-Controlled Private Suite |
| Author | Mohsen Arjmandi |
| arXiv | [2609.11987](https://arxiv.org/abs/2609.11987) (cs.AI; cs.CL; cs.SE) |
| Submitted | 2026-09-08 (v1) |
| Revised | 2026-09-08 (telemetry correction) |
| DOI | 10.48550/arXiv.2609.11987 |
| License | arXiv non-exclusive license (per the abstract page) |
| Retrieved | 2026-09-30 |

## Archived artefacts

| File | sha256 |
|---|---|
| `2609.11987.pdf` | `28d47ba16972ba0247714ee657d50d231d50ac41481150e8908919e6e027d9ad` |
| `main.tex` | `42a048b32f0aee56804a5eb2dab70bd8bf96cacc6ac9073da3f37baaa70cfb88` |

The retrieved archive is the paper's LaTeX source (`main.tex`, `sections/`, `tables/`,
`figures/`, `main.bbl`) plus the published PDF. The paper's *replication package* (orchestrator,
grading oracle, reanalysis code, derived aggregates) is a separate artefact referenced but not
included here; the task suite is private and not released.

Retrieved with:

```
curl -sSL -o 2609.11987.pdf  https://arxiv.org/pdf/2609.11987
curl -sSL -o src.tar.gz      https://arxiv.org/src/2609.11987
```

Regenerate the sha256 rows with `sha256sum` if this copy is ever refreshed; a changed digest is a
different paper and the study note MUST be re-derived.
