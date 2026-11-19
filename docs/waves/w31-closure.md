# W31 closure — Documents

Status: **closed 2026-09-25** (merge `0183532`, wave commit `c9c7bf7`). A document can be opened,
read, annotated, edited and saved without a second application; the default path is Tier A and
spawns no child process. Reviews follow the no-wait policy (`docs/DIRECTION.md`).

## Merged commit

`c9c7bf7` — Tier A renderer, span map, browser, reader, editor, notes store/tool, plate, controls.
Deviations below were reported rather than hidden.

## Deliverables

- **Notes core** (new `notes/**` module under `telos-core/src/`): the design §6.1 record
  shape, the W02-identical content hash (D10 checked), the fresh/relocated/orphaned anchor rule
  with `relocate` records (never a silent drop, never a guessed re-attach), provenance required
  before a record renders, an append-only store at `.intent/notes.jsonl` (git-ignored by default,
  `--share` API to opt in), supersede/retract records (no hard deletes), and an operator-only
  receipted purge.
- **Notes tool + events** (new `notes.rs` under `telos-agent/src/tools/`): `list`/`add`/
  `reply`/`relocate` over the same store, a `NotePolicy` seam (W10 implements the gate), agent
  records labelled `author=agent:<session>`, additive `Note`/`Edit` event kinds.
- **TUI documents** (new `documents/**` under `crates/intent-tui/src/`): Tier A Markdown →
  Intent AST → `ratatui` spans, `syntect` + `fancy-regex` + `two-face` highlighting (no
  Oniguruma), a Unicode math layout with `latex2mathml` fallback where unsupported math renders
  as byte-identical source, the owned cell↔byte span map, the browser (credential stores not
  listed, secrets not echoed), the reader with raw-source toggle and width determinism, the
  editor (atomic save, diff preview, stale-write guard), the notes view, and the summoned plate
  that yields to guard cut-ins.
- **Keymap**: `documents` is a legal scope with its pins; 13 rendered keys still resolve.

## Controls (quoted)

```
controls: all W31 controls red as required
```

Twelve seeded fixtures in a new `w31-controls.py` under `scripts/` (restored in `finally`):
D1 span-map off-by-one, R4 width determinism, D2 math honesty, D3 no external process, D4 anchor
mis-attach and silent drop, D5 provenance required, D6 stale-write guard, D7 credential store
listed and secret echoed, D8 plate yields to guard, D10 one hash vocabulary.

## Integrator verification (merged `main`)

```
cargo fmt/clippy                    ok
cargo test --workspace              passed: 673 failed: 0
python3 scripts/gates.py            green; --controls all red as required
python3 scripts/w31-controls.py     all red as required
design checks                       calm / language / keymap green
cargo tree -i onig                  no match (pure Rust default path)
```

## Review

Dispatched to MiMo (session `ses_f28755e95fferJTv4qsIIzCOiR`) fire-and-forget at merge; the
no-wait exception is recorded. A blocking finding becomes a dedicated fix pass plus recheck.

## Deviations and residuals (all reported, non-blocking)

- **D9** (an agent-browser row resolves to an event) belongs to W33 by the design.
- `--share` exists as the store API (`ensure_default_ignored`/`set_shared`, tested) but is not yet
  a CLI flag.
- The reader has no go-to-line prompt or line-number gutter (soft-wrap, scroll and raw toggle
  shipped); Tier B/C are unimplemented and `o` returns the opt-in notice only.
- The `edit` event type and helper ship; the shell performs the append (the TUI never writes).
- The `NotePolicy` gate is a seam; W10 implements it.
- Flake observed during integration: one `w27-controls.py` run reported a single broken control
  immediately after the W31 merge; three consecutive reruns were clean and the anchor/tests are
  unchanged. Recorded for W19's control-harness robustness work.

## Fix pass — review finding block (2026-09-25, branch `w31-fix`)

The Xiaomi/MiMo review (`design/reviews/w31-xiaomi.md`) is recorded. The fix pass wired the
contract clauses it flagged: `w` now opens the diff preview and requires a confirming second
press (`Esc` aborts with zero bytes; a stale refusal re-diffs against the new bytes), plate
selections map cells to bytes at the real display width, `v` creates a selection from the plate
input path (K-DOC-SELECT, added deliberately and mirrored in the TUI keymap), `c` refuses a
non-empty-body-less comment, `/` focuses a real filter, and a zero-width selection is refused.
The plate's hidden-marker widening now surfaces a visible notice. `scripts/w31-controls.py`
grows to fourteen controls, including the reviewer's independent relocate-in-place seed (it
reddens `relocate_updates_the_anchor_without_rewriting_the_record`) and a T6 preview-bypass
seed (it reddens `an_aborted_save_writes_nothing`).

Provenance note (accepted): the W31 merge edited `design/check-keymap.py` (`LEGAL_SCOPES` +
`documents`) although the wave's owned list named only `design/keymap.md` + pins. The change is
additive, the gate stays green, and this fix pass relies on it; it is recorded here rather than
reverted.

## Review and fix pass (narrow block, merge `f035059`)

MiMo's review (`design/reviews/w31-xiaomi.md`) blocked narrowly: the save path never showed the
diff preview, plate selections mapped at `u16::MAX` rather than display width, and nothing in the
running TUI created a selection. The fix (`30a83e1`…`1a3c222`) makes `save` two-phase (preview →
confirm, `Esc` writes nothing, stale refusals re-diff against the new bytes), maps selections by
real display width, adds the `v`/`h` selection path with the visible echo, refuses empty comment
bodies, makes `/` filter, refuses zero-width selections, and surfaces hidden-marker widening with
a notice. The reviewer's own `relocate`-in-place seed and the T6 preview-bypass seed are controls
14 and 15-class additions (14 total). All 14 controls red-on-removal; 710 tests on merged `main`;
design checks green. A recheck is dispatched fire-and-forget (`ses_f285395d0ffeBcnE1Mh5sdQECo`).
Residual: the plate has no operator comment-body field (the `notes` tool carries bodies).

## Recheck (unblock, 2026-09-25)

MiMo (`ses_f285395d0ffeBcnE1Mh5sdQECo`, `design/reviews/w31-xiaomi-recheck.md`) verified all
findings on merged `main`: two-phase `save` (preview writes nothing, confirm writes, `Esc` writes
nothing, a stale refusal re-diffs and stays refused, only `w` is live during preview) — the
reviewer's own bypass seed reddened `an_aborted_save_writes_nothing`; the `abcd`/width-10 wrapped
selection round-trips through the plate; `v`/`h` create a selection in the running surface with
the visible echo and a note anchored from it; empty comments are refused, `/` narrows the listing,
zero-width selections are refused, and hidden-marker widening surfaces a notice. 14/14 controls
red-on-seed including both reviewer-recommended seeds; gates and design checks green. Residual:
no operator comment-body field in the plate (the `notes` tool carries bodies).
