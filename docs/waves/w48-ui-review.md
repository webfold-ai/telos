# W48 — the TUI review: the open ranks

Brief for the open tasks of the 4 Oct 2026 TUI review. Authority: `docs/study/ui-review-codex.md`
(the ranked review; exact targets, minimal change, and the proposed rejecting control per rank).
Filed during the overnight fan-out; the review and this brief are the lead's to ratify.

## Goal

Land the still-open ranks of the review on the calm surface, each with its named accepting test and
its proposed rejecting control, under the normal gates.

## Serialization (one writer per file)

Every rank touches `crates/intent-tui/src/render.rs` (and most touch `render/rows.rs`). **One UI
rank runs at a time.** Order: 14 (geometry authority) → 13 (ground paint) → 12 (displayed mode) →
5/6/8/9 as they return. Do not run two ranks in parallel.

## Rank status

| Rank | State | Evidence |
|---|---|---|
| 1 assistant body via Markdown | landed | `b70948a` (IL2/B) |
| 2 list/inline semantics | landed | IL2/A1 |
| 3 provider progress sink | landed | `a3205f6` (IL5/A3) |
| 4 publish tool events during execution | landed | `deaf8ff` (IL5/B) |
| 5 content rectangles | open | rank 5 below |
| 6 author labels | open (verify) | rank 6 below |
| 7 composer edit cursor/selection/viewport | landed | `cf04272` (IL6/A1) |
| 8 keyboard enhancement + paste | open | rank 8 below |
| 9 full-screen editor (`:editor`) | open | IL6 remainder |
| 10 tool widgets | landed | IL3/A1 + IL3/B |
| 11 approval decision rectangle | landed | `ea27e26` (UI-APPROVAL) |
| 12 displayed mode + replay label | **open** | task W48/T12 |
| 13 ground paint + colour roles | **open** | task W48/T13 |
| 14 grapheme/display-width geometry | **open** | task W48/T14 |

## W48/T14 — grapheme/display-width geometry (the authority)

Goal: one shared grapheme + terminal-display-width authority for clip, wrap, spans and cursor
placement.
Files owned: `crates/intent-tui/src/render.rs`, `render/rows.rs`, `documents/span.rs`,
`documents/markdown.rs`, `composer.rs`.
Control (rejecting): `wide_and_combining_text_share_cursor_geometry` — `界`, a combining accent and
a joined emoji in body and draft; a scalar-count mutation must fail the placement and border
assertions. Gate: `cargo test -p intent-tui` + fmt + clippy + `intent check` (budget).
Out of scope: colour (T13), mode (T12).
Done: control red/restore on the live tree; golden diffs quoted.

## W48/T13 — ground paint and colour roles

Goal: paint the frame's ground explicitly, then apply the shared body/metadata/code/focus styles;
remove the permanent failure-coloured composer focus and the full-width gold dividers.
Files owned: `crates/intent-tui/src/render.rs`, `chat/surface.rs`.
Control (rejecting): existing `text_colors_meet_aa_on_the_ground` plus new
`frame_paints_its_measured_ground` — removing the background fill fails the buffer check; mutating a
body foreground below 4.5:1 fails the contrast check. Gate: as T14.
Out of scope: geometry (T14), mode (T12).

## W48/T12 — displayed mode and replay label

Goal: derive the displayed mode from this invocation's driver authority after installing the replay
view; label replay history separately; shorten focus to the scope.
Files owned: `crates/intent-tui/src/main.rs`, `render.rs`.
Control (rejecting): `replay_mode_cannot_override_invocation` — open a sovereign log under a guarded
invocation; the displayed active mode must be guarded. Gate: as T14.

## Later ranks (open, queued behind the three above)

- **T5** — independent content rectangles (prose ≤88 cells; code at reader width; two-cell side
  padding; one blank row between authors). Control `prose_measure_stays_bounded_on_wide_frame`.
- **T6** — `YOU` / `INTENT` author labels; timing secondary. Control
  `adjacent_authors_have_separate_labels`.
- **T8** — keyboard enhancement + bracketed paste as one edit transaction. Control
  `enhanced_and_legacy_newline_routes`.
- **T9** — full-screen editor via `:editor` (VISUAL/EDITOR, temp file, modes restored; import never
  auto-sends). Control `editor_round_trip_retains_draft`.
