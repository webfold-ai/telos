# W31 — Documents

Status: filed, dispatchable after the W05/W26-fix merges (they own surface files this wave touches).
Design: `design/documents-design.md` is the authoritative spec; this brief is the contract.
Parent: `docs/ROADMAP.md` W31. RFC 2119/8174 (`docs/RFC-KEYWORDS.md`).

## Goal

Reading, reviewing and annotating a file inside Intent, without a second application: a file
browser, a text reader with a cell↔byte span map, a Markdown/LaTeX/KaTeX viewer (the pre-registered
Tier A decision), notes anchored to content hashes, and a minimal editor with a stale-write guard.
"No second editor" (owner decision) is the acceptance that matters.

## Entry

W03′ shell (plates, focus, keymap law), W02 content-hash anchors (the same vocabulary, D10),
W05/W25 merged (surface arms). W12 tokens are a styling dependency only — do not block on them;
use the existing palette constants and flag any missing token.

## Files owned

A new `notes/**` module under `telos-core/src/` (record model, anchor rule, append-only
store); a new `documents/**` module under `crates/intent-tui/src/` (browser, reader, span map,
viewer, editor plate, notes rendering); additive tool registration for `notes`; tests; a new
`w31-controls.py` under `scripts/`; `justfile`; `design/keymap.md` + pins if any key is added.

## Tasks

- **T1 Rendering decision (pre-registered).** Adopt Tier A from the design §5.1/§5.3: parse
  Markdown with `pulldown-cmark` into an Intent-owned AST, render to `ratatui` spans, highlight
  code with `syntect` + `fancy-regex` + `two-face` (no Oniguruma), lay out common math in Unicode
  with `latex2mathml` as fallback. Unsupported math MUST render as its source text, byte-identical
  (never a mangled approximation). Tiers B/C are opt-in, capability-detected, and MUST NOT be in
  the default path or required by any gate.
- **T2 Span map (the load-bearing part).** Own the rendered-cell ↔ source-byte-range map; selection
  → byte range reproduces the selected text exactly; the anchor uses the W02 content hash.
- **T3 Browser.** Files listed with provenance; a known credential store MUST NOT be listed and a
  secret MUST NOT be echoed; no child process in the default path (`$EDITOR`/`xdg-open` seeded
  defect reddens).
- **T4 Reader + viewer.** Raw-source toggle; identical render at the same width across runs;
  layout cache invalidated on resize; the surface is summoned and yields to guard cut-ins.
- **T5 Notes model.** Record shape per design §6.1; validation on open is fresh / relocated /
  orphaned with `relocate` records, never a silent drop or a guessed re-attach (D4); every
  rendered record carries author+session+time or MUST NOT render (D5); curation produces
  supersede/retract records (no hard deletes; operator-only purge with a receipt).
- **T6 Editor.** Atomic save (temp + rename), diff preview before write, stale-write guard that
  refuses if the on-disk hash changed since open, an `edit` event with before/after hashes, and
  the same revision hash vocabulary as the note anchor (D10).
- **T7 Notes tool + events.** A thin `notes` tool (`list`/`add`/`reply`/`relocate`) over the same
  store, emitting a `note` event; agent-authored records labelled `author=agent:<session>`,
  policy-gated (the W10 gate is an interface here; W10 implements it; an agent MUST NOT retract or
  supersede an operator record).
- **T8 Calm integration.** Summoned plate only; no persistent chrome, tabs, tables or rails; one
  focus owner with a visible echo; the guard plate wins focus; any added key amends
  `design/keymap.md` and its pins.

## Controls

The design's seeded-defect set is the checklist, implemented as `w31-controls.py`:
D1 span-map round-trip (off-by-one reddens), D2 math honesty (unparsable math mangled ⇒ red),
D3 no external process (seeded spawn ⇒ red), D4 anchor rule (silent drop/mis-attach ⇒ red),
D5 provenance required, D6 stale-write guard, D7 secrets not browsable, D8 plate yields to guard,
D10 one hash vocabulary; plus §5.4 R1–R4 (span round-trip, math, no-process, width determinism).
All controls seeded and red-on-removal with restoration in `finally`.

## Acceptance

A document can be opened, read, annotated, edited and saved without any other application; the
default path spawns no child process; anchors round-trip and changed files relocate or orphan
visibly; the note store replays append-only; `cargo fmt/clippy/test --workspace`,
`python3 scripts/gates.py`, the W31 control script, and the design controls
(`check-calm`, `check-language`, `check-keymap`) are green.

## Proof

The anchor rule is a data invariant (tested); hashing is an encoding boundary. Register a
`#[pure_core]` candidate only if a pure decision function emerges (e.g. anchor resolution as a
finite-state predicate); no Aeneas claim without extraction.

## Out of scope

Tier B/C as defaults; embedded browser or localhost server; LSP/code actions; multi-buffer IDE
tabs; tree-sitter grammars; WYSIWYG/CRDT; PDF/image annotation; hosted note sync; a KaTeX-in-Rust
port. The artifact matrix (HTML, LaTeX/KaTeX, Mermaid, PDF rendering in-plate) and the
modern-editor build-out are **W35** — the design §5.5 lane extends the viewer this wave settles;
it MUST NOT change the W31 default path (no child process for text/Markdown, Tier A) or block
this wave.
