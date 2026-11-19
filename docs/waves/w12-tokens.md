# W12 — Aesthetic implementation: tokens, ladder, contrast, dither, reduced motion

Status: filed 2026-10-05. No W12 code exists at filing; every figure below is read from the tree
at `feff4ae`, not a result for this wave. Parent: `docs/ROADMAP.md` W12. Surface law:
`docs/AESTHETIC.md`. RFC 2119/8174 (`docs/RFC-KEYWORDS.md`).

## Why this brief exists

Five W12 tasks had no filed brief, so `AGENTS.md` §Brief ("a task not in a filed brief MUST NOT be
dispatched") held them out of dispatch. This is a filing defect, not staleness: the parent wave
text has been in `docs/ROADMAP.md` since W00 and the surface work has been landing under other
waves' briefs (W29, W30, W48/T13). This brief files the three W12 tasks as rows and nothing more.
It MUST NOT be edited after dispatch.

## Goal

The palette, the type roles and the depth ladder have one source in the console, the console's
contrast floor is a rejecting check rather than a comment, dithered fills exist as a rendering
mechanism with a threshold, and a `reduced-motion` capability exists as a resolved setting with an
authority behind it.

## Entry, measured at `feff4ae`

- The palette is already twelve named constants and nothing else: `OXBLOOD`, `INK`, `INK_DIM`,
  `GOLD`, `GOLD_DIM`, `CRIMSON`, `CRIMSON_DEEP`, `EMBER`, `STEEL`, `VIOLET`, `AMBER`, `CODE` in
  `crates/intent-tui/src/render.rs`, all `pub(crate)`, and all twelve `Color::Rgb` literals in that
  crate are these definitions — `crates/intent-tui/src/render/rows.rs` contains zero raw colours, and
  the three in `crates/intent-tui/src/render/cells.rs` are the `Color`-to-hex match arm that reads a
  cell back and two literals inside that file's own test module, not palette constants.
- The type roles are ten `Style` items beside them in the same file: the constructors `st`, `body`,
  `metadata`, `code`, `focus`, `focus_off`, `label`, `ground` and `key_style`, and the `EMBER_STYLE`
  constant.
- `crates/intent-cli/src/ui_cmd.rs` restates the ground and the ink as `&str` hex because the TUI
  constants are `pub(crate)`; its own comment says so at the constants. The only guard is
  `the_document_colours_are_the_palette_s` in `crates/intent-cli/src/ui_cmd_tests.rs`, which
  asserts both literals against **hardcoded strings**. That test cannot fail on a palette edit:
  changing `OXBLOOD` in the TUI leaves it green until someone edits its literal too. This is the
  defect W12/T1 removes, and it is the counter that proves T1 fired.
- `crates/intent-cli/Cargo.toml` already depends on `intent-tui`, so a `pub` tokens module in the
  TUI crate is readable by the CLI without a manifest change. `intent-cli` does not name `ratatui`
  types anywhere (`crates/intent-tui/src/render/cells.rs` states the rule), so the module's shared
  surface must be ratatui-free hex; the `Color` view stays a TUI-side adapter.
- Ladder steps measured as landed: step 1 (relocate, never delete) is `wrapped_bar` in
  `crates/intent-tui/src/render/rows.rs` and the ladder clause is its doc comment; step 3
  (right-to-left status truncation in reverse priority, focus/key echo and MODE survive) is the
  `(priority, display order)` segment list in `crates/intent-tui/src/render.rs`. Step 2 (titleband
  metrics move to the status line) and step 4 (the scene collapses to a one-line sparkline) are
  **not** implemented: no sparkline glyph exists anywhere in the tree.
- The contrast gate exists and is strong: `text_colors_meet_aa_on_the_ground` and
  `frame_paints_its_measured_ground` in `crates/intent-tui/src/render_tests.rs` measure the
  buffer's own cells against 4.5:1 on `OXBLOOD`, on `CODE`, and the one `CRIMSON_DEEP` pair.
  `GOLD_DIM` was already bumped to `#9a7a3e` to hold the floor. `docs/ROADMAP.md` W12's "control:
  contrast test fails below minimum" is therefore already discharged for the *palette* and is not
  re-claimed here; W12/T2's gate extends it to the fills it adds.
- Dither does not exist: no dither ramp, no `░▒▓█`, no half-block and no braille renderer is in the
  tree. `docs/AESTHETIC.md` §2 names `--maroon` `#2a0e10` as the dithered-fill ground and §7 makes
  the `░▒▓█` ramp a law.
- `reduced-motion` does not exist as a key, a type, or a check: the only occurrences of the string
  in the repository are `docs/AESTHETIC.md` §1 principle 5 and `docs/ROADMAP.md` W12, plus one CSS
  `prefers-reduced-motion` media query in `design/tokens.css` for the design mock. The settings
  core that would own the key is `telos-core/src/settings/mod.rs`
  (`defaults_layer`, `validate_effective`, `schema_json`, and the `LOG_LEVEL_KEY` precedent at its
  line 445 for naming a key once).

## Budget

Per task: one build-bearing step under `systemd-run --user --scope -p MemoryMax=6G
-p MemorySwapMax=0`, `timeout 540`, gates ≤ 540 s. Wave ceiling: three tasks, no task over its own
540 s; a task that exceeds it stops and reports (`AGENTS.md` §4.8). Measured at filing: 2.8
build-bearing lanes concurrent is the derived maximum for three tasks on this file set.

## W12/T1 — tokens module + depth ladder

Goal: one `pub` tokens module owns the palette hexes, the type roles and the ladder step
resolution, and the console's two renderers read the palette from it rather than each restating it.

Files owned: a new `tokens.rs` in `crates/intent-tui/src/`; the palette constants and the ten
style items in `crates/intent-tui/src/render.rs` (moved, then re-exported so no call site
changes spelling); the `GROUND` / `INK` literals and their restating comment in
`crates/intent-cli/src/ui_cmd.rs`; `the_document_colours_are_the_palette_s` in
`crates/intent-cli/src/ui_cmd_tests.rs`; the `pub mod tokens;` line in `crates/intent-tui/src/lib.rs`;
one `w12_*` test target under `crates/intent-tui/tests/`. Read, not owned:
`crates/intent-tui/src/render/rows.rs` and `crates/intent-tui/src/render/cells.rs` (their call sites
keep the current spellings, so this task adds no edit there).

Interface: `tokens::Palette` (twelve ratatui-free hex strings plus the 256/16 fallbacks
`docs/AESTHETIC.md` §6 names) and, on the TUI side, the same twelve as `Color` values behind the
existing constructor names, and the ten style roles behind the existing ten items. The hex surface is
what `intent-cli` reads; the `Color` surface stays `pub(crate)` to the TUI, so the crate boundary
does not widen into ratatui.

Exposure: the duplication the CLI currently pays for. The counter is the palette test: with
`tokens.rs` removed and `ui_cmd.rs` back to its own literals, `the_document_colours_are_the_palette_s`
must go red on a TUI-side palette change instead of staying green. A test that stays green under
that mutation is a broken control and T1 does not close.

Endpoints: the eval MUST report two figures, correctness and completion, and refuse to merge if
either is absent: **correctness** — the palette has exactly one definition per token and the CLI's
document colours are read from it, so a TUI-side edit is visible in the SVG document; **completion**
— the ladder step resolver returns a step for every measured width, and every step relocates
information rather than deleting it (no rung drops a field the previous rung carried).

TDD: written first, in this order — `palette_has_one_definition_per_token` (twelve names, no
duplicate hex, no unlisted token); `cli_document_colours_are_the_palette_s` (the CLI reads
`tokens`, and the mutation is the old literals); `ladder_step_is_total_over_measured_widths`
(80×24, 120×40, 200×60, 7×3 — the last is the frame-smaller-than-the-floor case); and
`ladder_step_relocates_and_never_deletes` (the rung's field set is a subset-preserving relocation
of the previous rung's, asserted on the status line's surviving segments).

Falsifiable control: `seed-w12-palette-two-copies` — restore the `GROUND` / `INK` literals in
`crates/intent-cli/src/ui_cmd.rs` and delete the tokens read, leaving the TUI's copy untouched.
`cli_document_colours_are_the_palette_s` must then fail on a TUI-side palette change, and pass with
both sides reading one definition. Second mutation, `seed-w12-ladder-deletes` — make one ladder rung
drop the focus/key echo instead of relocating it; `ladder_step_relocates_and_never_deletes` must
fail naming the dropped slot. Both restored byte-identically. A compile error is not an attributable
red.

Proof: none. Grade `tested`. The palette is a constant table and the ladder is a total function
over widths; neither is an algebra core, no `#[pure_core]` attribute is written and no row in
`proof/register.toml` is owed. If a later task extracts the ladder resolver, it owes the attribute
and the row in the same task (`scripts/proof-register.py` enforces both directions).

Done: `cargo test -p intent-tui --test w12_tokens`, `cargo clippy --workspace --all-targets -- -D
warnings`, `cargo fmt --all -- --check`, `cargo run -q -p intent-cli -- check --root .` and the
`w12` control group green, both mutations red by name and restored byte-identically;
`python3 scripts/test-counts.py --write` run for the new target; closure notes recorded at the wave
barrier.

Out of scope: changing a hex. The twelve values are `docs/AESTHETIC.md` §2 and the measured
contrast gate is the enforcer; a new value is a decision, not a task. Also out: typography
tracking and label spacing (the DOM mock's problem, `design/tokens.css`), the titleband and status
line's own field sets, the collapse ladder's step 4 (its sparkline is W13's scene), and every
colour the four other W12 tasks own.

OWED: the row says "depth ladder" without naming which. Two readings are live in this tree — the
AESTHETIC §6 collapse ladder (steps 1–4, of which 1 and 3 are landed) and the AESTHETIC §5 glyph
depth tint toward `--floor`. This brief takes the collapse ladder, because it is the one W12's
typography and window-chrome rows depend on and because step 4 is where the two W12 tasks meet. If
the lead means the glyph depth tint, this task's ladder clauses are OWED to W13/T1 and the
substitution is a brief amendment, which `AGENTS.md` §3 forbids after dispatch — so the reading
must be settled **before** dispatch.

## W12/T2 — contrast gate + dithered fills

Goal: the AA floor is a rejecting check over every cell the console paints including the new
fills, and a dithered fill is a rendering mechanism with its own capture threshold rather than a
documented intention.

Files owned: a new `fill.rs` in `crates/intent-tui/src/` carrying the dither ramp and the fill
compositor; the `crates/intent-tui/src/lib.rs` module line — **integrator-carried**, see below; the
`crates/intent-tui/src/render_tests.rs` additions for the fills' contrast cases (796 lines at
filing, against the 1200-line `budget` cap in `crates/intent-cli/src/tooling/gates.rs`, so a fill
whose cases do not fit lands in the `w12_*` target instead); a new `w12_contrast.rs` test target
under `crates/intent-tui/tests/`; a new `w12_fills.rs` capture target beside it writing under
`tests/captures/`.

Interface: `fill::ramp(level) -> &'static str` over `░▒▓█` and the half-block, plus the compositor
that takes a `(fg, ground)` pair and a coverage level. **OWED: which colour pairs the compositor
accepts.** `docs/AESTHETIC.md` §2 names `--maroon` `#2a0e10` as the dithered-fill ground and §7
makes the ramp a law, but no document enumerates the fill roles (a progress fill, a band shading, a
scene ground). This task implements the compositor over the roles it can name from the existing
style constructors (`body`, `metadata`, `focus_off`, `code`) and MUST record every role it adds
rather than infer the rest.

Exposure: the existing contrast gate's blind spot. `frame_paints_its_measured_ground` asserts a
cell's background is one of four declared grounds, so a dithered cell — which paints a glyph as its
own background — is refused by the gate rather than by a fill-specific rule. The counter is a
dithered cell that the extended gate accepts at a measured ratio and that a coverage change
reddens.

Endpoints: **correctness** — every cell of every drawn frame, dithered fills included, clears 4.5:1
against the background of its own cell, measured from the buffer; **completion** — each fill role
renders at every coverage level the ramp names, and each level's rendered glyph is reported with the
diff count against its recorded capture.

TDD: written first — `dither_ramp_covers_every_level` (each level renders a distinct glyph, never
the empty string); `dithered_cells_clear_aa_on_their_own_background` (the extended gate over the
existing `short_view` and guard views at 80×24, 120×40, 200×60, 7×3); and
`fill_coverage_change_exceeds_the_recorded_threshold` (the capture leg, per the pattern in
`crates/intent-tui/tests/w03b_captures.rs`).

Falsifiable control: `seed-w12-dither-degrades-to-blank` — make the compositor return the space
glyph at every level, so a fill carries no density. `fill_coverage_change_exceeds_the_recorded_threshold`
must go red (the diff falls to the background) and the contrast case must go red (a blank cell is
skipped, so the ramp case `dither_ramp_covers_every_level` fails first and names the mechanism).
Second mutation `seed-w12-fill-contrast-floor` — lower one fill foreground below 4.5:1;
`dithered_cells_clear_aa_on_their_own_background` must fail naming the cell and the ratio.

Proof: none. Grade `tested`, and the ratio arithmetic is an `Encoding boundary` in the
`docs/PROOF.md` sense: it converts an 8-bit triple to a luminance float, it is property-tested
(round-trip, monotonicity, saturation) by the existing helper in `crates/intent-tui/src/render_tests.rs`,
and it is never called proved. No register row is owed.

Done: `cargo test -p intent-tui --test w12_contrast`, `cargo clippy --workspace --all-targets -- -D
warnings`, `cargo fmt --all -- --check`, `cargo run -q -p intent-cli -- check --root .` and the
`w12` control group green, both mutations red by name and restored byte-identically;
`python3 scripts/test-counts.py --write` run for the new targets; closure notes recorded at the wave
barrier.

Out of scope: the glyph scene and the Bevy renderer (`docs/AESTHETIC.md` §5's other renderers, W13's
cut and deferred past M6); photography or image import; any change to the twelve palette values;
and CSS dither in `design/tokens.css`, which is the mock's own file.

OWED: `crates/intent-tui/src/lib.rs` carries one `pub mod` line per module and T1 also owns that
line. One writer per file per wave (`AGENTS.md` §3), so T2's module declaration is routed through
the integrator, not written by T2. Same for the `crates/intent-cli/src/tooling/control_catalog.json`
entry: that file is integrator-owned (`AGENTS.md` §3), so both W12 controls are registered by the
integrator in the same merge, or the wave has no runner-reachable control and does not close.

## W12/T3 — reduced-motion capability

**This task carries an OPEN lead decision and MUST NOT be dispatched until it is settled.** The
decision is recorded in full below; T3 is filed so the decision has an owner, not so it can be
worked around.

Goal: `reduced-motion` is a resolved setting with a key in the settings core, a declared default,
and a capability that every animated surface in the console consults — with the decision about what
"disable" means recorded, not assumed.

Files owned: `telos-core/src/settings/mod.rs` (the key constant on the `LOG_LEVEL_KEY`
precedent, the defaults layer, `validate_effective`, `schema_json`); a new `motion.rs` in
`crates/intent-tui/src/` carrying the resolved capability and its registry of animated surfaces;
the `crates/intent-tui/src/lib.rs` module line — integrator-carried, as in T2; the animation sites
in `crates/intent-tui/src/render.rs` (the `EMBER_STYLE` caret pulse and the transcript's live
markers) and in `crates/intent-tui/src/timeview.rs`; a new `w12_motion.rs` test target under
`crates/intent-tui/tests/`.

Interface: `settings::MOTION_KEY` beside `LOG_LEVEL_KEY`, a `motion::Capability` resolved from
`Effective`, and one registration per animated surface so a new animation that does not register
fails the check instead of ignoring the setting.

Exposure: the animation sites themselves. The counter is the registry: an animation registered and
one deliberately unregistered, with the check red on the unregistered one.

Endpoints: **correctness** — under the reduced capability every registered surface renders a static
equivalent, and the static frame is byte-identical across two renders; **completion** — the setting
resolves from the defaults layer, from a user layer and from a `--set` override with the same result,
and an unknown value is refused by `validate_effective` naming the key and the accepted set.

TDD: written first — `motion_key_resolves_from_every_layer` (defaults, user, `--set`);
`motion_unknown_value_is_refused_by_name`; `reduced_motion_renders_a_static_equivalent` (two renders
of the same view are byte-identical); and `an_unregistered_animation_fails_the_check`.

Falsifiable control: `seed-w12-motion-ignored` — delete the capability check from the caret pulse
so the surface animates regardless. `reduced_motion_renders_a_static_equivalent` must go red (the
second render differs) and `an_unregistered_animation_fails_the_check` must go red naming the site.
Second mutation `seed-w12-motion-silent-suppress` — make the reduced path drop the animated element
instead of substituting a static one; `reduced_motion_renders_a_static_equivalent` must fail on the
missing glyph. That second mutation is the control for the open decision below, whichever way the
lead resolves it — a suppression reading makes it pass, which is why the decision cannot be left to
the implementer.

Proof: none. Grade `tested`. No `#[pure_core]` attribute, no register row.

Done: `cargo test -p intent-tui --test w12_motion`, `cargo clippy --workspace --all-targets -- -D
warnings`, `cargo fmt --all -- --check`, `cargo run -q -p intent-cli -- check --root .` and the
`w12` control group green, both mutations red by name and restored byte-identically;
`python3 scripts/test-counts.py --write` run for the new target; the substitute-or-suppress reading
recorded in the closure notes; closure notes recorded at the wave barrier.

Out of scope: the DOM mock's `prefers-reduced-motion` query in `design/tokens.css`, which already
does the CSS half and is not the console; OS-level detection (whether a `NO_COLOR`-style environment
variable should imply this key is part of the open decision); any change to the twelve palette
values; and the motion policy for the Bevy renderer, deferred past M6.

### OPEN lead decision — what "disable all of it" means

`docs/AESTHETIC.md` §1 principle 5 says a `reduced-motion` setting MUST disable all motion, and
§6's ladder says every rung relocates information and MUST NOT delete it. Those two clauses are in
tension for every animated surface, and only the lead can settle it:

- **Substitute.** A static equivalent carries the same information at the same location: the live
  caret becomes a steady marker, a streaming pulse becomes a static glyph. Preserves §6's
  no-deletion rule. Costs a per-surface decision that the task cannot invent.
- **Suppress.** The animation is removed and nothing replaces it. Simpler, and it contradicts §6's
  no-deletion clause wherever the animation carried the only signal — so it needs either a §6
  amendment or a written finding that no animated surface in this tree carries a unique signal.

A third question rides with it: the key's default. `docs/AESTHETIC.md` §1 requires the setting to
exist but does not say whether motion is on by default, and `design/tokens.css` honours the OS
preference while the TUI has no way to read it. The lead must state (a) substitute or suppress,
(b) default on or off, and (c) whether an OS-level preference may imply the key. Until then T3 has
no acceptance that can be written without guessing, and `AGENTS.md` §5 forbids shipping a contract
no check can fail.

## Acceptance

Each is a command with an exit status. None has been run for W12 at filing, because no W12 artefact
exists; the figures below are the state read from the tree at `feff4ae`.

```sh
cargo test -p intent-tui --test w12_tokens        # T1
cargo test -p intent-tui --test w12_contrast      # T2
cargo test -p intent-tui --test w12_motion        # T3
cargo test -p intent-tui --test w03_surface       # the landed ladder cases, still green
cargo test -p intent-tui --test w03b_captures     # the landed capture pattern, still green
cargo clippy --workspace --all-targets -- -D warnings
cargo fmt --all -- --check
cargo run -q -p intent-cli -- check --root .     # docs_paths, doc_roles, rfc_language
```

Acceptance criteria, each falsifiable by the control named above: one definition per palette token
with the CLI reading it; every measured width resolves a ladder rung; every rung relocates and never
deletes; every painted cell clears 4.5:1 against its own background including dithered fills; each
fill level renders a distinct glyph and its coverage change exceeds its recorded threshold; the
reduced capability produces a byte-identical static frame; the setting resolves from every layer and
refuses an unknown value by name.

Two obligations the implementing tasks inherit and MUST NOT silently drop: `scripts/test-counts.json`
is frozen by the `test_counts` check (`scripts/gates.py`), so a new `w12_*` target is registered by
its generator `python3 scripts/test-counts.py --write` in the same task; and the `w12` control group
does not exist in `crates/intent-cli/src/tooling/control_catalog.json` at filing, so the integrator
adds the group in the same merge or the wave's controls are not runner-reachable.

## Out of scope

The window chrome and cut-in work (`docs/AESTHETIC.md` §7's System-7 tool windows and the cut-in
queue are already in the surface and under W30's overlay ownership); the glyph scene (W13); the
Bevy renderer and the other three scenes, deferred past M6 by `docs/ROADMAP.md` W13; the DOM mocks
under `design/`; and any change to `docs/AESTHETIC.md`, which is design law and this wave reads.

## Closure notes

Written by the integrator at the wave barrier. Empty at filing by design: a brief is not edited
after dispatch (`AGENTS.md` §3), and closure evidence belongs in this wave's closure record, which does not exist at filing.