# PR #67: Enforce typed plan dependencies and claim approvals

- Author: yokoszn
- State: closed
- Created: 2026-12-02T14:02:12Z
- Merged: -
- Closed: 2026-12-03T02:06:35Z
- URL: https://github.com/webfold-ai/telos/pull/67
- Head: hubert/plan-edits-146 @ 181cf75c7b1ce6341da550f90d64ffbe85369ef3
- Base: hubert/plan-maintenance-146

## Body

Adds operator-scoped task edits and approvals for a current claim generation. Blocks and feeds_into enforce completion, and suggests is advisory. Inherited dependency cycles and edits affecting assigned work are rejected. Completion and composite roll-up use the same approval requirement. The older pinned upstream permits completion with only the approval flag recorded.

Includes a schema 2 failed-task fixture that omits recovery fields and exercises explicit retry after maintenance. Runtime gate pending isolated builder access. Rust formatting and diff checks completed.

Orca item 146. Source author Hubert, direct engineering. Stacks on Telos PR 66.

## Reviews (0)

## Review comments (0)

## Issue comments (0)
