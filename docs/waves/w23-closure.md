# W23 closure — surface interaction law

Status: **closed 2026-09-25**. Branch `w23-interaction-law` merged into `main` as `b192ce8`;
no Rust changed; `docs/AESTHETIC.md` §3/§6/§9 amended by the integrator from the wave's A1–A5.

## Merged commits

- `fc4a9e5` keymap · `f46988d` amendments · `5d43201` annotations · `5d0100a` control
- `86be0a2` reviews — DeepSeek and MiMo, both **block**
- `7831c52` fix — control v3, guard-focus invariant, corrected amendments/annotations;
  A1–A5 applied to `docs/AESTHETIC.md`
- `eaf126a` rechecks — both reviewers **unblock**
- `7ed5212` control v3.1 — any-tag key markup refused; strict queue ancestry

## Controls

`design/check-keymap.py` green on the live design (14 rendered tokens). A 22-case mutation
battery reddens on every defect and returns green on restore: attribute/extra-class/
single-quote/uppercase key spans with their row deleted; `<kbd>`; `<b class="key">`;
lowercase and digit chords; self-closed stray `<div class="inspector" />` (inert, no
allow→ask flip); `.queue` outside `main`/inspector and `.queue` inside a composer inside
`main` (loose); swapped Key/Scope columns; rendered reserved `Ctrl+C`; deleted law row;
renamed priority line; unmatched close tag; Esc action rewritten to decide; pinned key
removed. `scripts/gates.py` green; `--controls` all red as required.

## Reviews and dispositions

- **DeepSeek** — block: exact-literal key matcher, fail-open scope inference, Esc-action
  rule; recheck: **unblock** (all three addressed; residuals noted).
- **MiMo** — block: markup variants, tag-stack desync + guard→ask flip, Tab/pointer escape
  from a pending guard; recheck: **unblock** (all verified).
- Non-blocking items were addressed in the fix (table validation, comments/attributes
  excluded from notation, full priority line, reserved rows, `:` composer scope, coverage
  map anchored structurally, ANN corrections).
- **GLM exclusion note.** The wave's implementer session was GLM-family before the owner's
  2026-09-25 exclusion (`docs/DIRECTION.md`). No GLM artifact is counted as a review; every
  post-exclusion change was integrator-authored and reviewed by DeepSeek + MiMo.

## AESTHETIC amendments applied

- **A1** §3 hierarchy: “rail” defined; Sovereign/Operator surfaces; `Ctrl+N` nav and `Ctrl+P`
  inspector overlays until the W28 registry.
- **A2** §6 80×24 collapse ladder (six steps; focus/key echo MUST survive truncation).
- **A3** §9 keymap: pointer to `design/keymap.md`, restored “MUST NOT be ambiguous”.
- **A4** §9 cut-ins: exactly one visible **and focused**; guard-pending blocks promotion;
  defer returns focus to the composer; `Esc` never resolves.
- **A5** §9 view state: file semantics; no conversation content **or pending decisions**.

## Proof

None owed (surface wave, no Rust). `docs/PROOF.md` unaffected.

## Residuals (non-blocking, recorded)

- Duplicate `.queue` containers in one named container are not rejected (the control does
  not count containers).
- Chord resolution is case-sensitive (`ctrl+t` reddens fail-closed rather than resolving).
- Runtime behaviour — focus plates, echo replacement frame-timing, key-repeat swallowing —
  is text-law until the TUI exists (W03′/W28).
- Terminology `round-result` → `evolution result` harmonised in `ROADMAP.md` /
  `design-synthesis` in this closure commit.

## Budget

Within the wave's declared ceiling; all agent probes bounded.
