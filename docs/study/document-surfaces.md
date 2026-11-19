# Documents, knowledge and their surfaces — evidence

> Evidence — not normative (`docs/RFC-KEYWORDS.md` §4). Nothing here is a requirement; it is
> the measured ground truth and the option survey the W31–W33 briefs must argue from.

Extracted 2026-09-25 by read-only inspection of this host (`~/.claude`, `~/.config/opencode`,
`~/.codex`, repo `.opencode/`, `AGENTS.md`) plus the vendor source already read into
`docs/study/opencode.md`, `docs/study/codex.md`, `docs/study/omp-claude-code-usage.md`,
`docs/study/hermes-openclaw-usage.md`, `docs/study/oh-my-pi.md`, `docs/study/reasonix.md` and
`docs/study/syndesi.md`. Only counts, paths, sizes and structural patterns were read; no file
contents and no secret material are reproduced. Where a number comes from a moving store, it is
a snapshot with its path and the command class that produced it.

## 0. Why this study exists

`docs/DIRECTION.md` (2026-09-25) makes the operator's desk five summoned surfaces — Chat,
Agents, Knowledge, Documents, Notes — and names the two anti-patterns explicitly: memories the
owner *cannot account for*, and reviewing a file requiring *another application*. This document
supplies the ground truth for both: what actually exists on the machine today, what renders
Markdown/LaTeX/KaTeX in a Rust terminal, and how each incumbent surfaces files and memories.

## 1. Memory-sprawl audit (ground truth)

### 1.1 What exists, and where

| Store | Path | Artifact | Count (snapshot) | Written by | Reviewable today |
|---|---|---|---|---|---|
| Claude Code project instructions | repo trees under `~/Workspace/**` | `CLAUDE.md` | 25 files | operator + agent, committed to each repo | yes, as normal source in git |
| Agent instructions (OpenCode/Codex/others) | repo trees under `~/Workspace/**` | `AGENTS.md` | 144 files (26 at a repo root) | operator + agent | yes, as source, but no index across repos |
| Other instruction files | repo trees | `GEMINI.md` / `copilot-instructions.md` | 2 / 4 | operator + agent | yes, as source |
| Claude auto-memory | `~/.claude/projects/<escaped-path>/memory/` | `*.md` + `MEMORY.md` index | 20 `memory/` dirs, 319 files, 303 with YAML frontmatter, 16 `MEMORY.md` | Claude Code memory tool (agent self-write) | only by knowing the hidden path; no cross-project browser |
| Claude session transcripts | `~/.claude/projects/*/*.jsonl` | session JSONL | 369 transcripts, 27 project dirs | Claude Code runtime | not a surface |
| Claude history / plans / tasks / snapshots | `~/.claude/history.jsonl`, `plans/`, `tasks/`, `file-history/` | prompt history, plan md, task json, file snapshots | 10,242 lines; 5 files; 40 files; 2,523 snapshots (23 sessions) | Claude Code runtime | no |
| Claude synced skills | `~/.claude/skills/synced/` | skill bundles | 206 files | skill sync mechanism | no |
| OpenCode agents | `~/.config/opencode/agent/` | agent defs `*.md` | 9 files (5 active, 4 `.disabled`) | operator | by reading the files |
| OpenCode global config | `~/.config/opencode/opencode.jsonc`, `cli.json`, `service.json` | config JSON | 25 keys; `service.json` holds a secret by value | operator + app | partial (no per-key provenance, `docs/study/config-ux.md`) |
| OpenCode instruction store | `~/.local/share/opencode/opencode.db` | SQLite blobs | 239 `instruction_blob`, 209 `instruction_state`, 0 `instruction_entry`; 992 sessions, 67,209 messages, 292,396 parts; 7 `credential` rows | OpenCode runtime | no entry-level addressability |
| OpenCode repo extensions | `<repo>/.opencode/` (3 repos) | agent/command/glossary/skills md | `command/` 8 md, `skills/` 2 `SKILL.md` | operator | yes, as source |
| Codex memory | `~/.codex/memories/` | `MEMORY.md` (558 lines), `raw_memories.md` (1,306), `memory_summary.md` (113), 22 `rollout_summaries/*.md`, 1 `extensions/ad_hoc` | 80 files | Codex consolidation job (agent) | only by reading markdown |
| Codex memory index | `~/.codex/memories_1.sqlite` | tables `stage1_outputs` (22), `jobs` (42), `consolidation_progress` (1) | 266 KB | Codex consolidation job | no |
| Codex history / state | `~/.codex/history.jsonl`, `.codex-global-state.json` (×2 with `.bak`), `logs_2.sqlite` | prompt history, global state, logs | 337 lines; 864 KB ×2; 98 MB | Codex runtime | no |

Instruction/memory markdown artifacts alone total roughly **574 files** (25 `CLAUDE.md`, 144
`AGENTS.md`, 2 `GEMINI.md`, 4 `copilot-instructions.md`, 319 Claude auto-memory files, 80 Codex
memory files) spread across three hidden stores and dozens of repos, plus 206 Claude synced skill
files and 9 OpenCode agent definitions.

### 1.2 What makes them unaccountable

1. **Provenance exists but is not surfaced, and is incomplete.**
   - Claude memory frontmatter carries `metadata.type`, `metadata.node_type` and
     `metadata.originSessionId` (294 of 319 files) — a session UUID. Only 48 files carry
     `metadata.modified`; there is no author/model, no evidence reference and no timestamp for
     the other 271. The join to the session JSONL is *possible* (the transcript exists) but no
     surface performs it, and the UUID is not a time.
   - Codex memory is richer (`cwd` 63, `task` 62, `updated_at` 44, `rollout_path` 44, `thread_id`
     22, `git_branch` 12) but those are agent-internal filenames; there is no UI that answers
     "why does the agent know this?".
   - OpenCode stores the AGENTS.md aggregate as `instruction_blob`/`instruction_state` rows with
     **zero** `instruction_entry` rows — individual fragments are not individually addressable.
2. **No supersedes chain.** A memory that contradicts an older one leaves no link; the Claude
   store has `type`/`node_type` but no `supersedes` edge, and Codex has none. There is no
   "this replaced that, on this evidence" record anywhere.
3. **No evidence link.** None of the three connects a memory to the tool result, file or user
   message that justified it. A memory is an assertion with an origin, not an argument.
4. **Duplication without an index.** `AGENTS.md` is repeated 144 times, 26 of them at a repo
   root, with nested copies per package; `CLAUDE.md` repeats per project. No dedup, no
   cross-repo search, no canonical home.
5. **Mixed authorship in one namespace.** Operator-written and agent-written text sit in the same
   files/dirs with no class marker; nothing today distinguishes "the operator told me" from "I
   inferred this last Tuesday".
6. **Secrets sit beside the memories.** `~/.claude/.credentials.json`, `~/.codex/auth.json` and
   `~/.config/opencode/service.json` (a plaintext secret, per `docs/study/config-ux.md` §3.1)
   are siblings of the memory stores, and the OpenCode DB has a 7-row `credential` table. Any
   "browse all the files" surface is therefore a secret-exposure hazard and must inherit the
   redaction rules of `docs/DIAGNOSTICS.md` §0.

**Consequence for design.** The problem is not the absence of memory — it is the absence of a
*rendering* of memory with source, evidence, author, time and supersession. The files are
sufficient raw material; W32 is an interface over them, not a new store (consistent with W10's
"files + SQLite index" in `docs/ROADMAP.md`).

## 2. Rendering-options research (Markdown + code + LaTeX/KaTeX in a Rust terminal)

### 2.1 Concrete options surveyed

| # | Option | What it is | Where it is strong | Where it is weak |
|---|---|---|---|---|
| A | **TUI-native markdown + Unicode math** | `pulldown-cmark` AST → `ratatui` `Text`/spans; `tui-markdown` is the closest crate; `syntect` (with `fancy-regex`) or `two-face` for fenced code; Unicode approximations for math | universal (any UTF-8 terminal), pure Rust, offline, cheap, **text cells map to source ranges** | no 2-D math layout; `tui-markdown` is self-described experimental with partial tables/footnotes and no incremental renderer |
| B | **Image protocol (sixel / kitty / iTerm2)** | typeset math or whole pages rendered to an image and emitted via `ratatui-image` | print-quality math; works for any typeset content | patchy terminal support; opaque cells; no text selection/copy; multiplexer re-emit; needs a rasteriser and fonts |
| B1 | **External typesetter → image** | `typst compile --format svg` (self-contained ~15 MB binary, offline) then rasterise → B; LaTeX→SVG only with a full TeX install | best fidelity per byte of source | a second binary (and for LaTeX a TeX distribution, hundreds of MB); a process spawn per equation unless cached |
| C | **Local HTML preview with annotation sync** | local page using KaTeX + highlight.js, opened by Intent; anchors synced back over a file/IPC channel | real KaTeX fidelity; browser-grade scroll/selection | a **second surface and usually a second application**; JS runtime/localserver; breaks the calm-surface "one surface" rule and risks the "no second editor" rule itself |
| D | **Hybrid** | A by default; B as an opt-in escalation for display math on capable terminals; C as an export/debug escape hatch only | tiered fidelity without making the fragile path mandatory | must be capacity-detected and must degrade to A visibly, never silently |

### 2.2 Decision matrix

Fidelity is split because the axes trade off differently.

| Option | Prose / tables / code fidelity | Math fidelity | Terminal support | Dependency weight | Offline | Latency | Input / scroll / selection | Annotation anchoring |
|---|---|---|---|---|---|---|---|---|
| A TUI-native + Unicode | med–high (`tui-markdown` experimental; own wrapping) | low–med (no stacked/2-D) | **universal** | **low** (pure Rust, `pulldown-cmark` + `syntect`/`unicode-width`) | **yes** | **low** (per-frame spans) | native scroll; **text selection needs our own range model** | **strong** — cells ↔ byte ranges |
| B Sixel/kitty image | high | high | **fragmented** (Alacritty/Konsole ✗; tmux re-emit) | med (image + encoders + fonts) | yes | med (encode + re-emit) | no text selection over the image | **poor** — opaque cells |
| B1 typst → image | high | **highest** | as B | **high** (external binary; TeX much worse) | yes | med–high (cold compile) | as B | poor |
| C HTML preview | **high** | **highest (KaTeX)** | needs a browser/JS | **high** (server/webview, JS assets) | yes if assets vendored | low render, process spawn cost | **best** | good (DOM range → anchor) |
| D Hybrid (A + opt-in B/C) | as A | as A with escalation | A always | A + optional features | yes | A fast path | as A | as A |

### 2.3 Honest weaknesses of the ecosystem

- **`tui-markdown` is a proof of concept.** Its own docs say so; it has no incremental/streaming
  renderer, and tables, footnotes and nested wrapping are partial. Codex wrote its *own*
  incremental Markdown renderer for exactly this reason (`docs/study/codex.md` §TUI: syntect plus
  an "incremental streaming renderer" with code-fence/math/mermaid holdback). A Documents viewer
  that must stream an agent-written doc cannot assume `tui-markdown` gives it that.
- **No crate gives a source-span map.** The anchor feature (highlights to content hashes) needs a
  mapping from rendered cells back to source byte ranges. Neither `tui-markdown` nor `ratatui`
  offers it; it must be built and owned.
- **`syntect` defaults to Oniguruma (a C dependency) and carries a load cost.** `fancy-regex`
  avoids the C dep; `two-face` supplies the modern theme set. Tree-sitter is the higher-fidelity
  alternative but costs a grammar per language and pins parser ABIs — and `docs/ROADMAP.md` §8
  defers full LSP past M6, so tree-sitter buys little until then.
- **Unicode math cannot lay out 2-D.** Stacked fractions, matrices, `align`, and big operators
  with limits are approximations at best; glyph coverage depends on the terminal font. The
  `pi-terminal-math` package shows the practical ceiling: fractions, roots, sums, limits, Greek
  and operators, with unsupported input deliberately "visible as source text". Intent should copy
  that failure mode: never silently mangle math.
- **Image protocols are not universal.** `ratatui-image`'s own compatibility matrix: Kitty,
  Ghostty, foot, xterm and mlterm work; WezTerm only via iTerm2 (bug-prone); **Alacritty and
  Konsole do not support sixel**; a sixel fork exists but is unmerged. Inside a multiplexer the
  image must be re-emitted or it is lost on scroll, and images do not participate in text
  selection or copy. This rules B out as the *default* review path.
- **There is no Rust KaTeX.** KaTeX is JavaScript; using it implies a JS runtime or a browser.
  `latex2mathml` plus a MathML→Unicode fallback is the only pure-Rust approximation; Typst is the
  only credible offline typesetter with a Rust callable path, and even that is best invoked as a
  binary (crate `typst-svg` pulls the whole compiler).
- **Terminal text is not typography.** Wide/emoji/CJK width tables and combining marks still
  misalign; any math or table layout must be recomputed per terminal width, and a resize
  invalidates it.

**Ecosystem verdict (evidence, not a decision).** Only option A satisfies "offline, pure Rust,
every terminal, annotatable, latency-cheap" at once. Its cost is math fidelity; options B/B1/C buy
fidelity by giving up universality or the single-surface rule. W31's rendering decision should be
pre-registered on that trade-off, not on fidelity alone.

## 3. Incumbent prior art — files, docs and memories today

| Incumbent | File browser | Doc viewer | Editor | Memory surface | Review needs a second app? |
|---|---|---|---|---|---|
| **Claude Code** | none in the TUI; files appear as inline `Read` tool output | none beyond terminal text | diff-approval only; real edits happen in another editor | none: memory is hidden files; `/memory` opens a file | **yes** — reading/reviewing at scale and every non-trivial edit |
| **OpenCode** | none; custom TUI components (`docs/study/opencode.md` §8) | terminal Markdown with a merman Mermaid renderer and latex, braille sparkline | spawns `$EDITOR`; Zed SQLite/ACP integration; **v2 has no LSP runtime** | `AGENTS.md` aggregate with mid-conversation updates; skills in `.opencode/skills` and config paths | **yes** for edits (spawns an external editor); memory is files |
| **Codex** | command/file search popups (`docs/study/codex.md` §TUI) | the best incumbent renderer: ratatui + syntect/two-face, **incremental streaming Markdown** with code-fence/math/mermaid holdback, inline HTML visualisations | `apply-patch` with diff summaries; no in-TUI editor | consolidation job writes `~/.codex/memories/*` and `memories_1.sqlite`; no provenance UI | **partly** — docs render in-harness, but memory inspection is `cat` |
| **oh-my-pi** | TUI with markdown/editor/per-tool renderers; URI scheme `agent:// memory:// skill:// mcp://` | in-harness renderers | in-TUI editor | `memory://` URI as a first-class namespace | no (reference design; `docs/study/oh-my-pi.md` §UI) |
| **Syndesi** | artifact/drawer model | not studied | not studied | Markdown vault memory (`src/memory.rs`) + hcom edges (`docs/study/syndesi.md`) | n/a |
| **Reasonix** | n/a | n/a | n/a | memory split: stable policy + standing instructions in the system prompt, dynamic facts in a per-turn session-context snapshot; `memory_changed` is a named cache-break reason (`docs/study/reasonix.md`) | n/a |
| **Hermes/OpenClaw** | n/a | n/a | n/a | prompt-size by system/skills/memory/user/tool-schema; rollout rollups (`docs/study/hermes-openclaw-usage.md`) | n/a |

Key observations:

1. **No incumbent has a file browser.** The closest are Codex's file-search popups and
   oh-my-pi's renderer set. Every incumbent leaves "see the repo tree and open a file" to the
   shell (and a second editor).
2. **Codex is the only one whose docs renderer is a first-class TUI subsystem**, and even it
   surfaces memories only as files. Intent can adopt the incremental-renderer *lesson* without
   copying the renderer.
3. **The URI-as-namespace idea is prior art** (oh-my-pi's `memory://`) and matches Intent's
   habit of naming provenance classes; the Knowledge surface can use the same vocabulary.
4. **Reasonix already prices memory as a cache break** (`memory_changed`). Any Knowledge write
   that changes the prompt prefix must be priced, per `docs/DIRECTION.md` non-negotiable 9.

## 4. What this implies (analysis, non-normative)

- The audit says the account problem is a *surface* problem: the raw provenance mostly exists
  (session ids, rollout paths, timestamps) and is not rendered, and where it does not exist
  (evidence links, supersedes chains, authorship class) W32 must add it at write time, not
  invent it at read time.
- The rendering survey says the default is TUI-native text with a source-span map; image
  protocols and an embedded browser are escalations, and an embedded browser is the one option
  that most directly re-creates the "second application" anti-pattern the owner rejected.
- The prior-art survey says "file browser + reader + basic editor + notes" would already exceed
  every local incumbent; the bar for W31 is the no-second-editor rule, not fidelity parity with
  a renderer we do not need.
