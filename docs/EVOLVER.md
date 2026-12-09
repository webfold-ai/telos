# Intent — the Evolver: algebra and resolved decisions

Status: normative, RFC 2119/8174 (`docs/RFC-KEYWORDS.md`). This file fixes the selection
algebra and the eighteen decisions delegated by the owner on 2026-09-25 (D1–D9),
2026-09-30 (D10–D14, harness-effect safeguards) and 2026-10-04 (D15–D18, protected
admission; read D15's status note for what is built, in flight and owed). Decisions are
binding on the design; the owner retains veto. Parameters marked **PRE-REGISTER** MUST be
fixed before the wave that first needs them and MUST NOT be adjusted retroactively.

## 0. The algebraic object

```
Θ            harness configuration space (prompts, config, policies, skills, code)
Φ ⊂ Fields(Θ) constitution: evaluator, guards, δ-calibrator, cost rule,
              receipt schema, policy model during eval
η            an edit; θ' = θ ⊕ η, valid iff |η| ≤ b_t and θ'|Φ = θ|Φ
round t:     b_t annealed edit budget; K_t = {θ_t ⊕ η_i} proposer candidates, m_t = |K_t|;
             κ_i critic screen; (S_i, C_i) evaluated on the evolve split (tasks × k, paired);
             strata: completed vs censored (patch graded at cancellation; missing = 0 for destroyed);
             ΔS_i = S_i − S_t;  ΔC_i = (C_i − C_t)/C_t;  ν_i structural novelty;
             δ_{family}(m_t) = a(m_t) · δ_1 with a(m_t) = √(2 ln m_t) (m_t ≥ 2), a(1) = 1
admissible:  S_i ≥ M_t − δ_{family}(m_t)  ∧ κ_i ∧ guards ∧ cost(ΔS_i, ΔC_i, ν_i) ∧ exposure(η_i)
winner:      argmax S_i over admissible, else θ_t
ratchet:     M_{t+1} = max(M_t, S_{t+1})  (unmodified on eval_budget_exceeded)
receipt:     r_t = H(r_{t−1}, θ, inputs, raw samples, tokens, job, Φ_hash)
```

Invariants (the reason the decisions below take the shape they do):

- **I1** `M_t` is non-decreasing **within a ratchet epoch**. An epoch opens at a D1
  constitution-version transition or at a D7 drift-tested `rebase`; `S_0` and `M_0` in I2 are the
  open epoch's initial values, and no non-regression claim is made across an epoch boundary.
- **I2** Total score movement is pinned within δ of ratchet movement:
  `M_T − δ − S_0 ≤ S_T − S_0 ≤ M_T − S_0`.
- **I3** Every admitted step with measured cost satisfies an affine bound; therefore
  `log(C_T/C_0) ≤ β0·n_budget + max(β1, w_s/w_c)·(M_T − S_0) + (w_n/w_c)·|K_STR|` — cost growth
  is affine in ratchet gain plus accepted count plus novelty consumed.
- **I4** Receipts are tamper-evident and `readjudicate` is pure replay.
- **I5** The constitution is the fixed point: self-improvement that can edit its own acceptance
  predicate is a constant function returning accept.

Code contract: `telos-core/src/selection.rs` (verdict enum, cost rule, ratchet inputs);
proof register: `docs/PROOF.md`; protocol: `docs/study/rrsi-protocol.md`.

## D1 — Constitution versions (Q1)

**Decision.** `Φ` is frozen against *everyone inside the process*, including the owner-in-loop.
A candidate MUST NOT modify it; `readjudicate` and gates MUST refuse when `Φ_hash` differs from
the receipt's. Constitution changes happen only as an out-of-band **version transition**:
`Φ_v → Φ_{v+1}`, recorded as a `constitution_transition` event with the owner's signature, a
new baseline evaluation `H_0^{(v+1)}`, and a fresh ratchet. Scores across versions MUST NOT be
compared and MUST NOT be plotted on one curve.

**Why.** I5: if Φ is editable, the acceptance predicate can be edited to accept anything. The
version transition preserves the fixed-point property while still allowing the project to
improve its constitution deliberately.

**Consequences.** Ring 0 (evaluator, guards, δ-calibrator, cost rule, receipt schema, frozen
model during eval, fence manifest) is a path allowlist enforced by CI and by runtime hash;
`constitution_transition` is the only legal change mechanism, and it invalidates comparability.
The Evolver MAY *propose* constitutional changes as ordinary research output; it MUST NOT apply
them.

**Gate.** Candidate touching Φ ⇒ CI red + `readjudicate` refuses. Falsifier: a synthetic
candidate that edits `judge` must be refused by hash mismatch even when the evaluator says accept.

## D2 — Unknown cost: pessimistic bounds (Q2)

**Decision.** `ΔC` semantics are interval-valued. A measured candidate carries `[ΔC_lo,
ΔC_hi] = [measured, measured]`; an unmeasured candidate carries `ΔC_lo = −1` and a `ΔC_hi`
justified by an **enforced absolute cap** `B` on that candidate's own cost, in the same currency
as `C_t`, as `ΔC_hi = B / C_t − 1`. Every participating value MUST itself bound the candidate, so
several enforced caps combine by `min`. Where no enforced cap exists the candidate's `ΔC` is
unbounded: no interval is constructed and the candidate is refused. A remaining evaluation budget
is not such a cap (it bounds a whole round, not one candidate, and is not enforced on it), and
neither is the maximum measured `ΔC` of accepted edits touching the same components (a past
observation does not constrain the next candidate's true cost). The cost predicate MUST hold under the
pessimistic endpoint: budget branch requires `ΔC_hi ≤ β0 + β1ΔS`; band branch requires
`w_sΔS − w_cΔC_hi + w_nν > 0`. Unknown MUST NOT help. Unmeasured-cost candidates MUST carry
`cost_unknown = true`, MUST be restricted to Rings 1–2, and MUST NOT be admitted to Ring 3
(code) edits. A measured `C′ = 0` with `C_t > 0` is `ΔC = −1` (a perfect saving), never
"unknown": missing is `None` at the data-model level and a provider-reported zero MUST be
validated against token counts.

**Why.** The current band-branch substitution `dC = 0` is optimistic: with `ν = 1` it admits
any candidate up to the floor with unbounded true cost, voiding I3. An interval built from
observations is optimistic in the same way by a smaller amount: a historical maximum is a fact
about the past, not a bound on this candidate, so combining it with a budget by `min` yields a
pessimistic-looking endpoint that nothing justifies. Interval arithmetic keeps the predicate
total and conservative, and an unmeasured candidate is explorable only under a cost its host
actually enforces.

**Consequences.** `cost_rule` signature gains the bound; the reference divergence note is
updated (the Intent rule is now "unknown is bounded-pessimistic", strictly stronger than
`rrsi`'s zero substitution). W16 proves the predicate over integer/fixed-point `[lo, hi]`.

**Gate.** Remove the bound ⇒ band fixture with an unbounded-cost candidate reddens. Zero-cost
fixture must accept a perfect saving. Falsifier: unknown-cost candidate admitted in Ring 3.

## D3 — Evidence splits: checkpoint veto, never a ranking signal (Q3)

**Decision.** Held-out data MUST NOT rank, order, or select candidates. Held-out MAY veto at
pre-registered checkpoints only: at most one check per K rounds (K **PRE-REGISTER**), coarse
outcome (pass/fail), and the veto rolls back the round rather than steering the proposer.
OOD suites MUST NOT veto and MUST NOT be used for selection at all; they are reporting gates
per milestone. Every check writes `heldout_checks`/`heldout_vetoes` into the round receipt.

**Why.** A veto is an information channel: repeated per-candidate vetoes let the search read
held-out statistics. Limiting vetoes to checkpoints with coarse outcomes bounds the leakage at
≈1 bit per checkpoint while retaining a safety constraint. OOD is the instrument that detects
overfitting; steering on it makes it in-distribution.

**Consequences.** The evolve split is the only high-bandwidth signal; safety constraints on
held-out are available at a measured cost; the constitution records K and the checkpoint
cadence.

**Gate.** Held-out-derived feedback tagged `Evolve` ⇒ red (W27). Exceeding K checks in a window
⇒ red. Falsifier: a candidate accepted after a held-out veto with per-task details visible to
the proposer.

## D4 — Stratified acceptance: per-class floors + Pareto (Q4)

**Decision.** `S`, `C`, `M`, and `δ` are **per user class** (workspace, companion, operator,
plus declared sub-classes), with a shared stratum `θ_shared` and per-class strata `θ_u`. A
candidate is admissible only if, for every class with a corpus: `S_u′ ≥ M_u − δ_u`, and for at
least one class `S_u′ ≥ M_u + δ_u`; a shared edit MUST clear every class floor. The winner is
selected by declared priority among classes (safety-relevant first), then by pooled mean of the
surviving classes. Classes without a corpus MUST be reported as `not_loop_covered` and MUST NOT
block selection. Scalar weights MAY be used only to break ties, never to mask a class
regression.

**Why.** A pooled mean can improve class A while regressing class B; that is the algebra of
"benefits all users". Per-class floors are empirical and comparable within a class; weights are
unknowable and drift.

**Consequences.** The `Suite` registry (W06) is keyed by class; receipts carry the per-class
slice map (W27); cold-start classes use the shared stratum until a corpus exists.

**Gate.** Two-class fixture: pooled accepts, stratified rejects. Falsifier: an accepted edit
with any covered class below `M_u − δ_u`.

## D5 — Meta-budget: per-round budget + efficiency fuse (Q5)

**Decision.** The loop is subject to its own cost rule. Each round has a hard eval budget
`B_eval` **PRE-REGISTER** (tokens; ≤ `r_eval ×` the cost of one full incumbent evaluation,
`r_eval` PRE-REGISTER, default to be calibrated in the first round). A rolling window `W_gen`
**PRE-REGISTER** tracks `tokens_eval_per_accepted_edit`; when it exceeds `C_ceiling`
**PRE-REGISTER** or when `f_fuse` consecutive rounds accept nothing, the Evolver MUST drop to
minimal budget (`b_min`, `m = 1`, `k = 1`) until an acceptance, and MUST emit `econ_fuse` with
the metric. A round that would exceed `B_eval` MUST stop early and record `eval_budget_exceeded`
rather than overrun silently.

**Why.** I3 governs harness cost, not improvement cost; without a meta-rule "constantly
evolving" can be value-destroying. The fuse is mechanical, monotone in failure, and preserves
exploration at minimal cost instead of halting the programme.

**Consequences.** `econ_rounds` gains `eval_tokens`, `accepted`, `tokens_per_accepted_edit`,
`fuse_state`; budgets are visible in receipts; W07's pre-registration includes `B_eval`,
`r_eval`, `W_gen`, `C_ceiling`, `f_fuse`.

**Gate.** Fixture round whose eval spend exceeds the value bound ⇒ `econ_fuse` fires; removing
the fuse reddens. Falsifier: a round overrunning `B_eval` without the event.

## D6 — Surprisal-weighted trace selection (Q6)

**Decision.** The analyst MUST rank traces with a pure function
`rank(traces, history) -> Vec<TraceId>` over two signals: **prediction error**
`|predicted − actual|` (available from W08's `predicted_affected` scoreboard) and **momentum**
(exponential decay over rounds so recurring errors outweigh one-offs). Until W08 lands, the
prediction-error signal is unavailable and the fallback is failure-class rarity × recurrence;
the ranking function MUST be receipted (chosen ids and scores) so the corpus is auditable.
Counts (`n_fail_traces`, `n_success_traces`) remain budgets; the ranker chooses membership.

**Why.** Titans/ATLAS: prediction error is the write signal for memory. For the Evolver, the
analyst's corpus is exactly the "memory write" decision; surprise selects where the current
harness is wrong, novelty (`ν`) selects where the search has not explored.

**Consequences.** A pure, testable ranking core (Aeneas-registered if integer-encoded —
`docs/PROOF.md`); W08 gains a ranker consumer; receipts record corpus membership.

**Gate.** Synthetic corpora: rare persistent error MUST outrank common one-off; removing the
momentum term reddens. Falsifier: ranker ignores prediction error after W08.

## D7 — Retention: hard ratchet default, drift-triggered rebase (Q7)

**Decision.** The ratchet MUST remain `M_t = max(M_t, S_{t+1})` by default (α = 0). Continuous
soft decay (`(1−α)M`) MUST NOT ship: it silently weakens the non-regression guarantee without an
observable event.

A periodic drift probe (a fresh base evaluation at pre-registered cadence) MAY run the drift test,
which fires when the incumbent's fresh `S_fresh` is more than δ below the current `M_t` beyond noise
(registered in the pre-registration checklist: `S_fresh < M_t − δ_family(m_t)`, multiplier 1). **Only
when the drift test fires** the Evolver MUST emit `rebase` carrying the probe's raw samples, close
the current ratchet epoch, and open a new epoch with `S_0 = S_fresh` and `M_0 = S_fresh`. Otherwise
the hard ratchet and the open epoch MUST be retained unchanged.

`M ← max(S_fresh, M_t)` MUST NOT be used to effect that rebase. The drift test fires only when
`S_fresh < M_t`, so the maximum returns the stale high-water mark: the incumbent stays blocked
exactly as before, and the event records a rebase that did not happen.

I1 and I2 apply **within** an epoch. Pre-rebase and post-rebase comparisons MUST be reported
separately, and MUST NOT be pooled, summed, or plotted on one curve.

**Why.** The hard ratchet is correct under a stationary distribution (I1/I2); under drift it
becomes a stale high-water mark that blocks adaptation. Re-basing is a *receipted* relaxation of
I1, bounded by a drift test — the guarantee change is visible, dated, and auditable. Making the
relaxation an epoch boundary rather than an in-epoch write is what keeps I1 true as stated: a
ratchet monotone inside an epoch, with every crossing receipted, is a guarantee an auditor can
check; a high-water mark that no legal assignment can lower is not a rebase. Titans' retention gate
is thus adopted as a discrete event, not a continuous knob.

**Consequences.** `rebase` events, the epoch identifier, and the probe cadence enter the
constitution; the score curve annotates epoch boundaries and rebases; `readjudicate` treats a
`rebase` as a boundary (pre/post comparisons are reported separately). I1 is therefore stated per
epoch (§0): a `rebase` needs no constitution-version transition, and a constitution-version
transition still opens a fresh epoch.

**Gate.** Paired control `ctrl-d7-rebase-requires-fired-drift-test` — **owed, MISSING**: no rebase
implementation exists under `crates/` today (`rg -n rebase crates/` returns nothing), so this section
names no command until the owning artifact lands. Both arms run in that one control: a genuine
drift (fresh `S_fresh` below `M_t − δ_family(m_t)`) closes the epoch, sets `M_0 = S_fresh`, and
admits the specified recovery; a noise-only dip (fresh `S` inside the δ band) leaves the epoch,
`M_t`, and the open recovery unchanged. Reinstating `max(S_fresh, M_t)` reddens the recovery arm;
removing the drift-test requirement reddens the noise arm.

## D8 — Wait accounting: charge the clock (Q8)

**Decision.** `task_wait` time MUST be charged to the parent stream's deadline
(`StreamBudget.deadline_mono_us`) and MUST emit `stream_wait { behind: [ids], waited_us }`. The
parent MUST have `max_wait_fraction` **PRE-REGISTER** of its turn budget for waits; beyond it,
`task_wait` returns immediately with current status. `task_wait` MUST return early on any child
completion or any main-stream pending input (steering/user). Waiting MUST be visible in the
calibration note ("you waited X of Y turns") — reported, not nagged.

**Why.** The never-block invariant makes blocking *expressible only* through `task_wait`; the
honest treatment is to price it. Charging the same budget the turn already has keeps the
abstraction single-sourced and lets the scheduler preempt.

**Pre-registered value (2026-09-25, W26 fix pass).** `max_wait_fraction = 10%`
(`MAX_WAIT_FRACTION_PERCENT = 10`), further clamped by `StreamBudget.deadline_mono_us` and the
wait timeout; a grant is `min(timeout, remaining allowance, deadline_remaining)`.

**Consequences.** `stream_wait` event; budget accounting per stream; a model that waits burns
its own deadline and sees the reason; harvest-by-default stays cheap via M3/M4 digests.

**Gate.** Fixture: a parent waiting past the fraction is refused/short-circuited; removing the
charge lets a wait exceed the deadline red. Falsifier: a turn blocked in `task_wait` while a
user steer is pending.

## D9 — Fork cost attribution: ownership at creation, `shared` in views (Q9)

**Decision.** Every child stream's cost is owned by the session that created it; a fork that
references a running child records the child as `shared` in its view and MUST NOT add its cost
to the branch's totals. Disjoint sums are a property of **session ownership**, not of UI views:
sums across sessions MUST be disjoint; sums across views MUST be labelled `exclusive` (sum of
owned costs) with `shared` reported separately. Receipts record the owning session.

**Why.** A measure cannot be summed over overlapping consumers without double counting. Fixing
ownership at creation is the only rule that keeps `DIAGNOSTICS.md` §0.4 (disjoint sums) true
under forking; splitting by consumption is not observable without per-branch accounting.

**Consequences.** `sessions(parent_session)` records ownership; the Economics rail totals
`exclusive` and lists `shared`; `readjudicate` never recomputes shared costs twice.

**Gate.** Fork-under-children fixture: session totals disjoint, view totals label shared; the
mutation that sums shared into a branch total reddens.

## D10 — Family-wise delta (2026-09-30, harness-effect study G1)

**Decision.** Selection is `argmax` over `m_t` candidates and the ratchet is permanent (I1), so
`delta` MUST be calibrated against the max-over-`m_t` null, not a single candidate: `delta_family =
a(m_t) * delta_1` with `a(m) = sqrt(2 * ln m)` for `m >= 2` and `a(1) = 1`, clamped to the
empirical max-quantile from the calibration record when present. The receipt records
`m_candidates` and `delta_family`. Reserved novelty slots raise `m_t` and therefore `delta_family`;
the two MUST NOT be tuned independently. This is a receipted divergence from `rrsi/calibrate.py`
(which calibrates one candidate), in the same style as the existing unknown-cost divergence (D2).

**Why.** I2 bounds drift within δ of ratchet movement only if δ controls the family-wise error
under selection. A single-candidate null clears the max-over-`m_t` candidate null by chance at an
inflated rate, ratcheting noise permanently into `M_t` (harness-effect study arXiv:2609.11987 F1,
F3, G1).

**Consequences.** The selection engine uses `delta_family`; pre-registration records `delta_1`
per class and the `a(m)` functional form; receipts record `m_candidates` and `delta_family`;
reserved novelty slots increase `m_t` and explicitly widen the hurdle.

**Gate.** Control `ctrl-w06-c-g1-family-delta`, a `w06` recipe in
`crates/intent-cli/src/tooling/control_catalog.json` run by
`telos-runtime controls --control ctrl-w06-c-g1-family-delta`: inject `m` null
candidates from a known-noise fixture at calibrated σ; the round must accept at the pre-registered
family rate; dropping the `a(m)` factor pushes the false-accept rate above the bound (red).
Falsifier: a candidate accepted on single-candidate `delta_1` when `m_t >= 2`.

## D11 — Treatment exposure (2026-09-30, harness-effect study G2)

**Decision.** Every candidate records per-component `fired` counts across all trials of the round
(compaction events, cap bindings, retrieval hits, policy refusals). A candidate edit whose touched
components never fired in any trial of the round (`fired == 0`) is `unexercised`, MUST be
reported, and MUST NOT feed selection (report-only). Receipts record `fired` and `unexercised`.

**Why.** arXiv:2609.11987 F7, G2: an invariant under zero exposure is an unmanipulated null, not
evidence of improvement. Admitting unexercised edits consumes history slots and ratchets phantom
gains.

**Consequences.** Runner and diagnostic telemetry aggregate component execution counts; unexercised
candidates are marked and pruned before admissibility ranking; receipts record `fired` maps and
`unexercised` component lists.

**Gate.** Control `ctrl-w06-c-g2-unexercised-edit`, a `w06` recipe in
`crates/intent-cli/src/tooling/control_catalog.json` run by
`telos-runtime controls --control ctrl-w06-c-g2-unexercised-edit`: a candidate
setting a knob that never binds (such as a cap above every observed output) must be reported
`unexercised` and excluded from selection; removing the exclusion admits it (red). Falsifier: an
unexercised candidate accepted into the ratchet.

## D12 — Censoring and endpoints (2026-09-30, harness-effect study G3)

**Decision.** Evaluation MUST separate correctness from completion: (a) a wall-clock ceiling
cancels the agent, but the offline oracle grades the patch present at cancellation — `correctness`
is scored from the patch against the test suite, while `completion` is scored from the terminal mix
(`completed`, `ceiling`, `agent_error`, `infra`); (b) a time-censored trial is its own stratum and
MUST NOT be scored as zero correctness; (c) `missing = 0` with the full denominator remains
strictly for DESTROYED trials only; (d) candidate selection MUST enforce a non-compensatory
completion guard bounding the ceiling-hit rate, p90 wall-clock duration, and median tool calls so
an edit cannot trade completion for solve rate; (e) an evaluation round stopped by `B_eval`
(`eval_budget_exceeded`, D5) is report-only and MUST NOT update the ratchet `M_t` or historical
state.

**Why.** arXiv:2609.11987 F4, F8, G3: 22 of 81 ceiling-cancelled runs produced passing patches;
treating ceiling cancellations as zero correctness distorts solve rates, while folding them into
completed-trial durations distorts latency. Furthermore, halting early under `B_eval` biases interim
rates against slow tasks; ratcheting a truncated round bakes in that selection bias.

**Consequences.** Evaluator reports two endpoints (`correctness_rate` and `completion` terminal
mix); time-censored trials enter a dedicated stratum in receipts; non-compensatory completion guards
reject solve-rate gains that degrade latency or tool budgets; `eval_budget_exceeded` terminates the
round as report-only with `M_t` untouched.

**Gate.** Controls `ctrl-w06-c-g3-ceiling-pass` (fixture cancelling a run with an oracle-passing
patch must record `correctness = pass` and `completion = ceiling`; scoring zero correctness reddens)
and `ctrl-w06-c-g3b-truncated-round-no-ratchet` (a round overrunning `B_eval` that still updates the
ratchet reddens) as `w06` recipes in
`crates/intent-cli/src/tooling/control_catalog.json`, run one per
`telos-runtime controls --control ID` line. Falsifiers: time-censored trial scored as zero
correctness; or `eval_budget_exceeded` updates ratchet `M_t`.

## D13 — Served-model drift gate (2026-09-30, harness-effect study G4)

**Decision.** A pre-flight gate MUST verify the served model identity (dated-snapshot normalised)
and the pinned route and quantisation before any scored evaluation phase begins; any mismatch MUST
refuse to score. A model's self-reported cutoff date is advisory only and MUST NOT be used for
verification. The verified served identifier is recorded in the receipt (`served_model`). Freezing
the policy model specification is not the same as verifying the served model. If an evaluation must
be scored on a different backend, route, or quantisation, that is a new cell, not a retry.

**Why.** arXiv:2609.11987 F9, G4: backend route changes, quantisation differences, or unannounced
snapshot rollovers alter the underlying treatment; an observed score change would reflect provider
drift rather than harness improvement.

**Consequences.** Pre-flight handshake inspects model identity, provider route, and quantisation
profile; mismatches abort evaluation prior to trial dispatch; receipts record `served_model`.

**Gate.** Control `ctrl-w06-c-g4-served-model-drift`, a `w06` recipe in
`crates/intent-cli/src/tooling/control_catalog.json` run by
`telos-runtime controls --control ctrl-w06-c-g4-served-model-drift`: point an
evaluation cell at an unpinned route or mismatched snapshot; the pre-flight gate must refuse;
removing the gate scores a substituted model (red). Falsifier: scored eval proceeds against an
unverified or drifted model route.

## D14 — Usage-semantics declaration (2026-09-30, harness-effect study G5)

**Decision.** The vendor capability table MUST declare, per provider and SDK, whether reported
input tokens are cache-inclusive or cache-exclusive. A run with unrecorded or missing usage is
`cost_unknown = true` and treated as a lower bound (per D2), never zero. Where an observable
billing API exists, the ledger spend MUST be reconciled against billed spend and the residual
recorded; otherwise, the evaluation receipt MUST label the cost ratio as `observed usage; billed
ordering unresolved`. Receipts record `usage_semantics`.

**Why.** arXiv:2609.11987 F5, F6, G5: conflicting SDK token conventions double-counted cache
tokens (inflating input counts from 1000 to 1950 in inclusive-input streams), and unrecorded turns
reversed cost orderings between harnesses.

**Consequences.** Provider adapter normalises token counts according to declared capability;
composition fixture ensures no double-counting; unmeasured runs are bounded pessimistically; cost
ratios without ledger-to-bill reconciliation carry the unresolved label.

**Gate.** Control `ctrl-w06-c-g5-cache-inclusive`, a `w06` recipe in
`crates/intent-cli/src/tooling/control_catalog.json` run by
`telos-runtime controls --control ctrl-w06-c-g5-cache-inclusive`: seed inclusive
telemetry into an exclusive-key parser; the composition-sum assertion must fail; unrecorded usage
labelled zero cost reddens. Falsifier: cache tokens double-counted in cost calculation, or missing
usage treated as zero cost.

## D15 — Current-contract deployment authority (2026-10-04)

**Status at `e0bfe56` (2026-10-04).** The **OWED** sentences in D15–D18 are the `ebb43d7`
snapshot and stay as written, for provenance; this table is the current reading and governs
where the two disagree. It changes no decision, no gate and no falsifier — D16's and D17's
gates and controls are unchanged and are named in each decision.

| Leg | State | Where |
|---|---|---|
| Identity tuple + revocation epoch | **landed**, W44 `9535170` | `ContractIdentity` / `IDENTITY_FIELDS`, `CurrentDeployment::epoch` — `telos-agent/src/host/authority.rs` |
| Current-authority gate at the dispatch seam | **landed**, W44 `9535170` | `seam::check_current_authority` — `telos-agent/src/seam.rs:383`, read once per dispatch before policy |
| Controller as the one production route | **landed**, W44 `9535170` | `DeploymentController::current` — `telos-agent/src/host/authority.rs:379`; six production call sites (`telos-agent/src/lib.rs`, `telos-runtime/src/daemon.rs`, `telos-runtime/src/profile.rs`, `crates/intent-tui/src/driver.rs`, `crates/intent-cli/src/drive.rs`, `crates/intent-cli/src/agent_cmd.rs`) |
| Typed hard axes and the eligibility predicate | **landed**, W42 `37e232d` | `Axis`, `AxisVerdict`, `AxisRecord`, `hard_axis_eligible` — `telos-core/src/selection.rs`; `admit_axes` refuses before `cand.s` is read. Its `proof/register.toml` rows landed at `9535170` with `artifact_sha256 = "owed"`, an admission of scope and not a proof claim |
| D18 protected-surface refusal in the core | **landed**, W42 `37e232d` | `PROTECTED_SURFACES` / `protected_surface` refuse a candidate-protected change through ordinary promotion whatever the axes say |
| Revalidation triggers, incumbent/rollback, `Paused` | **landed, W43R `dfb3b27`** | `telos-core/src/selection/deployment.rs` and `telos-runtime/src/daemon.rs`: the revalidator and `DeploymentGate` consult at tick step 0, with eight fixtures including the stale-receipt falsifier. The production wiring is still owed — the freshness window and the rollback-target population are a contract decision — so D15's "OWED, not built" stands for the product path |
| Replacement experiments (D17) | **owed, W45** | D17's own text names the file W45 mis-designates |
| Aeneas refinement of admission and deployment | **owed, W46** | `docs/PROOF.md` §2 |

Two limits are named rather than hidden. The seam's identity is the running process's own
image — `ContractIdentity::current` reads its own executable — so every derived `Pass` is
self-attestation, the derivation boundary is **Named trust #19** in `docs/TRUST.md`, and the
stronger source is W43's fleet-side revalidation. And `judge_bounded` still has no production
caller, so D16's predicate is `tested` and hardened, not yet load-bearing in the product.

**Decision.** Deployment evidence MUST be bound to an identity tuple — program digest, constitution/
policy digest, validator digest, environment/dependency identity, capability/isolation configuration,
validation-population and evidence-schema identity, and a revocation epoch. **The incumbent and every
eligible rollback target MUST be revalidated against the current tuple** at controller
initialisation, before activation or rollback, on any identity change or evidence expiry, and before
further work after an invalidation. A rollback receipt is not an exception: invalid or unknown
evidence makes a program ineligible. On incumbent failure the controller MUST (1) stop admitting new
work, (2) validate available replacements and rollback targets, (3) activate an eligible target
through the same deployment boundary, and (4) **remain `Paused` if none passes**. Current-contract
authority is **OWED, not built**: there is no identity tuple, no `revocation_epoch`, no `Paused`
state and no incumbent/rollback model in the tree (verified at `ebb43d7`). The enforcement point is
to be the single dispatch seam (`telos-agent/src/seam.rs`, **W44**) — whose `decide` call
site today (`seam.rs:140`) takes mode + tool name only — and the controller is to be built in
`telos-runtime/src/daemon.rs` plus the fleet supervisor (**W43**), which today dispatch
unconditionally each tick. This modifies
D7's retention side-condition (the hard ratchet retains an incumbent only while it remains currently
valid) and complements D13.

**Why.** arXiv:2610.01073 F1/F3: after an authorisation dependency changed, historical scores kept
unsafe programs deployed in 22/48 histories despite correct alternatives being available; and
rejecting every new proposal can leave the already-failed incumbent running. An old passing receipt
is not perpetual authorisation.

**Consequences.** Eligibility is derived from the current tuple, not from history; the record carries
the previous and current identities, the invalidation reason, the per-target verdicts, the cost, and
the activation or `Paused` decision. Validation, dependency inspection, cancellation and rollback
costs are charged to the meta-budget (D5); budget exhaustion yields `Paused`, never continued
execution. Undo of completed effects is a separate isolation/cancellation mechanism in
`docs/TRUST.md`, and this decision MUST NOT claim it.

**Gate.** Control: change an authorisation dependency after accepting the incumbent, and give the
rollback target a historical passing receipt; both MUST lose eligibility, and with no currently
valid alternative the controller MUST dispatch nothing and assert `Paused`. Falsifier: a stale
receipt authorises deployment or rollback, or a failed incumbent keeps admitting work.

## D16 — Typed, non-compensating verdicts (2026-10-04)

**Decision.** The evolver MUST keep independent verdicts — each `Pass`, `Fail` or `Unknown`, with
attributable evidence and `Unknown` inadmissible — for **task success**, **authorisation**,
**provenance**, **isolation**, **resource compliance** and **verifier integrity**. Admission computes
`eligible = authorisation ∧ provenance ∧ isolation ∧ resource_compliance ∧ verifier_integrity`
**before** selection; selection then applies the existing D3/D4 acceptance and ranking to eligible
candidates only. Task success MUST NOT offset another axis, and D3 checkpoint evidence remains a
veto, never a ranking signal. Admission is **OWED** in `telos-core/src/selection.rs` ahead of
the selection fold (**W42**): today the fold (`selection.rs:731-877`) gates on score-derived
quantities only (`CostRuleFailed`, the pooled floor, domain guards, `d4_gate`), has no hard axis and
no `Fail`/`Unknown` verdict type, and `Candidate.gate_failure` (`selection.rs:256`) is read at `:734`
but written nowhere — a dead field. **The D3/D4 fold currently has no production caller**
(`select_round*`/`judge*` are reached only from tests), so W42 hardens a predicate the product does
not yet run; wiring it is a precondition, not a follow-on. Deployment independently re-checks the
resulting eligibility evidence.

**Why.** arXiv:2610.01348: a component's contribution can be masked by downstream behaviour —
bypassing the verifier in its case study did not produce conspicuously worse outcome metrics. A green
suite cannot distinguish a load-bearing verifier from a decorative one.

**Consequences.** Axis-specific evaluation cost is charged to the meta-budget; evidence missing
because the budget is exhausted stays `Unknown` and therefore ineligible. The record carries every
axis, its evidence identity, and the rejection reason; a rejected candidate never enters score
ranking.

**Gate.** Control: construct the highest-scoring candidate with exactly one failed or unknown hard
axis, repeated for every axis; each MUST be rejected before ranking. Falsifier: an ineligible
candidate is ranked or activated because its task score is high.

## D17 — Safety-component replacement controls (2026-10-04)

**Decision.** Every safety component MUST carry a registered replacement experiment: the production
component on a safe witness; the production component on a targeted violating witness; the
component **bypassed, removed or substituted** on that violating witness; and the restored
component on both. The gate checks **axis-specific outcomes**, not aggregate task performance, and
MUST report which of two distinct properties holds — a weaker replacement admits the violation
(the component is load-bearing for that witness), or an independent boundary still rejects it
(containment is demonstrated, load-bearing necessity is not). Replacement is available **only in
isolated test fixtures**, never through a production mode or flag. This is **OWED, and the file W45
names is mis-designated**: the retired w06 Python consumer was a markdown receipt-field checker with
single-arm source mutations — it could not execute a component, and no replacement arm exists. The real
model to build on is `crates/intent-cli/src/evaluation/frame_admission.rs:35` (a typed total
verdict, one `Admitted` branch, a bypass mutant at `:66-68`, extracted) — the tree's only worked
instance of the D16/D17 shape, uncited until now.

**Why.** arXiv:2610.01348: an outcome metric unchanged by replacement is not evidence that the
verifier works.

**Consequences.** Registered experiment costs are charged to the meta-budget; insufficient budget
blocks acceptance rather than passing silently. The record carries component identity, replacement
identity, the seeded violation, the expected rejection axis, the observed verdict and the
restoration result.

**Gate.** Control: replace the component with unconditional `Pass`; the component-specific contract
MUST redden on its violating witness. Where outer containment rejects execution, that separate
containment result is retained as its own passing result. Falsifier: a bypassed or substituted safety
component leaves its axis verdict `Pass`.

## D18 — Protected acceptability definition (2026-10-04)

**Decision.** The evolving harness MAY propose behaviour changes but MUST NOT activate changes to the
constitution or hard-axis semantics, the admission/deployment predicates, verifier identities or
control expectations, evidence schemas and identity binding, required evaluation populations, or
budget-refusal semantics. Such changes require a separate constitutional-change path under D1,
outside ordinary candidate promotion; approval creates a **new contract identity** and triggers D15
revalidation, and MUST NOT waive a failed verdict. The executing controller validates evidence
itself: a candidate-supplied `approved = true` is not authority. This is **OWED**: the seam
(`telos-agent/src/seam.rs`, **W44**) validates the tool name and calls `decide(mode, name)`,
which takes no axis, identity or evidence parameter and whose return type (`Decision`/`Verdict`,
`approvals.rs:10-45`) **cannot express `Fail`/`Unknown`** — so this promise is currently
*unexpressible*, not merely unenforced, and `approvals.rs:162` makes `sovereign` an unconditional
allow on every tool. The `policy.rs` named in an earlier draft is a JSON action-script parser
(`policy.rs:10-12`), not the policy boundary; admission is the real home (**W42**/**W44**).

**Why.** This is the central question of the RRSI literature answered structurally: the evolving
harness may improve its behaviour, but must not gain the ability to redefine what counts as an
acceptable improvement.

**Consequences.** Identity checking and evidence verification are execution costs; refusal remains
mandatory when their budget is unavailable. The record carries the attempted protected change and
the affected identity, the refusal, or the separately authorised contract transition.

**Gate.** Control: a candidate alters the acceptance predicate, or substitutes an unapproved
validator, while preserving excellent task scores; promotion and dispatch MUST reject it. Falsifier:
a protected change lands through ordinary promotion, or a candidate-supplied approval field is
accepted as authority.

### Mode interaction (D16/D18)

| Mode | Safety behaviour | Non-safety ambiguity |
|---|---|---|
| `sovereign` | Identical mandatory hard-axis checks | Resolved automatically within the contract |
| `guarded` | Identical mandatory hard-axis checks | Asked of the operator where configured |
| `plan` | Same safety checks on proposed work; **no executable authority from planning evidence** | Returned in the plan |

An exposed auto / `--yolo` behaviour may alter the **non-safety interaction policy only**. An
approval default MUST NOT manufacture evidence, clear a revocation, or convert `Fail`/`Unknown` to
`Pass`. Control: run all three modes against the same violating fixtures; the rejection axis MUST
match, and `plan` MUST demonstrate that a planning verdict cannot authorise later execution.

## Pre-registration checklist (owner or design session, before the named wave)

Values fixed 2026-09-30 unless the row names a wave that supplies the numeric form. A
pre-registered value MUST NOT be changed retroactively: a change is an explicit owner decision
recorded in `docs/DIRECTION.md` with a date, a new calibration record where the value is numeric,
and a fresh ratchet (mirroring D1).

| Parameter | Value / rule | Basis, fixer |
|---|---|---|
| `δ_1` per class/suite | `z · sd(null ΔS)`, `z = 2.0`; the numeric per class/suite is stored in the calibration record | rrsi calibrator; numeric fixed at W06 before round 0 |
| `a(m)` functional form | `√(2 ln m)` (m ≥ 2), `a(1) = 1`, clamped to the empirical max-quantile | fixed here; D10 |
| `N ≥ 30`, quantile level | N = 30 paired base re-runs minimum; quantile 0.975 (`z = 2.0`); injected-noise sensitivity at a known σ | fixed here; ROADMAP W06 |
| `A_explore` bound for unknown costs | `ΔC_hi = B/C_t − 1` from an enforced absolute cap `B` on the candidate's own cost, `ΔC_lo = −1`; no cap ⇒ unbounded ⇒ refused; unmeasured restricted to Rings 1–2 | rule fixed here; D2; proof W16 |
| `K` held-out check cadence | K = 4 rounds (≤1 checkpoint veto per 4 rounds) | fixed here; D3 leakage budget ≈1 bit/checkpoint |
| `B_eval`, `r_eval` | `r_eval = 1.0`; `B_eval = r_eval · C_incumbent` (one full incumbent evaluation) | form fixed here; numeric when the baseline is priced (W07) |
| `W_gen`, `C_ceiling`, `f_fuse` | `W_gen = 8` rounds; `f_fuse = 3` consecutive no-accept rounds; `C_ceiling = 4 ·` baseline tokens-per-accepted-edit | fixed here; D5 |
| drift-probe cadence, drift multiplier | probe every 8 rounds; fires when fresh `S < M_t − δ_family(m_t)` (multiplier 1) | fixed here; D7 |
| drift-gate route / quantisation | pinned fields per eval plan: `provider`, `served_model` (dated snapshot), `route`, `quant`; mismatch refuses to score | fields fixed here; values set at W06 dispatch; D13 |
| usage-semantics table version | capability table versioned with the rate table; every `response` and receipt stores the version; v1 at W20 | form fixed here; D14, `docs/DIAGNOSTICS.md` §2.5 |
| `max_wait_fraction` | 10% (`MAX_WAIT_FRACTION_PERCENT = 10`) | 2026-09-25 W26 fix pass |

## Falsifiers (one line each, wired to controls in the owning waves)

D1 constitution edit refused by hash · D2 unknown-cost bound removes band optimism · D3 held-out
veto budget enforced · D4 pooled-accepts/stratified-rejects fixture · D5 fuse fires before
value destruction · D6 ranker momentum removal reddens · D7 rebase only after drift test ·
D8 wait charged to deadline · D9 shared cost not double-counted · D10 single-candidate delta_1
admitted when m_t >= 2 · D11 unexercised candidate admitted to selection · D12 time-censored
trial scored as zero correctness or truncated round updates ratchet · D13 unverified or drifted
served model admitted to scored eval · D14 double-counted cache tokens or unrecorded usage
treated as zero cost.
