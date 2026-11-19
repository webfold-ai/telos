# Lessons from our own projects

Status: evidence base for W00 (gate integrity); **not normative** (`docs/RFC-KEYWORDS.md` §4) — requirements live in the linked documents. Compiled 2026-09-25 from local git histories
(`apeiron`, `penglai`, `syndesi`, `fold`, `rrsi`, `guardfold`, `agent-loop`, `sanguinehost.com`)
and the studied harnesses. Every item is a failure we can reproduce mechanically.

## 1. The depth ladder — what our projects teach about depth

| Level | Exemplar | Anatomy | What Intent adopts |
|---|---|---|---|
| L5 | **apeiron** | a `docs/` set (direction, intent, spec, plan, evidence) + trust boundary + RFCs; `direction.md` is *the sole programme authority*; claims graded (proved/tested/anchor); "a theorem name is a pointer, not evidence"; receipts per measurement; mutation controls | `docs/DIRECTION.md` as authority; `docs/TRUST.md`; intent/spec/plan/evidence per feature; receipts |
| L5 | **penglai** | Wave plans: intent → tasks (files owned, pure-helper extraction, determinism clause) → acceptance → out-of-scope → **closure record**; capture-based view acceptance; playtest gate | Wave briefs + closure records; capture tests for TUI/glyph-3D; explicit "NOT touched" lists |
| L4 | **syndesi** | `iter-N` specs, `ISSUES.md` recurring-pattern log (symptom/why/resolution/rule), `HANDOVER.md`, `MODULES.md` map, CI | `ISSUES.md` pattern log; iter specs; freshness checks so maps cannot rot |
| L4 | **fold** | `master-catalogue.md`, `COMPLEXITY.md`, `GOAL-FRAMEWORK-REVIEW.md`, benchmark receipts | catalogue + benchmark receipts; reject its scope sprawl |
| L3 | **rrsi** | README maps every paper claim → file:line; per-domain READMEs; conformance tests | keep paper↔code mapping and conformance fixtures |
| L2 | **guardfold / agent-loop** | README + tests only; fine for leaf crates | leaf crates stay small and single-purpose |
| L1 | **opencode / codex / hermes / openclaw** | docs + many workflows at scale, but drift shows (openclaw: 526 stale/superseded markers; omp: 43% fix-commits) | borrow patterns, not scale |

## 2. Failure catalogue (git-log evidence)

| # | Failure | Evidence | Mechanism | Class |
|---|---|---|---|---|
| 1 | **The gate measured itself** | apeiron `cf94f81`: "`whole_surface.rs` prints a LOSS marker … its `best()` is generic … all twenty-four instantiations landed in one frame … The gate was measuring itself." Fixed with `#[inline(never)]`; `contains` moved 0.90x→0.99x | measurement instrumentation changed the measured code | measurement integrity |
| 2 | **Visual regressions found only by playtest** | penglai `view-readability.md`: "only the surface of the water is rendered … no burning whatsoever" | no automated view acceptance until captures were added | missing acceptance |
| 3 | **Model collapsed to the majority baseline** | fold `e117970f` revert: "the GBM collapsed to the majority baseline under word-unigrams" | quality regression invisible until a benchmark was read | quality floor |
| 4 | **Core promise broken for many commits** | fold `4b9254d4`: "compact is still broken" | no failing gate on a headline capability | gate gap |
| 5 | **Dead monorepo / floating deps** | fold stops 2026-08-26; syndesi `93411b3` repoints off "the dead fold monorepo"; apeiron dev-dep `file:///home/socol/Workspace/fold` | dependency identity drift | reproducibility |
| 6 | **CI targets non-existent crates** | syndesi `ci.yml:31` builds `-p gateway-ast-index` while `Cargo.toml:12` members = `["."]`; main CI red in 5s | manifest and CI are two truths | manifest truth |
| 7 | **No committed lockfile** | syndesi (also rrsi, agent-loop) | builds resolve differently over time | reproducibility |
| 8 | **Docs rot** | syndesi `MODULES.md` "STALE — none of these crates exist"; `HANDOVER.md` (Jun 27) contradicts code; openclaw 526 stale markers | docs not gated | doc integrity |
| 9 | **Duplicate machinery, then revert** | syndesi `48cd7c2` revert(stage): "modelfold::auto::switchyard already does this, better"; apeiron `00a3629` "delete competing containers"; "delete the Keystore enum" | unowned duplication | ownership |
| 10 | **Vocabulary churn** | guardfold `e8125d9` "Rename tim_consult -> verdict_consult"; opencode v1→v2 permission rename rejects old configs; codex deprecated alias layers | interfaces renamed without compat | interface drift |
| 11 | **Unattributed dirty state** | apeiron memo §7: 69 modified files, +2720/−751 held uncommitted while treated as the basis | basis ≠ commit | state ambiguity |
| 12 | **God modules / sprawl** | omp `agent-session.ts` >10.5k lines, `agent-loop.ts` >3.6k; codex `session/mod.rs` ~5k; openclaw 48,946 files / 6.3 GB | no size budget | maintainability |
| 13 | **Stacked retry/failure policies** | omp 3 layers; syndesi failover + switchyard; hermes classifier + pool + fallback | no single owner for failure | failure policy |
| 14 | **Security boundary bypass** | syndesi `dispatch_action` calls `ToolRunner` with `Permissions::allow_all` (agent-loop `gate.rs:69`); Telos only on the TUI path | enforcement not at one boundary | enforcement |
| 15 | **Hostile provenance** | claude-code mirror: tests stripped, dangling imports, unlicensed | reference code with no contract | provenance |
| 16 | **Eval censoring** | `docs/study/harness-effect.md` §1 (F4): 22 of 81 ceiling-cancelled runs held a passing patch; scoring as zero conflates timeout with incorrectness | ceiling cutoff treated as correctness failure | eval integrity |
| 17 | **Unexercised edit** | `docs/study/harness-effect.md` §1 (F7): 30 KB tool output cap probe had no manipulation check; unexercised knob looked invariant | invariant under zero treatment exposure taken as evidence | experimental validity |
| 18 | **Family-wise delta** | `docs/study/harness-effect.md` §1 (F1): neither contrast resolved an average advantage; `argmax` over m candidates against single-candidate null ratchets noise | selection over m candidates inflates false-positive rate | statistical validity |
| 19 | **Served-model drift** | `docs/study/harness-effect.md` §1 (F9 + drift-gate incident): unpinned routes/quantizations scored as policy improvement; frozen policy is not a verified served model | unverified backend route drifts under frozen policy | reproducibility |
| 20 | **Usage-semantics double count** | `docs/study/harness-effect.md` §1 (F6): SDK inclusive input tokens added to read/write tokens booked 1950 tokens on 1000 turn; 48% cache share was arithmetic artifact | conflation of inclusive vs exclusive token accounting | cost integrity |
| 21 | **Post-hoc partition** | `docs/study/harness-effect.md` §1 (F3): contest vs repo split chosen after seeing panel; q moved from 0.10 to 0.013 on post-hoc family change | retrospective stratum selection masks aggregate reality | statistical validity |

### Scale-of-practice reading

Fix/revert share of commits: apeiron 2/280, penglai 0/65, syndesi 14/129 (~11%) vs codex ~13%,
opencode ~27%, omp ~43%, hermes ~48%. Not causal, but visible: plan-heavy, gate-heavy work
absorbs far less fix churn per commit. Intent should keep its own ratio low **because gates
exist**, not because nothing is attempted.

## 3. Reproduce them now — W00 gate suite

Every row becomes a mechanical check with a declared mutation. `just gates` runs the checks;
`just controls` runs each check's mutation and requires it to go red.

| # | Failure | Reproduction in Intent | Control (mutation that must redden it) |
|---|---|---|---|
| 1 | gate measures itself | every control declares its mutation; CI runs it (`scripts/gates.py --controls`) | remove the mutation from a control → the controls audit fails |
| 2 | visual regression | glyph/TUI capture tests with recorded thresholds (`tests/captures/`) | delete a depth cue → capture diff exceeds threshold |
| 3 | majority baseline | eval mini-suite floor per proposer/policy change | point the proposer at a constant-output fixture → floor test red |
| 4 | broken headline promise | each epic names its headline test; it runs in `gates` | disable compaction boundary → resume test red |
| 5 | dead deps | `deps.lock` check: no `branch =`, git deps pinned to 40-hex revs, deny-list of dead paths (`fold`, `file://` outside dev-deps) | flip a rev to a branch → check red |
| 6 | manifest truth | the manifest-truth check in `scripts/gates.py`: every `-p/--package` in CI/docs resolves to a workspace member; `cargo metadata` clean | add `-p ghost` to a workflow → check red |
| 7 | lockfile | assert `Cargo.lock` committed and unchanged by `--locked` build | delete the lockfile → gate red |
| 8 | doc rot | path/§-reference resolver; STALE banners must name the superseding doc | delete a referenced file → resolver red |
| 9 | duplication | new module must be listed in the crate map with its owner; duplicate-purpose PRs blocked at review | add a second scheduler module → ownership check warns/fails |
| 10 | vocab churn | golden config fixtures parsed by the current binary; renamed fields fail | rename a fixture key → parse test red |
| 11 | dirty state | candidate worktree must be committed and clean before evaluation | touch an untracked file → eval refuses |
| 12 | sprawl | file ≤1200 lines (`just budget`) — per-file only since the owner decision of 2026-09-30 removed the crate-wide cap | add an oversized fixture module → budget gate red |
| 13 | retry stacking | structural lint: retry/backoff loops only in `intent-providers::retry` | add a retry loop in the loop crate → lint red |
| 14 | boundary bypass | only `intent-agent::pipeline` may call `ToolRunner`; Guarded e2e negative fixture | force `allow_all` in the pipeline → negative fixture red |
| 15 | provenance | `third_party/` entries require LICENSE + NOTICE + pinned rev | add a vendored dir without LICENSE → gate red |
| 16 | eval censoring | run cancelled at ceiling with passing patch | `ctrl-w06-c-g3-ceiling-pass`: score ceiling run with passing patch as zero correctness or missing → red; `ctrl-w06-c-g3b-truncated-round-no-ratchet`: ratchet update on `eval_budget_exceeded` round → red |
| 17 | unexercised edit | candidate modifies knob that never binds (`fired == 0`) | `ctrl-w06-c-g2-unexercised-edit`: candidate with zero exposure admitted to selection → red |
| 18 | family-wise delta | round selects `argmax` over `m` null candidates | `ctrl-w06-c-g1-family-delta`: drop `a(m)` factor from `delta_family` → false-positive accept rate exceeds bound (red) |
| 19 | served-model drift | eval execution points to unpinned route or substituted model | `ctrl-w06-c-g4-served-model-drift`: unpinned route bypasses pre-flight drift gate → red |
| 20 | usage-semantics double count | provider input tokens treated as exclusive when vendor reports inclusive | `ctrl-w06-c-g5-cache-inclusive`: composition sum check fails on Anthropic-style inclusive usage fixture → red |
| 21 | post-hoc partition | candidate rejected on declared strata admitted on post-hoc subset | `ctrl-w06-c-g6-post-hoc-partition`: post-hoc partition admitted to selection → red; `ctrl-w06-c-g7-task-clustered`: unclustered naive pairs narrow CI below task bootstrap → red; `ctrl-w06-c-g8-claim-level`: aggregate-only solve rate report emitted without completion endpoints → red |

## 4. Artefacts to adopt (and their owners)

- `docs/DIRECTION.md` — programme authority, one page, supersedes all other docs (apeiron).
- `docs/TRUST.md` — every named trust boundary and its failure mode (apeiron boundary doc).
- `docs/waves/w<NN>-brief.md` + `w<NN>-closure.md` — dispatch and evidence (penglai).
- `docs/ISSUES.md` — recurring failure → resolution → rule (syndesi, but gated for freshness).
- `docs/RECEIPTS.md` — measurement receipts (fold/apeiron style) for Evolver rounds.
- `reviews/w<NN>-<model>.md` — two adversarial reviews per wave (ROADMAP §5).
- `scripts/gates.py` (+ `--controls`) — the W00 machinery above.

## 5. Deliberately not copied

- apeiron's proof scope folded into Intent's roadmap end (we earn it in W14–W16, not up front).
- fold's catalogue sprawl; openclaw's surface count; codex's crate count.
- Any doc that cannot be gated: if a document's claim cannot fail, it is a note, not a contract.

## 6. The shared box — a fan-out is a resource claim (2026-10-04)

Symptom: opencode terminals died repeatedly during a 20-lane fan-out; no panic, no
kernel OOM line, journal shows three kitty scopes at 54.1/54.4/53.0 GiB RSS with
50.9/48.8/49.1 GiB swap peaks on a 62 GiB box. Cause: uncapped `cargo` workspace
builds (0.5–2.7 GiB each) and Lean lanes inside the same terminal cgroup; the kernel
stopped scheduling the cgroup rather than killing it, which presents as a frozen
terminal. A second failure class appeared the same night: `systemd-run` scopes with
caps smaller than their command's real need were OOM-killed (`Failed with result
'oom-kill'`), so a cap is only useful when it fits the command.
Resolution: `docs/ROADMAP.md` §9 — bounded, slotted builds (`build-slot`, 3 GiB
units against an eight-unit pool, caps 3/6/12 GiB), never a wider build fan-out than
eight lanes, and no measurements against a live fan-out. Rule: an uncapped build is
not admitted and its result is not evidence.
