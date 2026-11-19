# Intent — aesthetic language

Status: design law for every surface. Normative language: RFC 2119/8174 keywords
(`docs/RFC-KEYWORDS.md`). Sources: `../sanguinehost.com/public/map.css` (the
site's own stated law), Persona 5 Royal (composition, motion, cut-ins), `../penglai`'s
ASCII-glyph 3D view (`../penglai/src/view/*`, `../penglai/docs/plan/view-readability.md`), and the harness studies
(omp's density, codex's markdown/diff, claude-code's streaming cells).

## 0. One sentence

Oxblood ground, blood-red life, gold structure, ivory text, violet for the rare thing —
calm by default, one deliberate flourish at the moment of decision, and reasoning kept
*out* of the main view.

## 1. Principles

1. **Calm transcript.** The main view MUST be the work: prompts, tool calls, results, diffs,
   answers. Reasoning MUST NOT appear as a feed.
2. **Reasoning is a fold, not a feed.** Each reasoning burst MUST collapse to a one-line chip
   (`▸ thought · 18 lines · 1.2k tok`). `Ctrl+T` expands it inline; there is no reasoning rail
   (W29). Expanded state MUST be remembered per session.
3. **One flourish per moment.** There MUST be exactly one cut-in per decision (plan approval,
   guard trip); an evolution round result renders as an inline one-line entry, not a cut-in.
   Everything else MUST stay quiet. (P5R cut-ins are earned, not ambient.)
4. **Structure through type and rule, not boxes.** Hierarchy MUST come from uppercase tracked
   labels, thin rules, and negative space; nested borders MUST NOT be used.
5. **Motion explains, never decorates.** Motion MUST carry information; a `reduced-motion`
   setting MUST disable all of it.
6. **ASCII is a first-class renderer.** The 3D view MUST read in pure glyphs (Penglai
   discipline) before Bevy MAY make it pretty.
7. **Every state has exactly one color.** Success/gold, active-human/ivory, live-agent/ember
   (fills use blood), warning/amber, failure/crimson (inverted, never plain text), rare/violet,
   external/steel-blue. No color carries two meanings. The red family is *ours*; blue is only
   ever the outside world.

## 2. Palette (24-bit, with 256-color fallback)

| Token | Hex | 256 | Use |
|---|---|---|---|
| `--oxblood` | `#120a0a` | 232 | app ground |
| `--floor` | `#1a0e0e` | 233 | raised surfaces, rows |
| `--ink` | `#eae0c8` | 230 | primary text |
| `--ink-dim` | `#8a8172` | 246 | metadata, timestamps |
| `--gold` | `#d4a753` | 179 | structure: rules, labels, focus, success |
| `--gold-dim` | `#6b552a` | 94 | inactive structure |
| `--violet` | `#7a60c8` | 98 | rare: new structural edit, evolution accept |
| `--crimson` | `#c0392b` | 124 | failure/denial — inverse block (ink on crimson) or rule, never plain text |
| `--amber` | `#e0a33a` | 178 | warning, within-noise-band, stalled |
| `--blood` | `#8f1d1d` | 88 | life fills and rules only (2.2:1 — never carries text) |
| `--ember` | `#d4614f` | 173 | live text/pulse: streaming, active session, hover (5.2:1) |
| `--maroon` | `#2a0e10` | 234 | raised panels, 3D scene ground, dithered fills |
| `--steel` | `#3d7ea6` | 74 | external systems only (MCP servers, non-Intent models) |

Rules: accent color ≤ 10% of glyphs on screen. Crimson is never used for decoration. Violet
appears only when the Evolver accepts a structural change (`ν > 0`) or a rare discovery is
surfaced.

## 3. Typography and layout

- **Mono everywhere** (the site law's Geist Mono as reference; terminal font is the user's
  choice). Proportional text is never mixed.
- **Labels:** uppercase, letter-spacing simulated with a space (`T A S K S`), gold.
- **Hierarchy:** one title band (session/round), one status line, one main pane. The default
  surface MUST be the transcript + composer + one status line; a persistent nav, inspector,
  companion or thoughts/events column MUST NOT exist, and a table view MUST NOT exist in the
  default state. Detail MUST be on demand only: an inline one-line entry that expands in
  place, or a `:` command view. This replaces W23's superseded “one surface, two densities”
  clause: **owner decision 2026-09-25** (`docs/DIRECTION.md`) cuts the persistent nav and
  inspector columns and the density toggle that revealed them. `design/check-calm.py` holds
  the default-state law (no `<aside>`, no nav/inspector column, no `<table>`); the normative
  keymap is `design/keymap.md`.
- **Composition:** 12/38/50 splits preferred; right-aligned numerals for scores; diffs use
  gold additions? No — additions `--ink`, deletions `--crimson`, context `--ink-dim`; a
  gold hunk header. The rest of the UI stays quiet so diffs carry the emphasis.
- **Corner plates** for overlays: oxblood glass (alpha), 1px gold at 22%, corner radius 1,
  drop nothing but a subtle darkening.

## 4. Bespoke moments (the Persona budget)

| Moment | Treatment |
|---|---|
| Tool call starts | one blood-red glyph pulse on the call line; the call folds to one line |
| Reasoning burst | collapsed one-line chip; `Ctrl+T` unfolds inline (no rail) |
| Plan proposed | `PLAN` cut-in: numbered steps, approve/edit/reject keys; queues behind a guard |
| Guard/policy trip | crimson cut-in with the exact rule and the fact that fired it; highest-priority modal surface, it preempts anything that holds focus and carries a live key echo |
| Evolution round result | violet inline entry: `round 7 accepted · +1.19pp · cost +2.1% · receipt 9f4c…`, expanding in place to raw samples; never a cut-in, never a table |
| Round settles | the accepted score is written to the one status line; the self-improvement curve redraws on demand |
| Detail request | an inline entry expands in place, or the `:` command line opens a view — this is the detail moment (W29) |
| Session ends | one-line summary plate: S, C, edits, receipts |

## 5. 3D / ASCII scenes

The scene graph MUST be shared; renderers MUST be interchangeable:

- **Glyph renderer (default, Penglai discipline):** pure function
  `scene -> glyphs(frame)`; half-block / braille density, camera-facing sprites, depth tint
  toward `--floor`, no animation that changes information. Tested with snapshot captures
  exactly like Penglai's view plans.
- **Bevy renderer (`bevy3d` feature):** bevy 0.17 + bevy_ratatui_camera 0.16 rendering the
  same scene into terminal cells (halfblocks strategy). Same camera model, no extra state.

Scenes:
1. **Search space** (Evolver): components as constellations, edits as orbiting nodes, score
   as radial height, accepted path in gold, pruned in `--gold-dim`, structural novelty violet.
2. **Self-improvement curve**: ΔS per round as a helix; floor and cost-rule bands shaded.
3. **Memory graph** (companion): provenance-colored nodes (human/agent/dream), edges by
   relation; violet for agent-authored.
4. **Attention orbit** (companion): scheduler lanes as rings, jobs as satellites.

## 6. Terminal constraints

- Color depth MUST follow: truecolor when `COLORTERM=truecolor`, else 256, else 16. 256
  indices: oxblood 233 (the red ground degrades to neutral — documented loss), maroon 236,
  blood 88, ember 173, gold 179, violet 98, steel 74, crimson 124, ink 230, ink-dim 246.
  16-color: gold→yellow, ember→red, violet→magenta, steel→blue. Failure MUST always be marked
  by inversion, never by hue alone.
- The UI MUST adapt at 80×24 minimum. The collapse ladder applies top-down until the frame
  fits; every step relocates information, it MUST NOT delete it. W29 retired steps 1–2 of the
  W23 ladder (nav → overlay, inspector → overlay): there is no persistent nav or inspector
  column to collapse.
  1. inline entries keep their one-line summary and defer the expanded detail; a long diff or
     raw sample collapses into its entry and stays readable through the `:` command view;
  2. titleband metrics (SCORE, COST/TURN, CACHE) → status line; the titleband keeps only the
     wordmark and the session id;
  3. the status line truncates right-to-left in reverse priority: the focus/key echo and the
     MODE field MUST survive; model, turn/elapsed and companion fields drop first;
  4. 3D scene becomes a 1-line sparkline; thoughts stay folded.
  Below 80×24 the console MUST refuse to render a second column rather than wrap.
- Contrast MUST meet (measured): `--ink` 14.9:1, `--gold` 8.8:1, `--ember` 5.2:1, `--ink-dim`
  5.1:1 on `--oxblood`; `--violet` 4.0:1 and `--steel` 4.4:1 are non-text accents and MUST be
  accompanied by a glyph; `--blood` 2.2:1 is fill/rule only. `--ink-dim` MUST NOT carry primary
  information.

## 7. The Nous layer (structure borrowed, palette refused)

The `NOUS-BRAND-BOOKLET-firstedition` establishes a language we adopt as Intent's default:
Courier-mono as law, 1-bit imagery, retro-computer chrome, and a rigorous type discipline.
Their palette is blue; ours is sanguine — we take the structure and leave the hue. It reads
as *serious instrument*, not toy — exactly the register Intent wants.

- **Typography law.** Body and UI: mono only (Courier/Geist-Mono lineage). Section labels in
  the booklet's form: `TYPOGRAPHY—COURIER NEW` → Intent uses `EVOLVER—ROUND 07`,
  `SESSION—WORKSPACE`, uppercased, one em-dash. Display type (round banners, welcome plate):
  a condensed serif wordmark rendered as half-block ASCII art — one `INTENT` banner, 6 rows
  tall, used on session open and evolution accepts, never as wallpaper.
- **1-bit imagery.** Dither ramps `░▒▓█` + half-blocks for photos/diagrams and the 3D glyph
  renderer; density is the depth cue (Penglai's rule, the booklet's texture).
- **Retro window chrome.** Tool calls render as little System-7 windows: title bar
  `□ tool · name` left, `×` right, 1px gold rule; scrollbar as `▐`; no drop shadows. Windows
  stack only inside the tool lane — never around the transcript (anti-box rule in §1.4).
- **Red is life.** Any live/agent-owned state (streaming, running tools, daemon presence,
  active session) uses the blood/ember reds; human-authored and settled states stay
  ivory/gold. Blue is reserved for the outside world: MCP servers, external models, anything
  not ours. Nous is blue; Intent is sanguine.
- **Voice.** Terse, declarative, all-caps labels; metadata as flavor (`ROUND 07 · 2026-09-25 ·
  LEVIATHAN`). The status line carries mode · model · context · spend · live streams; the
  former `— TOWARDS SELF-IMPROVEMENT` homage is cut by the 2026-09-25 calm-surface decision.
- **Copy rules.** Intent MUST NOT reproduce Nous logos, the wordmark glyphs, or booklet
  artwork; we borrow structure (type discipline, dither, chrome, blues), not assets.

## 8. Anti-patterns (MUST NOT ship)

- Raw chain-of-thought dumped into the transcript (omp's sea).
- Nested panels/boxes; double borders; gratuitous rounded corners.
- Emoji as status. (ASCII glyphs only: `▸ ◆ ● ○ ▁▂▃▄▅ ░▒▓`.)
- Animation without information; easing longer than 120 ms.
- More than one accent per state; red for anything but failure/denial.
- Widgets from the harness studies copied verbatim: Intent has its own language.

## 9. Console interaction law (direction D, staged)

- **Keymap.** The normative keymap is `design/keymap.md`; every rendered key MUST resolve to
  a keymap row (W23 control `design/check-keymap.py`; red on a deleted row or an undocumented
  key). Global keys (`Ctrl+T` fold, command line) MUST be distinct from modal keys
  (guard `a/d/g`, plan `a/e/r`). **A key that could mean
  "allow" and "approve" in different contexts MUST NOT be ambiguous**: at any instant exactly
  one focus owner exists, preemption follows the queue priority below, approval isolation
  holds within a scope (an approval-class key and a non-committal key MUST NOT share one
  physical key within a scope), and a modal key MUST NOT be live without its rendered key
  echo. `Esc` MUST NOT be bound to any deciding action.
- **Cut-ins.** Exactly one cut-in MUST be visible and focused at a time; the rest queue as
  one-liners with no live keys. Priority: guard > plan > evolution result. A guard cut-in
  MUST preempt whatever holds focus, and while any guard is pending — focused or deferred —
  no plan or evolution cut-in may take focus. An evolution result MUST NOT take focus
  (informational, no keys; in the calm surface it renders as an inline entry, not a cut-in).
  Resolving the focused cut-in promotes the next queued cut-in by
  priority; deferring returns focus to the composer while the cut-in keeps its queue
  position; `Esc` demotes the focused cut-in to a one-liner and MUST NOT resolve it. Text
  before and after the visible cut-in MUST NOT be occluded.
- **Time surfaces.** The turn fence carries the timestamp and Δ-since-last-message
  (`--ink-dim`); tool one-liners carry duration in the right slot; long actions show an ETA
  chip (predicted vs elapsed, amber past p95). Live timers are TUI-only (W24).
- **View state** (fold flags, scroll positions, expanded inline entries) MUST live in a session
  view-state file (one per session, beside the session store; exact path is an implementation
  decision for W03′), never in the event log: view state is machine-local, ephemeral, and not
  replayable, and writing it as events would fork logs and break resume/fork determinism.
  Resume restores it; a fork MUST NOT inherit it (a fork starts from defaults); deleting the
  file is the reset path. The file MUST carry a version field and MUST NOT contain
  conversation content or pending decisions — the deferral queue is session/approval state,
  so deleting view state MUST NOT drop a pending approval.
- **Staging.** An inline detail view, chip or scene MUST NOT render without its datasource,
  and empty states MUST NOT fabricate numbers.
