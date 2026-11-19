# Intent TUI review — 4 October 2026

> Evidence — not normative (`docs/RFC-KEYWORDS.md` §4).

## Verdict

**Reject the current surface for sustained coding use.** The first-contact composer placement and colour fixes landed, but the supplied real frame still fails the core reading task: identify the latest answer, understand its structure, inspect current execution, and act on a pending decision without scanning a wall of equally weighted text.

This is principally a rendering and interaction defect, with a secondary composition problem. It is not solved by recolouring the same rows or adding more boxes.

- **Ran / observed:** the owner's supplied screenshot shows raw `##`, `**`, backticks and list markers flattened into a continuous answer. Tool names, full paths, SHA-256 identifiers, timings and prose all compete. Human and assistant messages share nearly identical treatment; a turn fence identifies who initiated the turn, not every message's author. The approval is three transcript rows beside a crowded footer. `grant —` is offered without an intelligible scope. The frame displays `SOVEREIGN` alongside a guarded refusal.
- **Read:** `crates/intent-tui/src/render.rs:243` routes assistant text to `wrapped_bar`; `render/rows.rs:48` uses `split_whitespace`, deleting paragraph boundaries. The drawing path at `render.rs:817` paints a vertical row sequence directly into a ratatui buffer. That technique can implement a good TUI, but this implementation supplies very little geometry, interaction state or semantic hierarchy.
- **Ran / read:** the draft now owns a rounded box, with hints below it. The short-transcript pinning test passes. This is a real improvement. The extra separator above the box, the command catalogue below it, and verbose focus echo still make the bottom region unnecessarily heavy.
- **Read:** the composer is an append-only string with backspace and newline. It has no insertion cursor, selection, internal viewport, maximum height or editor route. Long drafts can consume the entire frame, leaving the draw loop to clip the bottom controls away. The drawn caret is always appended to the last row.
- **Inference / design judgment:** “blinding plaintext” is explained by the combination of full-width bright prose, absent paragraph rhythm and undifferentiated metadata. Passing minimum contrast does not establish a comfortable information hierarchy. Use quieter body text while keeping actual contrast at least 4.5:1; retain strong emphasis for the heading, current focus and the next required action.

## Prioritized implementation list

All test names below are **proposed acceptance tests**, except the existing pinning and contrast tests explicitly named below. Mutations are specifications for the implementation lane, **not controls run in this review**. The repo remained unchanged by this reviewer.

| Rank | Exact target | Minimal change and scope | Proposed rejecting control |
|---|---|---|---|
| 1 | `crates/intent-tui/src/render.rs:243`; `crates/intent-tui/src/documents/markdown.rs:251`; `crates/intent-tui/src/chat/surface.rs:197` | Render the default assistant body through the shared Markdown model, preserving block boundaries and styled spans. Do not simply call the current plain-text adapter. Quick integration plus a renderer lane. | `assistant_markdown_keeps_blocks`: revert `Entry::Agent` to `wrapped_bar`; heading, paragraph, numbered-list and fenced-code assertions must fail. |
| 2 | `crates/intent-tui/src/documents/markdown.rs:67`, `:169`, `:203`, `:257`; `crates/intent-tui/src/documents/span.rs:25` | Retain list start/index/depth and inline emphasis/code roles; draw headings without synthetic hashes, separate paragraphs, keep hard breaks, preserve fenced-code indentation. Parser/model lane. | `markdown_retains_list_and_inline_semantics`: erase list numbering/style flags; numbered and nested fixtures must fail. Restore `#` heading prefixes; visible-markup assertion must fail. |
| 3 | `telos-agent/src/providers/mod.rs:611`; `providers/openai_compat.rs:211`; `telos-agent/src/model_loop.rs:516` | Add a provider progress sink for assistant deltas and lifecycle events. Keep final accounting/usage acceptance as the settled record. Transport streaming currently assembles a whole result before returning it. Cross-layer lane. | `first_delta_visible_before_provider_release`: a fixture emits one chunk, blocks on a barrier, and the test must see that chunk in the UI before releasing the barrier. Disable the progress callback; the bounded wait fails. |
| 4 | `crates/intent-tui/src/driver/worker.rs:245`; `crates/intent-tui/src/driver.rs:516`; `telos-agent/src/host.rs:763` | Publish appended tool/turn events during execution, and drain transient progress on UI ticks. Do not wait for `pump_admitted` before publishing. Preserve event ordering and bounded queue/memory use. Worker lane. | `running_tool_visible_before_completion`: hold a tool at a barrier; see RUNNING and the admitted user message while it is held. Move publication after the turn again; the test fails. |
| 5 | `crates/intent-tui/src/render.rs:211`, `:394`; `crates/intent-tui/src/render/rows.rs:85` | Compute independent content rectangles: prose/composer at 88 cells maximum, code/diffs at the available reader width, two-cell side padding, one blank row between authors/paragraphs. Wide-screen quick fix. | `prose_measure_stays_bounded_on_wide_frame`: render at 200×60 and 300×80; expand prose to full width and the maximum-measure assertion fails. Code must still use its wider rectangle. |
| 6 | `crates/intent-tui/src/render.rs:236`; `crates/intent-tui/src/render/rows.rs:15`; `crates/intent-tui/src/model/entry.rs:72` | Label each message YOU / INTENT. Keep turn timing secondary. Stop relying on the turn initiator fence as an assistant role label. Quick fix. | `adjacent_authors_have_separate_labels`: remove the assistant label and blank-row boundary; a mixed-author fixture fails. |
| 7 | `crates/intent-tui/src/composer.rs:46`; `crates/intent-tui/src/render.rs:578`; `crates/intent-tui/src/input.rs:244` | Add a grapheme-aware edit cursor, selection and visual-row viewport. Height is 2–min(8, floor(H/3)) inner rows, reduced further when a decision area is visible. Arrow/Home/End operate on the draft; transcript top/tail moves to Ctrl+Home/Ctrl+End. Composer lane with keymap amendment. | `long_draft_keeps_cursor_and_status_visible`: a 50-line draft at 80×24 must retain the cursor, bottom border, helper and status. Remove the cap/scroll offset; assertions fail. Include combining text and CJK. |
| 8 | `crates/intent-tui/src/main.rs:395`, `:439`; `crates/intent-tui/src/input.rs:255` | Enable/restore keyboard enhancement when supported; enable bracketed paste and handle `TermEvent::Paste` as one edit transaction. Shift+Enter inserts newline where reported; Ctrl+J is the documented fallback. Capability handling lane. | `enhanced_and_legacy_newline_routes`: real PTY cases for enhanced Shift+Enter and legacy Ctrl+J. Remove the enhancement command or fallback; its respective case fails. Multiline paste must never send. |
| 9 | `crates/intent-tui/src/composer.rs:46`; `crates/intent-tui/src/main.rs:390`; `design/keymap.md` | Summon a full-screen draft editor preserving selection; add `:editor` to run VISUAL/EDITOR with a temporary file, restoring terminal modes around the editor. Cancellation/failure retains the prior draft; import never auto-sends. Editor lane. | `editor_round_trip_retains_draft`: a fake editor changes paragraphs, a failing editor exits nonzero, and both outcomes are checked. Import an empty/error result unconditionally; retention assertion fails. |
| 10 | `crates/intent-tui/src/model/entry.rs:33`; `crates/intent-tui/src/render/rows.rs:186`; `crates/intent-tui/src/input.rs:176` | Make each tool a focusable, expandable summary: state + tool + action, one concise result. Carry actual arguments/output from the log, tied to call_id. Remove nonfunctional `×`. Tool-widget lane. | `tool_widget_preserves_call_identity_and_detail`: two identical tool names with different call IDs; expand each and verify the correct output. Index by name or remove expansion; the fixture fails. |
| 11 | `crates/intent-tui/src/render/rows.rs:322`; `crates/intent-tui/src/render.rs:394`; `telos-agent/src/host/operator_channel.rs:117` | Distinguish suspended approval from a completed denial. Reserve a decision rectangle above the composer; wrap the exact target and scope; show separate actions and visible focus. Unknown grant scope disables grant. Bind retry/approval to the exact recorded call. Approval lane; no broadening of policy. | `approval_target_actions_survive_scroll_and_resize`: scroll the transcript away at 80×24; target and actions stay visible. Remove reservation; fails. `missing_window_has_no_grant_action`: offer `grant —`; fails. `verdict_cannot_authorize_another_call`: mismatch fails closed. |
| 12 | `crates/intent-tui/src/main.rs:116`; `crates/intent-tui/src/render.rs:699` | After installing the replay view, derive the displayed mode from this invocation's driver authority. Label replay history separately. Shorten focus to the scope; keep the command in the decision area. Mode/status quick fix. | `replay_mode_cannot_override_invocation`: open a sovereign log under guarded invocation; displayed active mode is guarded. Use the log mode; fails. |
| 13 | `crates/intent-tui/src/render.rs:36`, `:817`; `crates/intent-tui/src/chat/surface.rs:197` | Paint the background explicitly, then apply shared body/metadata/code/focus styles. Preserve syntax spans. Remove permanent failure-coloured composer focus and full-width gold dividers. Colour/background quick fix. | Existing `text_colors_meet_aa_on_the_ground`, plus `frame_paints_its_measured_ground`: remove the background fill; buffer check fails. Mutate one body foreground below 4.5:1; contrast check fails. |
| 14 | `crates/intent-tui/src/render.rs:168`, `:817`; `render/rows.rs:48`; `documents/span.rs:25` | Replace scalar-count width arithmetic with shared grapheme and terminal-display-width helpers for clip, wrap, spans and cursor placement. Cell-geometry lane. | `wide_and_combining_text_share_cursor_geometry`: `界`, combining accents and a joined emoji in body/draft; scalar-count mutation must fail placement/border assertions. |

## Design authority and Iota comparison

**Read:** `docs/AESTHETIC.md:74` requires the default transcript + composer + one status line and prohibits persistent navigation/inspector columns. The e-calm mock demonstrates semantic sections, compact tool disclosure, distinct guard content and a pinned composer. It is a design reference, not an executable specification of cell geometry or editing behavior. Its inline hint/input treatment was explicitly overruled by the owner. Preserve its calm composition, palette identity, one focused decision and detail on demand; discard that inline composer layout.

**Read / prior conversation:** the latest Iota artifact is `/home/socol/.codex/visualizations/2026/10/03/01a1000f-2e3b-7e40-82e2-daa077fa0110/iota-visual-language.html`. Its final CSS separates activity/navigation, file tabs, editor, bottom panel, terminal sessions and conversation. `.chat-centre .chat-surface` caps width at 860px; `.intent-stream` gives prose padding and line-height; the composer has a separate surface; one DOM conversation moves across hosts while preserving the draft. The cited conversation confirms those were the intended latest changes.

**Inference / design judgment:** Intent should carry Iota's semantic separation and stable identities into terminal cells. A desktop IDE shell is not required to make the default agent chat effective, and would conflict with the existing calm-surface owner decision. Documents, diff review and execution detail should be summoned full-area views with clear return paths; a future optional workbench can add dockable panes when explicitly authorized. Voice/device adapters should insert into the same draft and preserve it, not create separate conversations. A literal floating chat bubble belongs to the graphical shell; its terminal analogue is a summoned chat/editor view.

**Ran / limitation:** in-app browser navigation to the Iota `file://` URL was refused by browser policy. No workaround was used. The Iota comparison is source- and conversation-based, not a claim that its latest browser layout was visually verified.

## Markdown ruling

**Read:** the Documents module already supplies pulldown-cmark parsing, source-byte maps, headings, paragraphs, list items, quotes, fenced code, inline/display math, and syntect/two-face code highlight spans. `:chat` already calls that renderer for agent text. The default transcript does not.

This foundation is useful but incomplete:

- `markdown.rs:257` explicitly adds visible heading hashes.
- `Block::ListItem` stores neither numbering nor nesting; the renderer prefixes every item with a bullet.
- `Run` carries text/mapping/math but no emphasis/inline-code presentation role; the parser strips delimiters without retaining those styles.
- HardBreak and SoftBreak both become a space; paragraph blocks do not automatically gain reading separation.
- The `:chat` adapter colours whole `DocLine.text()` strings, discarding the code highlight spans.
- Unknown parser events and HTML are not comprehensively preserved despite the module comment's stronger claim. Avoid promising full Markdown coverage without new fixtures.

The minimal default wiring is `Entry::Agent -> parse/render -> shared DocLine-to-RenderLine adapter`, with Region::Transcript and NodeKind::Agent. The completion lane must repair the semantic losses above and reuse the adapter across Documents, Chat and the default transcript. Code contents remain literal; suppression of Markdown delimiters must never erase hashes or asterisks that are actual code/data.

## Tool and approval specification

**Read:** current ToolWindow retains call_id/name/status/summary/durations, but no action arguments or full result body. Pending, Ok, Denied and Error are the existing lifecycle states. “Queued” and “awaiting approval” must only be shown when actual recorded/live state supports them; absence of data is not a queued operation.

**Proposal:** collapsed row is `▸ COMPLETE · grep · locate pure-core declarations`. Optional timing sits at the end of the same bounded widget, not on a distant right screen edge. Empty completed output says `No matches` when the tool semantics support that; otherwise `Completed · no output`. Expanded detail contains the call parameters, complete result, provenance and errors; file changes use the existing DiffView with hunk/add/delete/context labels and a full-width summoned reader. Focus highlights the selected summary; Enter expands, Esc returns, and these keys are registered in the normative keymap. No decorative close glyph promises an action that does not exist.

**Read:** `OperatorApprover::verdict` immediately returns Deny when no answer is queued. The worker does not publish the new host log until `pump_admitted` returns. This is not an implementation that suspends a tool and waits for a visible human decision.

**Proposal:** a true pending request has a request ID, exact command, working directory, rule, permissions and scope; it occupies a reserved decision rectangle above the composer. A completed refusal instead says `DENIED` and offers a clear call-bound retry route. Allow once must not quietly queue authority for an unrelated future invocation. Grant labels include target and expiry; if the offered window is unknown, omit/disable grant. Esc defers, never decides. Key-repeat remains unable to grant twice. Existing policy is unchanged; the shell classifier's breadth is a separate authorization-policy decision.

## Streaming ruling

**Read: confirmed live-path buffering defect, not merely replay behavior.**

1. `openai_compat.rs:211` reads SSE incrementally but only returns `assembler.finish()` after the body ends.
2. `ChatProvider::stream_turn` returns a final TurnResponse with no incremental UI sink.
3. `model_loop.rs:516–574` waits for that result before appending AssistantMessage.
4. `driver/worker.rs:245–262` runs the admitted turn(s) to completion before sending RunnerEvent::Log.
5. `main.rs:438` polls every 200ms, but Shell::sync_tail in the worker branch only drains the worker channel. It does not independently tail the on-disk log mid-turn.

Keeping the keyboard thread responsive is not progressive rendering. Making the poll faster cannot repair these two buffers.

**Proposal:** add transient provider delta events with `(turn, attempt, message_id, sequence)` and publish durable host append events continuously. The UI folds committed events plus a provisional assistant tail. A retry/error marks or removes the corresponding provisional attempt; it never becomes a settled answer or double-counted transcript. Final assistant content reconciles the provisional tail; recorded usage/accounting and response acceptance remain authoritative. Stable completed Markdown blocks can be cached, while the unfinished final block remains mutable. Code blocks preserve source line structure across chunks. Bounded queues coalesce text only within the same attempt and never lose decisions/tool state.

Acceptance uses provider/tool barriers, not sleeps or tests that wait for turn completion. This review did not send a paid live model request or claim a measured first-token UI latency.

## Geometry, editing and colour specification

**Proposal:** layout is explicit ratatui Rects, with the typed render tree retained as the source for both drawing and controls. Use a vertical split for title, flexible conversation, optional decision, composer and one footer; compute the composition once for wrap, scroll, hit-test and caret. Built-in Layout/Block/Paragraph/Scrollbar or equivalent custom widgets are appropriate. The existing custom buffer is not inherently inadequate; adding widget names without geometry/state would leave the same defects.

- At 80×24: one title row, one footer row, composer inner height 2–6 plus box/hint rows; reserve readable transcript rows and reduce the composer when a decision is focused. Approval target/actions are pinned, their detail scrolls within the decision area. Very short windows prioritize decision/focus and offer the full editor rather than drawing controls outside the frame.
- At 200×60 or wider: prose at 88 cells, centered within its working area with at least two-cell padding; input shares that alignment. Code/diffs may use the wider available reader. No permanently empty sidebar is added just to consume width.
- Each author starts a labeled block; paragraphs/list blocks have one row of separation. Settled prose is neutral, not coloured as live activity. Older tool summaries and provenance are quieter and expandable. Do not dim old answers until they become unreadable.
- Empty/short transcripts start below the title. The composer stays at the bottom. Long transcripts follow the tail only while the user is at the tail; when scrolled back, a “new output” affordance preserves the reading position.
- Draft growth caps at min(8, H/3) inner rows. A scroll indicator and `line x of y` appear only when the cap is exceeded. The insertion caret follows editable grapheme/display-cell geometry, including full-width text and wrapped trailing spaces.
- Shift+Enter is negotiated via the terminal enhancement protocol; Ctrl+J always has a documented route. Paste is atomic and cannot trigger send. Undo/redo, cursor movement, selection and word deletion belong to the editor. Global shortcuts do not intercept ordinary modified character input incorrectly.
- Full-screen draft editor preserves the buffer and cursor; external editor uses VISUAL then EDITOR, with actionable failure if neither is configured. Restore raw mode, alternate screen, paste and keyboard enhancement on return. Never submit on import.
- Default helper shows send/newline/editor/help only. Remove “staged” commands from the permanent helper until usable. Command/help views retain discoverability. Footer carries focus, actual mode, then selected optional metrics; the exact approval command lives only in its decision area.

**Ran:** current contrast on the declared #120a0a ground: INK 14.90, INK_DIM 5.09, GOLD 8.80, GOLD_DIM 4.87, CRIMSON 5.04, EMBER 5.24, STEEL 5.84, VIOLET 5.87, AMBER 8.82; INK on CRIMSON_DEEP 6.61. All listed text pairs exceed 4.5:1.

**Read:** `write_surface` does not fill the frame with OXBLOOD. Most spans specify only foreground; the terminal's default background therefore matters. The current unit test proves a mathematical pair, not universal contrast on the actual terminal surface. Explicitly paint the intended ground. For a calmer body, a candidate #c5bdb0 on the same ground remains comfortably above AA; the proposal uses brightness tiers and whitespace, not a blanket reduction below accessible contrast. Measure every syntax foreground on its actual raised/code background too. Truecolor/256/16-colour capability handling remains a separate acceptance obligation; declarations in AESTHETIC alone do not establish runtime fallback.

## Frame sketches

The following are cell layouts; content is illustrative. The inline proposal is explicitly a design sample, not an installed Rust implementation.

### Default

```text
 INTENT  intent / workspace

        YOU
        What can you inspect and verify?

        INTENT
        Files are readable. Execution is blocked.

        I can inspect source and return paths and line numbers.
        Tests remain unverified until execution is available.

        ▸ COMPLETE · grep · locate pure-core declarations
        ▸ COMPLETE · read · inspect working agreement

        What remains unverified
        The shell request was refused by the configured policy.

        ╭─ Message ───────────────────────────────────────╮
        │                                                │
        ╰────────────────────────────────────────────────╯
        Enter send · Shift+Enter / Ctrl+J newline · :editor
 Focus composer   Mode: guarded               context —
```

### Running

```text
        INTENT
        I found the declarations. Checking their callers…

        ▸ COMPLETE · grep · selection.rs
        ▾ RUNNING  · shell · TUI fixture checks
          Output arriving progressively…

        ╭─ Message ───────────────────────────────────────╮
        │ Keep the public interface unchanged.▋           │
        ╰────────────────────────────────────────────────╯
        Enter steer · Shift+Enter / Ctrl+J newline
 Focus composer   Mode: guarded   RUNNING    Ctrl+C interrupt
```

### Pending decision

```text
        AWAITING APPROVAL                  FOCUS approval
        Run shell command in /home/socol/Workspace/intent
        pwd; whoami; ls -a | head -50
        Scope: this invocation only

        [a] Allow once    [d] Deny    [Esc] Defer
        Window grant unavailable: no scope supplied

        ╭─ Message ───────────────────────────────────────╮
        │ Draft retained while approval holds focus.      │
        ╰────────────────────────────────────────────────╯
 Focus approval   Mode: guarded
```

### Paragraph draft past its cap

```text
        ╭─ Message ─────────────────────────── line 8 / 14 ╮
        │ Inspect the parser and its callers.             │
        │                                                 │
        │ Keep the public interface unchanged.            │
        │ Add a fixture for the empty-input case.         │
        │                                                 │
        │ Record what remains unverified.▋               ▐│
        ╰────────────────────────────────────────────────╯
        Enter send · Ctrl+J newline · :editor expand
 Focus composer   Mode: guarded
```

## Evidence and limits

- **Ran:** launched the current intent-tui binary in a real Kitty desktop window, using a copy of events.jsonl and its chain in the desktop host's `/tmp/intent-ui-review/session`. No approval/send keys were used. The supplied owner screenshot is the decisive unoccluded visual evidence; automated desktop captures included an overlapping ChatGPT window and are not clean terminal-layout acceptance evidence.
- **Ran:** source checkout HEAD at inspection: `0f51aff67077233955f92743071d39bea5b77037`. Existing local modifications were the demo events log/chain and its view-state cache. Review did not edit source, commit or mutate the source for controls.
- **Ran:** `timeout 120s cargo test -p intent-tui --offline` on the desktop host: **331 passed, 0 failed, 0 ignored across 18 test-result groups**, including doc tests. Initial sandbox execution stopped at w03b_live_session's loopback bind with PermissionDenied; the host rerun completed. This is evidence of the current suite, not evidence that the UI satisfies this review's acceptance tests.
- **Read:** Codex reference `../codex/codex-rs/tui/src/bottom_pane/textarea.rs:1` explicitly shares editable text, cursor/wrap state, insertion-point geometry and grapheme/selection handling; `markdown_render/streaming.rs:31` retains the final mutable Markdown block. These are concrete mechanisms missing from Intent's current default path.
- **Read:** OpenCode reference `../opencode/packages/tui/src/component/prompt/index.tsx:424` routes to an external editor; `:1345` caps draft height at a configured value or one third of the terminal (at least six rows), with textarea min/max height at `:1375`. These explain why a boxed append-only string does not meet the normal coding-harness editing expectation.
- **Ran / limited:** the newly authored inline proposal was loaded through localhost; its rendered DOM, state selector and expanded-editor round trip were inspected. Browser screenshot capture was unavailable. This is a review mockup, not a tested ratatui port, and its sample actions do not grant permissions or run tools.
- **Ran:** final checkout advanced concurrently to `379d0b5b0d4ee9ae787de5b2ad27b2e1d8151498`. `git diff --stat 0f51aff67077233955f92743071d39bea5b77037 HEAD -- crates/intent-tui crates/intent-agent` was empty: the reviewed TUI/agent source did not change. The intervening CLI capture feature was not exercised by this review.
- **Ran:** final proposal editor round trip and carousel switch retained the paragraph draft and kept the editor closed on return.
- **Not run:** live-model streaming latency, terminal protocol matrix, mutation controls for future changes, and human readability acceptance. Those remain implementation-lane obligations.

Next integration action: implement the transcript Markdown/measure/author separation and genuine progress publication first, then the bounded editor and call-bound decision interaction. Keep this verdict as the design authority; accept the lane only on its proposed observable controls and fresh 80×24 / 120×40 / 200×60 frames from the real draw path.
