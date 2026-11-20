# W13 — Glyph scene (one): the self-improvement curve

Status: filed 2026-10-05. No W13 code exists at filing; every figure below is read from the tree
at `feff4ae`, not a result for this wave. Parent: `docs/ROADMAP.md` W13. Surface law:
`docs/AESTHETIC.md`. RFC 2119/8174 (`docs/RFC-KEYWORDS.md`).

## Why this brief exists

Two W13 tasks had no filed brief, so `AGENTS.md` §Brief ("a task not in a filed brief MUST NOT be
dispatched") held them out of dispatch. This is a filing defect, not staleness. This brief files the
two W13 tasks as rows and nothing more. It MUST NOT be edited after dispatch.

## Goal

One scene — the self-improvement curve, the one scene that answers a real question — rendered in
pure glyphs by a pure function, with per-cue capture thresholds pre-registered before the capture
run so a cue that carries nothing is dropped from the claim rather than defended.

## Entry, measured at `feff4ae`

- **No scene renderer exists.** There is no scene module, no camera, no glyph projection and no
  dither ramp in the tree; `grep` for a sparkline, a braille cell, a half-block and a dither ramp
  over `crates/` returns nothing.
- **The calm check currently forbids the thing this wave ships.**
  `crates/intent-tui/src/render.rs` carries `NodeKind::Scene` in the same list as `Rail`,
  `Inspector`, `Table` and `Nav`, and `crates/intent-tui/src/calm.rs` fails closed on it: the check
  fails on any frame containing a scene node, and `crates/intent-tui/src/lib.rs` names `scene` in
  the list the check refuses. `docs/AESTHETIC.md` §3 forbids a scene in the **default** state and
  `docs/waves/w29-calm-surface.md` §4 cut the scene from the default surface as "one ambient
  status-band glyph (TUI-only), never a tab" — so a summoned-only scene is consistent with both, but
  the check's forbidden set is a contract and changing it is integrator-owned
  (`AGENTS.md` §3, shared checker files). **OWED: whether the calm check learns a summoned-scene
  exemption or the scene renders through a node kind the check already permits.** The lead must
  state which before T1 is dispatched; a task may not widen a failing-closed check on its own
  authority.
- **The renderer law is written.** `docs/AESTHETIC.md` §5: the scene graph is shared, renderers are
  interchangeable; the glyph renderer is the default and is a pure function
  `scene -> glyphs(frame)`; half-block / braille density; camera-facing sprites; depth tint toward
  `--floor`; no animation that changes information; tested with snapshot captures. The same section
  names the curve scene: ΔS per round as a helix, with the floor and cost-rule bands shaded.
- **The claim is normative.** `docs/ARCHITECTURE.md` §7: "accepted edits per round, delta per round,
  held-out survival rate, tokens per accepted edit. The TUI MUST show this curve; it is the product."
  `docs/AESTHETIC.md` §4 adds the moment it belongs to: "round settles — the accepted score is
  written to the one status line; the self-improvement curve redraws on demand."
- **The data source does not exist yet, and this is the wave's smallest unresolved goal.** The TUI
  is "a pure projection of the event log"
  (`crates/intent-tui/src/lib.rs`), and `crates/intent-tui/src/model.rs` carries no round, score or
  ΔS series. The event log carries no such event either: `telos-agent/src/types.rs` has no
  round-settled or evolution-result kind, and the closest records — `EvalMarkerEvent`,
  `EvalReclaimEvent` and `EvalClosedEvent` in
  `telos-agent/src/model_switch/eval_record.rs` — carry `pid`, `job_id` and timestamps, with
  no score and no delta. The Evolver's per-round figures are written by `intent round` as
  `round.json` plus one `EditRecord` per evaluated candidate into an output directory
  (`crates/intent-cli/src/round_cmd.rs`), which is a file on disk and not an event in the session
  log. **Three readings exist and the lead picks one: (a) the scene reads the `round.json` series
  at summon time, which breaks the TUI's own pure-projection law and needs an amendment;
  (b) a new event kind carries the settled round, which is an `intent-agent` schema addition and
  therefore another crate's file and a schema version; (c) the figure is derived from events that
  already exist, which the field list above rules out.** T1 is not dispatchable until this is named,
  and this brief does not choose.
- **The capture mechanism exists and is weaker than the wave needs.**
  `crates/intent-tui/tests/w03b_captures.rs` computes a per-cell diff against a baseline under
  `tests/captures/` and then asserts a **hardcoded** `threshold = 5` for a single depth cue (the
  turn fence), chosen in the test body after the capture run. There is one threshold, for one cue,
  not pre-registered, and nothing records that it was chosen before the run.

## Budget

Per task: one build-bearing step under `systemd-run --user --scope -p MemoryMax=6G
-p MemorySwapMax=0`, `timeout 540`, gates ≤ 540 s. Wave ceiling: two tasks. T2 is the lead-held
task and holds no budget until the hold is released. A task that exceeds its ceiling stops and
reports (`AGENTS.md` §4.8).

## W13/T1 — the self-improvement curve scene

Goal: the self-improvement curve renders as pure glyphs from a pure function over a shared scene
graph, as a summoned surface only, at 80×24 and above.

Files owned: a new `scene.rs` in `crates/intent-tui/src/` carrying the scene graph and the
projection; a new `scene/glyphs.rs` beside it carrying the glyph renderer as
`scene -> glyphs(frame)`; a new `scene/tests.rs` beside those two; the `crates/intent-tui/src/lib.rs`
module lines — integrator-carried, see below; the calm check's forbidden set in
`crates/intent-tui/src/calm.rs` — **only if the lead's answer requires it**; the data-source file
named by the open decision above, which this brief cannot fix because it is not yet chosen; a new
`w13_scene.rs` test target under `crates/intent-tui/tests/`; one capture under `tests/captures/`
named by the integrator with the wave.

Interface: `scene::Scene` (rounds as points on a helix, the floor and cost-rule bands as shaded
rings, all three drawn from the same graph so a second renderer could draw them from one source) and
`scene::glyphs(frame) -> Vec<RenderLine>`, the pure function `docs/AESTHETIC.md` §5 names. Renderers
MUST be interchangeable: the graph carries no glyph and the renderer carries no geometry.

Exposure: the scene graph, and the check that the pure function is pure. The counter is the
determinism leg — the same scene projected twice is byte-identical, and projecting from a mutated
graph moves the expected cells and nothing else.

Endpoints: **correctness** — the projection is a pure function of its input (two renders byte-
identical), every point on the curve comes from a recorded round figure rather than an interpolated
or smoothed one, and the bands are drawn from the same recorded floor and cost-rule values the
Evolver uses; **completion** — the scene renders at 80×24, 120×40 and 200×60 with no second column
and no deletion of a band, and every cue T2 pre-registers is present in the frame it names.

TDD: written first — `scene_projection_is_a_pure_function` (two renders of one scene are
byte-identical, and a mutation that caches the last frame reddens it);
`every_point_comes_from_a_recorded_round` (no point lacks a source round, asserted against the
projection, not against the input); `bands_come_from_the_evolver_values` (the floor and cost-rule
figures the scene draws are the recorded ones, not restated constants); and
`scene_renders_at_every_measured_width` (80×24, 120×40, 200×60 — the AESTHETIC §6 floor).

Falsifiable control: `seed-w13-scene-fabricates-a-point` — interpolate a point that has no recorded
round so the curve looks continuous. `every_point_comes_from_a_recorded_round` must fail naming the
fabricated point. Second mutation `seed-w13-band-off-the-floor` — draw the floor band at a constant
instead of the recorded value; `bands_come_from_the_evolver_values` must fail with both figures.
Third `seed-w13-default-surface-scene` — draw the scene into the default frame instead of a
summoned plate; the calm check must fail. That third leg is the reason the calm check's forbidden
set is in the file set: if the check is amended rather than taught, this leg is what keeps the
amendment honest. All three restored byte-identically; a compile error is not an attributable red.

Proof: none claimed. Grade `tested`. The projection is a pure function over a graph, which is
extraction-shaped, but `docs/PROOF.md` records no glyph or scene core and no `#[pure_core]`
attribute is written here, so no `proof/register.toml` row is owed. **OWED: whether the projection
is registered as a core.** If the lead registers it, the row and the attribute land in the same task
(`scripts/proof-register.py` enforces both directions) and the row's status is the lead's to set —
`Aeneas` requires a `lake build` theorem over a frozen artefact, which this wave does not have and
does not claim.

Done: `cargo test -p intent-tui --test w13_scene`, `cargo clippy --workspace --all-targets -- -D
warnings`, `cargo fmt --all -- --check`, `cargo run -q -p intent-cli -- check --root .` and the
`w13` control group green, all three mutations red by name and restored byte-identically;
`python3 scripts/test-counts.py --write` run for the new target; closure notes recorded at the wave
barrier.

Out of scope: the search-space scene, the memory graph and the attention orbit, and the `bevy3d`
renderer — `docs/ROADMAP.md` W13 defers all of them past M6. Also out: animating the scene
(`docs/AESTHETIC.md` §5: no animation that changes information), a second scene on the same graph,
any change to the twelve palette values, and the DOM mocks under `design/`.

### OWED, and the smallest unresolved goal

The data source above. The wave's goal is a curve, and the curve's points do not exist in anything
the surface is allowed to read. That decision is the lead's: it crosses the TUI's pure-projection
law, and reading (a) and (b) differ by a normative amendment to `crates/intent-tui/src/lib.rs`'s own
stated contract. T1 MUST NOT be dispatched before the source is named.

## W13/T2 — pre-registered capture thresholds

**Lead-held at filing.** This task does not close, does not dispatch and does not run a capture
until the lead releases the hold, because a pre-registration is worthless if it is written after the
run it judges.

Goal: every cue the scene claims carries a threshold recorded **before** the capture run, each
cue's removal independently breaches its own threshold, and a cue whose removal does not breach it
is dropped from the claim.

Files owned: a new `w13_thresholds.rs` control script under `scripts/`; the threshold table it
reads — a new `thresholds.json` beside the existing captures, or a `docs/` record, **lead's choice**
(see below); the per-cue assertions in a new `w13_cues.rs` capture target under
`crates/intent-tui/tests/`; one `w13-controls.py`-shaped recipe line in `justfile` — integrator-
carried, `justfile` is shared (`AGENTS.md` §3); the `w13` group in
`crates/intent-cli/src/tooling/control_catalog.json` — integrator-carried, same reason.

Interface: one `(cue, threshold, capture)` row per cue, read from a committed table rather than
from a constant in a test body. The existing pattern to generalise is `count_diff_cells` and
`check_or_update_capture` in `crates/intent-tui/tests/w03b_captures.rs`.

Exposure: the threshold itself. The counter is per-cue independence: remove cue *k* and only cue
*k*'s threshold is crossed — a single shared threshold that any cue breaches is the defect, and the
control must fail on it.

Endpoints: **correctness** — each cue's removal breaches that cue's recorded threshold and no other
cue's row moves by more than its own tolerance; **completion** — every cue in the scene has a row,
every row has a capture, and the table's row count equals the scene's cue count, so a cue added
without a row is a red rather than an unclaimed artefact.

TDD: written first — `each_cue_breaches_only_its_own_threshold` (the per-cue independence leg);
`every_cue_has_a_threshold_row` (cue count equals row count); and
`a_cue_without_a_breach_is_dropped_from_the_claim` (a deliberately inert cue — one that changes no
cell — is reported as dropped, not silently retained).

Falsifiable control: `seed-w13-one-shared-threshold` — replace every per-cue threshold with the
single largest value in the table, so every cue "passes" regardless of what it does.
`each_cue_breaches_only_its_own_threshold` must fail naming the cues that no longer discriminate.
Second mutation `seed-w13-threshold-written-after-the-run` — the control script asserts the table's
content digest is recorded in the repository **before** the capture run and refuses when the table
is edited in the same commit as the capture that judges it; the mutation makes that digest check
pass unconditionally and must fail. Both restored byte-identically.

Proof: none. Grade `tested` — a recorded threshold is a measurement with a command, not a theorem.
No register row is owed.

Done: `cargo test -p intent-tui --test w13_cues`, `cargo clippy --workspace --all-targets -- -D
warnings`, `cargo fmt --all -- --check`, `cargo run -q -p intent-cli -- check --root .` and the
`w13` control group green, both mutations red by name and restored byte-identically;
`python3 scripts/test-counts.py --write` run for the new targets; the pre-registered table and the
commit its digest was recorded at both named in the closure notes; closure notes recorded at the wave
barrier.

Out of scope: the scene geometry itself (T1); the Bevy renderer and the other three scenes, all
deferred past M6 by `docs/ROADMAP.md` W13; a statistical significance threshold (these are
per-cell diffs against a committed baseline, not a sampled population — `docs/AESTHETIC.md` §5
calls for snapshot captures, and this task does not convert them into something else); and the
threshold for any cue T1 did not land.

**OWED: where the table lives and who writes each number.** A pre-registered threshold is a
lead-owned figure — the same rule `docs/EVOLVER.md` applies to a **PRE-REGISTER** parameter, and the
same reason the value cannot be chosen by whoever finds it failing. The lead must state (a) the
committed location for the table, (b) each cue's threshold, and (c) whether the table's digest is
recorded by hand in the closure record or derived from the commit the capture ran at. This task
cannot be worked from a threshold the implementer picked after seeing the diff.

## Acceptance

Each is a command with an exit status. None has been run for W13 at filing, because no W13 artefact
exists.

```sh
cargo test -p intent-tui --test w13_scene          # T1
cargo test -p intent-tui --test w13_cues          # T2
cargo test -p intent-tui --test w03b_captures     # the landed capture pattern, still green
cargo test -p intent-cli --test tooling_checks   # doc_roles, docs_paths, rfc_language
cargo clippy --workspace --all-targets -- -D warnings
cargo fmt --all -- --check
cargo run -q -p intent-cli -- check --root .
```

Acceptance criteria, each falsifiable by the control named above: the projection is a pure function
of its scene; every plotted point has a recorded source round; the bands carry the Evolver's
recorded figures; the scene renders at 80×24 and above as a summoned surface only and the calm check
still fails on it in the default frame; every cue has a pre-registered row, each cue's removal
breaches only its own threshold, and an inert cue is dropped from the claim rather than kept.

Obligations the implementing tasks inherit and MUST NOT silently drop: the `w13` group does not exist
in `crates/intent-cli/src/tooling/control_catalog.json` at filing, so the integrator registers it in
the same merge or the wave's controls are not runner-reachable (`AGENTS.md` §2); and
`scripts/test-counts.json` is frozen by the `test_counts` check, so each new test target is
registered by `python3 scripts/test-counts.py --write` in the same task.

## Out of scope

The three other scenes and the `bevy3d` renderer, all deferred past M6 by `docs/ROADMAP.md` W13;
the search-space scene's constellations and the memory graph's provenance colouring; any change to
`docs/AESTHETIC.md` or `docs/ARCHITECTURE.md`; the Evolver algebra in `docs/EVOLVER.md`; and the
`intent evolve readjudicate` receipt path, which is W08's and is read here, not re-derived.

**Document divergence, recorded and not resolved here.** `docs/ARCHITECTURE.md` §8's M5 milestone
exit names "`bevy3d` search-space + memory-graph scenes; Evolver dashboard showing the
self-improvement curve", while `docs/ROADMAP.md` W13 keeps the self-improvement curve alone and
defers `bevy3d` and the remaining scenes past M6. `AGENTS.md` §8 says a document that disagrees with
the direction is fixed by the document, so one of the two must change. This brief follows
`docs/ROADMAP.md` W13 because that is the delivery authority (`AGENTS.md` §8, stage 4) and W13 is
its parent; **the amendment to `docs/ARCHITECTURE.md` is owed and is not this wave's file to
write.** The lead owns it.

## Closure notes

Written by the integrator at the wave barrier. Empty at filing by design: a brief is not edited
after dispatch (`AGENTS.md` §3), and closure evidence belongs in this wave's closure record, which
does not exist at filing.