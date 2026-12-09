# PR #17: feat(workorder): enforce research intake and share runtime tool-evidence contract

- Author: yokoszn
- State: closed (merged)
- Created: 2026-11-22T02:23:09Z
- Merged: 2026-11-22T23:47:46Z
- Closed: 2026-11-22T23:47:46Z
- URL: https://github.com/webfold-ai/telos/pull/17
- Head: yokoszn/security-research-contract @ e5a11c6388d175282684d855c329d143df3d3c59
- Base: main

## Body

## Implementation

Operately: integrate-security-and-FIETcr1LrbJOZQxdfetdCc. This PR now contains CODE, not only the initial spec. Head e5a11c6388d175282684d855c329d143df3d3c59.

Research outcome requires a versioned intake: eight owner-worded answer slots (no inferred catechism embedded), baseline, held-out partition, control, acceptance, positive caps, mandatory sources and existing WorkOrder revision hash. Existing context gate, worker scoring and independent completion verification reject invalid intake. Removing the intake cannot turn typed research into legacy work. Non-research JSON/hash shape stays unchanged when the intake is absent.

One shared bounded runtime tool observation schema validates sequence/identity/outcome/digest shape, computes coverage/triage, and projects successful tools for citation grounding. It does NOT authenticate collectors, grant authorization, execute repairs or replace telos policy.

## Paired code

https://github.com/webfold-ai/peregrine-agent/pull/24 emits the runtime packet, prevents failed/denied tool citations and fixes canonical Pi discovery/naming.

https://github.com/webfold-ai/peregrine-sre/pull/2 consumes this exact pinned contract in the local/sandbox result parser, recomputes coverage and demotes unsupported hypotheses.

## Verification

Rust regressions added for research admission/omission, source/goal drift, missing inputs/caps/schema, legacy serialization, malformed traces and false-success observations. rustfmt parsed/formatted new Rust modules/tests; whitespace checks pass. Rust compilation/tests and paired end-to-end gates are NOT YET RUN: replacement remote lane admission requested via Orca msg_aaa513638e14; old sole lane absent. No laptop Cargo build/model/service.

Paired agent evidence: 35 pure Bun tests pass; planted false-success mutation triggers intended failure; real installed Pi loader probe loads one factory/registers bind_task and rejects helper-as-root negative control. Repository-native loader/session tests still need missing native addon on the admitted build lane. Remote SRE dependency lock resolution succeeded; this is not compilation proof.

## Remaining

Full scan/remediation provenance and independent review, ADR detector/benchmark adapters, full iFixAi trajectory/authorization fixtures and research-to-paper claim gates remain unfinished. Exact prior paper-orchestration artifact remains unrecovered; supplied question wording is not fabricated. No claim that all four frameworks are fully integrated. Draft until review and real remote gates pass.

## Reviews (0)

## Review comments (0)

## Issue comments (0)
