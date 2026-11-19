# The harness effect — evidence for Intent's guardrails

> Evidence — not normative (`docs/RFC-KEYWORDS.md` §4). Source: arXiv:2609.11987, archived under
> `docs/study/papers/2609.11987/` (provenance there). Read with `docs/study/rrsi-protocol.md`:
> that paper is the RRSI reference Intent ports; this one measures the thing Intent edits.

## 0. What it is

Mohsen Arjmandi, *Harness or Model? Isolating the Harness Effect in Agentic Coding with a
Contamination-Controlled Private Suite* (2026-09-08). Paired same-model contrasts: the model is
held fixed and the **harness** (tools, prompts, control flow) is the moving part.

- C1 `claude-agent-sdk` vs C2 `deepagents` on `claude-opus-4-8`;
- C3 `openai-codex` SDK vs C4 `deepagents` on `gpt-5.5`;
- C5/C6 side cells (`gemini-3.5-flash`, `deepseek-v3.2`) on the neutral harness.

256 private tasks (179 mined from four production repos, 77 post-cutoff contest), a frozen
cutoff registry, a runtime drift gate, an offline Docker oracle; 80 tasks in the frozen pool,
792 of 800 keys graded. The harness effect is the estimand Intent calls the self-improvement
contrast, so its measurement failures are Intent's failure catalogue, not a neighbouring field's.

## 1. Findings that bear on Intent

| # | Finding | Number |
|---|---|---|
| F1 | Neither contrast resolves an average harness advantage | Opus native − neutral: −1.25 pp, task-bootstrap 95% CI [−10.0, +7.5]; GPT-5.5: +1.25 pp, [−4.4, +6.9]. Sign-flip p 0.89 / 0.83; cluster-adjusted McNemar 0.78 / 0.65 |
| F2 | The Opus average hides opposite strata | repository (61 tasks) −9.0 pp, contest (19) +23.7 pp; 61/80·(−9.0) + 19/80·(+23.7) = −1.25 pp; label-permutation p = 0.003 |
| F3 | The stratum split was chosen after seeing the panel | one of several partitions; q = 0.10 → 0.013 only after the test family was changed on review |
| F4 | Correctness ≠ completion | 22 of 81 runs cancelled at the 1200 s ceiling had a passing patch (C2 11/32, C4 4/7, C6 5/29); the neutral harness hit the ceiling far more and issued ~2× the tool calls at equal solve rate |
| F5 | Observed token cost ≠ billed cost | neutral/native per solved task 1.3–1.6 (Opus, list prices) and 1.2 (GPT-5.5); 58 Anthropic runs left no usage record; allocating the residual to either cell moves the Opus ratio between 0.7 and 2.3 ⇒ billed ordering unresolved |
| F6 | Their own telemetry double-counted cache tokens | one SDK's inclusive/exclusive input convention applied to all three; a 1000-inclusive/900-read/50-write turn booked 1950 input tokens; the published "48% cache share" was the arithmetic signature of the defect (fixed: 87–98%) |
| F7 | A cap experiment had no manipulation check | tool outputs were stored only as 2000-char previews, so whether the 30 KB cap ever bound is unrecoverable; the probe's null is uninterpretable, not a falsification |
| F8 | Early halt censors slow runs | interim rates at the stop-loss halt were ~5 pp high across the frontier cells (and low for C6); only full-power figures are citable |
| F9 | The pool oversampled discordant tasks | 24/256 screening discordances = 30% of the 80-task pool (9.4% of the suite); every average is conditional on that selection |
| F10 | Pre-registration was weaker than claimed | a repo-dated plan (2026-06-11) and a private OSF file deposit of a *different* design; no registration |

## 2. Why these are degradation channels for a self-improving harness

Intent's whole bet is that the harness is the moving part and that moving it under
regularization makes it better. Each finding above is a way a harness can quietly get **worse**
while every recorded number says it improved.

- **Noise ratchets in permanently (F1, F3).** Selection is `argmax S_i` over `m` admissible
  candidates and `M_{t+1} = max(M_t, S_{t+1})`. If `δ` is calibrated for a *single* candidate,
  the max over `m` has a higher chance of clearing it by chance; I1 then keeps every false gain
  forever. A per-candidate null understates the round's false-accept rate by the family size.
- **Aggregate hides a stratum regression (F2, F3).** A candidate that helps contest-shaped work
  and hurts repository-shaped work passes a pooled floor and is the winner.
- **Solve rate hides a completion regression (F4).** An edit that raises wall-clock, hits the
  ceiling more often or doubles tool calls at the same pass rate is a real degradation that a
  pass-rate-only `S` accepts.
- **A scored run can be a substituted model (F9, drift gate).** Intent freezes the *policy*
  model, but if the served identity, route or quantisation drifts, the candidate's score is not
  the candidate's.
- **The cost rule can fire on a wrong `C` (F5, F6).** `ΔC` drives the budget branch; a
  cache-semantics defect inflates it, and an unrecorded turn silently becomes a free edit.
- **An unexercised edit looks like a safe improvement (F7).** A candidate that changes a knob
  which never fires produces a null result that is evidence of nothing; accepting it consumes
  the ratchet and the history slot.
- **An undersampled round is biased (F8).** A round stopped by the meta-budget has censored its
  slow tasks; its `S` must not feed the ratchet.

## 3. Already covered by Intent (cite, do not re-litigate)

| Channel | Mechanism |
|---|---|
| Editing the acceptance predicate | `Φ` frozen; D1 constitution versions; I5 |
| Silent ratchet decay | hard ratchet I1; D7 rebase only on a receipted drift test |
| Class-wide regression | D4 per-class floors + Pareto; shared edits clear every floor |
| Held-out leakage | D3 checkpoint veto only (≤1 per K rounds), OOD never selects |
| Destroying hard trials | W06 missing trial = 0 with the full denominator |
| Unknown cost paying for a gain | D2 pessimistic `ΔC_hi`; unknown restricted to Rings 1–2 |
| Runaway evolution spend | D5 meta-budget + efficiency fuse |
| Cost from unrecomputable aggregates | receipts recompute `S`/`C` from raw; `readjudicate` refuses on mismatch; micro-USD + versioned rates |
| Invisible components feeding selection | non-negotiable #10 + §13 loop visibility, seeded-defect rule |
| Contamination / overfitting | W06 evolve/held-out/OOD registry; W17 cross-policy replication |
| Pre-registration | `docs/EVOLVER.md` checklist; parameters marked **PRE-REGISTER** |
| Censored time in stats | `comparison-protocol.md` §1.1: abandoned/crashed tasks are a `wall_uncertain`/truncated stratum and MUST NOT enter completed-task p50/p90 |

## 4. Gaps the study exposes — proposed safeguards

Each row is a change to a named document/wave with a falsifiable control. None of these is a
rewrite; they are additions at existing seams.

### G1 — Calibrate `δ` for the round's candidate family, not one candidate
- **Where:** `docs/EVOLVER.md` selection algebra + pre-registration table (W06/W07).
- **Change:** selection receipt records `m_t` (candidates evaluated) and uses a family-adjusted
  threshold `δ_m = a(m_t)·δ_1` where `a` is the max-order factor (e.g. `√(2 ln m_t)` under a
  normal null, or an empirical null of the max from the calibration re-runs). Reserved novelty
  slots (`m_draft`) raise `m_t` and therefore `δ_m`; the two cannot be tuned independently.
- **Why:** I2 bounds drift within δ of ratchet movement only if δ is the right δ; a per-candidate
  z does not control the max.
- **Control:** inject `m` null candidates from a known-noise fixture at the calibrated σ; the
  round must accept at the pre-registered family rate, and dropping the `a(m)` factor must push
  the accept rate above the bound (red).

### G2 — Treatment exposure is a condition of selection
- **Where:** `docs/ARCHITECTURE.md` §13; `docs/RECEIPTS.md`.
- **Change:** every candidate carries per-component `fired` counts (compaction events, cap
  bindings, retrieval hits, policy refusals). A component whose edit never fired in any trial of
  the round is `unexercised`; the round MUST NOT accept on it (report-only). The receipt stores
  `fired` beside `slices`.
- **Why:** F7 — an invariant under zero exposure is not a pass; it is no experiment.
- **Control:** a candidate that sets a knob which cannot bind (e.g. a cap above every observed
  output) must be reported `unexercised` and excluded; removing the exclusion admits it (red).

### G3 — Censoring: grade at cancellation, split the endpoints, and never ratchet a truncated round
- **Where:** W06 evaluation runner; `docs/EVOLVER.md` D5; `docs/study/comparison-protocol.md`.
- **Change:** (a) the wall-clock ceiling cancels the agent but the oracle grades the patch present
  at cancellation — `correctness` is scored from the patch, `completion` from the terminal state;
  (b) selection MAY use correctness, but a non-compensatory guard bounds the round's ceiling-hit
  rate / p90 wall / tool-call count; (c) a round stopped by `B_eval` (`eval_budget_exceeded`) is
  reported only — `M` and the history are unchanged — and is never compared across rounds; (d)
  censored trials (time censoring) form their own stratum and MUST NOT be scored as zero
  correctness.
- **Why:** F4 (22/81 ceilinged runs passed) and F8 (the halt biased interim rates); "missing = 0"
  is right for destroyed trials and wrong for censored-but-correct ones.
- **Control:** a fixture that cancels a run with a passing patch must record `correctness = pass`,
  `completion = ceiling`; scoring it as zero reddens. A round that overruns `B_eval` and still
  ratchets reddens.

### G4 — Verify the served model identity before every scored phase
- **Where:** W06 eval pre-flight; `docs/TRUST.md` (new row).
- **Change:** a pre-flight gate verifies the served model id (dated-snapshot normalised) and the
  pinned route/quantisation; a mismatch refuses to score; a model's self-reported cutoff is
  advisory only; the gate result and the served id enter the eval receipt. If a run must be
  scored on a different backend, that is a new cell, not a retry.
- **Why:** F9 + the paper's OpenRouter/DeepInfra incident — the same model reference served from a
  different route is a different treatment.
- **Control:** point a fixture cell at an unpinned route ⇒ the gate refuses; removing the gate
  scores a substituted model (red).

### G5 — Declare usage semantics; unknown usage is unknown, never zero
- **Where:** `docs/DIAGNOSTICS.md` §2.5 (cache capability table); `docs/RECEIPTS.md`; D2.
- **Change:** the vendor capability table declares, per provider/SDK, whether reported input
  tokens are cache-**inclusive** or **exclusive**; a fixture ("1000 inclusive, 900 read, 50
  write") asserts the composition sum is not double-counted. A run with no usage record is
  `cost_unknown = true` and a lower bound (D2 already), never zero. Where a billing API exists,
  reconcile ledger vs billed spend and record the residual; when it does not, the receipt labels
  cost ratios `observed usage; billed ordering unresolved`.
- **Why:** F5/F6 — the exact defect that invalidated the paper's first cost conclusions.
- **Control:** seed the Anthropic-style inclusive record into an exclusive-key normaliser; the
  composition-sum control must fire, and the cost-ratio line must read unresolved (red).

### G6 — Declare strata before the round; post-hoc never selects
- **Where:** `docs/EVOLVER.md` D4/D6; receipt schema.
- **Change:** strata (user class *and* workload/type) are recorded in `Φ` before the round;
  a partition chosen after seeing the panel is labelled `post-hoc` and MUST NOT feed selection;
  the receipt counts partitions considered. A reported interaction uses a declared test with the
  primary family fixed before data.
- **Why:** F2/F3/F9 — an average that combines opposite strata, and a q-value that moved with the
  family.
- **Control:** a pooling fixture where the pooled floor accepts and the per-stratum floors reject
  reddens (D4's gate, extended to the workload partition); a post-hoc label reaching selection
  reddens.

### G7 — Cluster the significance statement by task
- **Where:** W06/W07.
- **Change:** every round-level ΔS statement is a task-level paired test (paired seeds; cluster by
  task; bootstrap over tasks); the naive run-pair count is supplementary, never primary.
- **Why:** F1 — pooling correlated repeats overstates precision.
- **Control:** a fixture with two correlated repeats per task must show a wider interval than the
  pooled count implies.

### G8 — Claim discipline for the product surface
- **Where:** `docs/study/comparison-protocol.md` §5; the project metric in `docs/ARCHITECTURE.md` §4.
- **Change:** no aggregate harness premium is published; each comparison row carries its stratum,
  its completion endpoint and an `observed usage` cost label with provenance and level, per the
  existing per-metric `Level` column. The Evolver curve is joined by a completion curve
  (terminal-state mix, p90 wall) and a per-stratum panel.
- **Why:** F1/F2/F4/F5 — a single aggregate solve rate is not the quantity a deployment decision
  needs; the paper's own conclusion.
- **Control:** a make-believe aggregate-only report is rejected by the docs path/claim checker.

## 5. What this does not change

Intent already rejects the reference's `dC = 0` (D2), already keeps held-out out of selection
(D3), already freezes the constitution (D1), and already requires recompute-from-raw receipts.
The study adds no new *thesis* — it is evidence for the thesis and a checklist of the ways the
measurement around it can lie. It also supports the roadmap's comparison stance: Intent does not
need to beat an incumbent on an aggregate solve rate to be worth building; it needs a
per-stratum, multi-endpoint, receipted comparison on the operator's own workload
(`docs/study/comparison-protocol.md` §4 already grades every metric by comparability level).
