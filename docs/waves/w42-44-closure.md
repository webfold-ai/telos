# W42/W43/W44 closure — typed eligibility, revalidation, deployment authority

Status: **closed as one record 2026-10-04 at `11862ad`**, with two exceptions and seven
deferred items. W42, W43 and W44 are the three enforcement waves of E9 (protected admission);
the mechanism is on the dispatch path and every component has a registered falsifier that
reddens under its own removal. The wave-over-the-wave claims in `docs/ROADMAP.md` §6 are
stale in the conservative direction (it still reads `W45, W46 | owed`); the truth is recorded
here and the correction belongs to the integrator.

One file, not three. No brief exists for any of the three waves (see *Exceptions*), so nothing
demands separate records; W44's authority chain and W43's deployment authority landed inside
one commit (`9535170`) on shared files; and the falsifier lane for all three is the single
W45 control set. The closure questions — no brief, no review, no production caller for the
fold, owed revalidation wiring — are shared facts that three files would each restate. The
per-wave sections below split cleanly if the lead wants three.

## What merged, with evidence

| Wave | Commit | Artefacts on disk (measured) |
|---|---|---|
| W42 typed eligibility | `37e232d` | `telos-core/src/selection.rs`: `HARD_AXES:361`, `hard_axis_eligible:469`, `PROTECTED_SURFACES:484`, `protected_surface:498`, `admit_axes:873` (the first statement of `judge_bounded:766`, before `cand.s` is read) |
| W43 revalidation, half 1 | `9535170` | `DeploymentController::current` as the one production route, six install sites |
| W44 dispatch-seam enforcement | `9535170` | `telos-agent/src/seam.rs:389` `check_current_authority`, read once per dispatch from `dispatch_core:120` |
| W43 revalidation, half 2 | `dfb3b27` | `telos-core/src/selection/deployment.rs` (new), `DeploymentRevalidator:194` + `DeploymentGate:321` in `telos-runtime/src/daemon.rs`, `DeploymentRevalidator::set_identity:296` |
| W43/W44 trust row | `54e466e` | `docs/TRUST.md` boundary 19 |
| status prose | `e77a807` | dated status tables in `docs/EVOLVER.md` + `docs/ROADMAP.md` |

Follow-up waves, named only in commit subjects and not in `docs/ROADMAP.md` §6:

| Follow-up | Commits | What it added |
|---|---|---|
| W44R | `fd502d3` (`AuthorityCause` on the record; `ClaimOutcome::Claimed(Box<Event>)` because the additive cause pushed the variant to 232 bytes against clippy's 200), `e0dca09` (characterisation: a `Paused` population leaves the W44 pair installed and current) | the refusal cause reaches the wire; the tick gate and the seam gate are pinned as separate facts |
| W45 falsifiers | `9de2fbb` seam, `31051d2` `DeploymentGate`, `90865d8` `approvals::decide`, `209efe4` axes + evidence rule, `dc43eaa` protected surface, `720231e` the six catalog recipes (162 → 168; frozen digest `ad039b6a` → `fd2e9b61`) | the registered control surface for all three waves |
| W46 refinement | `4316411` `hard_axes_pass`, `1748323` `ineligible` + `first_eligible`, `f8e2d9f` frozen extraction set, `331f02f` re-pin `admit_frame`'s hash, `379d0b5` the three cores proved, `4387c2f` five further selection rows | three register rows `owed` → `Aeneas (evaluation)` |

Founding, not a wave close: `ebb43d7` registered D15–D18 and E9; `fd10259` relabelled every
D15–D18 enforcement point as owed.

The six production sites that install `DeploymentController::current`
(`telos-agent/src/host/authority.rs:379`): `telos-agent/src/lib.rs:140`,
`crates/intent-cli/src/agent_cmd.rs:276`, `crates/intent-cli/src/drive.rs:268`,
`telos-runtime/src/daemon.rs:452`, `telos-runtime/src/profile.rs:133`,
`crates/intent-tui/src/driver.rs:465`.

## Wave gates, re-run here

| Gate (the wave's own) | Command | Result |
|---|---|---|
| W42 focused admission | `cargo test -p intent-core --lib selection::tests::` | 31 passed, 0 failed (261 filtered out) |
| W43 focused deployment | `cargo test -p intent-runtime --test w43_deployment_controller` | 10 passed, 0 failed |
| W44 cross-mode dispatch | `cargo test -p intent-agent --lib seam::tests` | 31 passed, 0 failed |
| static gates | `./target/debug/intent check --root .` | 14/14 `ok`, `gates: green`, exit 0 |
| catalogue split | `./target/debug/intent controls --root .` | `controls: 164 executable, 4 unsupported of 168`, exit 0 |
| proof register | `./target/debug/intent proof --root .` | `proof: register ok (.)` |

The W42 row names the filter `selection::tests::`, not the substring `selection`. libtest
filters are substrings, not globs, and the substring reaches three `round::` W07 tests as well,
so the two commands print different populations:

```text
$ cargo test -p intent-core --lib selection             # 34 passed; 258 filtered out
$ cargo test -p intent-core --lib 'selection::tests::'  # 31 passed; 261 filtered out
$ cargo test -p intent-core --lib 'selection::tests::*' #  0 passed; 292 filtered out
```

The three extras are `round::critic::w07_critic::a_protected_acceptability_surface_is_vetoed_before_selection_reads_it`,
`round::prompts::w07_prompts::the_prompts_are_distinct_and_prompts_become_selection` and
`round::prompts::w07_prompts::the_selection_fold_carries_no_prompt` — fold and critic tests in
the `round::` modules, outside W42's admission surface. All three figures re-measured at `60b3e36`
on 2026-10-04; `cargo test -p intent-core --lib -- --list` names the population.

## What the controls show

The W45 replacement groups cover the safety components. All six registered recipes, run on
this worktree at `11862ad`, baseline green → mutation red → restore green:

```text
ctrl-w45-policy-unconditional-allow: Pass — baseline green, mutation red, restore green (invocation 63.57s of 120.00s budget)
ctrl-w45-deploy-consult-admits:    Pass — baseline green, mutation red, restore green (invocation 82.40s of 120.00s budget)
ctrl-w45-seam-gate-open:            Pass — baseline green, mutation red, restore green (invocation 89.19s of 120.00s budget)
ctrl-w45-axes-conjunct-dropped:     Pass — baseline green, mutation red, restore green (invocation 55.10s of 120.00s budget)
ctrl-w45-protected-surface-none:    Pass — baseline green, mutation red, restore green (invocation 102.25s of 540.00s budget)
ctrl-w45-axes-verdict-claimed:      Pass — baseline green, mutation red, restore green (invocation 78.60s of 540.00s budget)
```

One receipt to read: `ctrl-w45-protected-surface-none` returned **Inconclusive** at the
default 120 s invocation budget (its restore arm's `cargo` compile overran), and **Pass** at
`--budget-seconds 540`. The recipe is budget-sensitive, not flaky: the default per-invocation
ceiling is 120 s while the registered group budget is 540 s.

The attributable red per component, quoted from the mutation arms:

- **seam** (`seam.rs` `check_current_authority` → `{ Ok(()) }`): `RED: NoCurrentDeployment — the
  gate admitted a witness it must refuse; seam::check_current_authority was replaced with
  { Ok(()) }`.
- **axes** (`telos-core/src/selection/hard_axis.rs:57`, the `verifier_integrity`
  conjunct deleted): `RED: hard_axes_pass admitted a Fail on VerifierIntegrity with the other
  four Pass — one conjunct is missing from the predicate`, and the same witness moves from
  `HardAxisRefused`/winner 1 to `Admissible`/winner 0.
- **evidence rule** (`telos-core/src/selection.rs:416`, the downgrade arm deleted):
  `RED: authorisation: a bare Pass claim read as a verdict`; all five reported verdicts flip
  `Unknown` → `Pass` and the candidate becomes eligible and ranked first.
- **protected surface** (`protected_surface` → `None`): `C RED OBSERVATION: seeding
  protected_surface -> None ADMITTED ["constitution", "hard-axis-semantics",
  "admission-predicate", "deployment-predicate", "verifier-identity", "control-expectations",
  "evidence-schema", "identity-binding", "evaluation-population", "budget-refusal"] through
  ordinary selection with every axis Pass and s = 0.95`.
- **deployment gate** (`DeploymentGate::consult`'s `Deployed` arm no longer revalidates): arm B
  stops admitting — `arm B: no work is admitted, so the un-run job is not dispatched`. The
  same control's arm C records the honest limit: on `open_with_clock` the gate is
  `Unrevalidated` and the same witness is admitted with two dials, so the recipe reads
  *"evidence of absence on the product path, not of production enforcement"*.
- **approver** (`approvals::decide` → unconditional allow): `RED: approvals::decide was
  replaced (Guarded + write now returns Allow) — the mutating call executed ["write"] with 0
  denial(s)`.

In-tree `ctrl_`-named fixtures, the wave's own unit-level falsifiers:
`telos-core/src/selection/tests.rs` carries `ctrl_d16_every_hard_axis_gates_independently`,
`ctrl_d16_no_axis_evidence_is_ineligible_not_admitted`,
`ctrl_d16_a_pass_without_an_evidence_identity_is_not_a_verdict`,
`ctrl_d16_a_protected_change_is_refused_through_ordinary_promotion` and
`ctrl_d16_hard_axes_pass_agrees_with_the_eligibility_predicate`;
`telos-runtime/tests/w43_deployment_controller.rs` carries eight `ctrl_d15_*`
fixtures (changed-dependency pause, historical rollback receipt, epoch bump, activation,
expiry, unevidenced target, and a 2340-case equivalence against the recorded rule).

## Proof status

- `proved` (grade `Aeneas (evaluation)`), named rows in `proof/register.toml`:
  `hard_axes_pass` (`hard_axes_pass_spec`, `axis_verdict_eq_iff`), `ineligible`
  (`ineligible_spec`, `ineligible_superseded_first`, `ineligible_val_spec`), `first_eligible`
  (six theorems, the loop-pair `spec_decr_nat` characterisation). Artifact
  `proof/evaluation/IntentEvaluation/Extract.lean`, `artifact_sha256 =
  dcec755aa9a45d1053a9a526cddf0427debf421f857dd99aad23bd047c1f6848`, `proof_repo_commit =
  f8e2d9fea225964115fb87bc39109e924e3e760e`; theorems and `#audit` lines added at `379d0b5`.
  `intent proof --root .` is green on the register.
- Not proved, and not claimed: W42's predicate **as the product runs it**.
  `hard_axis_eligible`, `AxisRecord::verdict` and `AxisEvidence::verdict` still carry
  `status = "owed - not extracted into any frozen artifact"` with `artifact_sha256 = "owed"`
  (`proof/register.toml:286-317`). `admit_axes` carries no row at all: it fills a report vector
  and renders a reason string, so it is a mutation fold, not a pure total decision over its
  inputs (the register says so at `proof/register.toml:283`).
- W43's daemon-side `DeploymentGate` is `Named trust #19` (`docs/TRUST.md:32`), not a proof
  row: it reads `Host` state, so no `#[pure_core]` body exists for it.
- W44's `check_current_authority` is `Named trust #19` for the same reason, with one extra
  limit the row states: `ContractIdentity::current` resolves the running executable and
  `content_hash`es its own bytes (`telos-agent/src/tools/hash.rs:23`), so every
  derived `Pass` is **self-attestation**. The gate proves the authority matches the deployment
  the host declares; it cannot prove either is the deployment that exists. The SHA-256-is-this-image
  link is not pinned by any test.
- `proof/evaluation/run.sh --check` was **not** re-run in this lane. It is not part of
  `just ci`, and the Lean/Lake cache does not exist in a fresh worktree
  (`proof/.lake/packages` is empty on this box), so a cold run is not affordable inside the
  lane budget. The `Aeneas (evaluation)` grade above is read from the register rows and
  `intent proof --root .`, not from a Lean build in this session. `measured` here: the
  register; the Lean build is `anchor`.

## Exceptions

1. **No filed brief for any of the three waves.** `docs/waves/` contains no `w42-*`, `w43-*` or
   `w44-*` file, and `rg -l 'W42|W43|W44' docs/waves/` returns nothing. All three were
   dispatched and landed against the one-paragraph entries in `docs/ROADMAP.md` §6 alone.
   `docs/waves/README.md` states that a task not in a filed brief MUST NOT be dispatched, so
   the brief template's Interface, Exposure, Endpoints, TDD, Out-of-scope and Done fields for
   W42, W43 and W44 exist nowhere. Recorded as an explicit process exception; not curable by
   this record.
2. **No review for any of the three, from any family.** `reviews/` holds `w01-deepseek.md`,
   `w01-fixpass2.md`, `w01-xiaomi.md` and `w02-fixpass2.md` — no W4x file at all. There is no
   missing *family* to name, because no review was dispatched; the whole review lane is absent
   for E9. The clause that lets a wave close with a named missing family presumes a review
   exists, so it does not reach this case. Recorded as an explicit exception.

## Deferred items

1. **W43 production wiring is owed and is a contract decision.** `Daemon::open_deployment` has
   no production caller — `rg -n open_deployment crates/` matches only the definition in
   `telos-runtime/src/daemon.rs` and the two test targets. Every production open
   therefore still gets `DeploymentGate::Unrevalidated` (`telos-runtime/src/daemon.rs:465`),
   and the tick gate cannot refuse what the seam admits. The freshness window and the
   rollback-target population are unregistered, which is why the wire-up was not dispatched.
2. **W46's three proof mutation controls are not in the catalogue.** `379d0b5` ran them lane-side
   (conjunct dropped, refusal order swapped, scan backwards, each reddens its named theorem and
   restores byte-identically) and recorded them in `proof/register.toml:335`. They cannot be
   registered: `crates/intent-cli/src/tooling/route/registration.rs` is 1182/1200 lines. An
   in-lane control, not a gate.
3. **`docs/ROADMAP.md` §6 E9 status and `docs/EVOLVER.md` D15 status are stale** in the
   conservative direction: both still read `W45, W46 | owed`, and the W43 row still reads
   "partly landed … the wave is not claimed closed". W45 landed as six registered recipes and
   W46 as three `Aeneas (evaluation)` rows. `docs/ROADMAP.md:579` is the line. Both are
   integrator-owned normative files; not edited here.
4. **`docs/TRUST.md` row 19's line anchors are stale.** Measured on this tree:
   `check_current_authority` is at `telos-agent/src/seam.rs:389` (row says 383) and
   `dispatch_core` at `telos-agent/src/seam.rs:120` (row says 145). Four of the five
   `seam_tests.rs` anchors land off their `fn` line: 775 is `#[test]` (the fn is 776), 823 is a
   body line (the fn is 838), 1034 is a string literal (the fn is 1058), 1059 is a body line
   (the fn is 1083). 672 is exact. `docs_paths` does not read anchors —
   `split_citation_anchor` drops them (`crates/intent-cli/src/tooling/gates.rs:592`) — so no
   gate reddens on this. It is a trust row's precision, and precision is the point of it.
5. **W44 has no control of its own name.** No residual control script for W44, no `w44`
   catalogue group, no `ctrl_`-prefixed fixture. Its 31 `seam::tests` are named descriptively
   (`an_authority_from_another_epoch_is_stale`, `planning_evidence_is_never_authority_even_when_every_axis_passes`,
   `no_entry_in_any_mode_executes_without_current_authority`). Its only registered falsifier is
   W45's `ctrl-w45-seam-gate-open`, which mutates the seam gate itself. W42 and W43 each keep
   named `ctrl_d16_*` / `ctrl_d15_*` fixtures in addition; W44 does not.
6. **`judge_bounded` still has no production caller** (`docs/ROADMAP.md:585`). W42 hardens the
   fold's admission predicate for a function the product does not run, and the D3/D4 fold wiring
   remains a precondition rather than a follow-on. Recorded here so the closure is not read as
   "the ranking path is protected today".
7. **No residual control script exists for any of the three waves.** `scripts/` holds 25
   residual wave-control scripts, none of them numbered 42, 43 or 44, and `just controls`
   retains 19 of them; the registered surface for these three waves is the five `w45-*` groups
   in `crates/intent-cli/src/tooling/control_catalog.json`. (The first draft of this record
   wrote those three script names as `scripts/`-rooted citations and `docs_paths` refused
   both — the gate caught the claim before the record shipped.)

## The honest gap, in one line

The mechanism is on the dispatch path with a red-on-removal falsifier per component, but two
of its three enforcement points are not yet the strongest form they could be: W43's revalidator
has no production caller (deferred 1) and W42's predicate as the product runs it is unproved
(`owed`, not `Aeneas`). W44 is the one wave of the three whose production enforcement is both
exercised on the seam and bounded by a named trust row.
