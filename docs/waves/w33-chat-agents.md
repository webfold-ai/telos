# W33 — Chat + agent browser

Status: filed, **blocked on W09** (the companion session Chat attaches to); the agent browser
itself builds on W26 (merged). Design: `design/documents-design.md` §9 is the authoritative
sketch; this brief is the contract. Parent: `docs/ROADMAP.md` W33. RFC 2119/8174
(`docs/RFC-KEYWORDS.md`). No mock is produced this pass.

## Goal

A summoned general-chat surface attached to a companion session — the same loop, the same
dispatch seam, no second runtime — and a summoned agent/session browser whose every displayed row
is a pure derivation of the event log.

## Entry

W26 merged (streams, digests, cancel), W03′ shell, and W09 (companion daemon) for Chat. Dispatch
only when W09 lands so the Chat surface and the browser share one consistent session model.

## Files owned

A new `chat/**` and `agents/**` module under `crates/intent-tui/src/`, additive CLI/plate wiring,
tests, a new `w33-controls.py` under `scripts/`, `design/keymap.md` + pins if a key is added.

## Tasks

- **T1 Chat plate.** `:chat` reuses the transcript + composer + one status line vocabulary and
  attaches to a companion session through the one loop and dispatch seam; pasted or opened
  documents render through the W31 markdown viewer so chat and Documents look identical.
- **T2 Agent browser.** `:agents` lists live and recent streams/sessions with one-line digests,
  expandable in place. Every field derives per the design table: identity/kind/parent from
  `stream_dispatch`; state/phase/elapsed from `stream_state`; digest from `digest`; result from
  `stream_result`; cancel from `stream_cancel`; steering from `steer`; model and switch price from
  `stream_dispatch` + `model_switch`; tokens/cost per stream from `response`/`tool` attributed by
  session.
- **T3 Actions through the one loop.** `open`/`steer`/`cancel` map to `TurnInput::{Steer, Cancel}`
  on the child session; `Ctrl+C` stays unbound unless and until the keymap says otherwise
  (`design/keymap.md` K-GLOBAL-INTERRUPT).
- **T4 Calm integration.** Both plates are summoned (`:chat`, `:agents`); no persistent chrome,
  no tables; expanding a row is inline; the guard cut-in still wins focus.

## Controls

The stream-derivation law as a seeded fixture: a browser row with no `stream_*`/`digest` event
behind it MUST NOT render (the D9 control from the documents design), plus: a cancelled stream
renders cancelled (not failed), a digest-less stream renders its raw state rather than a
fabricated summary, and a steer is attributable to its child. All controls seeded, attributable
and restored in `finally` by a new `w33-controls.py` under `scripts/`.

## Acceptance

Every displayed stream row resolves to an event-log derivation; steering and cancel route through
the one loop; Chat introduces no second runtime and no second store; `cargo fmt/clippy/test
--workspace`, `python3 scripts/gates.py`, the W33 control script and the design controls are green.

## Proof

None: derivations are folds over the event log, tested. If a pure derivation predicate is
extracted, register it as a `#[pure_core]` candidate.

## Out of scope

A second chat runtime or model client; persistent panels, tabs or rails; fabricated summaries for
streams without digests; any new global keybinding beyond the summoning plates.

## Closure notes (2026-10-04)

Record: `docs/waves/w33-closure.md`. T1–T4 all merged; the file set below is on the tree and
on the build path.

- **Merged**: `662aa36` T1 Chat plate · `1689f5d` T2 Agent browser · `f097194` T3 actions through
  the one turn seam · `b514ce0` T4 the browser yields its echo to the guard · `7e70327` T4 summoning
  plates through the seam · `d667410` the agents module splits into parent/row/action ·
  `85b9ff0` the five stale seed anchors the split created, found and fixed · `7a0fab3` the
  `input.rs` overlay split, with six W33 seed paths re-pointed. All four Control laws shipped a
  seeded leg: no-phantom-row, cancelled-not-failed, digest-less raw state, steer attributable to
  its child.
- **Controls**: `python3 scripts/w33-controls.py` exit 0, 71.39 s, 50 named legs — 30 acceptance
  green on the real tree, 20 seeded red-on-removal and green after restore, final line
  `controls: all W33 controls green`. `85b9ff0` is this wave's found-and-fixed red control
  (`docs/ROADMAP.md` §5).
- **Doc gate**: `./target/debug/intent check --root .` exit 0, `gates: green`, with `docs_paths`
  reddening and the run exiting 1 under a seeded dangling citation in this file, restored green.
- **Proof**: none claimed, as this brief states. No `#[pure_core]` in `chat/**` or `agents/**` and
  no `proof/register.toml` row; derivations are folds over the event log, tested above.
- **Reviews**: none exist for W33 (`reviews/` holds four W01/W02 files). Two adversarial reviews
  from different model families are owed; the record does not except them.
- **Not run here, not claimed**: fmt, clippy, `cargo test --workspace`, `python3 scripts/gates.py`
  and the three design controls. `w33` has no catalogue entry (`justfile:62-65`), so its Python
  consumer at `justfile:136` is the only route. This brief declares no token/cost ceiling; the
  record carries wall-clock only.
