# RRSI reference — benchmark + evaluation protocol (evidence)

> Evidence — not normative (`docs/RFC-KEYWORDS.md` §4).

Extracted 2026-09-25 from `/home/socol/Workspace/rrsi` (Apache-2.0), the executable reference for
RRSI: *Regularized Recursive Self-Improvement of Agent Harnesses* (Xia et al., arXiv 2609.24972).
Feeds `docs/ROADMAP.md` W06/W07/W17 and `docs/DIAGNOSTICS.md`. Refs are `rrsi/<path>:line`.

## 1. Estimator (the paper's Eq.)

`rrsi/evaluate.py:28-42`:

```text
S_hat(H) = 1/(k|D|) Σ_x Σ_j r(x, τ_x^(j))          r ∈ [0,1], optional weights
C_hat(H) = 1/(k|D|) Σ_x Σ_j c(τ_x^(j))             c = policy tokens
```

- **Missing trial ⇒ r = 0 with the full denominator** (`evaluate.py:33-36`,
  `TaskResult.rewards` comment `:53`). Never an absent slot — "a candidate cannot look better
  by destroying the trials it finds hard."
- **Weights** (`aggregate :104-119`): coding/eng trials weight 1; Harvey LAB trial weight =
  criteria total, reward = criteria passed/criteria total, so `S` is the benchmark's own metric
  (fraction of criteria passed over all tasks).
- **Cost** `C_hat` is mean per-trial policy tokens; `None` when no trial carries counts
  (`:117`). Reference's `relative_cost_change` maps `None`/falsy to `0.0`
  (`evaluate.py:131-135`) — the exact behaviour Intent rejects (unknown ≠ zero).
- Per-task records persist rewards/weights/tokens/missing (`TaskResult :51-68`); `EvalResult`
  serialises to JSON (`:82-101`).

## 2. Noise calibration

`rrsi/calibrate.py:28-41,85-108`:

- `delta = z · sd(null ΔS)`, `z = delta_z` (2.0 default): an unchanged harness clears
  `S* − delta` ~97.5% of the time.
- Two methods: ≥2 independent base evaluations → direct sd of scores × √2; otherwise bootstrap
  over trials within each task (`bootstrap_se :54-68`, reps 2000, seed 7) × √2 (with the k
  correction `:101`).
- Output records `delta, z, sd_null, sd_null_bootstrap, se_bootstrap, method, n_evals, k,
  n_tasks, S_base, C_base` (`:104-108`) — the calibration *provenance* is persisted.
- `delta = null` in an instance config triggers re-estimation (`README.md:53`).

## 3. Instances (paper's three, with exact configs)

| Instance | Evolve | Held-out | OOD | Metric | δ | β0 / β1 | k | Guards |
|---|---|---|---|---|---|---|---|
| coding | Terminal-Bench 2.1 | — | SWE-bench Verified | pass rate | 0.017 | 0.10 / 44.5 | 2 | — |
| workspace | Harvey LAB, 120 tasks | 40 ID, stratified by practice area | JobBench, GDPval, APEX-Agents | weighted fraction of rubric criteria | 0.004 | 0.10 / 35.4 | 2 | — |
| eng | EngDesign-Open, 61 tasks | whole suite | Frontier-Eng | pass rate (combined score as extra) | 0.020 | 0.15 / 24.4 | 4 | valid-rate drop ≤0.03, no-submission rise |

Sources: `rrsi/domains/coding/rrsi.json:4-13`, `rrsi/domains/workspace/rrsi.json:3-6`,
`rrsi/domains/eng/rrsi.json:4-24`, `rrsi/domains/eng/adapter.py:218-225`,
`rrsi/domains/workspace/README.md:3-6`.
Splits are named `evolve_ids`, `heldout_ids`, `smoke_ids`; the workspace split is generated
deterministically (stratified) at a pinned upstream commit (`workspace/README.md:3`).
Guards are non-compensatory `Domain.guards(incumbent, candidate) -> list[str]`
(`rrsi/domain.py:78`; eng adapter `:221-225`).

## 4. Protocol

- Sequence: `smoke` (liveness before evaluation) → `baseline` (Evaluate(H_0), seeds
  `frontier.json`) → `run` (rounds 0..T−1, resumable, `STOP` file) → `heldout`/OOD wrappers
  (`README.md:83-121`).
- Candidates live in git worktrees on branches off `evolve/<domain>`; accepting fast-forwards,
  so the incumbent is always a commit (`README.md:35`).
- `readjudicate --t <t>` is pure re-application of Algorithm 2 to a stored round; `reevaluate
  --t <t>` re-measures only after infrastructure failure (`README.md:92`) — replay vs re-run.
- Reporting: every number is against H_0 **in the same window**; results table separates
  evolve / ID held-out / OOD (`README.md:123-139`); cross-policy replication with a different
  frozen policy (Gemini 3.5 Flash) is reported (`README.md:139`).
- Critic: domain regex denylist + LLM review, bounded repair (`rrsi/critic.py`;
  `README.md:48`).
- Evidence per edit: component, hypothesis, measured score + cost, verdict (`README.md:36`);
  raw trials kept under `runs/<name>/`.

## 5. Intent subsumption map (pointer only — normative form lands with the architecture pass)

| Reference criterion | Intent owner | Shape |
|---|---|---|
| `Suite`/`Domain` registry (smoke/evolve/heldout/OOD + runner/scorer/weights/guards/δ) | W06 | one trait, adapters per mode/user class |
| missing = 0 with full denominator; weighted S | W06 | estimator invariant + test |
| `C` unknown ≠ 0 | existing Intent divergence | keep + receipt; add reference-behaviour test |
| δ per instance, calibration provenance persisted | W06 | calibration file; per-class δ for stratified selection |
| non-compensatory guards | W06/W07 | typed predicates, red control per guard |
| readjudicate (replay) vs reevaluate (re-measure) | W07/W08 | two CLI verbs, distinct receipt semantics |
| same-window H_0 comparison; evolve/held-out/OOD report | §7 milestones | reporting rule, no cherry-picking windows |
| cross-policy replication | W17 | second frozen policy on the same suite |
| worktree-per-candidate; incumbent = commit | W06 | already the plan; keep fast-forward invariant |
