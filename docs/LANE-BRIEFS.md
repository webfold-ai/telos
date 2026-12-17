# Lane briefs - the ScientistTwo default shape

Status: normative for lane briefs and their receipts. Source: ScientistTwo
(arXiv:2609.19644, read 2026-12-09) section 5, the twelve lifted patterns. The
typed checks live in `telos-policy/src/lane.rs` (`telos_policy::lane`); this page
is the policy text a sweeper or a seat reads.

The one loop shape:

```
stage(candidate, critic, refine, max_rounds)
```

A candidate is made, a critic answers accept / refine(feedback) / discard, a
refine is bounded by `max_rounds`, a discard keeps its trace. Every pattern
below is that shape at a different scale.

## 0. Already covered by merged work

Two of the twelve patterns are already enforced by the R-X owner floor in
`telos-harness`, and are recorded here rather than duplicated:

| pattern | where it is covered | what it does |
|---|---|---|
| P1 - rounds are a number (`stage(..., max_rounds)` as a brief rule) | `docs/OWNER-FLOORS.md:360` (the R-X section), `telos-harness/src/owner_floor.rs:55` (the rule registry), `telos-harness/src/owner_floor.rs:5284` (`brief_refusal`) | a written or launched brief carrying an unbounded loop phrase is refused; `max_rounds: N` is the bound |
| P2 - the three-way critic verdict | `telos-harness/src/owner_floor.rs:5340` (`Verdict`), `:5407` (`parse_verdict`) | accept / refine-with-rounds-left / discard-with-reason; malformed and zero-round verdicts are refused |

The R-X live-gate table is 68 rows, 37 refused and 31 allowed
(`docs/OWNER-FLOORS.md:472`; `telos-harness/tests/r_x_table.tsv`, counted by
expected exit code: 37 x exit 2, 31 x exit 0). The typed `Stage` in
`telos-policy/src/lane.rs` is the task-level half of P1 that the text floor
cannot express: `max_rounds` is a `NonZeroU32` argument of the only
constructor, so a stage call without it does not compile (a `compile_fail`
doctest pins that).

The Evolver name is overloaded: `docs/EVOLVER.md` is the self-improvement
selection algebra. P4 below is a different role - the idea Evolver over one
item's trace - and is defined here.

## 1. The default brief

Every lane brief carries these sections. `telos_policy::lane::brief_template`
renders the text; `telos_policy::lane::check_brief` checks the fields of a
brief that is passed as data. There is no brief generator in `telos-harness`
(the crate reads briefs for R-X, it does not write them), so the template lives
here in `telos-policy` and the sweeper's generator calls it.

```
# Lane brief - <item>
max_rounds: N

## 0. Hold-out
The item's own reviewer is never the only verdict: the independent lane is the
hold-out. Report both.

## 1. Subset first (the FIRST receipt)
Reproduce the incumbent on a measured subset before any new idea: command,
count, wall time, log path. A lane that is not a research or performance lane
writes `subset: not applicable - <why>`.

## 2. Idea
The candidate, and the current best it would replace.

## 3. Critic: three-way verdict
accept (MERGE-READY) | refine (MERGE-AFTER-DISPOSITION, rounds left: N) |
discard (REJECT, reason)

## 4. Strict comparison
The current best is <measurement from <log>>. The candidate is adopted only if
a separate measurement shows it STRICTLY better; otherwise it is discarded and
the previous best stands, recorded too.

## 5. Ablation
For every changed component, the measured effect of removing it.

## 6. Evolver pad
Evolved from ALL traces (the failed attempts included), padded with the next
unevaluated seeds by novelty.

## 7. Doc lanes
Every citation fetched and read (read date); the method commit is named and
every code claim checked against it.

## 8. Meta-review
Does the ITEM meet the bar? On refine the IDEA changes and the downstream
stages re-run.
```

## 2. The patterns and the check that carries each

### P3 - subset before full set (the first receipt)

The incumbent is reproduced on a measured subset before any new idea is
implemented, and the receipt is recorded first. In the brief this is
`LaneBrief::subset_receipt`: `None` or an empty string is a
`BriefDefect::MissingSubsetReceipt`; an explicit `not applicable - <why>` is
accepted, silence is not.

### P4 - the Evolver role

The Evolver reads an item's FULL trace - the failed PRs and closed attempts
included, because a diagnostic failure is fuel - and proposes the next
candidate set. It ALWAYS pads with the next unevaluated seed ideas by novelty,
so the search cannot collapse into the local optimum of the early seeds.

`telos_policy::lane::evolve(traces, seeds, pad)` returns
`EvolvedSet { evolved, padded }`: one evolved idea per trace (attempt, outcome,
lesson), then the `pad` highest-novelty seeds that are not yet evaluated, ties
broken by id. `pad_is_short` reports when fewer uncharted seeds remain than the
brief asked for.

### P5 - strict comparison before a fix is adopted

No refinement replaces the current best unless a separate measurement shows it
strictly better; a tie is not an improvement. `Measurement` carries the unit,
the direction (lower or higher is better) and the log line the number traces
to. `compare_strict` answers `StrictlyBetter`, `Equal`, `Worse` or
`NotComparable` (different subject, unit or direction, or a NaN); `adopt`
replaces the best only on `StrictlyBetter` and otherwise returns the discarded
candidate with the kept best.

### P6 - ablation as a gate

A multi-component change carries its breakdown: for every changed component,
the measurement with that component removed. `check_ablation` reports a
`MissingRow` per changed component with no row, `MissingLog` for a number with
no source, `NoMeasuredEffect` when removing the component changed nothing, and
`Harms` when removing it made the result better. The findings are recorded;
a component with no measured effect is a finding, not a silent pass.

### P9 - doc-lane integrity audit

Every doc lane runs reference verification and method-code alignment.
`audit_doc_lane` reports `UnsourcedCitation` (no source), `UnreadCitation` (a
source but no read date), `MissingMethodCommit` (a document about code that
does not name the commit it describes) and `UnalignedCodeClaim` (a path and
symbol the described tree does not contain). The tree is a predicate supplied
by the caller, so the policy does no git I/O.

### P8 - the item-level meta-review

Above the PR reviewer sits an item-level critic that asks whether the ITEM
meets the owner's bar. `meta_review(&ItemEvidence)` returns `Accept` only when
every recorded done-mean is met; otherwise `SendBack { idea_change, rerun }`,
where the idea changes (not the prose) and the downstream stages re-run. An
item with no recorded bar is a send-back ("record the done-means first"), never
an accept.

### P12 - the hold-out evaluator

The item's own reviewer is never the only verdict on quality. The independent
lane is the hold-out; the two roles stay apart and both are reported. This is
section 0 of the template, not a type.

## 3. Receipts on real work (Orca item 308)

`ctx_d61f8115263e` is the earlier seat that was stopped; `ctx_de3788ff916a`
is the seat that continued it.

| pattern | receipt | class |
|---|---|---|
| P1, P2 | R-X is merged and verified in main (68-row table, 37/31); this lane adds the typed half | already-covered row + typed check |
| P3 | the default brief and `check_brief`; this lane is a policy lane, so its own subset field reads `not applicable - policy text, no benchmark` | policy + check |
| P4 | the Evolver over item 308's real trace (below) | outcome receipt |
| P5, P6 | `adopt` and `check_ablation` with their tables | policy + check |
| P2, P5 | the aging seat's replay: the re-scope spent 1 of 2 verdict rounds (refine then accept); the install/head candidate was discarded on a measured tie and the outcome proof adopted on a strict improvement (2 -> 3 outcome-receipt rows, counted from this document by `telos-policy/tests/lane_item308_outcome.rs`) | outcome receipt |
| P8 | item 308 after R-X merged: the PR was merge-ready and the ITEM was not, so the work went back to the idea (below) | outcome receipt |
| P9 | this document audited by its own rule: every citation has a source and a read date, and the method commit (the base) is `25acb96f` plus this lane's diff | policy + check applied |

## 4. Proof

On the build box, against this lane's branch: `cargo test -p telos-policy lane::`
-> 23 passed, 0 failed (28 filtered out); `cargo test -p telos-policy --doc lane`
-> 3 passed, 0 failed (the passing example and the two compile-fail cases:
no `max_rounds`, and a bare count instead of a `NonZeroU32`). A second gate
running the whole crate plus clippy was refused by the build box's disk floor
(5416 MB free, below the 6000 MB floor), and the floor was not overridden.

### P4 worked example - the pad from item 308's trace

The trace, summarised from the item's records (`orca bot item show 308`):

- PR #4 (hook install): review FINDINGS -> fix round 1 -> re-review FINDINGS ->
  fix round 2 -> narrow re-review MERGE-READY.
- PR #91 (R-X): the gate was blocked by the workspace pins, the PR was closed
  on that block, then merged after the re-pin.
- PR #8 (SRE delegation line): merged.
- `ctx_d61f8115263e`: stopped (aging seat).

`evolve` with `pad = 5` over that trace yields evolved ideas naming each
attempt and its lesson (for example "PR #91 (closed) - gate blocked by
workspace pins"), then pads with the five highest-novelty unevaluated seeds.
The item's own plan lists six unevaluated seeds in order - P3 subset-first, P4
the Evolver role, P5 strict comparison, P6 ablation, P9 reference
verification, P12 hold-out - so taking that order as the novelty rank, the pad
is exactly P3, P4, P5, P6, P9. The next seat (`ctx_de3788ff916a`) took those
five (P12 became the template's hold-out section rather than a new type): the
pad did not collapse into the R-X work that was already done.

### P8 worked example - the item bar after R-X

After R-X merged, `ItemEvidence` had one met done-mean ("the stage loop is
bounded") and several unmet ones ("subset-first in the default brief", "the
Evolver role", "strict comparison and ablation", "reference verification",
"the meta-review"). `meta_review` returns
`SendBack { idea_change: "the item bar is not met: ...", rerun: [subset, ablation, drafting, review] }`,
not `Accept`: a merge-ready PR does not make a done item. The real outcome is
the continuation dispatch to this seat.
