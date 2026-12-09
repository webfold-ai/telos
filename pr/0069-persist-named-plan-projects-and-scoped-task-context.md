# PR #69: Persist named plan projects and scoped task context

- Author: yokoszn
- State: closed
- Created: 2026-12-02T14:13:20Z
- Merged: -
- Closed: 2026-12-03T02:06:40Z
- URL: https://github.com/webfold-ai/telos/pull/69
- Head: hubert/plan-projects-146 @ 347bf5fc51194539d2b1120b091e252501cd0b0b
- Base: hubert/plan-graph-queries-146

## Body

Adds tenant-scoped project registry and per-project graph/context journals. Checks authenticated membership and active status under the registry lock before admitting project operations. Adds bounded list/overview and atomic task batches. Stores task notes, shared context, and artifact/result references. Context search and author/editor prune are project-local. Formats and diff checks passed. Native compilation pending isolated builder. Orca item 146, source author Hubert. Stacks on Telos PR 68.

## Reviews (0)

## Review comments (0)

## Issue comments (0)
