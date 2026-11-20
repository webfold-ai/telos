# I-W26 — Non-blocking streams (wave brief)

Status: filed, not dispatched. Parent: `docs/ROADMAP.md` W26. Normative language: RFC 2119/8174
(`docs/RFC-KEYWORDS.md`). Entry dependency: W02 (tools + spawn seam) and W04 (store, claims,
resume/fork).

## Goal

A child stream is dispatched through the single seam and never blocks the main loop: pure
`schedule_ready` with `StreamCaps`, accepted-then-settled cancel, coalesced notifications, the
`task_status`/`task_result`/`task_wait` harvest tools, and stream state that resume/fork
reconstruct.

## Entry condition (MUST be merged before T1)

- W02: the subagent spawn stub and the one pipeline (`telos-agent/src/tools/**`,
  `run_tool_once`), so `task_start` is a tool call through the same seam
  (`docs/waves/w02-tools-pipeline.md`).
- W04: append-only event log with write-ahead claims; streams are derived state reconstructed by
  resume/fork (`docs/waves/w04-store-resume-fork.md`; `docs/ARCHITECTURE.md` §11).
- `docs/ARCHITECTURE.md` §11 is the normative source; `docs/DIAGNOSTICS.md` §1 defines the
  `stream_dispatch`/`stream_state`/`stream_result`/`stream_cancel` events; design-synthesis §3
  fixes the shapes. `mono_us` comes from a read-only clock interface; while W24 is unmerged,
  tests MUST use a fake clock (precedent: W01 tested against a mock provider).

## Files owned

- `telos-agent/src/orchestrate/**` — `DispatchSpec`, `schedule_ready`/`admit_dispatch`,
  `StreamCaps`, cancel, `classify_notification`, harvest tools.
- The stream event kinds (`stream_dispatch`, `stream_state`, `stream_result`, `stream_cancel`)
  and their `parent`/`session`/`mono_us` fields, added in one declared serialization commit
  coordinated with W04's v1; additive event kinds only, never a rewrite of W04's payloads.
- `domains/tiny/**` — mocked-child fixtures.
- MUST NOT touch `intent-tui` (W03′), `telos-agent/src/tools/**` (W02),
  `telos-core/src/clock/**` (W24), or any normative doc.

## Tasks

- **I-W26-T1 — DispatchSpec + task_start.** `DispatchSpec { kind, prompt, model, tools, budget,
  expect_us, worktree }`; `task_start` is a tool call through the single seam and MUST return the
  dispatch receipt immediately; the main stream's step function MUST NOT await a child
  (`docs/ARCHITECTURE.md` §11). TDD: dispatch returns before the child finishes; receipt recorded.
  Control **C-O1** non-blocking dispatch ordering (design-synthesis §6).
- **I-W26-T2 — pure scheduler.** `schedule_ready(views, caps, now)` — priority
  `Main > steered > Subagent > Task > EvalTrial`; `StreamCaps { max_running = 4, max_queued = 16 }`;
  overflow MUST return a typed `QueueFull`; spawn MUST NOT be unbounded; depth cap 1
  (`docs/ARCHITECTURE.md` §11). TDD: ordering fixture, cap fixture. Control **C-O2** QueueFull at
  cap.
- **I-W26-T3 — accepted-then-settled cancel.** Cancellation is accepted-then-settled and the
  never-orphan tool pairing MUST hold across cancellation (`docs/ARCHITECTURE.md` §11). TDD:
  cancel mid-tool, cancel queued, exactly one result per `tool_use`. Control **C-O3** never-orphan
  under cancel.
- **I-W26-T4 — notification classification.** `classify_notification`: progress ⇒ `Silent`,
  done/fail ⇒ `Digest`, permission/budget decision ⇒ `Steer`, user/budget breach ⇒ `Interrupt`;
  digests coalesce to ≤1 per 60 s or step boundary, and 100 child events in 1 s ⇒ one digest
  (design-synthesis §3; `docs/DIAGNOSTICS.md` §1 `digest`). TDD: total table fixture; an unknown
  event MUST map to `Silent`/typed error, never panic. Control **C-O4** digest coalescing (100→1).
- **I-W26-T5 — harvest tools + one loop.** `task_status`, `task_result`, `task_wait(timeout)` —
  `task_wait` is the only blocking primitive, timeout-capped and interruptible; `TurnInput` stays
  the union `User | Steer | ChildEvent | ModelSwitch | Cancel | Scheduled`
  (`docs/ARCHITECTURE.md` §11). TDD: child result arrives as `TurnInput::ChildEvent` at a step
  boundary. Control **C-O5** one-loop structural gate: the main-stream step function contains no
  await on a child.
- **I-W26-T6 — stream lifecycle + resume.** Emit `stream_dispatch`/`stream_state`/`stream_result`/
  `stream_cancel` with `parent`+`session`; an in-flight stream at crash MUST become `Orphaned` and
  be requeued or explicitly dropped — exactly once (`docs/ARCHITECTURE.md` §11;
  `docs/study/comparison-protocol.md` §2.2). TDD: kill/resume fixture. Control **C-O6** kill-resume
  requeue exactly once.
- **I-W26-T7 — fork under children.** Streams are derived state; fork MUST reconstruct them and
  the canonical fold hash MUST stay exactly-once over the fork (`docs/ARCHITECTURE.md` §11;
  `docs/waves/w04-store-resume-fork.md`). TDD: fork while a child is running. Control **C-O7**
  fork-under-children fold hash.

## Falsifiable controls (one per task)

C-O1…C-O7 from `docs/study/design-synthesis-2026-09-25.md` §6: `C-O1` non-blocking dispatch
ordering, `C-O2` QueueFull at cap, `C-O3` never-orphan under cancel, `C-O4` digest coalescing
(100→1), `C-O5` one-loop structural gate, `C-O6` kill-resume requeue exactly once, `C-O7`
fork-under-children fold hash.

## Acceptance

- Exit (ROADMAP W26): a mocked 60 s child plus a live stream, with keystroke ack p95 < 200 ms.
- The never-block invariant holds: no `await` on a child in the main-stream step function;
  `task_wait` is the only blocking primitive.
- Every control above red-on-removal; `just controls` runs all of them.
- `cargo fmt` + `clippy -D warnings` + tests green; `python3 scripts/gates.py` green.

## Proof

`docs/PROOF.md` §2/§4 assigns **Aeneas (W26)** to `schedule_ready`, `admit_dispatch` and
`classify_notification` over integer priority/enums; each MUST ship a mutation control that
reddens the refinement (`docs/PROOF.md` §1). `classify_notification`'s unknown event MUST be
`Silent`/typed, never panic. The float-free fragment permits the refinement; if the proof repo
is not wired, the rows stay unhonoured and MUST NOT be described as proved.

## Out of scope

Clock triad, markers and task identity (W24); the `Started`/`Finished` pairing and split tagging
(W27); depth > 1 and worktree isolation (W06); TUI stream presentation (W29/W33); remote or
multi-host dispatch (YAGNI, `docs/ARCHITECTURE.md` §9).

## Carry-in obligation (W24)

At stream/session quiescence the loop MUST call `TaskTracker::finish()` so the last task of a
session closes (the W24 one-step close deferral). W26 wires this in
`orchestrate::engine::finish_task`; any future loop MUST preserve it.
