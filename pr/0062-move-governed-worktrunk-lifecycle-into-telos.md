# PR #62: Move governed Worktrunk lifecycle into Telos

- Author: yokoszn
- State: closed (merged)
- Created: 2026-12-02T10:25:25Z
- Merged: 2026-12-02T11:26:41Z
- Closed: 2026-12-02T11:26:42Z
- URL: https://github.com/webfold-ai/telos/pull/62
- Head: hubert/worktree-service-139 @ 8f9a697db149683a654f0c4a5da75832be684b98
- Base: main

## Body

Telos now owns the worktree lifecycle that Conduit previously implemented in its sessions service. The optional worktrunk-backend feature imports the Worktrunk library at fc86fa87 with its CLI features disabled. It uses native repository and configuration APIs to find the source and destination, checks the host-bound Telos task and configured filesystem roots, and invokes the existing wt executable for checkout, merge and removal. Callers keep the existing JSON list response.

An isolated, unprivileged fixture used the real pinned wt binary and a temporary Git repository. It created a branch, committed a file, merged it into main, and removed a separate checkout. Missing task harness and out-of-root destinations were refused. The locked telos-harness and telos-hook run passed 111 tests. The binary still executes the lifecycle operations. Separate revision indexes, shared-file conflict review and SaaS authorization remain open.

Hubert, Orca item 139, direct coordinator implementation. Operately task item-139-telos-native-and-HXFpvbmqVZEuoqUEdBe0fT.

## Reviews (0)

## Review comments (0)

## Issue comments (0)
