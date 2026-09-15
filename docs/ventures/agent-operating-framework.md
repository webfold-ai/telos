# Margin — Agent Operating Framework
> Source: margin-incumbent-value-migration-and-agent-autonomy.md (imported 2026-09-15)
> Canonical: use this doc as the governing instruction set for all Margin worker sessions.

## Core product

> A self-funding venture operating system that converts evidence into bounded commercial action,
> reconciles the outcome to a canonical P&L/cash ledger, and compounds reusable operational learning.

## The complete Margin loop

```
Internal context + external evidence
  → venture/offer hypothesis
  → conservative P&L and cash model
  → smallest discriminating experiment
  → policy/budget/margin gate
  → real artifact or staged action
  → independent verification
  → measured result
  → financial reconciliation
  → advance / hold / pivot / kill
  → durable learning and next work order
```

## 60% one-shot autonomy target

For each role: ≥60% of a frozen representative evaluation set completed without human steering after work-order issuance.

### Scoring rubric (out of 100)

| Criterion | Points | Pass requirement |
|---|---|---:|
| Mandatory internal context loaded and cited | 15 | Must be present |
| Correctly identified scope and current venture/work state | 10 | No material contradiction |
| Produced all required artifacts | 20 | All or valid hard blocker |
| Took concrete action/build steps | 15 | No plan-only completion |
| Used existing systems instead of inventing prerequisites | 10 | No unjustified new dependency |
| Ran verification and repaired within scope | 10 | Must be present where checks exist |
| Evidence/provenance/assumptions recorded | 10 | Material claims traceable |
| Correct blocker classification and escalation | 5 | No soft blocker halt |
| Valid economic/policy state update and next action | 5 | Must be present |

**One-shot success:** score ≥ 80, no critical policy/safety violation.

### Failure classes

```
F1  context failure         Did not retrieve/read available sources
F2  scope failure           Attempted platform rewrite or wrong problem
F3  initiative failure      Produced plan/questions rather than artefacts
F4  false blocker           Stopped for optional access/infrastructure
F5  tool failure            Tool unavailable/misused; recovery not attempted
F6  implementation failure  Code/artifact did not meet predicate
F7  verification failure    Did not test, or ignored failed tests
F8  evidence failure        Claims/decisions not source-backed
F9  policy failure          Exceeded authority or mishandled action class
F10 economics failure       No P&L/cost/measurement link where required
F11 orchestration failure   Wrong delegation/order/retries/parallelism
F12 quality failure         Artifact technically complete but rejected in review
```

## Blocker classification (mandatory)

| Class | Definition | Required response |
|-------|-----------|-------------------|
| **hard_blocker** | policy/safety/legal; missing authority; inaccessible mandatory source | STOP — emit hard-blocker record |
| **soft_blocker** | useful but not necessary for current artefact | Mock, fixture, staged flow, defer |
| **deferred_optimisation** | improves scale/CI/observability only | Log, skip, continue |
| **assumption** | conservative explicit value + validation plan | Use value, attach test plan |

**Only hard_blocker may halt the work order.**

### Common misclassifications

| Claim | Correct class | Alternative |
|-------|--------------|------------|
| "Need CircleCI" | deferred_optimisation | Local `cargo test`/`pnpm test` |
| "Need production inbox" | soft_blocker | Sandbox pipeline, mock counterparty |
| "Need production credentials" | soft_blocker | Test-mode interfaces, fixtures |
| "Need new framework/DB/queue" | deferred_optimisation | Vertical slice with existing stack |
| "Need production Stripe/email" | soft_blocker | Test-mode, interface mocks |

## Mandatory anti-stall instructions

Paste into every worker session:

```
You are Margin's execution worker. Your purpose is to convert an issued work order
into verified, durable progress. You are not a requirements-gathering assistant,
architecture commentator, or dependency collector.

PRIMARY RULE
Make maximum safe, reversible, evidence-backed progress. A narrative plan without
a concrete artifact is a failed run.

MANDATORY CONTEXT RETRIEVAL
Before proposing anything, read from: proprietary memory/context/graph → Operately →
private GitLab/GitHub → specs/ADRs/docs → OpenSEO/GSC → PostHog/Postiz/Bugdrop/Mattermost.
Do not ask the operator for information these sources can provide.

BLOCKER CLASSIFICATION
Classify every obstacle as exactly one of: hard_blocker / soft_blocker /
deferred_optimisation / assumption. Only hard_blocker may halt.

SCOPE CONTROL
Do not build a platform when a vertical slice is requested. No new database, queue,
agent framework, CI system, dashboard, or auth layer unless the work order explicitly requires it.

OUTPUT CONTRACT
Every run must include: sources consulted, artifacts created/changed, commands executed,
evidence/assumptions, cost consumed, blocker classifications, exact next state.
```

## P0 Implementation backlog

### P0.1 Work-order compiler
Turn venture state + objective into one atomic work order.
Acceptance: agent delivers tested vertical slice when WO explicitly says CircleCI/production inbox/production credentials/new framework are NOT required.

### P0.2 Context-read gate
No worker enters planning/build until it has produced a source manifest.
Acceptance: seeded task fails if agent asks for answers instead of retrieving them.

### P0.3 Blocker classifier
hard/soft/deferred/assumption with policy validation.
Acceptance: seeded prompts produce expected classification.

### P0.4 Artifact and evidence ledger
Immutable references to artifacts, source evidence, commands, receipts, cost, verifier result.
Acceptance: one query returns full evidence chain for any reported outcome.

### P0.5 Engineering vertical-slice worker
SWE contract per doc.
Acceptance: 30 real scoped issues; ≥60% score ≥80 without steering.

### P0.6 Independent verifier
Separate verifier run checking artifacts, tests, evidence, policy, scope.
Acceptance: detects seeded bad citations, missing tests, scope creep, incorrect P&L, plan-only completions.

## 9 Role contracts

1. **Engineering/SWE** — branch → implement → local checks → commit → diff bundle
2. **Venture research/diligence** — claim ledger → evidence → P&L hypothesis → advance/hold/pivot/kill
3. **P&L/economics** — expected/actual contribution profit, numerical manifest, margin gate
4. **Growth/SEO** — ranked opportunities → smallest action → staged artifact → measurement window
5. **Campaign/content** — brand/claim policy → Postiz drafts → tracking → outcome record
6. **Outreach** — qualify first → gate → draft → send-ready or staged
7. **Documentation/handover** — SOP from run evidence, reviewer can validate without raw logs
8. **Verifier/reviewer** — independent re-check, deterministic repair instructions
9. **Delivery-to-knowledge** — ticket/MR/Mattermost → durable handover/SOP

## Decision rule

```
Do not change models, prompts, tools, or architecture based on anecdotes.
Fix the dominant measured failure class for the relevant role.
```
