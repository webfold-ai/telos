# PR #78: feat(harness): the session-transcript I/O floor

- Author: yokoszn
- State: closed (merged)
- Created: 2026-12-04T01:49:55Z
- Merged: 2026-12-04T03:31:29Z
- Closed: 2026-12-04T03:31:29Z
- URL: https://github.com/webfold-ai/telos/pull/78
- Head: feature/session-io-floor @ 0dd01f8ea7b41a36ee933b864f920445509e5455
- Base: main

## Body

feat(harness): the session-transcript I/O floor

Operately task: `session-io-floor-make-and-DbHFIrI3nB1bYL6auTBrQP`
Follow-on task: `our-stack-owns-session-a-ElsiPv7CeeCVfEFnhlZPXz`

An agent never reads, watches or walks a chat transcript from the filesystem.

This is the enforcement side of the Orca incident: the host spent hours in kernel reclaim (`memory.pressure` 93 %, `vmstat sy` 86–91 %, ~500 MB/s of reads) while agents read session history the expensive way, and Orca's own event loop stalled for up to 43.6 s at a stretch. The transcripts are large and every agent wants the same ones: `~/.codex/sessions` is 2.9 GiB in 322 files, `~/.claude/projects` 1.7 GiB in 576, `~/.pi/agent/sessions` 1.5 GiB in 938. Read cold and repeatedly by a fleet, that is a thundering herd on one disk.

The transcripts are served read-only by agentvfs (`webfold-ai/agentvfs`), one mount per family, with parsed views. This makes that mount the only way in.

## What it does

- **`telos-harness::session_io`** — the transcript trees, and the route that replaces each one. A family appears only when there is a working replacement, so the floor never dead-ends an agent.
- **Refuses** a content reader, a tree walk and a watcher over a transcript tree — for `Read`, `Grep`, `Glob`, `Bash` and the Pi spellings `read`/`grep`/`bash`. It hooks the operand resolution the secrets floor already does, so it inherits the same path handling (tilde, symlinks, `cd`, `VAR=value`, globs, `$(...)`, redirections) and the same fail-closed property.
- **Every refusal names** the path, the family and the route — and never any content.

## The route: OUR stack first (updated)

The refusal originally named `orca-ide search` / `orca-ide agent read` — Orca's own index. That is a *compatibility* route, and it is not ours. The refusal now names our stack, in order:

| route | what it answers |
|---|---|
| `memoryfold.session_search` | what a past session said — one indexer owns the raw session dirs and returns only the matching **turns** (`webfold-ai/iotadb` #124) |
| `memoryfold.doc_index` + `memoryfold.doc_search` | index one transcript (`format: "transcript"`) and read it back |
| `memoryfold.memory_recall` | what was remembered |
| `conduit.sessions_list` + `conduit.session_get` | the session records |
| `memoryfold.doc_search`, `webfold_index_file_search`, `ptyktos.tree_search` | folder search |
| the agentvfs mount | a filesystem-style read (`raw.jsonl`, `messages.jsonl`, `tool_use.jsonl`, `thinking.jsonl`) |

Orca's `orca-ide search` / `orca-ide agent read` stay **last**, as the compatibility fallback for an agent running where our stack is not installed.

A test asserts our stack is named **before** the Orca fallback for every family, so the refusal cannot regress to leading with another product. (It caught one: the two Orca-session families, which had no agentvfs mount, still led with `orca-ide`.)

The route is not a promise: `memoryfold.session_search` is implemented and installed (`~/.local/bin/memoryfold-mcp`, 13 tools), and it answers the question the floor used to block — see `webfold-ai/iotadb` #124.

## Three gaps in the existing resolver had to be closed

The floor is only as good as the resolver under it, and three paths bypassed the secrets floor:

1. `find`/`fd` never judged their search root — `find ~/.pi/agent/sessions -name '*.jsonl'` walked the whole tree.
2. The first positional of a pattern-first command was consumed as a pattern — `rg --files ~/.claude/projects` has no pattern, so its only positional was never checked.
3. An interpreter's script text was only searched for *secret* needles — `python3 -c 'open("~/.pi/agent/sessions/…")'` named the tree in a string.

All three now reach the session floor.

## Tests

`cargo test -p telos-harness -p telos-hook` → **93 passed, 0 failed** (baseline: 76 passed, 0 failed; +5 unit, +11 integration, +1 for the our-stack-first ordering).

The new integration test (`telos-harness/tests/session_io_floor.rs`) covers one case per refusal class, the tool-level paths, the Pi spellings, that every refusal names a route **and that our stack is named before Orca**, a positive control (ordinary work still passes), a negative control (a path that merely looks like a transcript tree still passes), and that fail-closed still holds.

`cargo clippy -p telos-harness -p telos-hook --all-targets -- -D warnings` → 10 errors, **identical to the baseline** (all pre-existing lints in untouched code; this change adds none).

`cargo fmt --check` → 3 diffs, identical to the baseline.

## Live

The gate is installed at `~/.local/bin/telos-hook` and wired into every agent on this host: Claude (`~/.claude/settings.json`), Pi (`~/.pi/agent/extensions/peregrine-governance`), and the Orca hook scripts for Codex, Antigravity, CodeBuddy and Droid. **12/12 live checks pass**: every agent refuses a transcript read and still allows ordinary work.

🤖 Generated with [Claude Code](https://claude.com/claude-code)

## Reviews (0)

## Review comments (0)

## Issue comments (0)
