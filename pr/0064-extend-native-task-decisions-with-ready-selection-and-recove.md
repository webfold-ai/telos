# PR #64: Extend native task decisions with ready selection and recoverable handoff

- Author: yokoszn
- State: closed (merged)
- Created: 2026-12-02T11:43:42Z
- Merged: 2026-12-02T12:44:21Z
- Closed: 2026-12-02T12:44:21Z
- URL: https://github.com/webfold-ai/telos/pull/64
- Head: hubert/plan-lifecycle-146 @ 4481a059a0776b652b283dd6adc8592c0c2bc721
- Base: hubert/plan-graph-146

## Body

Adds shared task decisions for the managed Peregrine service. Agent-facing routes belong to that service. The native graph handles filtered readiness, priority ordering, atomic claim/start, progress, heartbeat, pause, explicit retry, failure, cancellation and completion with a successor. Selection request IDs survive restart; an exact retry recovers the original selection. The writer lock covers eligibility, ownership and the Wirefold/iotaDB change. Existing schema 1 records reopen. Schema 2 fences older writers.

The locked telos-harness and telos-hook suites passed 132 tests on the isolated builder, including two independent processes competing and replaying completion and selection across processes. The existing CLI exercises the native contract. This change adds no external listener. The automatic PlanDB retry/timeout sweeper and broader comparison remain open.

Stacked on #63 to keep its initial graph changes independently reviewable. Orca item 146, existing source author Hubert chat 86c147a3, remote unit plan146-service-1796211178-2611202.service.

## Reviews (0)

## Review comments (0)

## Issue comments (0)
