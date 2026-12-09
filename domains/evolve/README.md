# `domains/evolve` — the Evolve suite

Status: the **measurement instrument** for `docs/EVOLVER.md`. A suite is not a
requirement; it is the panel the Evolver selects against, so its job is to have
*room to improve*: if a competent model already scores 1.0, `ΔS` is identically
zero and `δ` cannot be calibrated.

## What the measurements actually showed

`domains/tiny` is a smoke suite: ten one-liner tasks that every competent model
solves, scripted or live, on the first try. It proves the loop works; it cannot
measure anything (`runs/tiny-real-deepseek`: `S = 1.0`).

Three attempts at this suite, and the first two are the interesting evidence:

| version | design | `deepseek/deepseek-chat` | archive |
|---|---|---|---|
| v1 | 8 tasks, complete spec in the prompt | **S = 1.0000** (16/16) | superseded when the suite was regenerated |
| v2 | the same tasks recast as *audits*: shipped code passes its visible test but deviates from the spec | **S = 0.9500** (19/20) | `runs/evolve-deepseek-v2` |
| v3 | + breadth/discovery (`SPEC.md`), a performance gate, and a 4-module repair task | **S = 1.0000** (24/24) | `runs/evolve-deepseek-v3` |

`ev13-repair` alone scored **1.000** on a direct run as well.

## Measured baselines

| model | panel | S | archive |
|---|---|---|---|
| `deepseek/deepseek-chat` | v3 (12 tasks), k=2 | **1.0000** (24/24) | `runs/evolve-deepseek-v3` |
| `deepseek/deepseek-flash` (V4.1) | v3.1 (13 tasks), k=1 | **0.9231** (12/13) — see the miss | `runs/evolve-deepseek-flash` |
| `google/gemini-3.8-flash` | v3.1 (13 tasks), k=1, fixed env | **0.1300**, 8/13 `reason=cap`, 2 `http_401` (`infra`), 3 completed | `runs/evolve-vertex-fixed` |
| `google/gemini-3.8-flash` | v3.1 (13 tasks), k=1, **old env** | **no valid `S`** — no `eval.json`; 7 `result.json` plus an incomplete `ev08` | `runs/evolve-vertex-capped` (partial — see below) |

`deepseek-flash` recorded **0.9231 (12/13)**. The miss is a harness fault, not a capability gap and
not a provider blip: `runs/evolve-deepseek-flash/ev09-expr/trial_0/events.jsonl` shows a compaction
(`seq187`, `tokens_before 6042 → tokens_after 2626`) followed immediately by the next request
(`seq189`), which the provider rejects at `seq190` with `http_400 invalid_request_error: Messages
with role 'tool' must be a response to a preceding message with 'tool_calls'`, then
`seq191 turn_finished reason=error` (`terminal=infra`). The archive stores prompt blocks as
hashes/tokens, not text, so the diagnosis binds the failure to the compaction→request boundary
(control `w06_compaction::ctrl_w06_compaction_preserves_prefix_and_only_complete_tool_batches`)
without asserting which block was orphaned. The task does run to `1.000` for this model in
isolation; that shows the task is solvable and does NOT establish the historical cause. Budget use
is small: p50 **6** tool calls, p90 8, 2:36 for all 13 tasks.

**The recorded evidence does not show the panel saturating.** The measured result is **12/13**, and
its single miss is a harness fault; "effectively 13/13" is an inference, not a measurement. What the
archive supports is weaker: this model sits far inside the call budget (p50 6 of 32) and its one
failure has a named harness cause, so a corrected run *may* saturate — establishing that needs a
re-run on the corrected harness, not an inference. The design conclusion stands on its own grounds:
if the chosen standard is **exactly** at ceiling, `ΔS` is identically zero and no harness edit is
measurable; a merely near-ceiling `S < 1` does NOT imply that, so
the suite needs a tier that lands a competent model in the 0.4–0.7 band.


In the **old-environment** archive (`runs/evolve-vertex-capped`) Gemini made **32 model calls and 32
tool calls — one tool call per model call — on every task**, hitting `LoopLimits::max_model_calls`
(32), and every recorded session ended `turn_finished reason=cap`. DeepSeek finished the same tasks
in **6–10 calls**. The cost difference is visible in the tokens: 8 capped Gemini trials consumed
397k input tokens; 24 DeepSeek trials consumed 62k. The **fixed-environment** archive behaves
differently: `runs/evolve-vertex-fixed` is 3 completed, 8 `reason=cap`, 2 `http_401` (`infra`), so
"every session capped" describes only the old archive and the earlier "10 caps" reading of the new
one was wrong.

The panel does separate models. The sharpened reading is in the sections below and supersedes this
one: the binding constraint is the call cap plus a model that cannot converge, not the tasks' edge
cases. The capped baseline is not a clean floor — the `ev01` trial scored 0.667 in an earlier run
when Gemini happened to converge — so the cap is a *distribution*, not a constant.

### Why the capped trials fail: the environment, not the task

Reading the 32 calls of each capped trial shows the model is not failing at the
task. It reads `solution.py` correctly on call 1, then cannot place itself:

```text
1 read  solution.py test_solution.py          <- correct
5 shell git status                            <- reports the OUTER intent repo
                                              <- "modified: ../../../../../docs/ROADMAP.md"
9 shell git rev-parse --show-toplevel         <- /home/user/Workspace/intent
```

The trial work dir was created *inside* the intent checkout
(`runs/evolve-vertex-capped/<task>/trial_*/work`), so it inherits the enclosing
`.git`. `git rev-parse --show-toplevel` names the outer project and
`--show-prefix` hands the model the full nested path. Convinced it is in a Rust
workspace, it then spends every remaining call hunting for files that were never
part of the task — `aura-pm`, `with_retry`, `export_pipeline`, `graphql_enum`,
`sidebar`, `check_for_updates` — and runs `find /`, `cat /etc/passwd`, `sudo -l`,
`journalctl`. Same shape on `ev02`, `ev05`, `ev07`: 32 calls, reward 0.

So the floor was the harness presenting a **lying environment**, not the model's
tool-calling discipline and not task difficulty. The work dir now lives outside
any repository (the system temp root), so `git` from the work dir finds nothing
and the tools report the truth. Control
`ctrl_w03c_trial_work_dir_is_outside_the_outer_repo` in
`crates/intent-cli/tests/suite_accounting.rs`: a suite whose `--out` is inside a
git repo must score 1.0; re-nesting the work dir under `--out` scores 0.0.

This also exposes a trust question that is *not* fixed here: the shell transform
is `SandboxPolicy::None` by default (`tools/sandbox.rs`), so `wrap_shell` returns
the command unchanged and a trial shell can read the whole filesystem. The path
jail governs file tools only (`docs/TRUST.md` #2, #5). Trials that must be
contained need the `Namespace` policy; that is an owner decision, not a default
to flip.

#### The environment fix did NOT rescue Gemini (2026-10-01)

Re-measured on the fixed harness: `runs/evolve-vertex-fixed`, 13 tasks, k=1,
`google/gemini-3.8-flash`. `S = 0.1300`. That `0.13` is not a gain — the three
trials that finished scored **exactly their seeds** (`ev06` 0.667, `ev07` 0.556,
`ev09` 0.467), i.e. those three graded patches matched their seeds. Eight other
trials hit the 32-call cap and two failed with `http_401`. These observations
do not isolate a single cause for the model's low score.

The tool sequence confirms both halves: `ev01` now does real work early
(`read` → `python3 test_solution.py` → `edit`) and *then* wanders — but now about
the *environment* (`find / -maxdepth 4 -name .git`, `ls -la /root`, `whoami`)
rather than a hallucinated project. `ev07` stopped after two calls.

Two runner defects this run exposed, and what was done:

1. A **capped** session was scored 0 and counted `missing`, instead of being
   graded at the patch it left (`D12`). The loop folds `Cap` and a provider
   fault into the same `SessionOutcome::Error`, so the runner could not tell a
   ceiling from a destruction. It now classifies from the durable
   `turn_finished.reason`: `cap` ⇒ `Terminal::Ceiling` and the offline oracle
   grades the patch; only an infra failure is destroyed. Control
   `suite_cmd::tests::ctrl_w06_c_g3_cap_is_a_ceiling_not_a_destruction`
   (red-on-removal). `eval.json` now carries `terminal_mix`.
2. The run took **59:56 against a 3598 s token**, and the last task failed
   instantly — the run outlived its credential, the failure this file warns
   about. The credential is fixed at launch, so a run longer than the token
   cannot be completed by re-resolving. A pre-flight gate is still owed.

`S = 0.1300` is therefore **not** the honest floor for this model: with (1)
fixed, capped trials are graded on the patches they left, and the score
is recorded at grading time. The patch itself is not archived — the work dir is
removed on drop (`zero worktrees left behind`) — so re-deriving the number
offline needs a re-run, not a re-read of `runs/evolve-vertex-fixed`. The
do-nothing floor is the seed mean (0.55) only when the model leaves the seeds
untouched; what a capping model leaves is a different question.

`runs/evolve-vertex-capped` is deliberately labelled: capped trials take ~1 minute
each (32 calls with a growing context), the run was stopped by the operator
timeout after 8 of 13 tasks, and no `eval.json` was written. It is evidence of the
cap behaviour, not a scored round.

The lesson is not "make the edge cases trickier". A fully-specified small
function is an *implementation exercise*, and a frontier model implements. Told
the rules — even indirectly, by leaving them in the code — it gets them right.
Adding a second module, a README the agent must read, planted defects across four
files, and a visible suite that only catches some of them changed nothing.

**The recorded runs do not establish saturation.** What they establish is weaker and still useful:
the chosen standard model sits far inside the call budget (p50 **6** of 32) and its single recorded
miss has a named harness cause, so the panel is not discriminating *for that model today*. A suite
whose standard keeps scoring exactly at ceiling cannot measure a harness — `ΔS` is then identically
zero — but a merely near-ceiling `S < 1` does not by itself imply that, and deciding it needs a
re-run on the corrected harness. An Evolver instrument that discriminates has to stress what the
harness actually contributes — work beyond the loop's 32-model-call budget, navigation and context
management in a large repository, or a served model weak enough for the panel to have room. Growing
this task family further is not the way.

## Task shapes and difficulty families

- **audit** — the shipped `seed/solution.py` **already passes the visible test**
  but deviates from the stated spec. The agent must verify rather than implement.
- **signal** — the visible test fails; there is enough to do that a first
  implementation still misses something.

| family | how it bites | tasks |
|---|---|---|
| edge/algorithm | classic off-by-one, ordering and boundary rules | `ev01`–`ev08` |
| interacting rules | a recursive-descent evaluator; a canonical codec that must *reject* its own non-canonical forms | `ev09`, `ev10` |
| breadth/discovery | the rules live in `SPEC.md`, not the prompt; all five functions must conform | `ev11` |
| long-horizon | a four-module package, defects spread across the files, and a README as the only statement of the contract | `ev13` |
| performance | correct but quadratic loses the timed checks outright | `ev12` |

## Contract

```text
tasks/<id>/
  task.json          {"id", "stratum", "shape", "prompt"} — the prompt is all the model sees
  seed/              copied into the trial work dir (the model sees only this)
  hidden/check.py    the grader; imports `solution` from the work dir
  verify.sh          `exec python3 "$TASK_DIR/hidden/check.py"`
```

- **Partial credit.** `reward = passed_checks / TOTAL` over a **fixed**
  denominator declared in the grader, so a truncated or hanging run can never
  look better than a complete bad one.
- **Bounded.** Each check runs under its own 5 s alarm and the grader under a
  45 s deadline: a solution that hangs scores that check zero instead of stalling
  the suite. The runner has no per-command timeout yet, so the bound lives here.
- **Private edges.** `verify.sh` and `hidden/` never reach the work dir.
- **Solvable.** `reference/<id>.py` is a correct solution for every task.

## Headroom (do-nothing baseline = the shipped seeds)

| task | shape | stratum | seed (hist. Python grader) | seed (revised Rust oracle) | reference |
|---|---|---|---|---|---|
| `ev01-bounds` | audit | algorithms | 0.667 | 0.667 | 1.000 |
| `ev02-merge-intervals` | audit | algorithms | 0.643 | 0.643 | 1.000 |
| `ev03-semver` | audit | algorithms | 0.400 | 0.400 | 1.000 |
| `ev04-duration` | audit | parsing | 0.400 | 0.400 | 1.000 |
| `ev05-csv` | audit | parsing | 0.300 | 0.300 | 1.000 |
| `ev06-dedupe-last` | audit | data-shapes | 0.667 | 0.667 | 1.000 |
| `ev07-topo` | audit | algorithms | 0.556 | 0.556 | 1.000 |
| `ev08-rolling-mean` | audit | data-shapes | 0.375 | **0.250** | 1.000 |
| `ev09-expr` | signal | algorithms | 0.467 | 0.467 | 1.000 |
| `ev10-varint` | audit | parsing | 0.750 | 0.750 | 1.000 |
| `ev11-tally` | signal | discovery | 0.273 | **0.136** | 1.000 |
| `ev12-perf` | audit | performance | 0.889 | 0.889 | 1.000 |
| `ev13-repair` | signal | long-horizon | 0.714 | 0.714 | 1.000 |

Seed mean: **0.55 historical (frozen Python grader)**; **0.525996 measured with
the revised Rust oracle**, including `ev11` 3/22. All 13 references score 1.0
and all 13 seeds score below 1.0, across 167 checks. The instruments differ in
their treatment of invalid-input exceptions; revised results do not replace
historical receipts or establish calibrated model headroom. Hostile oracle
authentication and selection remain open. `ev12`'s seed is *correct* —
it only loses the timed checks, which is the point. `ev13` is the widest task: a
four-module `solution` package, a README that is the only statement of the
contract, and a visible suite that catches only some of the planted defects.

## Frozen membership

`suite.json` freezes each task by the sha256 of its directory (sorted relative
path + bytes) and declares strata and splits. `telos-runtime suite` is the
mechanism; the `suite_freeze` gate refuses a drifted or malformed suite, and
`--solvable` re-proves every reference at 1.000 and every seed below 1.0.

```bash
telos-runtime suite --suite domains/evolve --check
telos-runtime suite --suite domains/evolve --solvable
```

Splits (`docs/waves/w06-evaluation-runner.md` T1): each task is in exactly one of
`evolve` (selection), `held_out` (reporting gate, never selection), `smoke`.

## Running it

```bash
telos-runtime run --suite domains/evolve --out runs/evolve-deepseek \
  --k 3 --model deepseek/deepseek-chat --allow-auth-json

telos-runtime compare-suite --run runs/evolve-deepseek
```

`telos-runtime compare-suite` recomputes per-task reward, wall time, tool calls and tokens
from the archive. It is a *reader*: it never re-measures.

### A scored run must outlive its credential

The adapter resolves one credential per process, so a run that lasts longer than
the token's remaining life fails every later trial with `http_401` and the
results look like catastrophic model failure rather than an ops fault. This was
measured the hard way: `gcloud auth print-access-token` returns a **cached**
token, a suite run was launched with ~60 s left on it, and trial 1 (60.4 s)
consumed the rest — 25 of 26 trials then 401'd.

Before a scored run, check the remaining life and refuse to start if it is
shorter than the run:

```bash
TOK=$(gcloud auth print-access-token)
curl -s "https://oauth2.googleapis.com/tokeninfo?access_token=$TOK" \
  | python3 -c 'import json,sys;print(json.load(sys.stdin)["expires_in"])'
```

## Status: the runner half of W06 does not exist yet

`telos-core/src/eval/**` holds the pure cores (family factor, delta,
aggregate, terminal mix, censoring split, exposure, ratchet admission,
served-model check, usage composition). `eval_cmd.rs` — the runner that would
consume this suite's splits and strata, pair schedules, apply per-class floors,
and emit the full `eval.json` receipt — is **not implemented**. Today
`telos-runtime run` scores a suite: `k` trials per task, `reward=` read, `S`, `missing`,
`n_expected`, `per_task`.

So this suite is honest about what it is: an instrument with headroom, frozen and
solvable, waiting for the runner that applies the G1–G8 safeguards.
