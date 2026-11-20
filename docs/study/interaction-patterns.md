# Interaction patterns — coding agent harnesses

Status: **evidence — not normative**. Study documents are evidence and MUST NOT be cited as
requirements (`docs/RFC-KEYWORDS.md` §4). This survey records how reference coding agents handle
interactive agent loops, steering, permissions, transcript layout, and UI testing. Its purpose
is to supply direct empirical ground for Intent's interactive surface work (W03b,
`docs/waves/w03b-live-session.md`) and UI test architecture.

Citations to sibling checkouts in `/home/socol/Workspace/` are marked by repo prefix:
`oh-my-pi`, `ptyktos-coding-agent`, `opencode-v2` (v2.0.14), `opencode` (v1), `codex` (openai/codex @
2026-09-25), `claude-code` (unofficial mirror; architectural reference only), and `hermes-agent`.
Existing Intent studies built upon: `docs/study/opencode.md`, `docs/study/oh-my-pi.md`,
`docs/study/codex.md`, `docs/study/omp-claude-code-usage.md`, `docs/study/hermes-openclaw-usage.md`,
`docs/study/comparison-protocol.md`, and `docs/study/harness-effect.md`.

---

## 1. Reasoning display

Intent's architectural law is "Reasoning is a fold, not a feed" (`docs/ARCHITECTURE.md` §1.10).
A model's reasoning burst MUST collapse to a chip by default, and expansion MUST be explicit view
state. Incumbent harnesses split sharply across three distinct presentation strategies: streamed
scrollback feed, modal/status extraction, and collapsed disclosure chips.

### 1.1 oh-my-pi and ptyktos: the streamed feed

In oh-my-pi and ptyktos-coding-agent, thinking is streamed directly into the transcript as an
append-only feed by default.
- Implementation: oh-my-pi/packages/tui/src/chat/assistant-message.ts:174-178 declares:
  *"The exception is the leading run of visible thinking blocks: raw thinking only ever appends,
  so its frozen Markdown prefix publishes as append-only stable rows (`AppendOnlyTranscriptBlock`)
  and can retire into native scrollback while the block still streams — a long reasoning trace
  is no longer clipped to the mutable viewport."*
- Animation and speed: While generating, an animated starburst cycles through 8 glyphs
  (`THINKING_DOTS_FRAMES = ["✻", "✼", "❉", "❊", "✺", "✹", "✸", "✶"]`,
  oh-my-pi/packages/tui/src/chat/assistant-message.ts:86-94) and displays a smoothed tokens/sec gauge
  driven by `SpeedTracker` (lines 111-145).
- Formatting: oh-my-pi/packages/tui/src/chat/thinking-display.ts:4-32 uses an incremental line-fold
  cache (`formatThinkingForDisplay`) supporting a `proseOnly` mode that truncates raw thinking to
  first/last non-blank lines with ellipses (`...`).
- Suppression: Hiding thinking is not the default. The CLI provides `--hide-thinking` as an opt-in
  flag (oh-my-pi/packages/coding-agent/test/cli-hide-thinking-flag.test.ts:7-47;
  ptyktos-coding-agent/packages/coding-agent/test/cli-hide-thinking-flag.test.ts).
- Consequence: Without `--hide-thinking`, verbose thinking outputs (often 2k–16k tokens) stream
  directly across the terminal, overflowing native scrollback buffers and pushing preceding tool
  and user context completely out of view.

### 1.2 OpenCode (v2): dual show/hide modes with summary extraction

OpenCode v2 treats thinking as a collapsible block governed by a toggleable mode:
- Configuration: `ThinkingMode = "show" | "hide"` (opencode-v2/packages/tui/src/context/thinking.ts:1-20).
- Component: opencode-v2/packages/tui/src/routes/session/message-parts.tsx:20-91 (`ReasoningPart`).
- Default behavior: In hide mode (`ctx.thinkingMode() === "hide"`), local signal `[expanded, setExpanded]`
  defaults to `false` (lines 31, 37). The block renders only a single header line:
  `<ReasoningHeader toggleable={inMinimal()} open={!inMinimal() || expanded()} done={isDone()} title={summary().title} duration={Locale.duration(duration())} />`.
- Title extraction: opencode-v2/packages/tui/src/context/thinking.ts:9-14 extracts reasoning headers
  using the regular expression `/^\*\*([^*\n]+)\*\*(?:\r?\n\r?\n|$)/`. If the provider stream begins
  with a bolded title (standard in OpenAI Responses API), that title is placed directly into the
  header chip.
- Interactive expansion: Clicking the header toggles `expanded`. Only when expanded (or when
  `thinkingMode === "show"`) is the full markdown body rendered inside a bordered box with muted
  foreground color (`SplitBorder`, muted text style, lines 68-87).

### 1.3 Claude Code: collapsed chip with keyboard expansion

Claude Code collapses thinking blocks by default in interactive terminal sessions:
- Component: claude-code/src/components/messages/AssistantThinkingMessage.tsx:19-85.
- Suppression: If `hideInTranscript` is true, the component returns `null` (lines 36-38).
- Default collapsed presentation: When not in transcript mode or verbose mode
  (`!isTranscriptMode && !verbose`, lines 39-58), it renders a single-line chip:
  `<Text dimColor={true} italic={true}>{"\u2234 Thinking"} <CtrlOToExpand /></Text>`.
- Expansion: Expanded full markdown (`<Markdown dimColor={true}>{thinking}</Markdown>`, line 69) is
  rendered only when explicitly triggered via verbose mode or transcript exploration (`Ctrl+O`).

### 1.4 Codex: status line extraction and summary cells

Codex does not stream raw reasoning into the transcript viewport during generation:
- Streaming handling: codex/codex-rs/tui/src/chatwidget/streaming.rs:302-345 (`on_agent_reasoning_delta`).
  Incoming reasoning deltas are accumulated into `self.reasoning_buffer`. It extracts
  `latest_summary_line(&self.reasoning_buffer)` and routes that header exclusively to the bottom
  shimmer/status widget (`self.status_state.terminal_title_status_kind = TerminalTitleStatusKind::Thinking; self.set_status_header(header);`).
- Transcript isolation: Raw reasoning deltas are completely bypassed from transcript cells unless
  `self.config.show_raw_agent_reasoning` is enabled (codex/codex-rs/tui/src/chatwidget/protocol.rs:132-139).
- Finalization: When the reasoning block completes, `on_agent_reasoning_final` (streaming.rs:347-369)
  creates a `ReasoningSummaryCell` via `new_reasoning_summary_block`
  (codex/codex-rs/tui/src/history_cell/messages.rs:739-798). It renders the extracted summary line in
  dim italic style (`summary_style = Style::default().dim().italic()`, line 369).

### 1.5 Intent alignment

Intent's implementation (`crates/intent-tui/src/model.rs:70-206` and `crates/intent-tui/src/render.rs:420-442`)
already honors the fold model: `ReasoningBurst` carries `{lines, tokens}` and renders as a single-line
chip `Ctrl+T expand` with line/token counts. Expansion is tracked in `viewstate.rs`
(`expanded_reasoning: BTreeSet<usize>`). Intent explicitly refuses the oh-my-pi/ptyktos streaming feed.

---

## 2. Steering and queuing

The interaction loop requires clear boundaries between steering a currently running step, queuing
a prompt for the next turn, and cancelling an in-flight operation without leaving orphaned tools.

### 2.1 OpenCode (v2): durable steer vs queue separation

OpenCode v2 models the inbox as a persistent, typed database table:
- Data model: opencode-v2/packages/core/src/session/inbox.ts:44-48, 240-257, and `sql.ts:136-143` define
  `SessionInboxTable` with explicit `delivery: "steer" | "queue"`.
- Promotion semantics: At step boundaries mid-work, `SessionRunner` calls `promote` with scope
  `"steer"` (inbox.ts:44-48, 505-510). Prompts marked `delivery: "queue"` are ignored while the active
  turn has more work. Only at an idle boundary (when no tools or steps remain) does the scope widen
  to `"input"`, promoting the next queued user prompt (inbox.ts:512-522).
- Mid-turn interrupt: `SessionExecution.interrupt(...)` (opencode-v2/packages/core/src/session/execution.ts:160-171).
  Interrupt requests are recorded immediately. In-flight tool fibers are cancelled and awaited under
  `uninterruptibleMask`:
  ```ts
  // opencode-v2/packages/core/src/session/runner/step.ts:140-145
  if (streamInterrupted) yield* interruptTools
  const joined = yield* restore(Fiber.awaitAll(toolRuns.map((run) => run.fiber))).pipe(Effect.exit)
  if (Exit.isFailure(joined)) yield* interruptTools
  ```
  This ensures settlement is clean and no background tool execution leaks across turn boundaries.

### 2.2 Codex: task cancellation and queue clearing order

Codex uses an actor loop fed by `Op` messages over channels:
- Interrupt dispatch: `Op::Interrupt` in codex/codex-rs/core/src/session/handlers.rs:434 calls
  `sess.interrupt_task()`.
- Abortion cascade: codex/codex-rs/core/src/tasks/mod.rs:535-564 (`abort_all_tasks`). It takes the
  active `RunningTask`, fires its `cancellation_token.cancel()`, and gives running work a 100ms
  grace period (`GRACEFULL_INTERRUPTION_TIMEOUT_MS = 100`, line 944) before issuing a hard `task.handle.abort()`.
- Race condition mitigation: `tasks/mod.rs:556-560` documents a critical sequencing invariant:
  *"Let interrupted tasks observe cancellation before dropping pending approvals, or an in-flight
  approval wait can surface as a model-visible rejection before `TurnAborted`."*
  `self.input_queue.clear_pending(&active_turn).await` runs strictly after task abortion.
- Post-interrupt continuation: If pending work was queued in `input_queue`, `maybe_start_turn_for_pending_work()`
  wakes the loop immediately after the abort settles (line 562).

### 2.3 oh-my-pi: cooperative steering signals and tool interruptibility

oh-my-pi distinguishes between mid-turn steering and turn-ending follow-ups:
- Queues: `Agent` maintains `steer(...)` for mid-turn injections and `followUp(...)` for post-turn
  idle continuations (oh-my-pi/packages/agent/src/types.ts:262-346).
- Cooperative signal: In addition to the hard abort signal, `ToolCallContext` provides a
  `steeringSignal: AbortSignal` (types.ts:620-627):
  *"Cooperative steering signal: aborted when a queued user/steering message arrives. Unlike the hard
  abort signal it NEVER kills the tool — long-running tools MAY observe it to finish early."*
- Selective interrupt: Tools declare `interruptible?: boolean` in their `AgentTool` descriptor
  (types.ts:1102-1109). Non-interruptible tools (file writes, shell execution) are allowed to finish;
  only waiting tools (such as subagent polling) are aborted mid-flight when a steering message arrives.

### 2.4 Claude Code: submit-interrupt substitution

In Claude Code, typing during a turn triggers an interrupt that substitutes the queued message:
- Handling: claude-code/src/query.ts:1044-1046 and 1499-1501 check
  `toolUseContext.abortController.signal.reason !== 'interrupt'`.
- Clean substitution: When the abort is triggered by a fresh user submission rather than an explicit
  `Ctrl-C`, the default synthetic notice `[Request interrupted by user]` is suppressed so the new prompt
  cleanly becomes the next turn without confusing context pollution.
- Keyboard cancel: Hardcoded binding `ctrl+c` → `app:interrupt` (claude-code/src/keybindings/defaultBindings.ts:40;
  reserved in `claude-code/src/keybindings/reservedShortcuts.ts:19`).

### 2.5 Intent alignment

Intent's composer design (`crates/intent-tui/src/composer.rs:23-40`) defines:
- `Submit::Steered(TurnInput)`: delivered directly to the running turn if at a step boundary.
- `Submit::Queued(TurnInput)`: parked in the composer queue for the next quiescent admission.
- Live session contract: `docs/waves/w03b-live-session.md` T1/T5 enforces that cancellation
  (SIGINT / `SessionHost::request_cancel`) cleanly settles in-flight tools, avoiding orphan tool calls
  and mapping directly to exit code 130.

---

## 3. Approvals

Permission prompts safeguard destructive actions (modifying files, executing shell commands). The
critical architectural questions are *where policy is enforced* (in the core loop vs the UI) and
*how approval requests surface* (modal dialog vs inline transcript card vs bottom prompt).

### 3.1 OpenCode: inline bottom prompt with full syntax diffs

In OpenCode v2, policy is enforced centrally, while presentation is rich and inline:
- Boundary enforcement: Policy is checked at the execution boundary in core:
  `permission.assert({ action, resources, ... })` (opencode-v2/packages/core/src/permission/index.ts).
  Rules `{ action, resource, effect: "allow" | "ask" | "deny" }` are evaluated with last-matching
  wildcard semantics.
- Surface presentation: opencode-v2/packages/tui/src/routes/session/permission.tsx:113-170 (`PermissionPrompt`).
  The prompt does not pop up as an unreadable modal that covers history; it replaces the bottom composer
  area (mounted in opencode-v2/packages/tui/src/routes/session/index.tsx:1372-1381).
- Visual diffing: When `request.action === "edit"`, `EditBody` (permission.tsx:22-111) renders an
  interactive diff via `PatchDiff`. It automatically chooses between split and unified diffs based on
  terminal width (`dimensions().width > 120 ? "split" : "unified"`, line 36) with syntax highlighting
  and line numbers.
- Decisions: Provides Allow once, Always allow (which writes to the SQLite `permission` table), and
  Reject (which opens a text input `RejectPrompt` allowing the user to provide corrective guidance).

### 3.2 Codex: inline cards with full-screen pager toggle

Codex combines inline transcript cards with full-screen pager inspection:
- Policy enforcement: `protocol/src/protocol.rs:985-1100` (`AskForApproval`: `Always`, `Never`,
  `OnFailure`, `UnlessTrusted`), sandboxing layer `core/src/tools/sandboxing.rs:46-195`
  (`ExecApprovalRequirement`, `ApprovalStore`), and `SandboxManager::transform` (`sandboxing/src/manager.rs:268`).
- Presentation: Approval requests arrive over the app-server JSON-RPC interface and are queued in
  `AppServerRequests` (codex/codex-rs/tui/src/app/app_server_requests.rs:75-147).
- Actions: Keyboard shortcuts in codex/codex-rs/tui/src/keymap_setup/actions.rs:232-239 expose:
  `approve`, `approve_for_session`, `approve_for_prefix`, `deny`, `decline`, and `open_fullscreen`.
- Full-screen pager: For file changes, codex/codex-rs/tui/src/app/file_change_approvals.rs:1-10 recovers
  the patch details and lets the user press `open_fullscreen` to open a dedicated full-screen diff pager
  rather than being constrained to a 5-line terminal widget.

### 3.3 oh-my-pi: fail-closed tool wrappers and ACP bridging

- Policy enforcement: Per-tool approval metadata in `AgentTool` (`approval: "always-ask" | "write" | "yolo"`).
  Enforced by `ExtensionToolWrapper` (oh-my-pi/docs/resolve-tool-runtime.md;
  oh-my-pi/packages/coding-agent/test/agent-session-acp-permission.test.ts:4-300).
- Headless safety: If a tool requires approval but no interactive UI is connected, it fails closed
  with the error `requires approval but no interactive UI` (agent-session-acp-permission.test.ts:295).
- External editor integration: Implements an ACP permission bridge (`ClientBridge.requestPermission`)
  allowing tools invoked in Zed or Cursor to trigger the host editor's native approval popups.

### 3.4 Intent alignment

Intent's architecture (`docs/ARCHITECTURE.md` §1.8) dictates:
*"The default approval mode MUST be Sovereign; policy MUST live at the executing boundary; unique
failure modes MUST be named."*
Intent adopts the pattern seen in OpenCode and Codex: policy strictly enforced at the dispatch/policy
seam (`intent-agent::orchestrate` and `intent-core::policy`), with inline transcript cards that expand
to full diffs without trapping terminal focus in modal dialogs.

---

## 4. Session/agent browser + composer

Modern coding agent surfaces have evolved significantly beyond simple single-line REPL prompts.

### 4.1 Transcript structure and tool grouping

- OpenCode v2: `createSessionRows` (opencode-v2/packages/tui/src/routes/session/rows.ts:22-100) projects
  durable session events into a reactive row model (`SessionRow` in `grouping/session.ts:21-29`).
  - Exploration grouping: Consecutive read-only tools (`read`, `glob`, `grep`) are automatically
    collapsed into an "exploration group" (`SessionGroupView` in `routes/session/index.tsx:1865-1914`).
    Instead of 10 individual tool cards flooding the screen, the transcript shows a single line:
    `Explored — 6 reads, 4 searches`, which can be clicked to expand.
  - Turn token summary: Per-turn usage is collapsed into a single summary line (`TurnTokenUsage`,
    lines 1484-1495) showing tokens and cache efficiency, expandable into a per-step breakdown table.
- Codex: Transcript is structured into `HistoryCell` trait implementations (codex/codex-rs/tui/src/history_cell.rs).
  - Incremental streaming markdown: Code fences, math formulas, and tables are held back until complete
    to prevent visual jumping during streaming (`codex-rs/tui/src/markdown_render.rs`).
  - Exec cells: Command execution cards (`ExecCell`) show live duration counters, running spinners,
    and exit codes, truncating command output with an inline pager toggle.

### 4.2 Composer architecture

- OpenCode v2: The composer area has been restructured into a tabbed bottom panel
  (opencode-v2/packages/tui/src/routes/session/composer/index.tsx:1-60). Tabs include:
  - Main prompt editor (`mini/prompt.editor.ts`)
  - Subagents monitoring (`subagents-tab.tsx`)
  - Active background shells (`shell-tab.tsx`)
  - Persistent interactive terminals (`terminals-tab.tsx`)
  - Context hints: The footer dynamically renders shortcut hints registered by the active tab
    (`ComposerHint`, index.tsx:12-16).
- Codex: Custom multi-line text editor (`CustomTextArea` in `codex-rs/tui/src/chatwidget.rs`) supporting:
  - `@` file search suggestions with fuzzy matching.
  - `/` slash command popup menu.
  - Multi-line pasting with bracketed paste mode.
  - Draft persistence across session switches.

### 4.3 Session switching and navigation

- OpenCode v2:
  - Vertical session tabs rail: Recent releases introduced a vertical tab rail along the left border
    (opencode-v2/packages/tui/src/component/session-tabs-rail.tsx:8-50) displaying active session badges
    and unread indicators.
  - Session list dialog: `dialog-session-list.tsx` allows fuzzy searching and switching across all
    historical sessions in the workspace.
- Codex:
  - Dedicated resume picker (`codex-rs/tui/src/resume_picker.rs:643`): Interactive table with search,
    sort tabs, linked worktree indicators, and a live side-by-side transcript preview pane
    (`resume_picker_transcript_preview_tests.rs`).

---

## 5. UI test patterns

Testing terminal user interfaces requires determinism, resize coverage, and isolation from live
model endpoints. Incumbents have converged on virtual terminal backends and snapshot testing.

### 5.1 Codex: VT100 parser + Crossterm test backend + insta snapshots

Codex maintains the most thorough Rust-native TUI testing harness:
- Test backend: codex/codex-rs/tui/src/test_backend.rs:21-45 implements `VT100Backend`, wrapping
  `ratatui::prelude::CrosstermBackend` around a virtual `vt100::Parser`.
  - Avoids calling real crossterm terminal queries (cursor position, terminal size) that touch stdout.
  - Simulates a real VT100 grid in memory with configurable scrollback buffers.
- Snapshot testing: Over 100 snapshot tests using `insta` (codex/codex-rs/tui/src/snapshots/*.snap).
- Multi-resolution verification: Tests explicitly assert renders across standard terminal geometries:
  `80x24` (VT100 standard), `120x40` (typical split), and `94x35`
  (e.g. `diff_gallery_80x24.snap`, `diff_gallery_120x40.snap`, `diff_gallery_94x35.snap`).
- Replay tests: Drives the TUI from recorded JSONL event streams (e.g. `tests/fixtures/oss-story.jsonl`),
  asserting that event-driven state transitions produce exact expected terminal screens.

### 5.2 OpenCode (v2): simulation websocket harness and headless drive mode

OpenCode v2 features a standalone simulation package:
- Package: `opencode-v2/packages/simulation`.
- Headless driver: When `OPENCODE_DRIVE_RENDERER=headless` is set
  (opencode-v2/packages/simulation/src/frontend/simulation.ts:10-29), the TUI runs without stdout/pty
  allocation, rendering into a `SimulationRenderer`.
- WebSocket control server: `SimulationServer` (lines 22-26) exposes a WebSocket API on an ephemeral port.
  Integration tests connect over WebSocket and dispatch synthetic UI actions (`SimulationActions`:
  typing, pressing key chords, resizing viewport, clicking coordinates) and assert on DOM semantics
  and terminal buffer snapshots (`packages/simulation/test/actions.test.ts`).

### 5.3 oh-my-pi: WebAssembly-compiled Kitty terminal emulator

oh-my-pi takes terminal fidelity to an extreme:
- Engine: oh-my-pi/packages/tui/test/virtual-terminal.ts:1-70 implements `VirtualTerminal` backed by
  `kitty-vt-wasm` (the real C source of the Kitty terminal emulator, `screen.c` + `vt-parser.c`,
  compiled directly to WebAssembly).
- Mechanics: Accurately tests emoji presentation, VS16 variations, zero-width joiners (ZWJ),
  combining character clusters, and Kitty graphics protocols directly inside unit tests without a PTY.
- Assertions: Direct assertions against the 8-word cell grid memory (`CELL_FG`, `CELL_BG`, `CELL_FLAGS`,
  lines 68-70).
- Differential fuzzing: `render-stress-scheduler.ts` stress-tests diffed viewports against full repaints
  under simulated stream jitter.

### 5.4 Intent alignment for W03b T7

Intent's testing task (`docs/waves/w03b-live-session.md` T7) requires:
*"A scripted-driver fixture (a recorded mock stream) runs the live loop headlessly and asserts the
state transitions; a `--print`/capture golden at 80×24, 120×40, 200×60; a steer-vs-queue fixture;
a reasoning-collapse fixture."*
Codex's `VT100Backend` pattern (wrapping `ratatui` with `vt100::Parser`) is the exact technical match
for Intent's Rust workspace: fast, in-memory, zero system dependencies, and verifiable against fixed
terminal geometries.

---

## 6. Pain points and anti-patterns

Evidence of specific failure modes, architectural debts, and developer friction in reference agents:

### 6.1 oh-my-pi / ptyktos
- Reasoning stream pollutes scrollback: Streaming thinking as an append-only feed
  (oh-my-pi/packages/tui/src/chat/assistant-message.ts:174-178) fills terminal history with thousands
  of lines of raw LLM thoughts, forcing constant manual scrolling to find past tool results.
- Massive file sizes (god objects): `packages/agent/src/agent-loop.ts` exceeds 3,600 lines; session
  state handling spans ~10,000 lines (`docs/study/oh-my-pi.md` §Take).
- Provider quirks in core loop: Loop explicitly handles Harmony leaks, soft tool requirements, and
  vendor-specific stream bugs directly in the main turn logic instead of isolating them in provider
  adapters (`docs/study/oh-my-pi.md` §Take).
- Test runner instability: Bun GC crashes required chunking test runs into separate buckets
  (`docs/study/oh-my-pi.md` §8).
- Lack of sandbox: No OS-level syscall sandboxing (Landlock/Bubblewrap/Seatbelt); operations rely on
  advisory tool wrappers (`docs/study/oh-my-pi.md` §5).

### 6.2 OpenCode (v1 & v2)
- Framework and schema churn: v1 monolith was rewritten to v2 Effect-TS schema/services; config keys
  and table schemas broke backwards compatibility (`services/www/src/docs/content/migrate-v1.mdx`).
- JSON extraction in hot paths: Session messages store JSON blobs in SQLite, which are repeatedly queried
  using `json_extract` in hot path projections rather than using structured relational columns
  (`docs/study/opencode.md` §Take).
- Lost LSP capabilities: v1 included a full LSP client integration; v2 regressed this to config-only
  stubs with unresolved TODOs in `file-mutation.ts:131` and `tool/plugin/edit.ts:107` (`docs/study/opencode.md` §8).
- Truncation file clutter: Tool output exceeding 50 KiB / 2,000 lines is written to temporary files
  under `tool-output/` requiring 7-day TTL cleanup sweeps (`docs/study/opencode.md` §5).

### 6.3 Claude Code
- Reverse-engineered mirror & licensing: Codebase is an unlicensed mirror; cannot be copied or vendored.
- Unbound mutable state: Usage accounting mutates a global in-memory `STATE` object, lacking
  reproducible recompute-from-raw receipts or multi-currency pricing (`docs/study/omp-claude-code-usage.md`).
- Hardcoded keybindings: Critical shortcuts (`ctrl+c`, etc.) are hardcoded in `reservedShortcuts.ts:19`
  and cannot be rebound by the user.

### 6.4 Codex
- Workspace crate sprawl: ~150 individual crates with deep dependency trees and multiple layers of
  deprecated alias crates (`docs/study/codex.md` §Layout).
- Feature flag explosion: ~150 `Feature` flags and stage gates (`Stage::Alpha`, `Stage::Beta`)
  permeate the core actor loop, making control flow paths difficult to trace or verify statically
  (`docs/study/codex.md` §Take).
- Client-daemon RPC friction: TUI drives core exclusively over app-server JSON-RPC even in local mode,
  requiring duplicated approval tracking maps (`app_server_requests.rs:75-77`) and protocol translation
  layers.

### 6.5 Hermes-agent and OpenClaw
- Usage metadata dropping: Hermes drops raw usage on arithmetic addition (`__add__` drops `raw_usage`),
  destroying fine-grained provider metrics (`docs/study/hermes-openclaw-usage.md`).
- Global SQLite synchronization locks: Session refreshing uses coarse SQLite locks that block UI
  responsiveness during heavy background logging (`docs/study/hermes-openclaw-usage.md`).

---

## 7. Adopt / refuse table

This table prescribes which interaction and surface patterns Intent MUST adopt and which it MUST refuse,
identifying the specific gap closed in Intent's live session milestone (`docs/waves/w03b-live-session.md`).
The `Intent verdict` column is the decision; a trailing clause in the last column (`Not landed:`,
`Violated:`) states whether the decision is implemented in the tree at the revision named there. A verdict
without that clause has not been checked against the source.

| Pattern | Source reference | Intent verdict | Rationale & gap closed in W03b |
| :--- | :--- | :--- | :--- |
| **Reasoning as a fold** | Claude Code (`AssistantThinkingMessage.tsx:44`), OpenCode v2 (`message-parts.tsx:31`) | **ADOPT** | Collapses thinking to a single chip with line/token counts (`render.rs:420-442`); closes W03b T4 and satisfies `docs/ARCHITECTURE.md` §1.10. |
| **Reasoning as a streamed feed** | oh-my-pi (`assistant-message.ts:174`), ptyktos | **REFUSE** | Destroys terminal scrollback; forces user to scroll through thousands of reasoning lines. Refused by law. |
| **Durable steer vs queue** | OpenCode v2 (`inbox.ts:44-48, 505-522`) | **ADOPT** | Mid-turn inputs steer the active step boundary; follow-ups queue for quiescent admission. Closes W03b T1/T3 (`crates/intent-tui/src/composer.rs`). |
| **Never-orphan tool cancellation** | OpenCode v2 (`step.ts:140-145`), Codex (`tasks/mod.rs:535-560`) | **ADOPT** | Tool fibers are cleanly cancelled and awaited under uninterruptible cleanup upon SIGINT/Esc before turn reset. Closes W03b T5. |
| **Submit-interrupt prompt substitution** | Claude Code (`query.ts:1044-1046`) | **ADOPT** | When user submits a prompt while running, cancel smoothly transitions to the new prompt without inserting synthetic `[Interrupted]` error clutter. Closes W03b T1. |
| **Read-only tool grouping ("Exploration")** | OpenCode v2 (`session/index.tsx:1865`, `grouping/session.ts:69`) | **ADOPT — not landed** | Groups runs of `read`/`glob`/`grep` into a single collapsible line (`Explored — 5 reads`). Prevents transcript sprawl. Informs W03b T2. **Not landed:** every `read`/`glob`/`grep` still gets its own tool window; `rg -ni "explored"` and `rg -ni "group"` over `crates/intent-tui/src/model.rs` and `render.rs` → 0 hits at `385583f`. |
| **Inline permission prompt with full diff** | OpenCode v2 (`permission.tsx:22-111`), Codex (`file_change_approvals.rs:1-10`) | **ADOPT — not landed** | Prompts appear inline in the lower viewport; file edits display syntax-highlighted diffs without modal focus traps. Informs W03b review flow. **Not landed:** the transcript has no diff entry — `Entry` carries only `TurnFence`/`Human`/`Agent`/`Thought`/`Tool`, and a tool result is folded to `first_line`, so an `edit` shows one line. The only diff renderer is the Documents editor preview, a different surface. |
| **Fullscreen pager for approval diffs** | Codex (`keymap_setup/actions.rs:232`, `actions.rs:417`) | **ADOPT — not landed** | Allows pressing a key to open large diffs in a full-screen scrollable pager instead of squinting at constrained widgets. Informs W03b review flow. **Not landed:** `rg -ni "pager"` and `rg -ni "fullscreen"` over `crates/intent-tui/src` → 0 hits at `385583f`. |
| **VT100 in-memory snapshot testing** | Codex (`test_backend.rs:21-45`) | **ADOPT** | Uses `ratatui` + `vt100::Parser` to run deterministic headless UI tests across fixed terminal sizes (80×24, 120×40, 200×60). Closes W03b T7. |
| **WASM Kitty emulator test harness** | oh-my-pi (`virtual-terminal.ts:1-70`) | **REFUSE** | Requires compiling Kitty C sources to WASM via Bun; excessive complexity compared to pure-Rust `vt100` parser. |
| **App-server JSON-RPC daemon indirection for local TUI** | Codex (`app_server_session.rs:312`, `app_server_requests.rs:75`) | **REFUSE** | Intent runs single-process in-memory live loop (`docs/DIRECTION.md` non-negotiable 1); no daemon or JSON-RPC hop required. Closes W03b T1. |
| **Provider quirks in agent loop** | oh-my-pi (`agent-loop.ts:27-28`) | **REFUSE** | Harmony leaks, soft tool nudging, and retry hacks must live in provider adapters (`intent-providers`), never in the core loop. |
| **Unbounded tool output disk files** | OpenCode v2 (`core/src/session/step.ts:122`, `docs/study/opencode.md` §5) | **REFUSE** | Writing full tool outputs to disk with a 7-day TTL creates uncontrolled file clutter. Intent enforces bounded event log payloads. |
| **Hardcoded reserved keybindings** | Claude Code (`reservedShortcuts.ts:19`) | **REFUSE — violated** | Keys must be configurable via Intent's keymap registry (`crates/intent-tui/src/keymap.rs`). **Violated:** `keymap::ROWS` is a `const` (`keymap.rs:60`) and `[keybinds]` is parsed (`telos-core/src/settings/model.rs`) and listed in the Settings overlay (`settings_overlay.rs:407`), but nothing reads it — `rg -n "keybinds" crates/intent-tui/src` → that one label at `385583f`. |
| **Feature flag explosion (~150 flags)** | Codex (`codex.md` §Take) | **REFUSE** | Avoid threading hundreds of runtime feature gates through core loops; keep Intent small, verified, and evolvable. |
