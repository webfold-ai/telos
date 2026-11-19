# W03′ closure — TUI v0 (calm surface)

Status: **closed 2026-09-25** (merged as `3a61f3b`). The console now renders concept E from real
events: transcript + composer + one status line, folded reasoning, tool windows, composer
steer/queue, keymap law, and markers M1/M2 from `intent_core::timeview`. Review exception
recorded (MiMo dispatched fire-and-forget; Gemini quota-dead).

## Merged commits

`36ed748` T1–T7 · integration `719c6d9` (merged `main` at `2638084` and `f42b893`) ·
wave merge `3a61f3b`.

## Deliverables

- Shell/transcript with golden snapshots at 80×24 and 120×40 (prose relocates, never clips);
  folded reasoning (`Ctrl+T`, collapsed by default); tool windows folded from
  `ToolCallRequested`/`ToolResultAppended`/`ApprovalDenied`; composer with steer/queue;
  keymap v0 mirroring `design/keymap.md`; `calm::check` forbidding rails/tables/inspector nodes.
- **Timeview wired to W24** (stub removed): M1 display = `+4h12m since your last message` from
  `clock::duration_us`; M2 = `format_dur` in the tool window; partial triads are `None`, never 0;
  the TUI performs no clock arithmetic.
- Justfile `controls` recipe extended with the TUI control test (the integrator-granted edit).

## Controls and acceptance

Seven `w03_controls` red-on-removal (transcript golden, unfold-all, tool window, queue path,
keymap row, marker golden, no-rails), plus the full set on merged `main`: 326 tests / 0 failed;
fmt, clippy, gates, gates-controls, W02 controls, W24 controls, calm/language/keymap controls
green.

## Decisions recorded (not implemented)

1. **Quit key** — proposed keymap amendment `K-GLOBAL-QUIT | Ctrl+Q | global` (closes the
   console; no decision; edge-triggered). Until ratified, an empty-draft `Esc` closes the loop.
2. **Reasoning metadata** — stopgap is an additive `reasoning:{lines,tokens,body}` payload field;
   W27 owns making it first-class (`AssistantMessage.reasoning` or a `TraceEvent` subject).
3. **Guard/plan cut-in events** — `Queue` is caller-fed today; W27 defines `guard_trip` /
   `plan_proposed` (or trace subjects) tied to the approval boundary.
4. **Wall timestamp display** — the fence shows the M1 Δ only; a preformatted wall-clock display
   field belongs to W24/W29 (the TUI must not do date math).

## Environment note

`/tmp` (32 G tmpfs) hit 100% during the run and a linker died with `signal 7`; the worktree's
target was relocated to `~/.cache/intent-wt-w03/target`. No tracked file outside the declared set
changed. **W19 MUST serialise control runs and W15/large builds SHOULD keep targets off `/tmp`.**

## Proof

None owed (surface rendering); no schema change beyond consuming W24's fields.

## Post-merge review disposition (MiMo, approve-with-objections)

Fixed at `w03-fix-pass2` (merged): `97cea57` Esc closes only with an empty draft and no focused
cut-in (the echo uses the same predicate); `217028e` unconsumed keys are inert and cut-in keys
route through `Queue::press` (no key path is a quit); `55f33a8` guard cut-ins render the payload
`rule`/`target`/`grant_window` or `—`; `3ab4599` the versioned view-state file is implemented
(`<events>.viewstate.json`, fold flags only, per-session by construction, safe to delete);
`90a3c28` sends are typed and visible with queue drain, `steerable` folded from an open turn, and
resolutions logged with scope+target. Lows: `e5b11da` only the toggled chip echoes `Ctrl+T`;
`5988099` `/plan` `/agent` echo `staged`; `0b932c2` `keymap.rs` machine-tied to
`design/keymap.md` §7 (bijection on ID/key/scope); `558dce1` M2 estimate reachable from
`ToolCallRequested.args.expect_us`; `18ae3aa` wrapping and M2 relocation.

W27 payload fields recorded (rendered `—` until they exist): reasoning metadata on the assistant
payload; guard `rule`/`target`/`grant_window`; tool `expect_us`; wall display (W24/W29).

Residuals: interactive tty key-repeat/§5 swallowed-repeat counter, a durable sink for the audit
line (notice exists), sizes below 80×24, and `resolve_events` against a real suite archive.
Review file: `design/reviews/w03-xiaomi.md`.
