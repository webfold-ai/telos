# D-002 — adopt R-S, split discipline

**Status:** DRAFT for owner approval (AUTO-002/TELOS-RD-008 boundary; binding only on the
owner's decision).

```text
Decision ID: D-002
Gate: adoption of a gate policy (AUTO-003 proposal)
Decision: (recommended: PASS — for the owner to decide)
Evidence reviewed: F7-failures.md rows F7-03, F7-04, M-03, M-04, M-18; META-ANALYSIS §4 class 2;
  docs/proposals/F7-RULES.md R-S spec and its stated limit; floor_f7.rs r_s_line and the R-S rows
  of f7_table.tsv
Unresolved objections: a named split ("on the chat split") does NOT satisfy the rule — that is
  deliberate (two named splits were F7-04's mismatch) and will refuse some honestly-written
  lines until the writer adds a digest or the like-for-like phrase; whether one human-readable
  split name plus a digest is required, or the digest alone, is the owner's call
Approved claim scope: (recommendation) a comparison or generalisation claim carrying a number
  carries a split digest of the scored unit ids on the same line, or the like-for-like phrase;
  two different digests in one comparison are refused; in-sample worded as predictive is refused
  outright; judged on provenance documents and outbound reports, rank 0
Approved next work: (recommendation) merge; webfold-research files the C12 ledger check
  (fit_digest ∩ split_digest = ∅, cross-arm comparisons need equal digests) — telos cannot see
  run records, only the text
Budget or resource limit: none beyond hook cost
Pass condition: F7-03's and F7-04's shapes exit 2 with the R-S tag; digested and like-for-like
  lines pass
Stop condition: a legitimate like-for-like comparison is refused for lack of the exact phrase twice
  → widen SPLIT_DIGEST_MARKERS, do not weaken the two-digest deny
Owner: (the owner)
Reviewer: (fresh read-only review before approval; not_run if it did not run)
Review date: (owner fills)
Recheck triggers: class-2 recurrence; C12 landing; any refusal the owner judges over-broad
```

Incidents stopped: F7-03, F7-04; M-04 partially (R-S fires only when the claim carries a listed
compare word; a bare reproduction claim is not a trigger). M-03 and M-18 partially.
