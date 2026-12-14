# Proposal: the F7 rules — making five recurring failure classes mechanically impossible to miss

**Status:** DRAFT PROPOSAL (AUTO-002, TELOS-RD-008). An agent drafted this document and the code
behind it on the branch `twn-lloyd/proposal-five-failure-classes`. It binds nothing until the owner approves it in the
decision records `docs/decisions/D-001` … `D-006` (WF-RD-001 §6) and merges the branch. Nothing is
merged and nothing is deployed. No existing floor's rule text, no existing threshold constant and
no policy file was edited; the six new rules are additions (`telos-harness/src/floor_f7.rs`,
`telos-harness/src/drift.rs`) wired beside the existing floors. **The diff DOES edit existing R-C
test material in place, and this proposal discloses it rather than denying it** — all forced by
R-H's new named-box-run contract, all preserving R-C's intent:

* `telos-harness/tests/r_c_table.tsv` — five `box-run …` rows gain `--host box`: `box-run bun
  test`, `box-run npm run build`, `box-run cargo test`, `box-run cargo build`,
  `box-run env -i claude -p x`.
* `telos-harness/tests/r_c_shapes.tsv` — the `box-run-array` row's array command gains
  `--host box`.
* `telos-harness/src/owner_floor.rs` — two test fixtures (`r_c_the_cluster_and_read_only_tools_stay_allowed`,
  `f3_cargo_slot_and_cargo_slot2_are_local_builds_and_are_refused_like_cargo`) change
  `refused("box-run cargo test", …)` to `refused("box-run --host box cargo test", …)`, and the
  constraint-delivery test's arithmetic updates for the six new rules (9 → 15 constraints;
  advisory set gains R-O; mechanical list gains R-N/R-S/R-L/R-H/R-V).

These edits are recorded in decision record **D-005** (the rule that forces them). One more
non-additive behaviour is disclosed under [Judged surfaces](#judged-surfaces) below and in D-001:
the shared report-lint loop that judges the new text rules on `gh pr create|comment|edit` and
`gh issue comment` bodies also runs R-A's existing slip lint there — a widening of R-A's domain,
which previously judged only `orca orchestration|bot` bodies.

Sources: the incident ledger and methodology table in the F7 facet index (30 incidents, 28
methodology failures), META-ANALYSIS §4 (the five classes). Coverage of all 58 rows:
`docs/proposals/F7-COVERAGE.md`.

## Judged surfaces

The text rules (R-N/R-S/R-L/R-V) judge two kinds of surface: (1) writes into provenance-bearing
paths, and (2) outbound report bodies. Surface (2) is **widened by this proposal**: the report-lint
loop in `owner_floor.rs` `check_command` now also runs for `gh pr create|comment|edit` and
`gh issue comment` commands, and because the loop is shared, the **existing R-A slip lint runs
there too** — surfaces R-A never judged before (`orca orchestration|bot` only). Every other
command surface is unchanged. The alternative — a separate loop for the new rules only — was
rejected to keep one lint path per surface; the owner may prefer it, and dropping the gh surfaces
from R-A is a one-line change (D-001 carries the decision).

## The five classes and the six rules

| Class (META-ANALYSIS §4) | Rule | Floor id | Enforcement home (mechanical) |
|---|---|---|---|
| 1. fixture/other-checkpoint numbers reported as results | R1 real-before-result | **R-N** | telos-hook PreToolUse (`floor_f7::f7_text_refusal`); promotion receipt: claims gate (interface below) |
| 2. fit and score on one split; two splits compared | R2 split discipline | **R-S** | telos-hook PreToolUse (text); digest-overlap check: claims ledger (interface below) |
| 3. capacity thinking on a tiered system; three ladders named as one | R3 named ladders and traffic | **R-L** | telos-hook PreToolUse (text) |
| 4. private bases, purged deps, duplicates, no claim rows, unpushed evidence | R4 drift and ownership | **R-O** | `telos-hook drift-check` — pre-merge check (git-hook / CI), pure analysis in `telos_harness::drift` |
| 5. safety rules in prose: memory admission, idle requirement, wrong machine | R5 machine admission | **R-H** | telos-hook PreToolUse (command shape) + the run-script wrapper (idle stamp, interface below) |
| (machinery) reviewer never ran counted as zero findings | R6 review verdicts | **R-V** | telos-hook PreToolUse (text); fresh-session review runner stays with the review loop tooling |

R6 was added because it fits the machinery exactly: it is the text half of REVIEW-002 ("a reviewer
that did not run is `not_run`, never zero findings").

---

## R-N — real-before-result (floor id `R-N`, mechanical)

**Trigger.** A performance or quality number written into a provenance-bearing document — claims
registers, receipts, results, evidence, `bench/`, `paper/`, design notes, decision records,
proposals — or sent to the owner or a pull request (the `orca orchestration` / `orca bot` report
surfaces and `gh pr create|comment|edit` bodies). Explicit metrics (`tok/s`, `recall`, `perplexity`,
`ppl`, `bpb`, `nats/token`, `bits/byte`, `hit rate`) trigger alone; a bare `%`, speedup (`x`), size
(GiB/GB/MB/bytes) or latency (ms) triggers beside a model-measurement context word.

**Inputs.** The written or sent text, line by line; fenced code and comment lines are skipped.

**Decision.**
- ALLOW when the line carries a where-measured field: `[real <file sha256>]` (reference model),
  `[other_checkpoint <name>]`, `[fixture]`, `[synthetic]`, `[projection]`, `[arithmetic]`,
  `[inference]`, a claim-row citation (`[claim C-*]`), a receipt reference, the register's status
  words (`measured` needs its where-word anyway; `cited`, `skipped`, `not_established`,
  `not_run`, `unregistered`, `withdrawn`, `superseded` qualify), or a citation of a recorded
  incident (`F7-nn`, `M-nn`).
- DENY when a number carries none of these.
- DENY when a fixture/synthetic/projection/other-checkpoint number is worded as the reference
  model's result (`the model decodes…`, `our baseline…`).
- DENY when a number's receipt is stamped `perturbed`.

**Refusal text** names what is missing and the next action:
> a result number carries no where-measured field. tag that line with where it was measured:
> `[real <file sha256>]` for the reference model, `[other_checkpoint <name>]`, `[fixture]`,
> `[synthetic]` or `[projection]`, or cite its claim row or its receipt. (class: F7-01 — the 28.9 %
> fixture hit rate reached the owner untagged.)

**Deny cases from the ledger:** F7-01 (28.9 % hit rate, 91 tok/s), F7-02 (the shipped default
predictor number), F7-22 (the ×32,228 proxy perplexity entering a merged PR), M-12 (bandwidth
constants quoted before measurement), M-14 (bits/weight accounting), M-15 (the 29,942× ratio),
M-19 (unit-mismatch speedups), M-23 (adapter-race numbers with no receipt), M-26 (degenerate
fixture-router numbers that read as regressions).

**Allow cases:** `[real 359c38ec] all-resident decodes at 5.7 to 6.4 tok/s on the box.` ·
`[fixture] the synthetic decodes at 91 tok/s; the model is untested.` · `F7-01 reported the 28.9 %
fixture hit rate as a result.` (quotation) · build numbers without model context (`312 passed,
100% of the suite`).

**Promotion to measured-on-reference** is deliberately NOT decided by this floor: it needs the
claims gate. **Interface for webfold-research tooling** (not implemented here): a C11 check in
`tools/paper_claims_gate.py` — every row in `MEASURED_SECTIONS` carries
`where_measured: real_model(file_sha256, machine) | other_checkpoint(name) | fixture |
projection`; a row whose `where_measured` is not `real_model` may render only inside an advisory
marker, and promotion to reference-model wording requires the receipt fields `file_sha256` +
`machine`, mirroring `DATA_PROVENANCE.yaml`'s fail-closed `must_contain` markers. The omp
extension seam already carries the workstation half of this class (no-local-build.ts); no change
is proposed there.

---

## R-S — split discipline (floor id `R-S`, mechanical)

**Trigger.** A line carrying a number plus a comparison or generalisation word (`beats`, `wins`,
`leads`, `vs`, `compared to`, `held-out`, `out-of-sample`, `predictive`, `generalises`,
`transfers`, `improves on`) in a provenance-bearing document or a report body; or a line where an
in-sample marker (`in-sample`, `same data`, `same trace`) meets a predictive/held-out claim.

**Decision.** ALLOW when the line carries a split digest (`split=<digest>`, `[split <digest>]`,
ids ≥ 4 chars) or a like-for-like phrase (`same split`, `identical split`, `like-for-like`,
`in-sample`); DENY a comparison with no digest; DENY two different digests compared in one claim;
DENY an in-sample number worded as predictive/held-out outright. Incident citations and
`withdrawn`/`superseded` lines are exempt. **A named split alone does not qualify** — chat against
chatx IS the F7-04 failure.

**Refusal text:**
> a comparison or generalisation claim carries no split digest. add the scored units' digest on
> the line (`split=<digest>`) or state the comparison is like-for-like on one split. a named split
> alone does not qualify: two named splits are F7-04's mismatch.

**Deny cases:** F7-03 (87.5 % in-sample as predictive), F7-04 (+4 across chat/chatx), M-04
(partially: R-S fires only if the line carries a listed compare word — `beats`, `vs`,
`held-out`, `predictive`, … — and "reproduced" is not one, so M-04 is caught only when the claim
is worded as a comparison), M-03 and M-18 partially.

**Statemented limit.** Whether the fit digest and score digest OVERLAP cannot be judged from text:
that needs the run records. **Interface for webfold-research tooling** (not implemented here): a
C12 check — every `scored` record carries `split_digest` (hash of the scored unit ids) and its
`fit_digest`; the ledger's promotion rule refuses a number whose `fit_digest` intersects
`split_digest`, and refuses a cross-arm comparison whose digests differ.

---

## R-L — named ladders and traffic (floor id `R-L`, mechanical)

**Trigger.** A size figure (KiB…TB, bytes) beside a capacity word (`KV`, `weights`, `indexer`,
`context`, `cache`, `resident`, `RAM`, `VRAM`, `memory`, `tier`) in a provenance-bearing document;
or an impossibility statement (`cannot fit`, `impossible`, `exceeds`, `too large`) about capacity.

**Decision.** ALLOW when the line names the ladder (`weight format`, `KV carrier`, `file rows`,
`q4_k`, `q8_0`, `f16`, `gguf`, `per expert/position/layer`, …) AND the artifact for the
bytes-per-unit (receipt, claim row, evidence path); DENY otherwise. An impossibility claim is
DENY unless it carries the traffic figure (`traffic`, `bytes/token`, `moved per token`, …).
Machine-admission prose (`MemoryMax`, `systemd-run`, `watcher`) is exempt — that is R-H's class.

**Refusal text:**
> an impossibility claim about capacity carries no traffic figure. state what the claim costs per
> unit: bytes moved per token and from which tier; a wall named without its traffic is F7-29's
> misattributed 1M-context wall (the real one was 10.2 GB of indexer keys, not attention KV).

**Deny cases:** F7-29 (the 1M-context "wall"), F7-22's unbounded bytes clause, M-12.

**Stated limits.** The three-ladder conflation as such (weight ladder vs KV format vs file rows
named as one) is prose; the floor forces each byte claim to NAME its ladder, which makes the
conflation visible, but no rule can parse a conflation. Semantic duplication of capacity
reasoning is not mechanical.

---

## R-O — drift and ownership (floor id `R-O`, advisory text + mechanical pre-merge check)

The floor function is ADVISORY because a rank-0 floor is pure — it cannot run git. The mechanical
gate is the `telos-hook drift-check` subcommand (`telos-hook/src/harness/drift_check.rs` +
`telos_harness::drift::analyse`), wired as a pre-push git hook and as a CI job on lane pull
requests:

```sh
telos-hook drift-check --base origin/main --deny-dep iotadb --claims paper/CLAIMS.yaml
```

Checks (exit 2 on any deny; fails closed when the branch cannot be judged):
1. **merge-base age** — commits of `origin/main` the branch lacks; the proposal's bound is 0
   (rebase before the PR; a new bound is an owner decision, D-004).
2. **denylist dependency** — `--deny-dep <crate>`: an added Cargo.toml line naming a purged crate
   (apeiron: `iotadb`, purged in PR #26).
3. **duplicate modules** — a file the branch adds whose file name the base already holds elsewhere
   (heuristic; stated limit: same-name duplicates, not semantic ones).
4. **claim rows** — every added receipt/evidence path is referenced in the claims register
   (`--claims`). **Stated fail-open on this one clause:** without `--claims` the clause is
   SKIPPED, visibly — drift-check prints `[owner-floor R-O claims] claims clause skipped (no
   --claims register supplied)` and judges the other four clauses. Supply the register on every
   run (D-004 carries the decision to keep or harden this).
5. **unpushed evidence** — every receipt path mentioned in added evidence or in `--body`
   resolves on the pushed ref.

**Deny cases:** F7-17 (145 commits missed, iotadb back, four duplicated modules, zero claim rows,
26 commits of evidence on no pushed ref), F7-30 partially (the denylist blocks the purged
substrate), M-01 partially (the duplicate check is a file-NAME heuristic and M-01's
re-implementations were fresh files whose names are not established to collide; the stale-copy
half is invisible to any text rule), F7-06 partially (the drift-check surface;
deployed-artifact freshness itself is a stated gap, interface: a serving receipt carrying the
built commit vs the fix commit).

**Approved exceptions** are declared on the command (`--allow-duplicate <path>`), never by editing
state.

---

## R-H — machine admission (floor id `R-H`, mechanical command shape)

**Triggers and decisions, per shell statement:**
1. `box-run` without `--host` → DENY (an unnamed box-run picks the desktop; builds name
   `box-run --host box`). Job-control forms (`wait`, `log`, `ls`, `--help`) are exempt.
2. `box-run --host twn-desktop-liam` → DENY (the desktop is not a build host).
3. A build/test/compile word (`cargo`, `rustc`, `nix`, `make`, `cmake`, `g++`, …) in a statement
   naming the desktop (`ssh`/`scp`/`rsync`/`systemd-run -M`) → DENY: builds never run there
   (owner order 2026-12-07; F7-15's laptop case is already R-C).
4. A model-run word (`llama-server`, `servefold`, `bench`, `sweep`, …) naming the desktop without
   `--lease <id>` → DENY naming what is missing.
5. Lease-marked desktop model runs must carry the guardrails on the command: at most 4 jobs,
   `nice 10` (token-adjacent: a `nice` whose value — `-n 10`, `nice 10`, or the adjustment form
   `nice -10` — is the required level; `nice 100` and an unrelated `10` elsewhere on the line do
   not satisfy it; stated limit: a nice set through a wrapper variable is invisible to a command
   check), no `--workspace`/`--all-features`, and under `systemd-run` a `MemoryMax` never
   below 14G (resident budget + 6 GiB expert cache) with `MemorySwapMax=0` and the memory
   watcher named (stops at 2.5 GiB available). Reads (`journalctl`, `systemctl status`) exempt.

**Stated limits.** The `--lease` token check is identity-only today: activity needs the
**telos-harness machine-lease API** (interface: `telos-harness lease check --machine <host>
--lane <lane> -> active|expired`, consulted by the hook once the lease store lands; the pure
floor receives only the command). The idle/perturbed stamp is a **run-script wrapper** concern:
interface — the wrapper reads VictoriaMetrics (`node_load1`, memory) over the run window and
writes `idle` or `perturbed` into the receipt; R-N refuses numbers whose receipt says `perturbed`,
which is the enforcement loop closing today.

**Deny cases:** F7-10 (the 11 G scope, swap death, hard reset), F7-11 (13 GiB cgroup on a 14.9 GB
box), F7-15 (laptop build; R-C), F7-28 (no admission control on the 64-expert load), F7-18 (GPU
shared with unleased residents), F7-08/F7-09 (blast radius: scope + swap-off would have killed
the runaway).

---

## R-V — review verdicts (floor id `R-V`, mechanical)

**Trigger.** A line in a provenance-bearing document or report body where a review word meets a
zero-findings/clean claim (`0 findings`, `zero findings`, `no findings`, `no issues`, `review
passed`, `review came back clean`, …).

**Decision.** ALLOW when the reviewer session is named (`[reviewer <id>]`, `reviewer:`, a session
id) or the review is marked `not_run`; DENY otherwise.

**Refusal text:**
> a review is claimed clean or zero-findings with no reviewer session named. a reviewer that did
> not run is not_run, never zero findings: record the fresh read-only reviewer session (id and
> findings path) on the line, or mark the review not_run.

**Deny cases:** No numbered ledger incident carries this trigger shape — the honest anchors are
the ledger's near-miss entries (the stalled independent review stopped and honestly recorded
`not_run`; the rule makes that the ONLY honest zero), and F7-16 is expressly NOT a deny case (it
is a watcher alert-design incident with no clean-review claim, so R-V would not have fired
there). The tested deny case is the synthetic clean-review-without-reviewer sentence in
`f7_table.tsv` (R-V row).
The fresh-session review runner itself stays with the review-loop tooling (WF-RD-001 §16.5,
REVIEW-PROMPTS.md); telos enforces the verdict's honesty, not the runner.

---

## What is enforced once approved, and what remains prose

**Mechanical when the owner merges (this branch, tested):** R-N, R-S, R-L, R-V text floors;
R-H command checks; R-O via `telos-hook drift-check`; the tables `telos-harness/tests/f7_table.tsv`
(shared by the in-process and gate-binary tests) and the drift-check e2e test.

**Stated interfaces, not implemented here (webfold-research / run scripts own them):**
claims-gate C11 (where-measured provenance per row) and C12 (split-digest overlap) in
`tools/paper_claims_gate.py`; the idle/perturbed stamp in the run-script wrapper fed by
VictoriaMetrics; the machine-lease activity check; the fresh-session review runner; deployed-
artifact freshness receipts.

**Prose forever (no gate can parse it):** the semantic three-ladder conflation, whether a
shortcut was in-distribution (M-02), cost-model quality fields (M-07), and the rest of the rows
marked `none` in the coverage table.
