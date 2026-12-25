---
description: Review a design, specification or plan with fresh-context "goldfish" reviewers that see only the draft and the source it references, then resolve their findings. Use when asked to review a design document, a PR plan or a spec against the live code, or to run a review loop. Never review in the same context.
license: Apache-2.0
metadata:
  upstream: https://github.com/google/elephant-goldfish-model
---

# Goldfish review

Design with an elephant, review with a goldfish. You (the agent holding the conversation) are the
elephant: you draft and you apply approved fixes. The reviewers are goldfish: each one is a new
subagent that has never seen this conversation. Absorbed from google/elephant-goldfish-model
(Apache-2.0); the Rust side is `crates/peregrine-goldfish`, the personas are `crates/peregrine-goldfish/prompts/`.

## Hard rule

If you cannot start a subagent with no conversation history, **stop and say so**. Reviewing in your own
context is not a goldfish review, and a record that claims it was is a false record.

## Steps

1. **Pick reviewers.** `peregrine-goldfish personas` lists them. Feature spec: `design_critic` and
   `structural`. Implementation plan: `implementation_readiness` and `codebase_details`. For a simple
   simplicity check add `zoom_out`.
2. **Build each reviewer's prompt with the tool, not by hand.**
   `peregrine-goldfish prompt <draft.md> --persona <name> --standard <standard>` assembles the persona, the
   standard, the draft and the source files the draft cites, and nothing else. `peregrine-goldfish context ...`
   prints the same inputs as a list so you can see exactly what the reviewer gets. Do not add the
   conversation, a summary of it, your own opinion of the draft, or an earlier review's findings.
3. **Spawn one fresh read-only subagent per reviewer** (tools: Read, Grep, Glob) with that prompt.
   A reviewer that times out, fails or returns nothing did not review: retry it once; if it fails
   again it is `not run`, and `not run` is never "no findings".
4. **Collect findings** with a severity (blocker, major, nit), an affected scope and a reason. Id them
   `<reviewer>-<round>-<n>`.
5. **Resolve in your own context.** Contest a finding or propose a fix; show the human the decisions;
   apply approved edits to the draft. A finding that is contested or accepted without a fix is
   *settled*; do not re-open it when a new reviewer raises it again. A finding raised again at the
   scope of a fix you applied means the fix failed or something regressed it: stop and ask.
6. **Next round with new reviewers.** A round is clean when there is no unsettled blocker or major
   and no reviewer is not-run. Two consecutive clean rounds converge. At most 5 rounds.
7. **Leave the record.** The loop driver in the crate emits `caretaker.review-loop/1`;
   `caretaker-gate review-loop <record>` (Peregrine/caretaker) fails a record that shows a reused reviewer, a
   transcript or unreferenced file as an input, a write-capable tool, or a clean round with a reviewer that
   never ran.

A review does not replace tests or human judgment.
