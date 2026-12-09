# PR #39: read floor: secrets rule mechanical for Bash/Read/Grep (and Pi)

- Author: yokoszn
- State: closed (merged)
- Created: 2026-11-28T16:13:34Z
- Merged: 2026-11-28T17:05:26Z
- Closed: 2026-11-28T17:05:26Z
- URL: https://github.com/webfold-ai/telos/pull/39
- Head: yokoszn/task-a66816fcda2e-orca-31 @ 0ce6aad1ea7db498de6a0fb7ed0583cfadd4d4f5
- Base: main

## Body

Orca item 31 (from the item 25 security audit). **Terminal handle: Orca session `b8b5aedb-d4d1-403b-953f-78497d5215bf`, task `task_a66816fcda2e`** (Claude worker; not the Pi terminal term_83d42eb4 lane).

## What
The secrets floor was mechanical only for Edit/Write (`auth::floor_trip`). This adds `telos-harness::read_floor`, the one policy for `Bash`, `Read`, `Grep` (+ `Monitor`, `NotebookRead`) and the Pi `bash/read/grep`:
- `telos-hook gate` runs it **first**: before repo/task/read-only allowances, not behind `TELOS_HARNESS_GATE=off`, fail-closed on unparseable payloads/commands.
- `telos-hook harness check --runtime pi --tool T --input JSON` is the seam peregrine-governance already calls (default bin `intent`); set `TELOS_HARNESS_BIN=telos-hook`, no TS edit.
- `telos-hook version` (the live binary has none).

Additive: one new module + one `pub mod` line in telos-harness, bindings in `telos-hook/src/harness.rs`. No changes to existing policy, no other lane's files. Policy is Rust only (R16/R23). See `docs/READ-FLOOR.md` (policy, install, residuals).

## Evidence (real binary, same table, box-run)
`telos-hook/tests/read_floor_cases.rs`: 398 BLOCK (each with gate on and `TELOS_HARNESS_GATE=off`, must carry the `[secrets-floor]` tag), 97 ALLOW, 5 fail-closed; no output may contain a fixture sentinel.

| build | block | allow | fail-closed |
|---|---|---|---|
| head (this PR) | 398/398 | 97/97 | 5/5 |
| base (origin/main) | 0/398 | 97/97 | 0/5 |
| live `~/.local/bin/telos-hook` | 0/398 | 97/97 | 0/5 |

`cargo test -p telos-hook -p telos-harness` all green on the box.

## Not closed
Script files, interpreter-built strings, git history/unscoped `git diff`, non-hooked tools, TOCTOU, `grep -r` in a repo containing a secret; known false positives (`find -exec cat`, `ls | xargs wc`, `ssh -i`). Details in the doc.

## Install (not done here)
New binary side by side, `version` check, atomic swap; then add `Read|Grep|Glob|Monitor|NotebookRead` to the telos-hook PreToolUse matcher in `~/.claude/settings.json`. Pi: `TELOS_HARNESS_BIN=telos-hook` (note `policySeam` fails open if the binary is absent).

🤖 Generated with [Claude Code](https://claude.com/claude-code)

## Reviews (0)

## Review comments (0)

## Issue comments (0)
