# PR #7: chore: remove the telos-workorder crate directory

- Author: yokoszn
- State: closed (merged)
- Created: 2026-10-04T14:35:17Z
- Merged: 2026-10-10T05:45:40Z
- Closed: 2026-10-10T05:45:40Z
- URL: https://github.com/webfold-ai/telos/pull/7
- Head: chore/remove-telos-workorder @ 3229e5ce159724d0757257f1769786e784cfc314
- Base: yokoszn/agent-observability-stack

## Body

## What

Follow-up to `1ccbe9a` ("drop unused telos-workorder workspace member"). That commit removed the member entry from the workspace but left the directory in the tree — 1209 lines that no longer build, because nothing compiles them any more.

```
telos-workorder/Cargo.toml    -17
telos-workorder/src/lib.rs    -1209
```

Pure deletion. No behaviour change.

## Nothing references it

The only hits for `telos-workorder` / `telos_workorder` anywhere in `~/projects` are in `attic/` and `.claude/worktrees/` — both dead trees. No live repo declares it as a path or git dependency.

## Verification

```
cargo check --workspace
→ EXIT=0, all 5 crates checked, with the directory absent
```

## Sequencing note

This is a strict follow-up and depends on nothing else. It is independent of the three other open telos PRs (`#4`, `#5`, `#6`) and can merge in any order — or last, since it is pure cleanup.

## Reviews (1)

### Review by chatgpt-codex-connector[bot] - COMMENTED - 2026-10-04T14:37:51Z

### 💡 Codex Review

Here are some automated review suggestions for this pull request.

**Reviewed commit:** `3229e5ce15`
    

<details> <summary>ℹ️ About Codex in GitHub</summary>
<br/>

[Your team has set up Codex to review pull requests in this repo](https://chatgpt.com/codex/cloud/settings/general). Reviews are triggered when you
- Open a pull request for review
- Mark a draft as ready
- Comment "@codex review".

If Codex has suggestions, it will comment; otherwise it will react with 👍.




Codex can also answer questions or update the PR. Try commenting "@codex address that feedback".
            
</details>

## Review comments (1)

### chatgpt-codex-connector[bot] on `telos-workorder/Cargo.toml:2` - 2026-10-04T14:37:52Z

**<sub><sub>![P1 Badge](https://img.shields.io/badge/P1-orange?style=flat)</sub></sub>  Keep the required work-order crate available**

Deleting this package removes the only implementation of the WorkOrder compiler, context-read gate, blocker classifier, and evidence ledger, even though the tracked harness still defines `telos-workorder` as part of the repository scaffold (`.harness/HARNESS.md:1`). A repo-wide search finds no `workfold` dependency or replacement for these APIs, so direct manifest/path consumers now fail rather than migrate to the promised canonical implementation; retain the crate until that replacement and migration are actually landed.

Useful? React with 👍 / 👎.

## Issue comments (0)
