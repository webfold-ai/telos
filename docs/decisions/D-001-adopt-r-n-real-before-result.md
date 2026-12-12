# D-001 — adopt R-N, real-before-result

**Status:** DRAFT for owner approval (AUTO-002/TELOS-RD-008: an agent drafted this record and MAY
NOT adopt it; only the owner's decision makes it binding).

```text
Decision ID: D-001
Gate: adoption of a gate policy (WF-RD-001 AUTO-003 proposal; telos TELOS-RD-008 boundary)
Decision: (recommended: PASS — for the owner to decide)
Evidence reviewed: F7-failures.md rows F7-01, F7-02, F7-22, M-12, M-14, M-15, M-19, M-23, M-26;
  META-ANALYSIS §4 class 1 and §9 (the 28.9 %, 91 tok/s and mixed-quant numbers that reached the
  owner as results); docs/proposals/F7-RULES.md R-N spec; telos-harness/src/floor_f7.rs and the
  refusing rows of telos-harness/tests/f7_table.tsv
Unresolved objections: the where-marker list admits bare words ("real", "cited") that a writer
  could use loosely; the tag grammar is a closed table the owner tunes, and R-N judges provenance
  paths and outbound reports, not plan documents (stated limit, M-21)
Approved claim scope: (owner fills — recommendation) R-N is mechanical, rank 0, judged on
  provenance-bearing documents (claims, receipts, results, evidence, bench, paper, design notes,
  decision records, proposals) and on outbound report/PR bodies; explicit metrics trigger alone,
  percentage/speedup/size/latency triggers require model-measurement context; fixture,
  other-checkpoint and projection numbers stay advisory and may never be worded as the reference
  model's result; perturbed receipts back no numbers
Approved next work: (owner fills — recommendation) merge the branch; rebuild and reinstall the
  hook from main; file the claims-gate C11 check (where_measured per row, promotion needs
  file_sha256 + machine) in webfold-research. Disclosed surface consequence: judging R-N/R-S/R-L/R-V
  on `gh pr create|comment|edit` and `gh issue comment` bodies (see docs/proposals/F7-RULES.md
  "Judged surfaces") also runs the EXISTING R-A slip lint on those bodies — a widening of R-A's
  domain from `orca orchestration|bot` only. The owner approves that widening with this record or
  asks for R-A to be kept off the gh surfaces (a one-line change).
Budget or resource limit: none beyond the hook's existing cost; the table tests run in seconds
Pass condition: a number without a where-measured field in a judged surface exits 2 with the
  R-N tag and names the next action (rows 1-4 and 16 of f7_table.tsv stay red on main)
Stop condition: two consecutive merges land numbers that R-N passed but the owner judged
  untagged-in-spirit → re-open the rule, not the incident
Owner: (the owner)
Reviewer: (to be run: a fresh read-only review session per REVIEW-001/REVIEW-002 before approval;
  a reviewer that did not run is not_run, never zero findings)
Review date: (owner fills)
Recheck triggers: any incident class 1 recurrence; a false-positive rate the owner judges noisy
  (tune WHERE_MARKERS/MODEL_CONTEXT tables, not the rule); claims-gate C11 landing (R-N text
  floor stays as the outbound backstop)
```

Incidents this rule would have stopped: F7-01, F7-02, F7-22, M-12, M-14, M-19, M-23, M-26
(partially M-15, M-16, M-21 — M-15's origin document is not a judged path; M-16/M-21 caught on
the report surface only). Coverage: `docs/proposals/F7-COVERAGE.md`.
