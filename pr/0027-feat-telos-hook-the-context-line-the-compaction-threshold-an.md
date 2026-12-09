# PR #27: feat(telos-hook): the context line, the compaction threshold and the rules — in Rust, not in pi's JavaScript

- Author: yokoszn
- State: closed (merged)
- Created: 2026-11-26T13:42:48Z
- Merged: 2026-11-27T02:28:15Z
- Closed: 2026-11-27T02:28:15Z
- URL: https://github.com/webfold-ai/telos/pull/27
- Head: yokoszn/telos-hook-session-trailer @ 7bb4116d3118b5c97fcc7b9a748734ec9a127414
- Base: main

## Body

Follow-up to the merged #25 (`telos-hook` + `commit-msg`). Three things that were still **logic in a coding agent's TypeScript** are now telos's, with the Pi extension reduced to collecting inputs and pasting back stdout.

## 1. The compaction threshold — a policy, not a leftover constant

```js
// pi, dist/core/compaction/compaction.js — what decided until now
shouldCompact(tokens, window, settings) = tokens > window - settings.reserveTokens   // 1,000,000 − 16,384
```

That is a compaction at **98.4 %**. Measured consequence: the session `2026-11-07T09-13-52` compacted 11 times, twice at 984,815 and 983,936 tokens, and an agent sitting at 983,092 of 1,000,000 said — **correctly** — *"context is essentially exhausted (~99 %), I have at most one or two tool calls"*.

`telos-hook compaction-due --tokens N --window M` replaces it: `COMPACT_AT_FRACTION = 0.70`, `MIN_HEADROOM_TOKENS = 32_000` (capped at half the window). 1,000,000 → **700,000**; 32,000 → 16,000; 8,000 → 4,000. A test pins the number it replaces (983,616) so nobody restores it unknowingly.

telos already owns the *machinery* — `telos-agent/src/prompt/compaction.rs`, 636 lines, cheapest-first ladder, circuit breaker, tamper-evident boundary chain. Its own doc says the one thing it leaves to the caller is the threshold; this is that input, in Rust.

## 2. The context line — the room, in the unit the model spends

```
CONTEXT (measured now): 120000 of 1000000 tokens used (12.0%). 880000 tokens of room left.
That is about 352 more tool calls at this session's own rate of 2500 tokens per call (48 calls so far).
Compaction is automatic: … the session CONTINUES … You cannot run out of context mid-task, and you are
never one or two calls from being cut off - so "the goal does not fit in this window" is not a true
statement about your situation. Do not shorten the work, cut scope, or report a conclusion you have not
measured in order to finish sooner; if the task needs more room, the session gets more room.
Compactions survived so far: 3 - each one is the session continuing, not ending.
```

A percentage is not enough — the agent has to see the room in tool calls, and hear that running out is not a state this session can reach.

## 3. The operating rules — the extension stops carrying prose

`telos-hook rules [--bound-task <id>]` renders the eight rules (1–6 operating, 7 LENGTH FOLLOWS THE WORK, 8 CONTEXT IS A NUMBER) and the BOUND TASK line. The extension now calls it, which removes the last ~45 lines of *logic* from that file; it keeps only input collection. Both the rules block and the context line come back empty if the binary is missing — **no TypeScript fallback**, by the law in peregrine-agent's `AGENTS.md`.

## Tests

**15 passing on the box** (7 `commit-msg`, 8 for the new verbs), including *"the threshold is a policy not a leftover constant"*, *"a small window keeps absolute headroom"*, *"pi's own rule would have compacted at 98.4 %"*, *"the context line says running out is impossible"*, and *"the rules carry the binding and both rule sets"*.

## What is left in pi, now measured

`ai-gateway` already has the provider dialects (`src/providers/{anthropic,openai,bedrock,vertexai,azure}/provider.rs`), streaming and tool calls (`src/models/{streaming,tool_calls}.rs`) and the model catalogue (`src/ai_models/{registry,instance}.rs`). telos has compaction, prompt assembly, policy, gates and receipts. **pi-only today: the tool executors, the TUI, and the session store.**

Refs: `caretaker-x-entireio-the-BhNS3POjQZeiyiXjCzTwcJ`

## Reviews (0)

## Review comments (0)

## Issue comments (0)
