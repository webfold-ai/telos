# PR #68: Project plan graphs and adapt task subtrees

- Author: yokoszn
- State: closed
- Created: 2026-12-02T14:07:50Z
- Merged: -
- Closed: 2026-12-03T02:06:37Z
- URL: https://github.com/webfold-ai/telos/pull/68
- Head: hubert/plan-graph-queries-146 @ 8fb3dcb2675e14e553e15bc3e77b6599fa4e7dc2
- Base: hubert/plan-edits-146

## Body

Adds a scoped graph replay through read-only handles, longest required path, bottlenecks, what-unlocks, bounded ahead and virtual cancellation/insertion. The preview operates on the replayed projection and never opens a writer. Adds editor-scoped insert, split, pivot and replan, persisted as one graph frame per accepted adaptation. Superseded history stays in the graph. Required external edges remain explicit.

Formatting and diff checks passed. Native compilation is pending the isolated builder. Orca item 146, source author Hubert. Stacks on PR 67.

## Reviews (0)

## Review comments (0)

## Issue comments (0)
