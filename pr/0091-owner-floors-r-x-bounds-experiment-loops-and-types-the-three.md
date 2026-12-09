# PR #91: owner floors: R-X bounds experiment loops and types the three-way verdict (Orca item 308)

- Author: yokoszn
- State: closed (merged)
- Created: 2026-12-09T02:36:40Z
- Merged: 2026-12-09T04:58:07Z
- Closed: 2026-12-09T04:58:07Z
- URL: https://github.com/webfold-ai/telos/pull/91
- Head: yokoszn/item-308-bounded-loops @ 84601fbec37698fbc74513b1547937a2462e95f9
- Base: main

## Body

## R-X: bounded experiment loops (Orca item 308, the telos half)

Source: ScientistTwo (arXiv:2609.19644), Listing 1, `stage(candidate, critic, refine, max_rounds)` - every stage is one loop, a critic decides at every stage with a three-way verdict, and refinement is bounded by a **required** `max_rounds`. The paper's cost is in refinement and experimentation (§4.3: ~2.5 days / $3,765 per problem), so the budget belongs to the loop.

This PR adds R-X as a rank-0 owner floor in the same shape as R-P/R-M (live-gate table, divergence test, mutation matrix, false-positive table). It is always on, independent of `TELOS_HARNESS_GATE`.

### What changed

- `telos-harness/src/owner_floor.rs`
  - `RULES` gains R-X, so every runtime receives it as a rank-0 constraint.
  - `Refusal` gains `audit: Option<AuditEvent>`; `Refusal::new` keeps the old behaviour (no audit).
  - **Brief policy**: `LOOP_PHRASES` (a closed list), `contains_phrase` (whole words), `line_has_round_bound`, `unbounded_loops`, `brief_refusal`, `brief_launch_refusal`.
    - A loop phrase with no numeric bound is refused when the text is written (write/edit payload, or a shell write: `cat >`, `tee`, `printf >`, `echo >>`, `sed -i`, ...) and when a brief is passed inline (`--spec`, `--brief`, `--prompt`, `--task`, and `-p` after `intent` or an agent runtime).
    - A bound is `max_rounds: N`, `rounds: N`, `rounds left: N`, `at most N rounds`, `bounded by N rounds`, `N rounds max`, `<= N rounds`, ... A bare count (`8 commits / 7 round-trips`) is **not** a bound.
    - A standalone `max_rounds` line bounds every loop in the brief; otherwise a bound covers the loop on the next line or within three lines.
  - **Verdict contract**: `Verdict::{Accept, Refine{feedback, rounds_used, rounds_left}, Discard{reason}}` and `parse_verdict(text, rounds_total)`.
    - `MERGE-READY` = accept; `MERGE-AFTER-DISPOSITION` = refine **and must carry a remaining-rounds count**; `REJECT` = discard **and must carry a reason**.
    - `rounds_used = rounds_total - rounds_left`; at zero it is an exhausted budget (error + audit event), not a refine. A malformed verdict is refused.
  - **Audit**: `AuditEvent::jsonl` produces one JSONL line with `ts, rule, event, loop, lane, item, rounds` - never the brief text.
- `telos-hook/src/harness.rs`
  - `gate` and the Pi seam append the audit line on an R-X refusal (`$TELOS_AUDIT_PATH`, else `$XDG_STATE_HOME/telos/audit.jsonl`, else `~/.local/state/telos/audit.jsonl`). A failed write is reported on stderr and does not weaken the refusal.
  - New `telos-hook harness verdict --text "<verdict>" --rounds <n>` parses one verdict, prints `{"verdict":...,"rounds_used":...,"rounds_left":...}`, exits 2 on a malformed one, and writes the `rounds_exhausted` line.
- `docs/OWNER-FLOORS.md`: the R-X section, the window semantics, the verdict budget, the audit shape, the **mutation matrix** and the **false-positive table**.
- Tests: `telos-harness/tests/r_x_table.{rs,tsv}` (in process) and `telos-hook/tests/r_x_table.rs` (the real binary: gate, Pi seam, in-process, divergence, tag, audit, exhausted verdict).

### Gate table counts

`telos-harness/tests/r_x_table.tsv`: **62 rows - 34 refused, 28 allowed.** Every one of the 24 loop phrases has at least one refused row (`the_table_is_not_trivial` asserts that), and every control has a negative row (bounded loop, prose `until`, the Qwen correction).

### Mutation matrix

**Written, not executed** - this worker has no box SSH and the workstation is not a build host, so nothing here was run. Each row names the mutation and the row expected to go red; the coordinator's run is what turns "expected" into "measured".

| control | mutation | expected red row |
|---|---|---|
| loop phrase list | delete `"until green"` from `LOOP_PHRASES` | `Loop until green, then merge.` becomes allowed |
| whole-word match | `contains_phrase` -> `lower.contains` | `Wait until cleanup completes.` is refused |
| local bound | remove the `line_has_round_bound` window | `Loop until green.\nmax_rounds: 6` is refused |
| numeric bound | accept a bare count | `repeat until it passes. At most 8 rounds.` is refused |
| global bound | `is_global_bound` -> `false` | a `max_rounds: 8` header stops covering distant loops |
| write seam | drop `brief_refusal` from the edit branch | every refused `Write` row is allowed |
| shell-write seam | drop `brief_refusal` from the candidate loop | `echo 'Loop until green.' > brief.md` is allowed |
| inline seam | `BRIEF_FLAGS` -> `&[]` | `orca orchestration worker-start --spec "Loop until green."` is allowed |
| `-p` scoping | treat every `-p` as a brief | `mkdir -p /repo/work` is refused |
| verdict mapping | `MERGE-READY` -> discard | `MERGE-READY` no longer accepts |
| refine budget | accept a refine with no count | `MERGE-AFTER-DISPOSITION: fix it` is accepted |
| zero-round close | allow `rounds left: 0` | the exhausted-budget row is a refine, not a close |
| tag | `Refusal::new` without the `[owner-floor ...]` prefix | every refused row loses its attribution |
| audit | `Refusal::audited` -> `Refusal::new` | the audit file is empty after a refusal |

### A real brief the floor would have refused

The memorybench 8-commit / 7-round-trip loop: **I could not find that phrase in a brief.** The only record of it is the paper-read document (§4, "the memorybench lane: 8 commits, 7 box round-trips"), and no recorded memorybench orchestration spec in `~/.config/orca/orchestration.db` carries a loop phrase. I am not going to quote a phrase I did not find.

What I did find in the recorded briefs, by scanning the DB with the same rules: two X-experiment briefs from 2026-11-29 (`task_66d89a58ab77`, `task_dbde3fcb5b24`) say verbatim **"keep going until you hit a located boundary or the target; do not stop at a first result and report"** - the phrase `keep going until`, no numeric bound. R-X refuses both. Across all recorded briefs that is the entire set of refusals (2 briefs), so the false-positive rate on the fleet's own history is zero.

A named limit: a real wait loop from this week's session - `bash -c 'until grep -q "box-run] exit\|panicked\|^error" .run-fold/run-nw.log; do sleep 5; done'` - is **not** caught, because bare `until grep ...; do ... done` is not in the closed brief-phrase list. R-X judges briefs, not arbitrary shell loops; extending it to shell wait loops is a follow-up, and the phrase list is where it would go.

### What the coordinator runs on the box (exact commands and expected output)

Build box: `ssh -A a user (name removed) build box`. No workstation builds.

```sh
# 0. your own checkout of the PR head; never a shared one
cd <your telos checkout>
git fetch origin yokoszn/item-308-bounded-loops
git switch yokoszn/item-308-bounded-loops      # head 446f994
df -m /                                        # the box floor is 6000 MB
export CARGO_PROFILE_DEV_DEBUG=0 CARGO_INCREMENTAL=0

# 1. the table, in process: expected 12 passed, 0 failed
cargo test -p telos-harness --test r_x_table

# 2. the table through the REAL binary (gate, Pi seam, in-process, divergence, tag,
#    audit, exhausted verdict): expected 6 passed, 0 failed
cargo test -p telos-hook --test r_x_table

# 3. both crates together: expected all green, no failures
cargo test -p telos-harness -p telos-hook

# 4. the floor is RED on main (the divergence proof). Build main's binary
#    somewhere outside the tree you are testing, then run the same table against it:
git switch -c item-308-base origin/main
CARGO_TARGET_DIR=target-base cargo build -p telos-hook
git switch yokoszn/item-308-bounded-loops
TELOS_HOOK_UNDER_TEST=<checkout>/target-base/debug/telos-hook \
  cargo test -p telos-hook --test r_x_table every_row_has_the_expected_exit
#    expected: FAIL - on main every refused row is allowed (0 of 34 refused),
#    because R-X does not exist there.

# 5. clean up only your own target dirs
find target -mindepth 1 -delete && rmdir target
find target-base -mindepth 1 -delete && rmdir target-base
```

If step 1 or 2 fails, the failing row is printed with `want N got M :: tool :: payload`; `RX_REPORT=1 cargo test ... -- --nocapture` prints one line per row.

### Authorship and DCO

This is AI-assisted work. `CONTRIBUTING.md` says to add a sign-off only when the contributor can certify DCO clauses (a)-(c) and that a sign-off must never be added automatically for bot or AI-assisted work, so **there is no `Signed-off-by` trailer on this commit**. The disclosure is here instead: the change was produced by a Pi agent (Orca worker, dispatch `ctx_96db366d871d`) under the owner's direction.

Operately: `item-308-telos-half-r-x-DfHGIIAG2dUoqMCa0Fw45H`. Orca item 308.

## Reviews (0)

## Review comments (0)

## Issue comments (1)

### yokoszn - 2026-12-09T04:44:02Z

Merge dependency: this branch cannot resolve the workspace on its own because it still carries agentvfs rev 9c52ece; telos#94's semver-tag pins are what resolve it. Land #94 first (or together), then merge this. Box gate at 84601fb (gate-only merged with #94): harness table 12/0, hook table 6/0, both crates 247/0, and the divergence against main's binary is red (34 rows want 2 got 0, R-X tag false). The mutation matrix in docs/OWNER-FLOORS.md is as written, not executed.
