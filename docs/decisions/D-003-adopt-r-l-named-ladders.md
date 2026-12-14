# D-003 — adopt R-L, named ladders and traffic

**Status:** DRAFT for owner approval (AUTO-002/TELOS-RD-008 boundary).

```text
Decision ID: D-003
Gate: adoption of a gate policy (AUTO-003 proposal)
Decision: (recommended: PASS — for the owner to decide)
Evidence reviewed: F7-failures.md rows F7-29, F7-22, M-12; META-ANALYSIS §4 class 3 and §9 ("I
  called the weight ladder, the KV code and the file rows one thing"); docs/proposals/F7-RULES.md
  R-L spec with its stated limits; floor_f7.rs r_l_line and the R-L rows of f7_table.tsv
Unresolved objections: the conflation as such (three ladders named as one) is prose; the rule
  forces each byte claim to NAME a ladder and an artifact, which surfaces conflations but parses
  none; machine-admission prose is exempt (that is R-H's class) — the boundary is the escape
  table and the owner should confirm it
Approved claim scope: (recommendation) a byte or capacity claim about KV or weights names its
  ladder (weight format, KV carrier, file rows) and the artifact for the bytes-per-unit on the
  same line; an impossibility claim carries the traffic figure (bytes per token, from which
  tier); rank 0, provenance documents and outbound reports
Approved next work: (recommendation) merge; nothing external — this class closes in telos
Budget or resource limit: none
Pass condition: "1M context is impossible on 21 GiB of f16 KV" exits 2; the same line with a
  traffic figure passes; ladder+artifact lines pass
Stop condition: capacity prose the owner judges operational gets refused repeatedly → extend
  R_L_ESCAPES by decision, never by agent edit
Owner: (the owner)
Reviewer: (fresh read-only review before approval)
Review date: (owner fills)
Recheck triggers: class-3 recurrence; any new tiered-system claim refused
```

Incidents stopped: F7-29, F7-22 (bytes clause), M-12.
