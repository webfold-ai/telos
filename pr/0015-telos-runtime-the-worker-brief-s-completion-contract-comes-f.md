# PR #15: telos-runtime: the worker brief's completion contract comes from the task's DoD

- Author: yokoszn
- State: closed (merged)
- Created: 2026-11-22T00:54:46Z
- Merged: 2026-11-22T23:47:16Z
- Closed: 2026-11-22T23:47:16Z
- URL: https://github.com/webfold-ai/telos/pull/15
- Head: yokoszn/worker-brief-dod-contract @ c8c9996cabbd7d552de5aaa505d55fe283e570a6
- Base: main

## Body

Operately task: `business-model-canvas-tas-FfFyvKKGVENfsHru1qTXRT`

`telos-runtime/src/orca.rs::worker_brief` is the canonical copy of the operating rules a launched worker is held to. The `intent` crate's pi adapter carries the same text, but per `MIGRATION.md` step (b) that adapter is orphaned and the runtime now lives here.

## What was wrong

> Done means worker_done carrying the PR or commit, test counts compared with a named baseline, an Operately comment with the same numbers, and a negative control. Blocked or finished: record it on the task and pull the next ready task in its space.

Two defects in one sentence:

**The completion contract was a fixed Rust checklist.** A worker on a docs task cannot honestly produce "test counts compared with a named baseline", so the only available output is filler — "clippy: N/A, stated rather than invented" — which reads like evidence and is not. That is why a correct agent ends up hedging: the brief asks for something the task cannot supply.

**"Pull the next ready task in its space" leaves no state for "finished, nothing changed".** A worker that has done its work has to invent motion, which in practice means re-running checks whose inputs have not changed and reporting the re-run as new information.

## What it says now

The task's own definition of done decides what a completion carries — a test count for code, a rendered artefact and its measured properties for a document, a number for a measurement — and `state: unchanged since <sha>` is a legal form: it cites the evidence already recorded instead of re-measuring. A blocked worker records the block and stops.

Same three subtractions as the pi adapter's copy, which is the gate that enforces it: [webfold-ai/peregrine-agent#22](https://github.com/webfold-ai/peregrine-agent/pull/22).

## Gates

| | baseline (base) | this branch |
|---|---|---|
| `cargo test -p telos-runtime --lib` | 42 passed, 0 failed | **43 passed, 0 failed** |
| `cargo test -p telos-runtime --test inbound_mcp` | 20 passed, 3 failed | 20 passed, 3 failed (unchanged) |

The three `inbound_mcp` failures are pre-existing and identical with and without this change: a pre-flight disk floor on the test host (`available_bytes = 10,639,015,936 B < 68,719,476,736 B`). Not this edit.

The new test `worker_brief_points_at_the_tasks_own_definition_of_done` is the negative control: it asserts the fixed checklist is gone, that `state: unchanged since` is present, and that the brief no longer tells a finished worker to pull another task. Reverting or loosening the rule makes it fail.

## Reviews (0)

## Review comments (0)

## Issue comments (0)
