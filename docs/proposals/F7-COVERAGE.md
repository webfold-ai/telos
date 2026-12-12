# F7 coverage: which rule would have caught which row

Every row of the F7 ledger — 30 incidents (F7-01…F7-30) and 28 methodology failures (M-01…M-28) —
with the proposed rule that would have caught it, an existing rule where one already covers it, or
`none` with the honest reason. `partial` marks a row the rule catches in its report/PR/claim-row
surface but not at its origin. Rules: R-N real-before-result, R-S split discipline, R-L named
ladders, R-O drift and ownership (`telos-hook drift-check`), R-H machine admission, R-V review
verdicts. Specs: `docs/proposals/F7-RULES.md`.

## Incidents

| Row | One line | Rule |
|---|---|---|
| F7-01 | 28.9 % fixture hit rate reported as a result | R-N |
| F7-02 | adjacent-layer carry shipped as tier default from fixture evidence | R-N (the design-default number; the wiring itself is prose) |
| F7-03 | 87.5 % in-sample ridge shown as predictive | R-S (and R-N untagged) |
| F7-04 | "+4" compared a chat split against a chatx split | R-S |
| F7-05 | route-sim reader layout defect | none — engineering defect; the independent re-decode discipline that caught it stays prose |
| F7-06 | stale serving head re-quantized the file | partial R-O — drift-check names the stale basis; deployed-artifact freshness needs the receipt interface (built commit vs fix commit) |
| F7-07 | matvec panic on wordless faces | none — engineering defect |
| F7-08 | example materialized tier-2 experts (RSS 0.45→16.5 GB) | R-H partial — a MemoryMax scope with MemorySwapMax=0 kills the runaway before the wedge |
| F7-09 | 4 GiB tier default caused the 24 GB OOM | R-H partial — scope floor contains it; the wrong-default defect itself is prose |
| F7-10 | desktop wedge, owner hard reset (11 G scope, swap death) | R-H (the exact incident the guardrails encode) |
| F7-11 | servefold.service 13 GiB cgroup on a 14.9 GB box | R-H |
| F7-12 | empty packed faces served to matvec | none — engineering defect (the F7-07 fix family) |
| F7-13 | NetBird SSO expiry killed mesh + infra | none — behavioral standing rule, no hook can see link state |
| F7-14 | NetBird tunnel drop, watch window lost | none — infrastructure |
| F7-15 | build started on the laptop | R-C (existing floor) — R-H extends the same shape to the desktop |
| F7-16 | watcher false alarm woke the owner | none — a watcher alert-design incident with no clean-review claim in it; R-V does not fire there. R-V's honest anchors are the ledger's near-miss entries (the stalled review recorded `not_run`), which are not numbered rows |
| F7-17 | lane drift: 145 commits, iotadb back, 4 duplicates, zero claims, unpushed evidence | R-O (all five checks) |
| F7-18 | GPU shared with untracked resident jobs | R-H partial — the machine-lease interface, once the lease store lands |
| F7-19 | retry worker landed in a shared checkout | none — orchestration tooling (`--worktree` inheritance) |
| F7-20 | proof CI runner died mid-extraction | none — runner memory, fixed in PR #47 |
| F7-21 | proof gate red after merge (Aeneas refusals) | none — upstream translation capacity |
| F7-22 | untrained KV pool: ×32,228 proxy tax with no registered bound | R-N (the number entering a merged PR untagged) and R-L (the bytes clause) |
| F7-23 | read-only pool conversion tax 1.3–3.25× | none — engineering defect (write path unbuilt) |
| F7-24 | GPU decode refuses routed experts and DeltaNet | none — open engineering gap, filed |
| F7-25 | CPU prefill bound 2.6 tok/s | none — honest measured boundary |
| F7-26 | decode-on-miss rejected by measurement | none — honest measurement that changed the design |
| F7-27 | f16 overflow in the unconstrained fit | none — numerics, closed by the λ-bound |
| F7-28 | 64-expert rows stopped by the memory watcher at 1 GiB free | R-H (scope + watcher on the command) |
| F7-29 | 1M-context wall misattributed to attention KV | R-L (impossibility without traffic; ladders unnamed) |
| F7-30 | iotadb has no chunk garbage collector | partial R-O — the denylist blocks re-introducing the purged substrate |

## Methodology failures

| Row | One line | Rule |
|---|---|---|
| M-01 | workers re-implemented shipped code, stale copy read | partial R-O — the duplicate check is a file-NAME heuristic and M-01's re-implementations were fresh files whose names are not established to collide, so the check is not guaranteed to fire; the stale-copy half is invisible to any rule in the proposal |
| M-02 | clean held-out gate accepted an in-distribution shortcut | none — needs a shifted gate by design, not by lint |
| M-03 | time-split test set went single-class after a policy change | R-S partial — a split digest would have exposed the split's composition at claim time |
| M-04 | A11 reproduced on an unrecorded split | partial R-S — fires only if the line carries a listed compare word (`beats`, `vs`, `held-out`, `predictive`, …); "reproduced" is not one, so a bare reproduction claim passes and only comparison-worded claims are caught |
| M-05 | G2 threshold assumed unshared frames | none — design assumption |
| M-06 | looping hurts (honest pre-registered FAIL) | none — the process working |
| M-07 | cost model had no quality field; readout choice wrong | none — record-schema gap (cost record) |
| M-08 | constant gating features made arms identical | none — evaluator bug, found and fixed |
| M-09 | count-prior leak gate failed as designed | none — the gate working |
| M-10 | block-diagonal Newton attempt failed | none — failed attempt, recorded |
| M-11 | ridge-on-lift negative result | none — honest negative |
| M-12 | decode-ceilings constants quoted before measurement | R-N |
| M-13 | speed rows without correctness gates (1064.8 tok/s computing nothing) | none mechanized — interface: a claims-gate check that every speed row carries a correctness verdict; R-N would still demand the where-measured tag |
| M-14 | 27B bits/weight accounting error | R-N (bits/weight is an explicit metric) |
| M-15 | 29,942× energy ratio, harness-printed | partial R-N — the origin document (`docs/RUN-2026-11-20-B200.md`) is not a judged path; R-N catches the number only when it travels through a judged surface (report body, PR text, provenance-path write) |
| M-16 | energy ordering reversed on repeat (n=1 spans) | R-N partial — the tag forces where-measured; n=1 stability stays a MEASUREMENT-STANDARD rule |
| M-17 | GIFT-Eval MASE zeros from NaN skips | none — harness bug, retracted in-doc |
| M-18 | original benchmark included test-period data | R-S partial — digest overlap is the ledger check (C12 interface) |
| M-19 | 1.88×/2.39× unit-mismatch retraction | R-N |
| M-20 | LTSF headline inconsistencies across draft files | existing claims-gate C-checks (single register) — telos adds nothing mechanical |
| M-21 | scaled-proxy h2h numbers "need re-verification" | R-N partial — caught on the report surface; plan documents are outside the judged paths (stated limit) |
| M-22 | pre-print over-claims vs the register | existing claims-gate C5 |
| M-23 | LoRA adapter-race numbers, no receipt | R-N |
| M-24 | H2 closed-form arm scored 0 | none — honest measured negative |
| M-25 | receipts pinned to pre-#63 semantics | none mechanized — interface: claim `recheck_triggers` + a drift-check staleness clause |
| M-26 | degenerate fixture router read as regressions | R-N |
| M-27 | cgroup page-cache test flake | none — test isolation debt |
| M-28 | pre-existing red on base | none — CI debt |

## Totals

Counting convention (stated so the arithmetic reproduces): every row is counted ONCE, under its
primary rule; a secondary rule named in the row text does not add a count (dual-mapped rows:
F7-03 counts under R-S though its text also names R-N; F7-22 counts under R-N though its text
also names R-L). `partial` rows are counted separately from full catches. Interface-only rows
(the clause is a stated interface, not this proposal's code) sit in the `none` bucket with their
interface named. Existing rules keep their own bucket.

| bucket | rows |
|---|---|
| R-N full | 8 (F7-01, F7-02, F7-22, M-12, M-14, M-19, M-23, M-26) |
| R-N partial | 3 (M-15, M-16, M-21) |
| R-S full | 2 (F7-03, F7-04) |
| R-S partial | 3 (M-03, M-04, M-18) |
| R-L full | 1 (F7-29) |
| R-L partial | 0 (F7-22's bytes clause is named in its row but counted once, under R-N as primary) |
| R-O full | 1 (F7-17) |
| R-O partial | 3 (F7-06, F7-30, M-01) |
| R-H full | 3 (F7-10, F7-11, F7-28) |
| R-H partial | 3 (F7-08, F7-09, F7-18) |
| R-V | 0 ledger rows — its anchors are the near-miss entries, not numbered rows |
| existing rules | 3 (F7-15 → R-C; M-20, M-22 → claims-gate checks) |
| none | 28 (F7-05, 07, 12, 13, 14, 16, 19, 20, 21, 23, 24, 25, 26, 27; M-02, 05, 06, 07, 08, 09, 10, 11, 13, 17, 24, 25, 27, 28 — M-13 and M-25 carry interfaces in-row) |

Arithmetic: full = 8 + 2 + 1 + 1 + 3 (R-N, R-S, R-L, R-O, R-H) + 3 existing = 18; partial =
3 + 3 + 0 + 3 + 3 = 12; none = 28. 18 + 12 + 28 = 58. ✓
Every row marked `none` carries its reason; every `partial` names the surface where the rule
fires and the origin it cannot see.
