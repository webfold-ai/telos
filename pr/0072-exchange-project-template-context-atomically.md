# PR #72: Exchange project template context atomically

- Author: yokoszn
- State: closed
- Created: 2026-12-02T14:29:18Z
- Merged: -
- Closed: 2026-12-03T02:06:48Z
- URL: https://github.com/webfold-ai/telos/pull/72
- Head: hubert/plan-yaml-146 @ f245ce6a7a0765a87046e9b94c8c409918e642d8
- Base: hubert/plan-templates-146

## Body

Adds shared notes, tags, local context references and declarative task conditions to portable templates. One graph frame contains imported tasks and context. Migrates context writes onto the graph journal while replaying older context journals. Graph SSE can now report newly recorded context IDs. Executable hooks are rejected by the typed schema. Formatting and diff checks passed. This head has no runtime receipt yet. Orca item 146, source author Hubert.

## Reviews (0)

## Review comments (0)

## Issue comments (0)
