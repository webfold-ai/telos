# PR #75: Report active task file declarations in plan selection

- Author: yokoszn
- State: closed
- Created: 2026-12-03T01:26:48Z
- Merged: -
- Closed: 2026-12-03T02:06:55Z
- URL: https://github.com/webfold-ai/telos/pull/75
- Head: hubert/plan-file-conflicts-146 @ e8e354d4061b30c23b69e74d3719bfed0236a0a3
- Base: hubert/plan-cli-scope-146

## Body

Adds advisory repository-relative file declarations to native plan tasks and reports the declared paths of other claimed or running tasks during plan selection. Task create and template import normalize the declaration list. Selection and projection use the same project journal lock and preserve selection replay.

File declarations leave workspace edit authorization with the existing leases. The native task record reads existing logs with no declarations.

Scoped formatting and diff checks passed. The real HTTP and MCP fixture is on the dependent managed API follow-up and awaits the existing operator. Orca item 146, source author Hubert, chat 86c147a3-4a75-4b18-96f0-549c2e4c44d5. Stacked on Telos #74.

## Reviews (0)

## Review comments (0)

## Issue comments (0)
