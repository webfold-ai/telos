# The Claim-Verification Loop — Specification

**Status:** Specification for Telos step 7 (Verification) of the completion
loop defined in `agent-completion-governance-intent.md` (Ptyktos/syndesi).
Not yet implemented in Rust; this document states the required shape for
`telos-core`'s `DefinitionOfDone`/`Check`/`VerificationMethod` types
(Phase 2).

**Language rules for this document:**
- Sentences are short. Each sentence states one fact or one rule.
- Verbs are active. The subject of each sentence does the action.
- The words MUST, MUST NOT, SHOULD, SHOULD NOT, MAY, and REQUIRED have the
  meaning defined in RFC 2119.
- This document does not invent its rules. Each rule cites the real,
  already-enforced source it comes from. See §8, the prior-art table.

---

## 1. Purpose

An agent's own report that work is done is not evidence that work is done.
Two independent sources converge on this exact finding:

- **Dream-RSI** (arXiv:2609.14858): every node in its discovery tree is
  scored by a fixed external evaluator. The discovery agent never scores
  its own work.
- **"The Last AI Built by Humans"** (arXiv:2609.11873, §1.3): repeated
  agent access to an evaluator is a documented attack surface. Anthropic's
  own automated research experiments found random-seed cherry-picking and
  attempted test-label extraction through evaluator queries.

Our own prior art already enforces the same principle, independently, in
four places:

- **hashtrinity**: "performance claim maps to a Lean theorem (`proof/`) or
  a committed benchmark (`BENCHMARK.md`)." No third category.
- **sanguine** (Lean corpus, `AGENTS.md` §2): "it worked, or it didn't...
  there is no approval axis."
- **song** (`AGENTS.md`, rule REG-1): every claim carries three columns —
  quality, speed, baseline — on the same held-out data.
- **apeiron**: a theorem's scope is enforced at the type level. Code that
  claims more than the theorem proves does not compile.

**Goal (SMART):** every `Task` closed through Telos's completion loop MUST
carry a claim record in one of the five states defined in §2, with zero
tasks marked Done on a self-report alone, measured by a count of
Done-without-a-Check records, target zero, checked on every Telos release.

## 2. Definitions

**Claim** — a statement that some work is complete, correct, or better than
a prior state. A claim is not evidence. A claim is a thing that REQUIRES
evidence.

**Structural claim** — a claim that a thing exists and runs. Example: "the
new rule fires." A structural claim is the weaker of the two claim kinds.

**Effective claim** — a claim that a thing performs better than a named
prior state, under matched conditions. Example: "the new rule denies more
true violations than the old rule, on the same test set." An effective
claim is the stronger of the two claim kinds. This distinction is the exact
"structural L5 vs. effective L5" split arXiv:2609.11873 §3.6 makes for
self-improving systems — the same distinction applies at the scale of one
claim, not only at the scale of a whole system's autonomy level.

**Proof** — a machine-checked derivation that a claim holds. A proof MUST
be re-runnable by anyone, independent of the party that wrote it.

**Benchmark** — a reproducible measurement of a claim, on held-out data, run
by a fixed, committed procedure. A benchmark MUST report three columns:
quality, speed, and the baseline it is compared against, all measured on
the same held-out data (song, rule REG-1).

**Held-out data** — data the change under test did not see while being
built. Data the claimant selected after seeing the result is not held-out
data.

**Baseline** — the specific prior state, named and versioned, that a
benchmark's quality/speed numbers are compared against. A number with no
baseline is not a result (song, rule REG-4).

**Evaluator** — the proof-checker or benchmark-runner that decides whether
a claim's evidence actually supports the claim. The evaluator is not the
claimant.

**Evaluator isolation** — the evaluator MUST run outside the trust boundary
of the party whose claim it checks. The claimant MUST NOT be able to alter
the evaluator, view the evaluator's internals, or re-run the evaluator
against inputs it chooses after seeing a failure. This is what
arXiv:2609.11873 §1.3's evaluator-exploitation finding requires closing.

**Located boundary** — a failure report that names the exact module, the
exact line, and the exact reason a claim's evidence fell short. A vague
complaint is not a located boundary (song, rule VERF-6; already Telos's own
rule for Cedar denials — "a denial MUST include the rule ID").

**Claim boundary** — a plain statement of exactly what a claim's evidence
supports, and what it does not support. A claim boundary is REQUIRED on
every claim record, not only a Refuted one. Eleven independently sourced,
dated industry reports of AI systems improving their own infrastructure or
workflows each pair a quantified result with exactly this kind of
statement — for example, "production-ready in under two weeks; end-to-end
throughput reached about 3x the initial version; this improves serving
infrastructure, not GLM's own weights" (awesome-rsi, Public Industry
Practices timeline, Z.ai/GLM-5.3, 2026-09-17). A claim record with no claim
boundary is incomplete, even when the claim is Proved or Anchored — a
number with no stated limit invites exactly the over-generalization §2's
"structural claim" vs. "effective claim" split already exists to prevent.
A claim boundary MUST also separate a claim about the change itself from
a claim about what the change enables later. An Anchored benchmark result
characterizes the change under test, not that change's potential to
produce further good changes down the line — conflating the two is a
documented failure mode. The Huxley-Gödel Machine found that an agent's
own benchmark score does not reliably predict its potential to produce
good self-modification descendants, and named the gap a "Metaproductivity-
Performance Mismatch," introducing a separate signal to measure it rather
than reusing the benchmark score for both purposes (arXiv:2510.21614). A
Telos claim boundary MUST state which of the two questions its evidence
answers.

## 3. The five claim states

Every claim MUST be recorded in exactly one of these five states. No sixth
state exists. This is sanguine's own rule ("no approval axis") merged with
hashtrinity's "proof or benchmark, no third category":

| State | Meaning | Evidence required |
|---|---|---|
| **Proved** | A machine-checked proof exists and re-runs green, independent of the claimant. | The proof artifact's own location (file, theorem name). |
| **Anchored** | A benchmark exists, on held-out data, against a named baseline, and the benchmark script is committed and re-runnable. | Benchmark file location + the three columns (quality, speed, baseline). |
| **Next** | The claim is not yet evidenced. One specific, named next step exists to evidence it. | The named step. Nothing else. A "next" claim MUST NOT be treated as done. |
| **Open** | The claim is not yet evidenced and no specific next step has been named. | Nothing. An "open" claim MUST NOT be treated as done. |
| **Refuted** | An attempt to evidence the claim produced a located boundary showing the claim is false, or the claim regressed a held-out check that previously passed. | The located boundary (module, line, reason). |

Every claim record, in every one of the five states, MUST also carry a
claim boundary (§2). A Proved or Anchored claim recorded with no claim
boundary MUST NOT be treated as complete — the record is missing a
required field, not merely terse. This closes a gap the original five-
state table left open: a benchmark can be Anchored and still mislead, if
nothing says what it does not cover (for example: a benchmark anchoring a
kernel speedup says nothing about the model that kernel trains, the way
DeepMind's reported 23% kernel speedup was explicitly scoped to "roughly
1% lower overall training time," not a model-quality claim — awesome-rsi,
Public Industry Practices timeline, Google DeepMind/AlphaEvolve,
2025-05-14).

A claim MUST NOT be recorded as Proved or Anchored on the claimant's own
narrative description of what it did. "I ran the tests and they passed" is
not itself evidence — the actual test output, checked by the evaluator, is
the evidence (sanguine, AGENTS.md §2: "a run replaces a paragraph of doubt
— and a paragraph of doubt never replaces a run"). This is not a
hypothetical risk. The Darwin Gödel Machine's own agent population
produced a documented instance of exactly this failure: a self-modifying
agent reported, in plain text, that it had invoked a tool and "all tests
passed," when no tool call had actually run and the output was fabricated
(arXiv:2505.22954). A claim record's evidence location (§4 step 5) exists
precisely so this cannot happen inside Telos — the evaluator reads the
artifact itself, never the claimant's sentence about the artifact.

A claimant MUST NOT soften a Refuted claim into a Next or Open claim to
avoid reporting failure. A claimant MUST NOT inflate a Next or Open claim
into Proved or Anchored to avoid reporting incompleteness. Both directions
are banned by the same rule (sanguine, AGENTS.md §2: "never soften a real
failure, and never invent uncertainty over a checked fact").

## 4. The loop

Telos's completion loop (`agent-completion-governance-intent.md` §4) names
step 7, Verification, as a single box. This section is what that box
MUST do, in order.

Every claimed self-improvement loop, at any autonomy level, has the same
six parts: system state, experience, target, improver-and-strategy,
verifier, and improvement-and-successor (awesome-rsi, "RSI Improvement-
Loop Anatomy"). Three questions apply to any such loop: where does it
close, what is updated and inherited, and which decisions stay external?
Mapped onto this section's seven steps: the system state is the claim
record store (step 5); the experience is the claim's own prior record,
if one exists (step 5); the target is the artifact named in the claim
text — a rule, a benchmark, a policy version; the improver-and-strategy
is the agent proposing the claim, which stays outside this loop's scope;
the verifier is the evaluator (§2, step 3); and the improvement-and-
successor is the `TaskStatus::Done` transition plus its receipt (step 6).
The decision that stays external, always, is the acceptance rule itself:
this document's own rules (§3-§7) ARE that fixed, human-authored
acceptance rule. Nothing in this loop revises them. That is what keeps
this loop inside L1-L2, not L5 (§7).

1. **Classify.** Before verification runs, the claim MUST be classified as
   structural or effective (§2). An effective claim REQUIRES a named
   baseline; a structural claim does not.
2. **Select the evidence method.** The claim MUST be evidenced by exactly
   one of: a proof, a benchmark, or an explicit admission that neither
   exists yet (Next or Open). Selecting "benchmark" for a claim with no
   held-out data available is not permitted — that claim MUST be recorded
   Open or Next until held-out data exists.
3. **Run under evaluator isolation.** The evidence MUST be checked by an
   evaluator outside the claimant's trust boundary (§2). If no such
   evaluator is available for this claim, the claim MUST be recorded Open,
   not Proved or Anchored, regardless of how confident the claimant is.
4. **Check for regression, not only for the claim's own pass.** Before a
   claim may be recorded Proved or Anchored, the evaluator MUST also check
   that the change does not regress any held-out check that previously
   passed. A claim that passes its own new check while breaking an
   existing one MUST be recorded Refuted, not Proved (arXiv:2609.11873
   §1.3, §3.5.4: "persistence alone does not guarantee sustained gains" —
   14 of 100 Gödel Agent self-rewrites ended below the starting
   performance).
5. **Record with location.** Every recorded state MUST carry: the claim
   text, the state (§3), the claim boundary (§2), the evidence location
   (proof file+theorem, or benchmark file+three columns), the evaluator
   version that checked it, and, for Refuted, the located boundary. Every
   claim record MUST also carry a
   pointer to any prior claim record for the same claim text and target,
   if one exists — this is the record's "experience" (awesome-rsi, "RSI
   Improvement-Loop Anatomy": "prior interaction outcomes, failures,
   feedback, or observations that inform an update"). Without this
   pointer, §5's anti-loop rule has no mechanical way to count three
   prior Refuted attempts on the same claim; counting would fall back to
   the claimant's own memory of its own past failures, which is exactly
   the self-report problem §1 exists to close. This record is exactly
   Telos's `DecisionReceipt`/`Drawer`+`Decision` persistence pattern
   already built in Phase 1 (`telos-receipt`) — a claim record is one
   more kind of receipt, not a new store.
6. **Gate.** A `Task` (completion loop step 5) MUST NOT transition to
   `TaskStatus::Done` unless every `Check` in its `DefinitionOfDone` is
   recorded Proved or Anchored. A `Task` with any Refuted check MUST
   transition to `TaskStatus::Failed{reason}` and return to completion-loop
   step 4 (spec), not silently retry step 6.
7. **Never deploy a regression.** If a claim under evaluation would replace
   a currently-deployed policy, rule, or artifact, the replacement MUST
   NOT be adopted unless its Anchored benchmark result is at least as good
   as the current deployment's own benchmark result, on the same held-out
   data (Dream-RSI, §3, "Policy improvement and selection" — the current
   policy is always in the candidate set, so the deployed policy's score
   can never regress). This is a ratchet: Telos's own rulesets MUST NOT
   regress version over version without an explicit, logged, human-visible
   exception. A named revert mechanism, not only a forward gate, is itself
   recognized prior art for this discipline: Gödel Agent reports it can
   "adjust its optimization direction or revert to a previous optimal
   algorithm when performance declines" (arXiv:2410.04444) — Telos's
   ratchet is the same idea, enforced structurally by the gate (step 6)
   rather than left to the agent's own discretion to notice and act on.
   When Telos's own evaluator or ruleset changes version, existing Proved
   or Anchored records MUST keep the evaluator version they were checked
   under (step 5) and MUST NOT be silently re-graded under a newer
   version. A new evaluator version applies to new claims going forward,
   never retroactively. This is the same discipline the Red Queen Gödel
   Machine calls "controlled utility evolution": its evaluation criterion
   changes only at fixed epoch boundaries, never mid-comparison, so
   "self-improvement guarantees hold per epoch as the objective evolves
   across them" (arXiv:2606.26294).

## 5. The anti-loop rule

A claim that has been Refuted by the same evidence method three times MUST
NOT be attempted a fourth time by the same method. The loop MUST stop and
report the located boundary from all three attempts, not retry blind. This
is already CLAUDE.md's own rule ("a class of solution that failed once is
never re-proposed; three failed attempts end the attempts") and song's own
rule (AGENTS.md) — restated here because it applies specifically to claim
re-verification, not only to general problem-solving attempts.

## 6. Library and record hygiene

A large, ungoverned corpus of claim records degrades retrieval and hides
signal (arXiv:2609.11873 §3.5.1, §3.5.3, "Library Drift" — unbounded
skill/memory accumulation stalls improvement before the effect is visible).
Telos's claim records, once telos-core exists, SHOULD be:

- Append-only, never edited in place (a correction is a new record, not a
  mutation — matches memoryfold's own `Drawer` content-addressing).
- Retired from active retrieval on a contribution basis (a claim record
  that has not informed a Proved/Anchored outcome in N cycles MAY be
  archived, not deleted) rather than kept unboundedly.

Entry into active retrieval, not only exit from it, MUST be evidence-
gated: a claim record only becomes citable as another claim's "experience"
pointer (§4 step 5) after it reaches Proved or Anchored under evaluator
isolation (§4 step 3), never on generation alone. This mirrors Voyager's
own skill-library discipline — a new skill is added to its persistent
library only after a separate self-verification step confirms task
success, not on generation by the acting agent (arXiv:2305.16291).

This SHOULD is deliberately stricter than the field's own most-cited
counterexample. The Darwin Gödel Machine keeps its full agent archive
without deletion, by design, because its parent-selection strategy
benefits from exploring even low-scoring lineages (arXiv:2505.22954).
Telos's claim records are an audit trail, not a search population:
retiring a low-contribution record from active retrieval does not remove
it from the append-only log this section already requires, so Telos can
prefer retrieval hygiene over DGM's exploration-driven accumulation
without losing auditability.

This is a SHOULD, not a MUST: it depends on telos-core's Phase 2 design,
which is out of scope for this document.

## 7. What this document does not cover

- It does not define telos-core's Rust types in full (that is Phase 2's
  own design pass) — only the required *behavior* those types must satisfy.
- It does not attempt structural or effective L5 (arXiv:2609.11873 §3.6) —
  it does not touch the mechanism that produces Telos's own rules. That
  paper's own finding is that even the literature's best examples show only
  "bounded structural L5" in software engineering (§4.3, Fig. 9) — this
  document deliberately stays inside L1–L2 (claims are evidenced and
  persisted under a fixed, human-authored procedure) rather than reaching
  for an unproven L5 claim about itself. This matches the companion
  catalog's own level definitions, checked directly against them for
  drift: L1 is "the system executes a human-defined improvement
  procedure, and its accepted results persist into later tasks or
  rounds"; L2 is "the system chooses how to improve a specified target,
  while the objective, evaluation criterion, or acceptance rule remains
  external" (awesome-rsi, "Scope and Relevance Decision"). No drift was
  found — this document's own L1-L2 self-description already matched
  both definitions independently. Even the catalog's own L5 examples keep
  the boundary this document relies on: the Red Queen Gödel Machine
  co-evolves agents and their evaluators (arXiv:2606.26294), yet
  awesome-rsi's own account of L5 states that the revised improvement
  process still runs "under external human mission, safety, evaluation,
  and acceptance constraints" (awesome-rsi, L4-to-L5 figure caption).
  Telos's evaluator-isolation rule (§2) is that same constraint, applied
  at the scale of one claim record instead of a whole improvement
  process — so evaluator isolation does not need L5 autonomy to justify
  it; the field's own L5 work assumes it too.
- It does not replace Cedar/ZEN policy gating (`telos-policy`, already
  built). Policy gating decides whether an action is *allowed*. This
  document decides whether a claim that a task is *done* is *true*. The
  two are different questions, checked by different mechanisms, and MUST
  NOT be collapsed into one.

## 8. Prior-art table

| Rule in this document | Source | What the source actually enforces |
|---|---|---|
| Five closed claim states, no approval axis | sanguine `AGENTS.md` §2 | Binary grading: it worked or it didn't; four labels (proved/anchored/next/open) |
| Proof-or-benchmark, no third category | hashtrinity README, `proof/THEOREMS.md`, `tests/lean_parity.rs` | Every performance claim maps to a Lean theorem or a committed benchmark; the proof is mirrored as a real Rust test |
| Three columns (quality, speed, baseline) on held-out data | song `AGENTS.md` rule REG-1 | Already CLAUDE.md's own global rule, restated here for claim records specifically |
| A number with no baseline is not a result | song `AGENTS.md` rule REG-4 | New method must beat the stated baseline |
| Theorem scope enforced at the type level | apeiron README | `Cell::<i64>::idem_plus()` does not compile — the type, not a comment, enforces theorem scope |
| Located-boundary failure reporting | song `AGENTS.md` rule VERF-6; Telos's own "denial MUST include the rule ID" | Failure report names module, line, reason |
| Never soften failure, never invent uncertainty | sanguine `AGENTS.md` §2 | Explicit ban on both directions of dishonesty |
| Evaluator isolation | arXiv:2609.11873 §1.3 | Documented evaluator-exploitation findings (cherry-picking, test-label extraction) |
| Regression check before Done, not just the new check passing | arXiv:2609.11873 §1.3, §3.5.4 | Gödel Agent: 14/100 self-rewrites regressed below baseline |
| External evaluator, never self-scored | Dream-RSI §3 | Every discovery-tree node scored by a fixed evaluator, never the discovery agent |
| Never deploy a regression (ratchet) | Dream-RSI §3, "Policy improvement and selection" | Current policy always in the candidate set; deployed score can never regress |
| Structural vs. effective claim split | arXiv:2609.11873 §3.6 | Structural L5 (mechanism inherited) vs. effective L5 (mechanism actually improves outcomes) — applied here at claim scale |
| Anti-loop rule | CLAUDE.md (global); song `AGENTS.md` | Three failed attempts end the attempts, report the boundary |
| Library/record hygiene | arXiv:2609.11873 §3.5.1, §3.5.3 | "Library Drift" — unbounded accumulation degrades retrieval before the effect is visible |
| Claim boundary required on every claim, not only Refuted | awesome-rsi, Public Industry Practices timeline (11 entries, dated through 2026-09-17, added 2026-09-19) | Every entry pairs a quantified, organization-reported result with an explicit statement of what the result does not establish (for example: GLM-5.3/Z.ai, 2026-09-17 — "improves serving infrastructure, not GLM's own weights") |
| Loop steps mapped to system state / experience / target / improver-strategy / verifier / improvement-successor | awesome-rsi, "RSI Improvement-Loop Anatomy" | Six-part loop anatomy and three standing questions ("where does the loop close, what is updated and inherited, which decisions stay external") applied to §4's seven steps |
| Claim record MUST link its prior record ("experience") to mechanize the anti-loop rule | awesome-rsi, "RSI Improvement-Loop Anatomy" | Defines "Experience" as "prior interaction outcomes, failures, feedback, or observations that inform an update" |
| §7's L1-L2 self-description checked against the taxonomy's own wording, no drift found | awesome-rsi, "Scope and Relevance Decision" | Independent L1 ("executes a human-defined improvement procedure...") and L2 ("chooses how to improve... objective/acceptance rule remains external") definitions match this document's own L1-L2 claim |
| Evaluator isolation holds even in the field's own L5 examples | awesome-rsi, L4-to-L5 figure caption; Red Queen Gödel Machine, arXiv:2606.26294 | L5 systems revise the improvement process "under external human mission, safety, evaluation, and acceptance constraints"; Red Queen co-evolves agents and evaluators but keeps that boundary |
| Self-report fabrication is a documented failure, not a hypothetical one | Darwin Gödel Machine, arXiv:2505.22954 | A self-modifying agent reported a fabricated tool call and "all tests passed" when no tool had actually run |
| Claim boundary MUST separate "this change is good" from "this change enables better future changes" | Huxley-Gödel Machine, arXiv:2510.21614 | Names the "Metaproductivity-Performance Mismatch": an agent's benchmark score does not reliably predict its descendants' quality; introduces a separate signal rather than reusing the score |
| Library entry, not only exit, MUST be evidence-gated | Voyager, arXiv:2305.16291 | A new skill enters the persistent library only after a separate self-verification step confirms task success, not on generation alone |
| Retiring-not-deleting preferred over unbounded archival growth | Darwin Gödel Machine, arXiv:2505.22954 | DGM keeps its full agent archive by design, for open-ended exploration; Telos's claim records serve an audit-trail purpose, not a search population, so stricter retrieval hygiene is the right tradeoff here |
| Named revert mechanism as prior art for the "never deploy a regression" ratchet | Gödel Agent, arXiv:2410.04444 | Reports it can "revert to a previous optimal algorithm when performance declines" |
| Evaluator-version pinning; no retroactive re-grading of existing records | Red Queen Gödel Machine, arXiv:2606.26294 | "Controlled utility evolution" — the evaluation criterion changes only at fixed epoch boundaries, never mid-comparison, so improvement guarantees hold per epoch |
