# PR #24: margin-planner: blank rollback / stop conditions are missing

- Author: yokoszn
- State: closed (merged)
- Created: 2026-11-26T03:56:42Z
- Merged: 2026-11-26T03:56:48Z
- Closed: 2026-11-26T03:56:48Z
- URL: https://github.com/webfold-ai/telos/pull/24
- Head: yokoszn/rollback-required @ 29f36994fddb479dbe1acbd3ab85ab215d86af17
- Base: main

## Body

Found by a probe of the servelet bot (#23): an empty rollback string was allowed. Planner now treats blank as missing. Negative control: reverting the trim turns the new test red.

🤖 Generated with [Claude Code](https://claude.com/claude-code)

## Reviews (0)

## Review comments (0)

## Issue comments (0)
