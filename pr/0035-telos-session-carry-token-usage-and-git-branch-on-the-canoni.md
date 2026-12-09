# PR #35: telos-session: carry token usage and git branch on the canonical record

- Author: yokoszn
- State: closed (merged)
- Created: 2026-11-27T09:09:27Z
- Merged: 2026-11-28T12:59:04Z
- Closed: 2026-11-28T12:59:04Z
- URL: https://github.com/webfold-ai/telos/pull/35
- Head: yokoszn/razorbill @ 72f4c626fcaf777bd6d3be021d2608a30f91326e
- Base: main

## Body

One additive meta record per model response (`usage`), Claude Code one-per-message-id last-wins, pi all-zero = none, branch from gitBranch. Exporters skip meta so round trips are unchanged. Needed by the conduit sessions slice (webfold-ai/conduit yokoszn/agent-source-control). 13 tests pass via box-run (3 new, SYNTHETIC fixtures). Validated against an independent jq sum on a real Claude Code session: exact on input/output/cache_read/cache_write.

🤖 Generated with [Claude Code](https://claude.com/claude-code)

## Reviews (0)

## Review comments (0)

## Issue comments (0)
