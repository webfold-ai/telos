# Test-time memory architectures — TITANS / ATLAS / Miras (evidence)

> Evidence — not normative (`docs/RFC-KEYWORDS.md` §4).

Extracted 2026-09-25 (web + abstracts; the linked papers are the source of record). This is the
line of work the owner flagged as related to Intent's Evolver/memory design. Feeds the
architecture pass (the planned `EVOLVER.md`) and companion-memory work.

## Papers

| Short | Title / ref | Core contribution |
|---|---|---|
| Titans | Behrouz, Zhong, Mirrokni. *Titans: Learning to Memorize at Test Time*. NeurIPS 2025; arXiv:2501.00663 | Neural long-term memory updated at test time by **surprise**; three integration modes MAC/MAG/MAL |
| ATLAS | Behrouz, Razaviyayn, Zhong, Mirrokni. *ATLAS: Learning to Optimally Memorize the Context at Test Time*. arXiv:2505.23735 | **Omega rule** (windowed memory objective), polynomial feature maps, **Muon** inner optimizer; DeepTransformers |
| Miras | Same group. *It's All Connected: A Journey Through Test-Time Memorization, Attentional Bias, Retention, and Online Optimization*. arXiv:2504.13173 | Four-axis framework: memory architecture, **attentional bias**, **retention gate**, memory algorithm |
| (sibling) | Sun et al. *Test-time regression: a unifying framework for designing sequence models with associative memory*. arXiv:2501.12352 | Regression–memory correspondence: association weights, regressor class, optimization algorithm |

## Mechanisms

**Titans.**
- Surprise = `∇ℓ(M_{t−1}; x_t)` (gradient wrt input in associative-memory loss); more
  expectation-violating input ⇒ larger update.
- Momentum surprise: `S_t = η_t S_{t−1} − θ_t ∇ℓ(M_{t−1}; x_t)`, `M_t = M_{t−1} + S_t`.
- Adaptive forgetting: `M_t = (1−α_t)M_{t−1} + S_t`; `α_t ∈ [0,1]` a gate; shown equivalent to
  mini-batch gradient descent with momentum + weight decay.
- Integration: MAC (memory as context prefix), MAG (memory as gated branch with sliding-window
  attention), MAL (memory as a layer); persistent learnable memory tokens.
- Claims: >2M context, NIAH gains, LM/commonsense gains over Transformer++/Mamba-2/Gated
  DeltaNet (340M–760M). NeurIPS 2025.

**ATLAS.**
- Omega rule: windowed objective `min_M Σ_{i=t−c+1..t} γ_i^(t) ‖M(φ(k_i)) − v_i‖²`, with
  input-dependent gates `γ` pruning/retaining window elements; `c=1` recovers the Delta rule,
  `c→∞` global least-squares. Memorizes the **local context**, not single tokens.
- Polynomial feature maps raise capacity from O(d_k) to O(d_k^p); Muon + Newton–Schulz for
  near-second-order inner updates; DeepTransformers family; chunked parallelization.
- Claims: BABILong ≥80% at 10M tokens (Titans degrades), S-NIAH/RULER/recall tasks; ablations
  support c>1, feature maps, deep memory, Muon. **Caveat:** independent review flags
  uncontrolled baseline comparisons and missing uncertainty estimates — treat headline numbers
  as directional, not established.

**Miras.**
- Every sequence model = associative memory learning keys→values under an *attentional bias*
  (inner objective), regularized by a *retention gate*, realized by a *memory algorithm* on a
  *memory architecture*.
- Forgetting reinterpreted as **retention regularization**; alternatives to dot-product/MSE
  biases (Huber, KL, Bregman, elastic net); models Moneta / Yaad / Memora.
- `Miras` means "legacy"/"heritage" in several languages (paper footnote) — relevant only as
  naming resonance with Intent's `L_t` history.

## Relevance to Intent (analysis, non-normative)

The shared algebra across all four systems and Intent's Evolver:

```text
state update from prediction error, under a retention regularizer, by some update operator,
with a stratum that is frozen.

inner loop (models):  M_{t+1} = Retain(M_t) + Update(∇ℓ(M_t; x_t))
outer loop (Intent):  θ_{t+1} = θ_t ⊕ η*,  η* = argmax_{filtered} S   (floor, cost rule, guards)
```

| Axis (Miras) | Titans/ATLAS instance | Intent Evolver equivalent |
|---|---|---|
| Memory architecture | deep MLP / matrix memory | editable harness space + `L_t` on apeiron tables |
| Attentional bias | ∇ℓ, Omega window, Huber/KL | analyst lenses; selection objective `S`; user-correction events |
| Retention gate | `(1−α_t)`, weight decay, γ gates | ratchet `M_t = max`, floor δ, prune window `n_prune`, annealed `b_t` |
| Memory algorithm | GD + momentum, Muon | propose → screen → evaluate → accepted edit (non-differentiable) |

Concrete adoptable ideas:
1. **Surprise-weighted trace selection.** RRSI's analyst draws fixed trace counts
   (`n_fail_traces=22`, `n_success_traces=6`). Titans/ATLAS say weight experience by prediction
   error, with momentum so a persistent surprise matters more than a one-off. Intent analogue:
   rank traces by |predicted − actual| from the W08 `predicted_affected` scoreboard, carry a
   momentum term across rounds. This complements `ν` (exploration): surprise decides *what to
   learn from*, novelty decides *where to explore*.
2. **Windowed evidence before ratcheting.** Omega rule (`c>1`) is the memory-side statement of
   "evaluate task families with paired seeds, never a single latest item". Intent already has
   N≥30 paired seeds pre-registered; add a **confirmation re-evaluation** of the round winner
   before `M_t` moves (also addresses the winner's-curse hole from the algebra review).
3. **Soft ratchet / retention gate.** Hard `M_t = max(M_t, S_{t+1})` never forgets; on a drifted
   task distribution it becomes unreachable. A decayed floor `M_t ← max(S_{t+1}, (1−α)M_t)`
   is exactly a retention gate: one pre-registered knob, re-earning the ratchet gradually.
4. **Companion memory injection modes.** MAC/MAG/MAL map onto: memory-as-context (session
   envelope), memory-as-gate (retrieval tool that can trigger/veto), memory-as-lane (background
   recall). Document the three as explicit modes rather than one accidental design.
5. **Memory benchmark criteria to subsume** (adapted, with the RRSI estimator): needle-in-history
   (single fact from N sessions back), multi-fact/multi-session reasoning (BABILong analogue),
   recall-under-compaction (compaction must preserve retrievability), key→value recall of user
   facts/skills (MQAR analogue), and **accuracy vs tokens at context sizes** (effective context
   length, not just accuracy). Owners: W10 (companion memory), W17 (OOD).

**Do not transfer** (model-internal, not harness-level): gradient updates inside the loop,
polynomial/exponential feature maps, Muon/Newton–Schulz, deep-memory MLP architecture,
persistent learned tokens. Those are provider capabilities; Intent's memory is files/tables/
events plus retrieval, and its "surprise" must be an *evaluated* prediction error, not a
gradient.

**Design soundness note.** The ATLAS headline (+80% at 10M) is not yet independently
established; Intent's benchmark discipline (paired seeds, pre-registration, uncertainty,
missing=0) is deliberately stronger than the evidence base of these papers. Borrow the control
laws, not the claims.
