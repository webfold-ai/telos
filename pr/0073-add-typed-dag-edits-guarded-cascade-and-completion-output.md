# PR #73: Add typed DAG edits, guarded cascade and completion output

- Author: yokoszn
- State: closed
- Created: 2026-12-02T14:34:23Z
- Merged: -
- Closed: 2026-12-03T02:06:50Z
- URL: https://github.com/webfold-ai/telos/pull/73
- Head: hubert/plan-operators-146 @ 8537be26d5bbbda03f7c47d366339c14a71849f6
- Base: hubert/plan-yaml-146

## Body

Project DAG returns typed explicit edges. Direct edge changes and amendments preserve assigned tasks; cancellation walks downstream required edges and rejects the whole operation if it would cancel an assigned task. Completion records claimant result and existing artifact references in the same graph frame as the completed claim. Prior schema recovery remains supported. Formatting and diff checks passed; no executed gate on this head. Orca item 146, source author Hubert.

## Reviews (0)

## Review comments (0)

## Issue comments (0)
