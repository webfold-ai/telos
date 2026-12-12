# D-006 — adopt R-V, review verdicts (not_run, never zero findings)

**Status:** DRAFT for owner approval (AUTO-002/TELOS-RD-008 boundary).

```text
Decision ID: D-006
Gate: adoption of a gate policy (AUTO-003 proposal)
Decision: (recommended: PASS — for the owner to decide)
Evidence reviewed: F7-failures.md row F7-16 and the near-miss register (the stalled independent
  review recorded not_run); WF-RD-001 §16.5 REVIEW-001..006; META-ANALYSIS preamble; docs/
  proposals/F7-RULES.md R-V spec; floor_f7.rs r_v_line and the R-V rows of f7_table.tsv
Unresolved objections: telos enforces the VERDICT's honesty, not the runner — whether a review
  actually ran in a fresh read-only session is attested by the review tooling (review-loop /
  REVIEW-PROMPTS.md), and this floor only refuses a clean-review claim with no named reviewer
  session; the negation-phrase table is closed and tunable by decision
Approved claim scope: (recommendation) rank 0: a review claimed clean or zero-findings names the
  fresh read-only reviewer session ([reviewer <id>], reviewer:, or its session id); a reviewer
  that did not run is recorded not_run; judged on provenance documents and outbound reports
Approved next work: (recommendation) merge; the review-loop tooling continues to own the runner;
  nothing external
Budget or resource limit: none
Pass condition: "review came back clean with zero findings" exits 2; "not_run" and named-reviewer
  lines pass
Stop condition: phrase table misses a spelling the owner meets twice → extend REVIEW_NEGATIONS by
  decision
Owner: (the owner)
Reviewer: (fresh read-only review before approval; recorded not_run if it did not run — the rule
  this record proposes applies to its own approval)
Review date: (owner fills)
Recheck triggers: F7-16 recurrence; the review-runner landing session attestations telos could
  verify instead of trusting text
```

Incidents stopped: F7-16; prevents the class where an unverified clean state is reported as fact.
