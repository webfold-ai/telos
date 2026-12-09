# PR #25: feat(telos-hook): a commit records the session that produced it (gap 1 of the entireio map)

- Author: yokoszn
- State: closed (merged)
- Created: 2026-11-26T11:48:32Z
- Merged: 2026-11-26T13:08:20Z
- Closed: 2026-11-26T13:08:20Z
- URL: https://github.com/webfold-ai/telos/pull/25
- Head: yokoszn/telos-hook-session-trailer @ c4ca2d3a87a5b3c692d8c271a855ba6ed2b10cfe
- Base: main

## Body

The join Entire calls a **checkpoint**, and the one item from the entireio map (webfold-ai/caretaker#50, gap 1) that needs no account and no service.

**The gap, measured:** we capture sessions (pi transcripts, `telos-runtime`) and every commit passes `telos-gate`, but nothing ties a commit to the session that wrote it. **0 % of agent commits carry that reference today, by construction.** Target: 100 % in any repository with the hook installed.

```
Session-Id: 01a200e7-3eab-746e-b04f-021a4a432d23
Agent: pi
```

From `TELOS_SESSION_ID`, `PI_SESSION_ID`, `CLAUDE_SESSION_ID`, `CODEX_SESSION_ID` — first non-empty wins — installed as a repository's `.git/hooks/commit-msg`:

```sh
#!/bin/sh
exec telos-hook commit-msg "$1"
```

## Why a git hook and not a coding-agent extension

Git is the one seam every runtime shares, so **one hook covers Pi, Claude Code, Codex and a human at a terminal**. A Pi extension covers Pi; we would then need three of them, each with its own logic — which is exactly the law we just wrote into peregrine-agent's `AGENTS.md`: decisions in Rust, the binding as a subprocess, nothing decided in TypeScript.

## Properties that are deliberate

- **never fails a commit** — every error path exits 0 and prints to stderr. A hook that blocks a commit over missing telemetry is worse than the missing trailer.
- **idempotent** — a second run, or a message already naming the same session, is unchanged, so `--amend` cannot stack trailers. A *different* session **is** added alongside: that is a new fact, not a duplicate.
- **an empty session id is no trailer**, not `Session-Id: ` with nothing after it.
- **writes beside the file and renames**, so a failed write cannot truncate a commit message.
- **no dependencies at all** — std only, so it builds in seconds and is not hostage to `telos-policy`'s vendored deps (which is also how it was verified in a sparse checkout: standalone, same source, own `[workspace]`).

## Tests — 7, run on the box

no session ⇒ no trailer · each runtime named correctly · exactly one blank line before the trailer however many trailing newlines the message had · a second run changes nothing · a different session added alongside · an empty message left alone · the file round trip is idempotent.

**Negative control:** deleting the idempotence check fails `a_second_run_changes_nothing` and `the_file_round_trip_is_idempotent` — **5 passed, 2 failed** — verified by mutation, then reverted.

## Gate note

This checkout is sparse and excludes `telos-policy`, so `cargo metadata` cannot resolve the workspace here; the crate was therefore verified standalone with the same source. A full checkout runs `cargo test -p telos-hook` unchanged — the crate has no dependencies, so there is nothing for the workspace to contribute.

Next on the same seam: gap 3 of the map (an eval score per change as a typed `telos-receipt`, reusing the fork `benchmarks/forgemark_evidence.sh` already uses).

Refs: `caretaker-x-entireio-the-BhNS3POjQZeiyiXjCzTwcJ`, webfold-ai/caretaker#50

## Reviews (0)

## Review comments (0)

## Issue comments (0)
