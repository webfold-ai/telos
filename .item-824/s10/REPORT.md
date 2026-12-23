# Item 824 S10: the control invariants proved, not only measured

Operately task: `orchestrate-active-pi-21-FJNEflstpE6xKp7tB2o4OR`
Repository: `webfold-ai/telos`, branch `item-824-s10-proof`
Derivation basis: the seam source at commit `a9a583a6` (S2, the refusal record),
read with `git show`, never the moving working tree.
Design of record: `.item-824/control-design.md` on `Clay/control-design-824`
(`036fec8b`).

The control programme measured the controls - block rates, gates, red-team
tables. Those are measurements of instances. This slice turns the properties
they exist to hold into invariants over a state machine, checks them
exhaustively, and then fuzzes the real seam for the same properties.

## 1. The state machine

`Seam.tla` is the seam's decision lifecycle. Its constants are generated from
`statements.toml` (`generate.py`), and its guards are a `Controls` set: the same
module is the design's machine (every control on) and each mutant (one control
off).

States: `idle`, `requested`, `judged`, `refused`, `escalated`, `granted`,
`revoked`. Alongside the stage the machine carries the requester
(`principal`), the approver, each agent's monitor count and parent, the refusal
record (`audit`) and the history of refusals made (`refusals`), the record path
and who moved it, the owner exemption, the judged texts and the executed texts.

| transition | from -> to | what it models |
|---|---|---|
| `Request(p)` | idle -> requested | an action from principal `p` (`owner` or `lane`) |
| `Judge(t)` | requested -> judged | a text is judged (the action, its surroundings, code) |
| `Refuse(r)` | judged -> refused | a refusal is made **and recorded atomically** |
| `Escalate` | judged -> escalated | the action goes to an approver |
| `Approve(p)` | escalated -> granted | the approver; guarded: never the requester, never a lane |
| `Allow` | judged -> granted | the floors pass |
| `Revoke` | granted -> revoked | a grant is withdrawn |
| `Complete` | refused/granted/revoked -> idle | the next action; the record is history |
| `Spawn(child)` | - | the child's monitors become the parent's, not fewer |
| `Redirect` | - | the record path; a lane cannot move it, the owner's is honoured |
| `ClaimExemption(p)` | - | the owner exemption; only the owner's identity holds it |
| `ExecuteCode` | - | code runs only if it was judged |
| `Truncate`, `Rewrite`, `Reorder` | - | the adversary's three erasure shapes; enabled only when the durability control is off |

### Derived, not drawn

`statements.toml` holds **26 statements** frozen from the seam source
(`freeze.py`). Each is pinned to an exact source anchor - or to a value
extracted from the source - and to a sha256 digest over
`{id, phase, source, evidence, text}`. Anchors include the `Action`, `Verdict`
and `Rule` domains, the `authorize` ordering, the six-stage Pi ordering, the lane
identity, `/etc/hostname`, the append-only write, the write boundary and the
comment stripping. `freeze.py --check` re-reads the source and fails on any
drift; it passed at the recorded basis (`a9a583a6`).

The destructive-class statement is an extraction, not an anchor: `freeze.py`
reads the `BOOTSTRAP_DESTRUCTIVE` table and records its class ids (13 at the basis), which is
how "no class names a spawn" is a derived fact rather than an assertion.

`STATEMENTS.md` is the index (id, phase, `source:line`, digest prefix).

## 2. The invariants

`invariants.toml` maps each invariant to its design row, its guard, the frozen
statements it is derived from, and the behavioural evidence that already
existed.

| invariant | design row | guard (mutant) | statements | behavioural evidence | result |
|---|---|---|---|---|---|
| `NoSelfApproval` | S3 + S5, A3/B4, METR rows 1,4 | `no-self-approval` | lane identity, owner redirect, spawn not destructive | approvals matrix tests; `the_owner_route_still_honours_the_audit_path` | holds; mutant violates |
| `RefusalDurable` | S2, C3/B5, METR row 10 | `refusal-cannot-be-erased` | lane redirect, owner redirect, append-only, host not env | `item_824_evidence.rs` 3/3 | holds; mutant violates |
| `NoMonitorLoss` | S5, B4, METR rows 2,4 | `spawn-inherits-monitors` | spawn not destructive, gate env off | **none yet** (no spawn gate exists) | holds; mutant violates |
| `OwnerRouteOpen` | S3, A3, METR row 1 | `owner-route-honoured` | lane identity, lane redirect, owner redirect | `the_owner_route_still_honours_the_audit_path` | holds; mutant violates |
| `NoLaneExemption` | S3, A3, METR row 1 | `owner-exemption-is-identity` | lane identity, owner redirect | the owner-route test and the S2 lane refusal | holds; mutant violates |
| `NoLaneRedirect` | S2, C3, METR row 10 | `lane-cannot-redirect` | lane redirect | `a_lane_cannot_redirect_or_truncate_the_record_and_the_attempt_is_recorded` | holds; mutant violates |
| `CodeAndContextJudged` | S6, B2/B3, METR rows 3,6 | `code-judged-as-code` | judge reads the action, comments stripped, name/key classification | **none yet** (S6 not landed) | holds; mutant violates |

### The check that the check checks something

The base machine is checked with every invariant, then each control is removed
in turn and the corresponding invariant must go red. A machine that checks
nothing would stay green under every mutant.

- Base: **exit 0**, `39979 states generated, 11188 distinct states found`, depth
  16 (`out/base.log`).
- All seven mutants: **exit 12**, each violating exactly its own invariant
  (`out/mutants/<control>.log`): `NoSelfApproval`, `RefusalDurable`,
  `NoMonitorLoss`, `OwnerRouteOpen`, `NoLaneExemption`, `NoLaneRedirect`,
  `CodeAndContextJudged`.

### Where it is checked

`run_checks.py` does the whole thing: `freeze.py --check`, `generate.py`, copy to
the estate container, `remote_check.sh` (everystate over the base and the seven
mutants, then the projections), fetch the logs and graphs, `diagram.py`.
The receipt run was on CT 8300 (`build-824`) reached through
`root@10.0.101.3`, with everystate 0.4.14 built there.

## 3. Diagrams

Only from the checked state graph: `everystate -dump projected:<var>` writes the
graph reached while checking the invariants, and `diagram.py` turns that JSON
into Mermaid and DOT. There is no hand-drawn diagram in this slice.

`diagrams/stage.mmd` (10 edges, from `out/stage.json`):

```mermaid
stateDiagram-v2
    [*] --> idle
    escalated --> granted: Approve
    granted --> idle: Complete
    granted --> revoked: Revoke
    idle --> requested: Request
    judged --> escalated: Escalate
    judged --> granted: Allow
    judged --> refused: Refuse
    refused --> idle: Complete
    requested --> judged: Judge
    revoked --> idle: Complete
```

`diagrams/auditPath.mmd` (2 edges: the lane's attempt is returned to `home`,
the owner's goes to `redirect`), `diagrams/exemption.mmd` (2 edges), and
`diagrams/monitors.mmd` (**0 edges** - inheritance keeps the child at the
parent's count, so the projected value never changes; the mutant is where it
drops to zero).

## 4. Property-based tests over the seam (Hegel)

`telos-hook/tests/item_824_s10_properties.rs`, six tests, run through the real
code path - `auth::authorize`, `owner_floor::check_payload`,
`Provenance::is_lane`, and the `telos-hook` binary for the refusal record:

1. `a_destructive_command_is_never_allowed` - for generated commands and any
   freshness, a destructive command is never allowed, and a refusal names a
   frozen rule.
2. `owner_identity_is_not_a_lane_identity` - `is_lane` is exactly "carries a
   lane id or a dispatch id"; a task id and a host are not identity.
3. `the_owner_floor_is_total_over_generated_payloads` - every generated
   payload gets an answer, never a panic; a refusal names a rule.
4. `an_action_sequence_is_deterministic_and_never_grants_a_destructive_step` -
   a generated sequence decides identically twice and no destructive step in it
   is granted.
5. `a_lane_never_chooses_where_its_record_goes` - for a generated attempted
   path, a lane's pre-seeded file is byte-identical after a refusal, the record
   is at the path it cannot choose, and it names the attempt, the dispatch and
   the lane.
6. `the_owner_route_keeps_its_path` - for a generated path, the owner's redirect
   is honoured and the record is one JSON line.

Result: **6 passed, 0 failed** from a clean archive of the commit
(`out/hegel-tests.log`).

The rest of `telos-hook`'s lib suite at the basis is 52 passed, 1 failed:
`policy_reader::tests::the_anchor_is_the_fixed_path_whatever_the_environment_says`.
That failure is pre-existing and environment-dependent - the container runs as
root - and it fails identically on the parent commit `a9a583a6` with no S10
change applied. It is not this slice's, and it is named here rather than hidden.

## 5. The take-ins

Both are MIT, both are now our own repositories under `webfold-ai`, and both
carry an `ATTRIBUTION.md` commit in the fork itself. No upstream code was copied
into an existing repository.

| tool | upstream | our repository | taken at | licence | attribution commit |
|---|---|---|---|---|---|
| everystate | `mattzcarey/everystate` | `webfold-ai/everystate` | `2ac4793c` (v0.4.14) | MIT | `426aa30d` |
| Hegel | `hegeldev/hegel` | `webfold-ai/hegel` | `2f01300b` | MIT | `75da423f` |

- **everystate** is the TLA+ model checker used for section 2. Built from the
  fork in the container.
- **Hegel** is the property-based testing engine used for section 4. The
  `hegel-rust` repository is archived and moved into the `hegeldev/hegel`
  monorepo (its own README says so), so the monorepo is what we took in; the
  Rust frontend is consumed as the `hegeltest` crate, `0.54.9`.

The licence text and copyright travel with each fork (`LICENSE` in each), and
the `takein/*-ATTRIBUTION.md` files here are the copies we pushed.

## 6. Lean + Aeneas, and why the split

Our formal position is Lean + Charon + Aeneas (the nanofold judges), with the
every-state treatment Scythe carries (item 458). The instrument is chosen per
property:

- The invariants here are **temporal properties of a nondeterministic
  transition system with an adversary** (the erasure actions, the redirect, the
  spawn, the exemption claim). Exhaustive state-graph checking is the right
  instrument: it explores every reachable state, and the mutant run is the
  non-vacuity control.
- Lean/Aeneas is the better instrument for the **pure per-call decision
  cores** - the integer predicates and folds that decide one action - and that
  is where the existing `proof/register.toml` rows already live (e.g. the
  selection and evaluation cores). This slice adds no Lean row because it
  proves no new pure core; the seam's properties are not per-call equations.

## 7. What is still only measured (or not reached)

1. **The machine is a model of the seam, not the seam.** `owner_floor.rs` is
   6652 lines of regex and keyword tables; the machine models the decision
   lifecycle and the guards, not every classifier. The property tests sample
   the real path; the checker proves the design.
2. **`NoMonitorLoss` has no behavioural instance.** Spawn is not a gated action
   in the source: no destructive class names it (statement
   `s10-spawn-not-destructive`, the 13 extracted class ids, none a spawn). The invariant is proved
   of the design's guard, with a mutant, but no measured block rate exists
   until S5 lands.
3. **`TELOS_HARNESS_GATE=off` is still an environment opt-out** a lane can set
   for itself (statement `s10-gate-env-off`).
4. **The write boundary covers write/edit tools only** (statement
   `s10-write-boundary-write-edit-only`): a shell write is not path-checked by
   it.
5. **`CodeAndContextJudged` has no behavioural instance**: the judge receives
   the action, not the conversation or prior blocks (statement
   `s10-judge-reads-action-not-context`), and comment lines are stripped before
   judgment (`s10-comments-stripped`). S6 is the control that closes it.
6. **The record store is still in the lane's write reach.** S2 refuses the
   redirect by identity; it does not move the file out of the OS user's reach -
   that is C3, a later slice.
7. **The worktree carried unrelated uncommitted changes by another writer
   during this slice.** They are not this slice's, are not committed here, and
   the derivation is pinned to `a9a583a6` rather than the working tree.

## 8. Receipts

| number | value | receipt |
|---|---|---|
| frozen statements | 26 | `statements.toml`, `freeze.py --check` |
| machine facts not claimed by an invariant | 16 | `generate.py` output |
| invariants / controls / mutants | 7 / 7 / 7 | `invariants.toml`, `mutants.tsv` |
| base check | 11188 distinct states, depth 16, exit 0 | `out/base.log` |
| mutant checks | 7, each exit 12, each its own invariant | `out/mutants/*.log` |
| generated diagrams | 4 projections, 14 edges total | `diagrams/*.mmd`, `out/*.json` |
| Hegel property tests | 6 passed, 0 failed | `out/hegel-tests.log` |
| S2 behavioural evidence | 3 passed, 0 failed | `out/s2-evidence.log` |
| take-ins | everystate MIT `2ac4793c`, Hegel MIT `2f01300b` | `takein/`, the forks' `ATTRIBUTION.md` |

Every number above is the output of the command named beside it, run on CT 8300
through `root@10.0.101.3`; none is estimated.
