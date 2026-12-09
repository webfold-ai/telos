# PR #63: Enforce inherited blockers when claiming nested plan tasks

- Author: yokoszn
- State: closed (merged)
- Created: 2026-12-02T10:57:50Z
- Merged: 2026-12-02T12:44:13Z
- Closed: 2026-12-02T12:44:13Z
- URL: https://github.com/webfold-ai/telos/pull/63
- Head: hubert/plan-graph-146 @ c6e68a6834177af1983fe5531c369bf66bf1d6a2
- Base: main

## Body

The Telos workspace CLI now creates tasks, decomposes them into nested children, reports effective readiness, and claims or completes work. A claim checks the task's blockers and each ancestor's blockers while holding the existing scope writer lock through assignment and iotaDB fsync. A batch of children is either accepted together or rejected. A retry by the winning actor returns its existing assignment.

The optional plan-graph feature uses the existing Apeiron table pin for the graph index, Wirefold typed MessagePack records and the native iotaDB log. The separate versioned stream preserves compatibility with workspace editors. The authenticated iotaDB planner continues to own plan specs, input hashes, approvals and runs.

## Verification

The locked telos-harness and telos-hook suite passed 129 tests on the isolated builder. Two new tests drive the normal telos-workspace binary in separate processes. A leaf had three, then two, then one unfinished blocker across three levels of nesting. Each early claim was refused. After release, agent two won, agent one was refused, and a fresh process reopened agent two as owner. A competing completion and cross-tenant lookup were refused. Cyclic and missing dependencies left no partial children. Forward sibling references and decomposition retries succeeded.

The pinned upstream reference accepted a grandchild of a still-blocked parent after two public decompositions. Telos implements the owner's stricter inherited-blocker rule. This commit covers local CLI and Rust callers. Managed HTTP and MCP acceptance remain with item 146.

Orca item 146. Author is the existing Hubert coordinator in chat 86c147a3. Based on Telos main abcefff. The validation cgroup was telos146-plan-1796208873-2537862.service on the isolated SSH build host.

## Reviews (0)

## Review comments (0)

## Issue comments (0)
