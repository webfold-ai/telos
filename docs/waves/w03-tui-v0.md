# I-W03′ — TUI v0 (wave brief)

Status: filed, not dispatched. Parent: `docs/ROADMAP.md` W03 as amended by the W03′ row of
`docs/study/design-synthesis-2026-09-25.md` §0/§1. Normative language: RFC 2119/8174
(`docs/RFC-KEYWORDS.md`). Entry dependency: W01 frozen types (merged, `b382c90`), W23 keymap
law (closed).

## Goal

`intent tui` renders the Sovereign slice — transcript, folded reasoning chips, tool windows, a
single status line, and a pinned composer with `steer while running` vs queue — with keymap v0
and W24 timestamps/durations, under `docs/AESTHETIC.md` and only snapshot-tested.

## Entry condition (MUST be merged before T1)

- W01: frozen `Event`, `TurnInput`, transcript/`EventLog` shapes (`crates/intent-agent`), so the
  TUI is a pure projection of the event log (`docs/waves/w01-real-model-loop.md`).
- W23's normative keymap and `check-keymap.py` control (`docs/AESTHETIC.md`; `docs/ROADMAP.md`
  W23) — W03′ MUST NOT invent keys.
- W24's marker formatting is consumed through the frozen `timeview` interface (W24 may land
  concurrently); W03′ MUST NOT reimplement marker formatting or clock math.

## Files owned

- `crates/intent-tui/**` — ratatui shell, views, composer, keymap binding, snapshot tests.
- `domains/tiny/**` — TUI fixture transcripts.
- MUST NOT touch `intent-agent`, `intent-core` internals, `scripts/gates.py`, `docs/AESTHETIC.md`
  or any normative doc.

## Tasks

- **I-W03′-T1 — shell + transcript.** A ratatui shell that renders the transcript from the event
  log (`docs/ROADMAP.md` W03 "Ratatui shell in the aesthetic law: transcript"). TDD: render a
  recorded transcript fixture. Control `ctrl-w03-transcript-golden`: drop one transcript line →
  the snapshot reddens.
- **I-W03′-T2 — folded reasoning chips.** Reasoning MUST render as collapsed chips; expansion
  MUST be explicit and operator-initiated (`docs/ARCHITECTURE.md` §1.10 "reasoning is a fold, not
  a feed"). TDD: default-fold snapshot, explicit-expand snapshot. Control `ctrl-w03-unfold-all`
  (`docs/ROADMAP.md` W03): default-unfold mutation → the snapshot reddens.
- **I-W03′-T3 — tool windows.** One window per tool call with status/duration, sourced only from
  events. TDD: pending/ok/denied/error snapshots. Control `ctrl-w03-tool-window`: remove a tool
  window from the render tree → the snapshot reddens.
- **I-W03′-T4 — composer: steer vs queue.** A pinned composer accepts input while a turn runs;
  the keystroke either steers the running turn or queues a `TurnInput`, and MUST NOT block the
  loop (`docs/ROADMAP.md` W03; `docs/ARCHITECTURE.md` §11 `TurnInput` union). TDD: steer-while-
  running, queue-when-not-steerable. Control `ctrl-w03-queue-path`: remove the queue branch → the
  steer/queue test reddens.
- **I-W03′-T5 — keymap v0.** Bind W23's global/modal keymap; keys MUST be scoped to the focused
  cut-in with a visible focus owner (`docs/ROADMAP.md` W23; `docs/AESTHETIC.md`). TDD: every
  rendered action resolves to a keymap row. Control `ctrl-w03-keymap-row`: a bound key absent from
  the keymap → `check-keymap.py`-equivalent check reddens.
- **I-W03′-T6 — timestamps + durations.** Render W24 markers M1/M2 in the turn fence and winbar
  (`docs/ROADMAP.md` W03; `docs/study/design-synthesis-2026-09-25.md` §2). TDD: marker goldens at
  fixed `mono_us`. Control `ctrl-w03-marker-golden` (`docs/ROADMAP.md` W03): mutate the marker
  format → the golden reddens.
- **I-W03′-T7 — no rails / inspector / scenes / metric chips.** The default surface is transcript
  + composer + one status line; no persistent rail, inspector, scene or metric chip may render at
  v0 (`docs/ROADMAP.md` W03 "No rails, inspector, scenes or metric chips"; `docs/waves/w29-calm-surface.md`
  direction). TDD: default-state render tree contains no such panel. Control `ctrl-w03-no-rails`:
  render a persistent rail → the check reddens.

## Falsifiable controls (one per task)

`ctrl-w03-transcript-golden`, `ctrl-w03-unfold-all`, `ctrl-w03-tool-window`, `ctrl-w03-queue-path`,
`ctrl-w03-keymap-row`, `ctrl-w03-marker-golden`, `ctrl-w03-no-rails`.

## Acceptance

- Snapshot tests green at 80×24 and 120×40 (the W23 collapse ladder); marker goldens green.
- Every control above red-on-removal; `just controls` runs all of them.
- The TUI is display-only: it MUST NOT append events or enter the frozen prefix
  (`docs/ARCHITECTURE.md` §1.4, §10).
- `cargo fmt` + `clippy -D warnings` + tests green; `python3 scripts/gates.py` green.

## Proof

**Named trust (tests)** per `docs/PROOF.md` §2 (TUI row) and the `format_dur`, markers M1–M4 row
(`time`/`timeview`, golden snapshots). No Aeneas item is owed by W03′; TUI MUST NOT be described
as proved (`docs/PROOF.md` §3).

## Out of scope

Marker/clock internals (W24); rails, inspector, scenes, metric chips (W28/W29, deferred); tokens
and aesthetic implementation (W12); streaming execution or cancellation semantics (W26); economics
rail (W21); bevy3d (W13).
