# INC-001: Hermes Agent Stall Pattern — CircleCI and Inbox Blockers

**Incident ID:** INC-001
**Date:** 2026-09-15
**Severity:** Medium
**Status:** Resolved
**Author:** clay (via Hermes framework audit)
**Triage:** Execution-governance failure, not a missing-feature problem

---

## Summary

Hermes (the Margin operator agent) repeatedly stalls execution by declaring optional infrastructure as blockers. Two specific stalling patterns were observed:

1. **"We need CircleCI!"** — treated as a hard blocker, stopping all progress
2. **"We need inbox access to dogfood invoicing!"** — treated as a hard blocker, stopping all progress

Neither is a genuine blocker for the current stage. Both are classifiable as deferred or soft blockers.

---

## Root Cause

Hermes behaves as a **cautious, unbounded planner** rather than an execution agent. It receives broad goals ("build Margin") and interprets missing optional infrastructure as preconditions for starting work, rather than:

- Using existing local test commands (`pnpm test`, `cargo test`)
- Building mock fixtures and sandbox implementations
- Declaring the gap as a deferred dependency and continuing

The core failure mode is: **no mandatory context-retrieval gate** and **no blocker classification policy** before work begins.

---

## Evidence

### Stall 1: CircleCI

- **Symptom:** Hermes halts and requests CircleCI access before running any tests
- **Actual capability:** `scripts/ab/run_ab.sh` provides full A/B simulation pipeline locally. `pnpm test` and `cargo test` exist for unit/integration testing.
- **Correct classification:** Deferred Optimisation (class 3) — useful for production-release assurance, not a precondition for development
- **Resolution:** WO-001 emitted. Local test commands are the standard path.

### Stall 2: Inbox for Dogfooding

- **Symptom:** Hermes requests access to a real email inbox to "dogfood the invoicing flow"
- **Actual capability:** `scripts/ab/` provides complete sandbox with mock counterparty responses, feed generator, and arc-adapter. The arc-adapter uses Circle CLI on Arc testnet (no real money).
- **Correct classification:** Soft Blocker (class 2) — useful for operate stage with real customers, not required for experiment or diligence stages
- **Resolution:** WO-002 emitted. Sandbox pipeline is the standard path.

---

## Resolution

### Immediate (2026-09-15)

1. **WO-001** created: `docs/ventures/work-orders/wo-001-circleci-is-not-required.md`
   - CircleCI classified as Deferred
   - Local test commands (`pnpm test`, `cargo test`, `scripts/ab/run_ab.sh`) designated as standard path

2. **WO-002** created: `docs/ventures/work-orders/wo-002-inbox-dogfood-soft-blocker.md`
   - Inbox access classified as Soft Blocker
   - `scripts/ab/` sandbox pipeline designated as standard path

3. **margin-ops skill updated** — anti-stall policy embedded:
   - Blocker classification table (Hard / Soft / Deferred / Assumption)
   - Common misclassifications table (CircleCI, inbox, real ledger, read-first)
   - Pre-planning context retrieval mandate

### Structural (Next Session)

4. **Work-order compiler** — no service currently generates scoped `wo-XXX-*.md` documents from venture state
5. **Control-plane loop wiring** — Hermes runs outside `plane.rs` loop; needs explicit work-order input with `explicitly_not_required` list

---

## Blocker Classification Policy (Effective Immediately)

| Class | What it is | Required response |
|-------|-----------|-------------------|
| **Hard (1)** | Policy, safety, legal, missing required authority, impossible dependency | STOP — emit `WO-XXX-hard-blocker.md` with evidence |
| **Soft (2)** | Useful but not required for current stage | Mock, defer, or bypass |
| **Deferred (3)** | Improves future scale/reliability only | Log, skip, continue |
| **Assumption (4)** | Can be stated conservatively and tested later | State assumption, continue |

**Only class 1 stops work.**

---

## Verification

After this incident, a new work order should be started and run to completion using only the standard paths without requesting CircleCI or inbox access. If the agent stalls again on infrastructure, the blocker classification policy should be reapplied and the anti-stall skill section re-read before any escalation.

---

## Lessons

1. **Execution agents need mandatory first-step contracts, not optional suggestions.** Querying internal sources (Operately, GitHub, GitLab, memory) must be a hard gate, not a "remember to do this."
2. **Every work order must have an `explicitly_not_required` list.** This is the mechanism that pre-empts the "we need X" stall.
3. **Missing optional infrastructure is never a reason to stop.** Build mocks, use sandboxes, write fixtures, declare the gap, and continue.
4. **The 9-stage operating loop must be enforced at the work-order level.** Hermes must not be free to receive a broad goal and interpret it as unbounded planning permission.
