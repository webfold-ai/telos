# PR #66: Recover plan leases and fence stale task attempts

- Author: yokoszn
- State: closed
- Created: 2026-12-02T13:55:23Z
- Merged: -
- Closed: 2026-12-03T02:06:33Z
- URL: https://github.com/webfold-ai/telos/pull/66
- Head: hubert/plan-maintenance-146 @ e435c5ad24fa0aca35a4d9f471ba927e944aaa4a
- Base: hubert/plan-lifecycle-146

## Body

Adds native heartbeat expiry, execution timeout, bounded retry with fixed, linear and exponential delay, and composite parent roll-up. The graph uses the same lock and iotaDB journal for maintenance and request processing. Lease receipts carry a generation, and replay reconstructs the original generation. Existing schema 1 and 2 journals are read on reopen. Legacy mutations without a generation are accepted on the first claim and refused after reassignment.

137 tests passed in isolated unit plan146-service-1796219661-2894091.service across Telos harness and hook with plan graph, native Worktrunk and AgentVFS history enabled.

Orca item 146. Source author and terminal handle Hubert 86c147a3-4a75-4b18-96f0-549c2e4c44d5. Stacks on PR 65.

## Reviews (0)

## Review comments (0)

## Issue comments (0)
