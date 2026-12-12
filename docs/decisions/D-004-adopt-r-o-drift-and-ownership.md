# D-004 — adopt R-O, drift and ownership (the drift-check pre-merge gate)

**Status:** DRAFT for owner approval (AUTO-002/TELOS-RD-008 boundary).

```text
Decision ID: D-004
Gate: adoption of a gate policy and a pre-merge check (AUTO-003 proposal)
Decision: (recommended: PASS — for the owner to decide)
Evidence reviewed: F7-failures.md rows F7-17, F7-30, F7-06, M-01, M-25; META-ANALYSIS §4 class 4;
  sevengill/DRIFT-AUDIT.md findings as quoted in the ledger; docs/proposals/F7-RULES.md R-O spec;
  telos-harness/src/drift.rs, telos-hook/src/harness/drift_check.rs,
  telos-hook/tests/drift_check.rs
Unresolved objections: the merge-base bound defaults to 0 (rebase before any lane PR) — the owner
  may prefer a looser bound for in-flight lanes; the duplicate-module check is a file-name
  heuristic and misses semantic duplication (stated); M-25's semantic staleness (receipts pinned
  to changed upstream semantics) needs claim recheck_triggers, not this gate
Approved claim scope: (recommendation) telos-hook drift-check runs before every lane pull request
  and every done claim, as a pre-push hook and a CI job; it refuses: the base missing more than
  the bound (default 0) commits, a denylisted purged dependency re-introduced (apeiron:
  iotadb), an added file whose name the base already owns (unless --allow-duplicate), added
  evidence paths no claim row references, and receipt paths that do not resolve on the pushed
  ref; it fails closed when the branch cannot be judged
Approved next work: (recommendation) merge; wire the pre-push hook and the CI job on the lane
  repositories (apeiron, omnigenous); register the measured serving numbers as claim rows so the
  check has a register to check against
Budget or resource limit: git calls only; runs in seconds
Pass condition: the F7-17 shape exits 2 naming all five findings; the rebased, registered, pushed
  branch exits 0 (telos-hook/tests/drift_check.rs)
Stop condition: not applicable (mechanical gate; relax by decision only)
Owner: (the owner)
Reviewer: (fresh read-only review before approval)
Review date: (owner fills)
Recheck triggers: class-4 recurrence; the bound (0) proving too strict for in-flight lanes;
  landing of the claims registers it checks
```

Incidents stopped: F7-17 (all five sub-findings), F7-30 partially, M-01 partially (the duplicate
check is name-based and M-01's re-implementations were fresh files); F7-06's drift surface
partially (deployed-artifact freshness stays an interface: a serving receipt carrying the built
commit against the fix commit).

**Clause note (disclosed):** the claim-row clause is fail-open when `--claims` is not supplied —
it is skipped, visibly (`claims clause skipped` line printed), while the other four clauses still
judge. Supply the register on every run; the owner decides whether to harden it to mandatory.
