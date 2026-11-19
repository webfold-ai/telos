# Octopus SI-OS — what to lift, what to refuse (evidence)

> Evidence — not normative (`docs/RFC-KEYWORDS.md` §4).

Filed 2026-10-27. Source: `miuuyy/Octopus-SI-OS` at `47ba36e` (MIT, research preview), read from a
shallow clone: `README.md`, `AGENTS.md`, `docs/architecture.md`, `docs/scenarios.md`,
`docs/security-model.md`, `docs/glossary.md`, `docs/contracts/{VERIFIERS,POLICY,LEDGER_INDEX,MEMORY_AND_SKILLS}.md`,
`registry/ee_template/self_improvement/`, `registry/verifier/{GUIDE.md,review_rubric/}`,
`.github/workflows/doomsday.yml`. Not read: the ~45,000-line Rust kernel, any test, the app.

Requested as lessons "related to the prime-agent, Harmony Harness, ScholarEvolve and redo work".
"Redo" is read here as RRSI (`docs/study/rrsi-protocol.md`); correct that if something else was meant.
Nothing here changes a decision in `docs/EVOLVER.md`; every change below is a proposal for a wave brief.

## 0 · Reading status of the comparison works

| Work | Read | Used for |
|---|---|---|
| Octopus SI-OS | Docs and registry listed above | The subject |
| Harmony Harness, arXiv 2610.15150 | Full HTML text; sections 1, 4, 4.2, 4.3, E.3, E.5, G.1 closely | Multi-objective search, scope factoring, validation and rollback |
| Prime Agent, arXiv 2608.23552 | The project README only, not the paper or the Continual Harness paper (2605.09998) | `/refine`, snapshots, bounded autonomy |
| ScholarEvolve, arXiv 2609.40169 | First 100k of 141k characters, in an earlier session | Five-module harness, paired-bootstrap champion update |
| RRSI, arXiv 2609.24972 | Through `docs/study/rrsi-protocol.md` | The regularised loop |

Prime Agent claims below rest on its README. Treat any claim about its mechanism as unverified.

## 1 · What Octopus is, in one paragraph

A small Rust kernel admits typed *artifacts* across declared *interfaces*, forms a *grant* at every
arrival (`worker ceiling ∩ environment chain ∩ authored bindings`), and appends every crossing,
including refusals, to a ledger. A *mark* is a ledger fact written by the runtime only after a
sandboxed verifier script passes the artifact. Agents are data (two JSON files), not programs. Its
stated aim is *self-evolution* (agents reshape the conditions of their own work); *self-improvement*
is named as the open research question, and the README says current models "do not take initiative on
their own".

## 2 · Lessons to lift

**L1 · The proposer cannot write the verdict.** Octopus has no operation, for a model or an
interface, that emits a mark (`VERIFIERS.md`: "There is no mark-emission tool or operation
anywhere"). RRSI's receipt for every accepted or rejected candidate has the same need. Check that no
code path lets the Evolver, or anything it can influence, write an acceptance receipt, and that this
is true by construction (no such function exists) rather than by convention. D18 already says a
candidate-supplied `approved = true` is not authority; L1 is the stronger form: remove the writer.

**L2 · Refusals are rows with a closed reason vocabulary.** `DeliveryRefused` and
`VerificationFailed` are ledger entries, and refusal reasons are a closed list (`no_binding`,
`policy`, `verification_failed`, `stale_epoch`, `checkpoint_spent`, …). Rejected candidates should
carry a reason from a closed enum, not prose, so rejection rates by reason are queryable. Octopus adds
a rule worth copying: nothing waits on a failure; a failed verification is diagnostic evidence, not a
wake key.

**L3 · Retain the bytes, not only the hash.** Each formed grant pins descriptor hashes and keeps the
normalized descriptor bytes in a content-addressed store, because "a hash alone would not recover a
descriptor after someone edited it" (`architecture.md`). D1 enforces `Φ_hash`. Check whether
the constitution, the verifier set and the control set are also retained as bytes per version, so a
past decision can be replayed against what was actually in force.

**L4 · Authority comes from place, never from the initiator.** "Who created the run is not an input";
widening is done by whoever already holds the right, and nothing widens itself (`POLICY.md`). Prime
Agent's `/refine` has the same shape one level up: it updates supplemental harness state and "never
rewrites the immutable base system prompt". A proposer that spawns a sub-proposer must not hand it
authority the proposer holds; the sub-proposer gets what its place grants.

**L5 · A gate states what it does not prove.** `review_rubric` documents itself as "a shape gate, not
a quality gate"; `VERIFIERS.md` ends with "What a mark does not prove". Prime Agent says the same of
its autonomous mode: "a passed gate checks only what that gate verifies; reaching a limit does not
imply task success". Add a mandatory `does_not_prove` field to every gate descriptor and to every
receipt that cites one. This is D16's typed verdicts made legible to a reader.

**L6 · Verifiers are removable, sandboxed, and cannot be handed a command.** A verifier is a
descriptor plus a script; its authority is declared, it gets no network by default, "the command
never comes from params", and any malformed leg (missing blob, hash mismatch, timeout) fails closed.
Evaluation statistics (noise-floor calibration, paired bootstrap, the cost rule) fit this shape: the
*run* that produces trial results is non-deterministic and uses a provider; the *judgement* over the
stored results artifact is deterministic and can be a no-network verifier. Splitting the two keeps
the judge replayable.

**L7 · Memory entries carry a claim type and conditions.** "A prepared plan, an installed
configuration and a successful execution support different claims"; "a useful failure may be saved
without recasting it as a solution"; "a newer note is not automatically stronger evidence". Notes keep
the scope they were saved under and never migrate; usage receipts (one per note per day) drive
consolidation. For ScholarEvolve's memory module and Prime Agent's persisted lessons, require each
entry to state its evidence type and the conditions under which it applies, and consolidate by use,
not recency.

**L8 · Keep the three claims apart.** Octopus's `AGENTS.md`: "A source check, a successful build, and
an observed model reply are three different claims. Keep them distinct", and its finishing rule is
changed files, verification run, observed result, and what remains unverified. Receipts should record
which of those a gate established.

**L9 · Time and thresholds are facts handed to the model.** Scenario 4: deterministic code measures
the pause and passes the model the fact; "the model does not reliably see the time between messages".
Where the Evolver's decisions depend on wall-clock or budget state, compute it outside the model and
pass the value in (D8 wait accounting is the same instinct).

**L10 · A manually dispatched stress suite.** `doomsday.yml` is a `workflow_dispatch` job: policy
formation, runtime replay, ledger proof and a round-trip latency test against a durable ledger, kept
off the pull-request path. A slow adversarial suite that is run on demand and reported as such is
better than none.

## 3 · Where Octopus is the counter-example

These confirm decisions Intent already took. They are the strongest evidence in this document.

**C1 · The improver can edit what judges it.** The `self_improvement` environment template lists
`registry_verifier_root`, `registry_mark_root` and `registry_ee_template_root` among its writable
root slots, so the template's ceiling permits a run in it to rewrite verifiers, marks and its own
environment template (whether a given run also holds the worker ceiling and bindings is a separate
intersection). Its docs say marks that detect deviation "are still to be designed" (`VERIFIERS.md`)
and warn not to grant registry paths to environments that read untrusted input (`security-model.md`). D1 (Φ frozen against everyone inside the
process) and D18 (verifier identities and control expectations are protected) are the answer to
exactly this. Keep them hard.

**C2 · Self-evolution without an evaluation loop.** The documents I read describe no proposal budget,
no screen, no noise floor, no champion update and no held-out split. Octopus records that something changed and replays
what happened; it does not say whether the change helped. Its README is candid that this is the open
question. RRSI, ScholarEvolve (paired-bootstrap champion update) and Harmony (evolve / held-out-ID /
held-out-OOD splits) supply the part it lacks. Do not borrow Octopus's vocabulary of "self-evolution"
as if it implied improvement.

**C3 · "No SelfImprover module" is the opposite design.** `AGENTS.md` treats a `SelfImprover` or
supervisor as a sign the framework was skipped: improvement is meant to be ordinary runs under policy.
Intent has a named Evolver with a regularised loop. The transferable half is that the loop's *effects*
should still be artifacts crossing a gate (L1, L2); the part not to copy is leaving the loop
unregularised.

**C4 · Sandbox depth is platform-bound.** Enforced process sandboxing is macOS-only, and a descriptor
may set `sandbox_mode: "disabled"`. Prime Agent states it is "not a security sandbox". Neither is a
reason to relax anything here; both say the containment claim must name its platform.

## 4 · Lessons from the comparison works, as seen through Octopus

**H1 · Harmony: a rising pass rate can come from loosening a gate.** The paper's example is a harness
that "improve[s] pass rate by relaxing a verification gate" (§1). Its static integrity check requires
that "every named self-test assertion of the parent must still exist in the child", because "the
cheapest way to make a failing self-test pass is to delete it" (E.5). Octopus's `self_improvement`
template would permit exactly that edit. Check that D18's "control expectations" are protected against
*deletion* as well as alteration, with a test that removes a control and expects a refusal.

**H2 · Harmony: a cheap deterministic pre-screen before the expensive evaluation.** A three-stage
pipeline (import and interface; offline stub-environment smoke test plus the genome's own self-tests;
AST integrity and call-signature checks) calls no LLM and starts no benchmark container, takes seconds
to minutes, allows one repair attempt, then restores the last valid parent. This is the "screen" in
RRSI. Octopus's verifier-on-the-edge is the same idea with a different home: put the pre-screen in
verifier packages so it is removable and replayable.

**H3 · Harmony: one objective's winner collapses elsewhere.** A harness evolved on its search-set
score fell to a combined score of 35.0 on held-out data, below the un-evolved baseline's 43.3 (G.1).
Octopus marks are separate ticks per requirement, which keeps safety a separate fact, but nothing
composes them. D4 (per-class floors plus Pareto) and D16 (typed, non-compensating verdicts) already
refuse to fold safety into success; the Harmony result is further evidence for keeping them separate
and for reporting hypervolume or the front itself, not one scalar.

**H4 · Harmony: filing scope is an auditable operation; Octopus forbids it.** Harmony's *generalize*
operator moves one misfiled unit between general and environment-specific scope and "adds no
capability"; a promoted unit must obtain each environment-specific fact at run time. Octopus's memory
follows place and "nothing migrates notes behind the user's back". Take both: allow promotion, but only
as an explicit receipted operation that adds no capability and requires the environment fact to be
recoverable at run time.

**H5 · Harmony: the composition agent selects, it does not edit.** At inference it builds a per-task
DAG from the general and environment pools and "does not modify the evolved components". Octopus forms
a grant at every arrival by intersection. Combine them: a composition step proposes which components
to activate, and the result is intersected with policy, so a composition error can narrow behaviour
but never widen it.

**P1 · Prime Agent: small evidence-backed updates, recorded history, rollback.** `/refine` persists
focused lessons as supplemental prompts, memories, skill descriptions or subagent specs, with
"recorded snapshots [that] support rollback"; new executable skills still need packaging and review.
This matches D7's retention and ratchet. The README gives no benchmark numbers for the loop, so it is
a design precedent, not evidence that the loop improves anything.

**S1 · ScholarEvolve: proposals from the literature, champion update by paired bootstrap.** Octopus
has no counterpart to either, which is the point of C2. No lesson from Octopus changes how the
literature-proposal source is treated (a proposal source, never a constitution editor).

## 5 · Proposed follow-ups (for a wave brief, not for action here)

1. Audit for a writer of acceptance receipts reachable from the Evolver (L1).
2. Add a closed reason enum to rejected-candidate receipts (L2).
3. Confirm per-version retention of constitution, verifier and control bytes (L3).
4. Add `does_not_prove` to gate descriptors and receipts (L5).
5. Add a control-deletion test under D18 (H1).
6. Specify promotion of scope as a receipted, capability-neutral operation (H4).
7. Require evidence type and conditions on persisted memory entries (L7).

## 6 · Still unread

The Octopus kernel and tests (so every statement about *enforcement* above is about its documents, not
its code); the Prime Agent and Continual Harness papers; the second 41k characters of ScholarEvolve;
Harmony's results tables beyond G.1.
