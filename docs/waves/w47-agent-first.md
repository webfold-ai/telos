# W47 — Agent-first conversation: CLI + MCP session verbs

Owner direction 2026-10-04: initial users are other agents; a CLI/MCP-driven conversation with
intent takes priority over the human TUI. The MCP server today exposes
`intent_state`/`intent_return`/`intent_decide`/`intent_launch` (fleet-shaped) and the CLI offers
one-shot `intent agent -p`. Neither lets another agent **hold a conversation**: open a session,
send turns, read events incrementally, answer a guard, close.

Design law: the session store (W04) is the one record; the turn engine is the existing agent
loop; the operator channel (IL4/A1) is the one decision surface. No new runtime, no new record
format. Every verb is a thin shell over those.

## W47/T1 — `intent session` verbs (CLI)

Goal: `session open [--title T] [--agent ROLE] [--mode M] [--work DIR]` prints the session id;
`session send ID "text"` admits one turn and streams its events to stdout as JSONL until
settle; `session events ID [--after N]` prints events after index N (live-tail when the turn
runs); `session answer ID --call CALL_ID --allow [--window N] | --deny [REASON]` resolves a
suspended decision; `session status ID` prints state (idle/running/awaiting_approval) + model +
spend; `session close ID`. Exit codes: 0 settle complete; 3 turn refused; 4 awaiting approval
(when `--until settle` is not asked); 2 usage; 1 error. `--json` on every verb.

Files owned: a new `session_cmd.rs` in `crates/intent-cli/src/`, one arm in `crates/intent-cli/src/main.rs`.
Interface: reuse the W04 store + agent loop; the events contract is the existing `--events` JSONL.
TDD: unit tests in `session_cmd.rs` for arg parsing, exit codes, and the event cursor (`--after`).
Falsifiable control: cursor off-by-one — `--after N` returning event N again must redden a named test.
Out of scope: daemon hosting, multi-writer sessions, TUI.
Done: fmt + clippy -D warnings + tests + `intent check` green.

## W47/T2 — MCP conversation tools

Goal: `session_open`, `session_send`, `session_events`, `session_answer`, `session_status` in the
`intent-mcp` server: catalog rows + handlers over the same store as T1. `session_send` answers the
settled turn's summary + the event cursor; `session_events` is the incremental read (after-index);
`session_answer` takes the recorded `call_id` and cannot authorise another call. Bounded output
(≤ 64 KiB per call, stated), typed refusals for an unknown id/call.

Files owned: `telos-runtime/src/bin/intent-mcp/catalog.rs`, a new `session_tools.rs` beside it,
`.../main.rs` dispatch lines.
Control: a call-id mismatch is refused by name; a mutation binding to the wrong call reddens.
Depends on T1's store access (same crate layout; can land after or with it).

## W47/T3 — Headless approval suspension + timeout

Goal: a guarded turn in a headless session suspends (IL4/A1 `PendingRequest`), emits an
`awaiting_approval` event carrying request id + command + cwd + rule + scope, and `session
answer`/`session_answer` resolves it; a session-level `--answer-timeout` refuses by name
(`timeout`, never a silent grant); Esc/deny semantics unchanged. This is the decision endpoint,
CLI/MCP first; HTTP later (UI-DRIVE/T4).
Files owned: `session_cmd.rs`/`session_tools.rs` as above + `telos-agent/src/host/operator_channel.rs`
only if an accessor is missing (flag to the integrator instead if so).
Control: removing suspension (answering optimistically) reddens the awaiting test.

## W47/T4 — Acceptance: a second process drives a task end to end

Goal: an integration case where a driver process runs `session open` → `send "write hello to
/tmp/x via the shell tool"` (mock provider) → sees tool events → (armed guard) `answer --allow`
→ `status` idle → `close`, with the transcript archived; plus one MCP-driven twin case.
Files owned: a new test target under `crates/intent-cli/tests/` (name and manifest update at
dispatch).
Control: a wrong call id in `answer` reddens; the driver's success path proves the conversation.

## Budgets

Each task: ≤90 min, gates ≤540 s under `systemd-run --user --scope -p MemoryMax=3G
-p MemorySwapMax=0`. Wave budget: 4 tasks, ≤8 build lanes concurrent (AGENTS.md build bound).
