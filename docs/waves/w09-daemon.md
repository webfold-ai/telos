# W09 — Daemon + scheduler

Status: filed, dispatchable. Parent: `docs/ROADMAP.md` W09. RFC 2119/8174 (`docs/RFC-KEYWORDS.md`).

## Goal

A long-lived per-host companion daemon whose scheduled jobs and external events enter the **same
loop** through the same dispatch seam as any other `TurnInput`; a restart MUST NOT lose a job, and
the scheduler MUST NOT become a second runtime.

## Entry

W26 (streams, durable inbox, accepted-then-settled cancel), W27 (loop visibility, task close),
W30 (layered config with provenance). Contract source: `docs/ARCHITECTURE.md` §3 (`ModeProfile`),
§4 (workspace vs companion), §10 (time), §11 (streams and orchestration).

## Files owned

A new `intent-runtime` crate (per `docs/ARCHITECTURE.md`: `ModeProfile`, companion daemon,
scheduler, workspace project glue), the workspace `Cargo.toml` member addition, an additive
`TurnInput::Scheduled` payload and its single loop arm, a `schedule` tool, a minimal
`intent daemon run|status|jobs` CLI, tests, and a new `w09-controls.py` under `scripts/`
(`just controls` wiring). `telos-core/src/memory/**` and the compaction/curation wiring
belong to W10 — do not touch them.

## Tasks

- **T1 `ModeProfile` as data.** `workspace | companion` selects toolset, approval mode, sandbox,
  context policy and surface; the loop MUST NOT branch on mode beyond the profile's data. Both
  modes write the same session records and use the same tool/permission pipeline.
- **T2 One loop, durable inbox.** The daemon resumes its session log on restart; scheduled ticks
  and external events become `TurnInput::Scheduled` (or `ChildEvent` for child completions)
  consumed at step boundaries; no second loop, thread or runtime exists (control: seed one
  ⇒ red).
- **T3 Scheduler.** A pure function of stream views and caps over the integer clock: priority
  `Main > steered > Subagent > Task > EvalTrial`; cron, heartbeat and one-shot jobs; overflow
  returns a typed `QueueFull`; jobs are persisted with identity; the `schedule` tool adds and
  removes jobs through the dispatch seam, and its calls are events.
- **T4 Wake-on-event.** A file change, child completion or inbox claim wakes the scheduler
  deterministically; sleeps are bounded waits (a named timeout), never busy polling.
- **T5 Restart safety.** Kill the daemon mid-job, restart: the job resumes or is explicitly
  re-queued with a recorded reason, **exactly once** from the log (never lost, never duplicated).
- **T6 CLI + calm.** `intent daemon run|status|jobs` minimal and scriptable; no persistent TUI
  chrome or panels (the calm surface is a summoned view only).

## Controls

Seeded red-on-removal fixtures: a second loop/thread in the runtime (red), a job lost across a
simulated restart (red), a double re-queue (red), priority inversion against the fixed order
(red), untyped overflow (red), and a busy-poll loop (red). Every control restores the tree in
`finally` and names its test.

## Acceptance

A scheduled job runs and its result is folded into the companion session log; a restart mid-job
resumes or re-queues exactly once; `cargo fmt/clippy/test --workspace`, `python3 scripts/gates.py`
and the W09 control script are green with every control red-on-removal.

## Proof

The scheduler's pure priority/partition function is a W26-registered Aeneas candidate; extend a
row only with a real extraction (W15b/W16 pattern). No claim without it.

## Out of scope

Channel adapters (deferred past M6), remote/multi-host daemons, a dashboard beyond the minimal
status surface, memory (W10).
