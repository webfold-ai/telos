# W03b — UI-DRIVE: screenshots and input driving (CLI, MCP, decision endpoint)

Owner request, 2026-10-04: "we need an operately item for driving the UI w/ screenshots
via MCP, CLI or the decision endpoint ... Maybe architecture for all the above." Board
rows: UI-DRIVE and UI-DRIVE-ARCH (project intent, milestone M1). This brief is the
architecture those rows ask for; dispatch extracts the tasks at the end.

Why: every first-contact UX failure this week was invisible to every text gate — the
goldens capture plain text, not the frame a human sees; the only visual evidence is the
owner's manual screenshots. A model that cannot see the frame cannot review the frame.

## One core

Frame capture is **the renderer itself, not a terminal scrape**. The TUI already folds a
session to a styled cell buffer ([`render_buffer`], `crates/intent-tui/src/render.rs`):
one pass over cells yields glyph, foreground, background and attributes exactly as drawn.
v0 therefore needs no terminal parser and no new dependency:

1. build the frame (`SessionView` from a recorded log, or from the live shell);
2. write it as a self-contained SVG (one `<text>` run per styled cell run, monospace,
   colours inline) — text, viewable in any browser, diffable, model-readable;
3. `--png` shells out to `rsvg-convert` or ImageMagick `magick` when present (both are
   installed on the owner's machine); the converter is named in the output and its
   absence is a typed refusal, never a silent skip.

Determinism: the frame is a function of (tree hash, binary hash, log, width×height,
scroll/selection state); same inputs ⇒ same SVG bytes modulo the converter step. The
manifest records all five. Font metrics are the one named tolerance and apply only to the
PNG leg.

## Surfaces over that core

- **CLI** — `intent ui shot --run <dir> [--turn N|--scroll N] [--width W --height H]
  --out <path.svg|.png>` and `intent ui shot --capture pty:<cmd> …` for a live spawn
  (needs a terminal-buffer parser, deferred to its own task with the dependency decision).
- **MCP** — `ui.capture` and `ui.drive` tools in `crates/intent-mcp`, thin wrappers over
  the same core: the MCP server never re-implements the pipeline, and a capture returns
  the SVG path + manifest hash.
- **Decision endpoint** — the guard/approval surface over HTTP on the E9 daemon
  (`docs/waves/w09-daemon.md`): a decision (`allow once` / `allow window` / `deny`)
  delivered without a terminal, idempotent by decision id, authorised by the daemon's own
  posture and named in `docs/TRUST.md`.

## Controls

- **PNG/SVG compare**: a seeded render defect (e.g. drop the guard rule) changes the
  frame; the capture differs from the recorded shot and the named test reddens.
- **Drive**: a wrong key script reddens the drive test; a right one reproduces the
  recorded frames.
- **Endpoint**: an unauthorised decision is refused by name (trust-boundary row).

## Tasks (dispatch extracts each with files + gate + control)

- UI-DRIVE/T1 — capture core: `intent ui shot` (replay -> SVG, optional PNG via a named
  converter). Files: a new `ui_cmd.rs` under `crates/intent-cli/src/`, one `main.rs` arm;
  no new dependencies.
- UI-DRIVE/T2 — live capture + drive: spawn under a pty, scripted keys, resize, quit;
  requires the terminal-parser dependency decision (Architecture-owned).
- UI-DRIVE/T3 — MCP surface: `ui.capture` / `ui.drive` over the core.
- UI-DRIVE/T4 — decision endpoint on the daemon + the trust row.
- UI-DRIVE/T5 — first use: capture the M1 demonstration flow into `artifacts/ui/` as
  W03b closure evidence, and one frame per IL row before/after.

Out of scope for v0: web UI capture, remote session driving, concurrent drive, and any
rasteriser dependency in-tree.
