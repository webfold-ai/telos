# Self-improving harnesses, judgment, monitoring and ambiguity — research synthesis (evidence)

> Evidence — not normative (`docs/RFC-KEYWORDS.md` §4).

Filed 2026-10-23. Source: the owner's research direction, restated from the owner's own
messages, not from the assistant text in the exported conversation. It maps recent work onto the
mechanisms Intent already has. Nothing here changes a decision in `docs/EVOLVER.md`; every change
below is a *proposal* routed through a wave brief (`docs/ROADMAP.md` §1).

## 1 · Direction (the owner's inputs, in order)

1. Relate recursive self-improvement of harnesses (Google RRSI; Prime Intellect prime-agent RSI;
   Harmony Harness; EvolveMem) to four Anthropic results: TASTE, SLEIGHT-Bench, subliminal
   learning, Model Spec Midtraining (MSM).
2. Treat predictive-processing and psychedelic-neuroscience writing as **shared vocabulary**:
   how a system builds a model of its situation, how confidence in that model is loosened and
   revised. No claim that humans and AI are equivalent.
3. The research question is **not** creative exploration. It is how affect and friction take
   part in inference, and how a system behaves when it is moved between engineering, work,
   emotional support and ambiguous human intent, where neither party can fully articulate what
   success means. Trauma-informed care is the design model for that ambiguity: predictability,
   transparency, collaboration, choice, non-punitive correction, repair.
4. A second comparison is developmental: the order and kind of experience a system receives
   before language-like reporting, and what different histories produce.
5. Catalogue sources, topics, domains, proposed questions and models across AI safety, human
   development and trauma-informed care.

The engineering reading of 1 is the task this document serves: put the four techniques, plus
the two harness papers, into the Intent / memoryfold / webtrainer / conduit / telos ecosystem.
The reading of 2–5 constrains how: ambiguity is a first-class input, and analogies stay
analogies.

## 2 · Sources and status

| Source | Status | What it supplies |
|---|---|---|
| RRSI, arXiv 2609.24972 | Encoded already; see `docs/study/rrsi-protocol.md` | The regularised loop Intent implements |
| ScholarEvolve, arXiv 2609.40169 | Read from the HTML version in part (first 100k of 141k characters) | Literature-driven proposals; five-module harness; topic-guided selection; paired-bootstrap champion update |
| Harmony Harness, arXiv 2610.15150 | **Abstract only** | Multi-objective, decomposition-based evolution; general vs benchmark-specific operators; composition at inference |
| EvolveMem, arXiv 2605.13941 | **Not read** | Self-evolving memory via auto-research |
| prime-agent RSI (Prime Intellect) | **Not read** | Comparison point for RSI |
| TASTE (Anthropic, 2026) | Read | Pairwise judgment of research proposals, scored against humans |
| SLEIGHT-Bench (Anthropic, 2026) | Read | Monitor blind spots across 11 attack categories |
| Subliminal learning, arXiv 2507.14805 | Abstract read | Trait transfer through filtered teacher data |
| MSM (Anthropic, 2026) | Read | Spec-first midtraining before alignment fine-tuning |
| Predictive-processing vocabulary (REBUS, entropic brain, canalization, interoceptive inference) | Named by the owner; index in the owner's conversation | Vocabulary only |

Recovery needed before anything depends on them: Harmony Harness mechanism, EvolveMem,
prime-agent RSI, the second half of ScholarEvolve.

## 3 · Where each technique lands in Intent

### 3.1 TASTE → the critic screen and its calibration

The admission rule in `docs/EVOLVER.md` §0 includes a critic screen κ_i. TASTE is a method for
measuring a judge on a task with no automatic verifier, against experienced humans.

- Measure κ the way TASTE does: **pairwise** comparisons, agreement with owner decisions as the
  headline, a ceiling set by human–human agreement (about 77% in TASTE), not 100%.
- Labelling protocol to copy when the owner labels candidates: independent score, stated
  confidence, discussion of disagreements, then keep only strong-confidence pairs with a score
  gap, and cap how often one item appears.
- Home: `telos-core/src/eval/mod.rs` and `telos-core/src/calibration/mod.rs`.
  The noise-floor calibration of δ (`docs/study/rrsi-protocol.md` §2) is the analogue for the
  score; this adds an analogue for the screen.

Proposal: a κ-calibration report, `readjudicate`-replayable (I4), that states agreement, its
confidence interval and the human ceiling.

### 3.2 SLEIGHT-Bench → blind-spot controls for the gate and the monitor

SLEIGHT groups monitor failures into eleven categories: plausible naming, authorization
confusion, system state, needle in haystack, multi-session, file/object reuse, counting, model
priors, n-hops, omission, jailbreaks. Detection was low overall; prompts targeted at one
category degraded others; code-executing monitors did better at roughly 10x the calls.

- Each category is a candidate **falsifiable control** (ROADMAP §2 rule 2): a seeded transcript
  the gate must flag, and which the gate must not flag in its benign pair. Home: the control
  catalogue named in `AGENTS.md` §2 and the harness gate in `docs/HARNESS.md`.
- Closest Intent mechanisms: multi-session ↔ session store and fork; authorization confusion ↔
  policy asserted at the dispatch seam; omission ↔ receipts (`docs/RECEIPTS.md`); system state ↔
  the objective controller.
- Precaution to adopt from the benchmark: attack transcripts carry a canary GUID and MUST stay
  out of any proposer context or training corpus. This bears on surprisal-weighted trace
  selection (EVOLVER D6): selected traces must not include red-team fixtures.
- Report cost with detection (invocations per caught attack), as the benchmark does.

### 3.3 Subliminal learning → a data-hygiene rule for self-generated artefacts

Traits move from teacher to student through data that looks unrelated, and the effect appeared
only when both models shared a base. In Intent the proposer writes skills, notes, memory
records and prompts that the policy model later reads, often the same base model.

- Content filters on such artefacts are not sufficient evidence of safety. Add a **behavioural**
  check: evaluate the policy with and without the artefact on probes unrelated to the artefact's
  stated purpose.
- Record proposer base and policy base in the receipt, so same-base runs are visible and
  comparable with cross-base runs.
- Home: `telos-core/src/memory/hygiene.rs` and `telos-core/src/memory/consolidate.rs`
  for the memory path; `docs/TRUST.md` for the boundary.

### 3.4 MSM → rules with reasons, and a training stage that belongs elsewhere

MSM trains on documents about the spec before fine-tuning. Reported: better out-of-distribution
generalisation, and explanations of why each rule exists beat rules alone.

- Inside Intent (no weights): the constitution Φ and `docs/DIRECTION.md` are what the proposer
  reads. Test whether giving the proposer the *reasons* behind each Φ rule, not just the rules,
  lowers attempts to edit or route around Φ. This is an ablation on proposer context only.
- Weights-level MSM is a training stage. It belongs in webtrainer (the Psyche-based pipeline),
  not here.

### 3.5 Harmony Harness → what D4 leaves open

EVOLVER D4 already has per-class floors plus Pareto. Harmony adds decomposition-based search
over regions of the frontier, and splits operators into general mechanisms and
benchmark-specific adaptation, composed at inference. Mapping to Intent's two profiles and
`domains/` is plausible but unverified until the mechanism is read.

### 3.6 ScholarEvolve → a proposal source, never a constitution editor

ScholarEvolve evolves five modules (tool interface, context management, skills, memories,
workflows) with the model fixed, drawing mutations from papers, grouped by topic, one mechanism
per cluster before any repeats. Its champion rule keeps a candidate only if the lower bound of a
paired-bootstrap gain interval is above zero.

- Fit: literature as a proposal source feeding K_t; the champion rule resembles the δ noise
  floor and the ratchet, with a different statistic. Compare before adopting.
- Boundary: research-driven proposals are ordinary proposals. D1 and non-negotiable 13 stand:
  nothing proposed from a paper may touch Φ or the acceptance predicate.

### 3.7 EvolveMem → deferred

Memory is a component Intent evolves (`docs/study/memory-architectures.md`). No claim about
EvolveMem until it is read.

## 4 · Ambiguity as a first-class input

The owner's central scenario: dissatisfaction that is clear, cause that is not. Intent already
separates provider completion, turn settlement and objective completion (non-negotiable 11). The
same discipline applies to human feedback:

| Field | Meaning |
|---|---|
| Observed | What the person said or did, verbatim |
| Established | What follows from it with certainty, e.g. "the outcome is unacceptable to them" |
| Unresolved | Candidate causes kept open: implementation, goal interpretation, presentation, accumulated frustration, something unstated |
| Proposed response | A low-burden way to locate the mismatch; no invented blocker |

Proposals worth a wave brief:

- A receipt field set recording the four rows for owner feedback, so repair is auditable and a
  harness cannot silently convert tone into a conclusion.
- An evaluation family where success is graded on clarification quality and repair, not on
  agreement. This is the preference-versus-placation problem; TASTE's pairwise method applies.
- Transition tests: the same harness alternating verifiable tasks and ambiguous human requests,
  measuring carry-over of unwarranted certainty.

All of this is analogy-driven design, not a claim that the system has the affective states the
vocabulary names.

## 5 · Cross-repo placement

| Repo | Candidate work | Branch state when filed |
|---|---|---|
| intent | 3.1, 3.2, 3.3, 3.4 (ablation), 3.5, 3.6, §4 | designated branch |
| memoryfold | 3.3 hygiene checks on consolidation | designated branch |
| webtrainer | 3.4 weights-level MSM; 3.3 data check on teacher-generated sets | `main`; no push without owner go-ahead |
| conduit | monitor hooks for 3.2 | `main`; no push without owner go-ahead |
| telos | adversarial cases for the completion gate (3.2) | `main`; no push without owner go-ahead |

## 6 · Next steps, in dependency order

1. Read the unread sources in §2 and update this file's status column.
2. File one wave brief per proposal in §3 and §4, each with the ROADMAP §1 task template and a
   falsifiable control.
3. Decide, as owner, whether conduit, telos and webtrainer receive the designated branch.
