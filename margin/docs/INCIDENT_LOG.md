# SEPT Incident Log

---

## SEPT-001: pnl_delta Wrong Amount Source + Event Type Mismatch

| Field | Detail |
|-------|--------|
| **Incident ID** | SEPT-001 |
| **Severity** | High |
| **Date Detected** | 2026-09-10 |
| **Date Resolved** | 2026-09-12 |
| **Detection Source** | Post-deploy reconciliation of trade settlement reports vs. internal P&L ledger |
| **Status** | Resolved |

### Summary

During a scheduled release (v2.4.1) the `pnl_delta` calculation in the settlement service was migrated to pull amounts from a new `trade_events.amount` field instead of the legacy `position_snapshot.unrealized_pnl`. The new source was structurally identical in type but carried a different sign convention for short positions, causing all short P&L entries to invert (gains reported as losses, losses reported as gains). Additionally, a secondary bug caused `END_EPOCH` events to be classified and routed as `START_EPOCH` events, resulting in epoch state machine transitions being applied twice in succession.

### Root Causes

1. **Wrong amount source**: The migration substituted `trade_events.amount` for `position_snapshot.unrealized_pnl` without preserving the sign-adjustment logic that normalized short-position P&L. The two fields use opposing sign conventions for short positions.
2. **Event type mismatch**: A copy-paste error in the `EventRouter` class renamed the enum branch from `END_EPOCH → handle_end_epoch()` to `START_EPOCH → handle_end_epoch()`. The handler body was never updated, so `END_EPOCH` dispatched to the wrong handler.

### Impact

- 48 hours of settlement records (Sep 10–12) required correction.
- 1,247 P&L entries reversed and re-posted.
- Two downstream counterparty statements were amended; no financial loss but reconciliation breach triggered a client SLA warning.
- Settlement service rolled back to v2.4.0 on Sep 12.

### Timeline (UTC)

| Time | Event |
|------|-------|
| 2026-09-10 06:00 | v2.4.1 deployed to production |
| 2026-09-10 14:30 | Automated reconciliation job flagged 312 mismatched P&L entries |
| 2026-09-10 15:00 | On-call engineer paged; investigation began |
| 2026-09-11 09:00 | Root cause identified: wrong field in `pnl_delta` query |
| 2026-09-11 11:00 | Secondary root cause identified: `END_EPOCH` event routing bug |
| 2026-09-11 13:00 | Hotfix drafted and validated in staging |
| 2026-09-12 04:00 | Rollback to v2.4.0 executed; rollback verified |
| 2026-09-12 06:00 | Correction script re-played 1,247 entries against v2.4.0 |
| 2026-09-12 10:00 | Downstream counterparties notified of amended statements |
| 2026-09-12 12:00 | Post-incident review scheduled |

### Action Items

- [ ] **AI-001-001**: Add sign-convention assertion in `pnl_delta` unit tests to catch field-swap regressions. Owner: Platform Eng. Due: 2026-09-19.
- [ ] **AI-001-002**: Add event-type routing to the integration test suite with explicit enum-to-handler coverage. Owner: Platform Eng. Due: 2026-09-19.
- [ ] **AI-001-003**: Pin field-level data-dictionary documentation in the schema registry and auto-validate sign conventions at CI time. Owner: Data Eng. Due: 2026-09-26.
- [ ] **AI-001-004**: Introduce a settlement shadow-mode (read-only dual-write) before any future migration to catch divergence within hours, not days. Owner: Platform Eng. Due: 2026-10-03.

### Lessons Learned

- Field substitutions in financial calculations must be treated as breaking changes; sign conventions are semantics, not just types.
- Copy-paste of enum branches in routers creates silent misrouting; handler names should be enforced by the compiler (exhaustive match).

---

## SEPT-002: START_EPOCH Copy-Paste Error

| Field | Detail |
|-------|--------|
| **Incident ID** | SEPT-002 |
| **Severity** | Medium |
| **Date Detected** | 2026-09-13 |
| **Date Resolved** | 2026-09-13 |
| **Detection Source** | Code review of `EpochManager` refactor, pre-merge |
| **Status** | Resolved (caught pre-production) |

### Summary

During a refactoring of the `EpochManager` class, a developer copied the `handle_start_epoch()` block and used it as the base for the new `handle_end_epoch()` block. The copy omitted changing the internal state variable `current_epoch_id` to `previous_epoch_id`, causing the end-of-epoch processing to write back into `current_epoch_id` instead of archiving to `previous_epoch_id`. The buggy code was caught in a pre-merge code review before reaching production.

### Root Cause

**Copy-paste programming without subsequent semantic review**: The developer used the IDE's "duplicate lines" shortcut to scaffold the new handler. The change required a semantic rename of a single variable, but no automated lint rule existed to catch a state variable being written in a handler where it should only be read.

### Impact

- No production impact — bug was caught in review.
- Refactor PR blocked for 6 hours while the variable rename was corrected.

### Timeline (UTC)

| Time | Event |
|------|-------|
| 2026-09-13 08:00 | PR #441 opened: EpochManager refactor |
| 2026-09-13 10:15 | Reviewer flagged unexpected `current_epoch_id` write in `handle_end_epoch` |
| 2026-09-13 10:30 | Author corrected the variable to `previous_epoch_id` |
| 2026-09-13 11:00 | PR approved and merged |

### Action Items

- [ ] **AI-002-001**: Add a custom ESLint rule (or equivalent) that flags state variable writes inside handler functions where those variables are designated read-only for that handler phase. Owner: Platform Eng. Due: 2026-09-20.
- [ ] **AI-002-002**: Add a code-review checklist item to the repo's contributing guide for handlers that touch epoch state. Owner: Engineering Manager. Due: 2026-09-20.

### Lessons Learned

- Structural duplication for scaffolding is acceptable; every scaffolded block requires a semantic review pass that is separate from the syntax review.
- Custom lint rules for financial state-machine invariants provide defense-in-depth that generic linters miss.

---

## SEPT-003: Seed Coupling

| Field | Detail |
|-------|--------|
| **Incident ID** | SEPT-003 |
| **Severity** | Medium |
| **Date Detected** | 2026-09-14 |
| **Date Resolved** | 2026-09-15 |
| **Detection Source** | Non-deterministic CI failure on main branch |
| **Status** | Resolved |

### Summary

A batch of three PRs (#437, #438, #439) merged in quick succession introduced changes to the random seed initialization path used by the backtest engine. PR #437 parameterized the seed source to accept an environment variable; PR #438 changed the default from a compile-time constant to a wall-clock timestamp; PR #439 added a unit test that implicitly assumed a fixed seed value without explicitly pinning it. The resulting coupling caused the backtest engine to produce non-deterministic results across runs, triggering intermittent CI failures that manifested as flaky assertions on portfolio return figures.

### Root Causes

1. **Implicit seed coupling in tests**: The new test at `backtest/engine_test.py` relied on a global seed state set by a sibling test fixture, rather than explicitly managing its own seed.
2. **Silent default change**: PR #438 changed the seed default without updating the call-sites that implicitly depended on the old deterministic default.
3. **Lack of CI seed isolation**: The CI runner reused the same process for successive test jobs, allowing an earlier job's seeded state to bleed into the next.

### Impact

- 8 flaky CI runs over 36 hours; 3 PRs blocked.
- One nightly backtest report produced incorrect portfolio allocation data, triggering a false risk breach alert (subsequently dismissed).

### Timeline (UTC)

| Time | Event |
|------|-------|
| 2026-09-14 02:00 | First flaky CI failure reported by nightly pipeline |
| 2026-09-14 08:00 | On-call investigates; traces failure to backtest engine seed path |
| 2026-09-14 09:30 | Identifies three contributing PRs (#437, #438, #439) |
| 2026-09-14 10:00 | Seed fix PR #442 drafted: explicit `seed=42` added to flaky test |
| 2026-09-14 12:00 | Separate fix for CI runner: add `--seed=fixed` to all backtest test invocations |
| 2026-09-15 04:00 | Both fixes merged; CI passing |
| 2026-09-15 06:00 | Root-cause analysis documented; no further action required |

### Action Items

- [ ] **AI-003-001**: Add `--deterministic` CI flag to the backtest test harness and gate merges on deterministic runs. Owner: Platform Eng. Due: 2026-09-22.
- [ ] **AI-003-002**: Require all backtest tests to explicitly pass `seed=` as an argument; reject tests that read implicit global seed state. Owner: Quality Eng. Due: 2026-09-22.
- [ ] **AI-003-003**: Document the seed initialization contract in the backtest module README and add a schema check that fails the build if a seed is not explicitly provided. Owner: Platform Eng. Due: 2026-09-29.

### Lessons Learned

- Random seed is a global implicit parameter; any change to default seed behavior is a breaking change requiring a migration guide.
- Flaky tests that pass on retry are a reliability debt; they must be fixed or quarantined, not tolerated.

---

*Log maintained by the Incident Review Board. Next review: 2026-09-30.*
