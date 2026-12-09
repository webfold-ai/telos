# PR #79: feat(harness): the memory floor — a harness's own directory is not a store

- Author: yokoszn
- State: closed (merged)
- Created: 2026-12-04T04:52:17Z
- Merged: 2026-12-05T04:09:10Z
- Closed: 2026-12-05T04:09:10Z
- URL: https://github.com/webfold-ai/telos/pull/79
- Head: feature/session-io-floor @ d42cdb96608f177bcc9741b9b5edc3cb389fef73
- Base: main

## Body

feat(harness): the memory floor — a harness's own directory is not a store

Operately task: `import-every-harness-into-B9JSItwmdtquePPtTjNaiv`

The transcript floor (merged in #78) stopped an agent reading a transcript. The same problem exists one level down: every harness writes its own memory into its own scattered directory — Antigravity's "brain" (the markdown an agent wrote), the Gemini CLI history, OpenCode's storage and state — so the same knowledge ends up in several places, in several formats, with no single index over it.

Our store now owns it. `memoryfold.session_import` reads a harness's history once, normalises every harness into one shape, and writes it into the durable store ([webfold-ai/iotadb#125](https://github.com/webfold-ai/iotadb/pull/125)), where one index and one search serve all of them. `memoryfold.session_archive` then moves the scattered original into `<store>/archive/<harness>/<stamp>/` with a manifest — nothing is deleted, and the archive is still importable.

This is the enforcement side.

## What the floor refuses

A **write** into — and a **read** from — a harness's own memory directory:

```
echo notes > ~/.gemini/antigravity/brain/plan.md      -> refused
tee ~/.gemini/antigravity/brain/plan.md                -> refused
cp notes.md ~/.gemini/antigravity/brain/plan.md        -> refused
echo x >> ~/.gemini/antigravity-cli/history.jsonl      -> refused
echo x > ~/.local/share/opencode/storage/session/x.json -> refused
cat ~/.gemini/antigravity/brain/plan.md                -> refused
ls ~/.local/share/opencode/storage                     -> refused
```

The refusal names the route that works:

> import the harness's history with `memoryfold.session_import` (it normalises every harness into one shape and writes it into the durable store), then find it with `memoryfold.session_search` or `memoryfold.doc_search` and recall it with `memoryfold.memory_recall`; the session records are listed by `conduit.sessions_list`. A harness's own memory directory is not a store.

The scattered locations are refused even by **inert** commands (`ls`), because listing a memory directory is the same manual read the transcript floor refuses.

## What it does not refuse

A path that merely *looks* like a memory location is still ordinary work:

```
cat ./brain.md                        -> allowed
cat ~/projects/brainstorm/notes.md    -> allowed
echo hi > ./brain/notes.txt           -> allowed
```

The floor is about the real directory, not about the words.

## Tests

`cargo test -p telos-harness -p telos-hook` → **97 passed, 0 failed** (baseline after #78: 93 passed, 0 failed; +4 — a write into each scattered location, a read from each, the look-alike paths still passing, and the transcript floor still applying).

## Live

`telos-hook` is installed at `~/.local/bin/telos-hook` and wired into every agent on this host: Claude, Pi, Codex, Antigravity, CodeBuddy and Droid. **12/12 live checks pass** — every agent refuses a transcript read and a memory-directory write, and still allows ordinary work.

🤖 Generated with [Claude Code](https://claude.com/claude-code)

## Reviews (0)

## Review comments (0)

## Issue comments (0)
