# W29 — Calm surface (owner directive)

Status: ready for dispatch once W22 closes (its mock is reviewed/fixed first). Parent:
`docs/ROADMAP.md` W29; authority `docs/DIRECTION.md` (owner decision 2026-09-25). Normative
language: RFC 2119/8174 (`docs/RFC-KEYWORDS.md`). Reference: the operator's OpenCode surface —
plain transcript, single-line tool boxes, folded thoughts, one status line; no panels.

## 1. Goal (one sentence)

The default surface is **transcript + composer + one status line**; the persistent inspector
(Scene/Checks/Receipts/Approvals/Limits) and the nav/workspace/companion columns MUST NOT exist,
while multi-agent streams and the companion stay first-class *inside the stream and status line*.

## 2. Cuts (definitive)

- Inspector panels and their tab head: Scene · Checks · Receipts · Approvals · Limits.
- The nav column and the workspace/companion column.
- Any table view on the default surface (receipts tables, candidate tables, prompt-breakdown
  stacks, provider bars).
- Density toggles that exist only to reveal those columns.

## 3. Keeps and moves

| Mechanism | Where it lives now |
|---|---|
| Approvals | the blocking guard cut-in (unchanged) + a status-band one-liner (`1 approval waiting`); full list only on demand |
| Evolver round result | one inline line in the stream: `round 7 accepted · +1.8pp · cost +2.1% · receipt 9f4c…`, expandable in place to raw samples; rejected rounds are dim one-liners |
| Receipts | inline, one line per accepted edit under its turn; expandable; never a table |
| Cost / limits | status-band chip (`$0.42 today · ctx 28%`); detail on demand (`:cost`) |
| Checks / prompt composition | one status chip; detail on demand |
| Multi-agent streams | indented stream entries: glyph + name + elapsed + one-line digest; expandable; no panel |
| Companion | status-band presence (name + state) and inline speech; no column |
| Scene | cut from the default surface; if kept at all, one ambient status-band glyph (TUI-only), never a tab |

Status line contents to match the reference's density: mode · model · turn/task elapsed ·
context % · spend · live streams · key hint.

## 4. Tasks

- **T1 — Mock rewrite.** Rewrite `design/d-sovereign-operator.html` to the calm surface
  (in place; the old layout remains in git history). No panel shapes survive; inline entries
  only. Demonstrates: one accepted round, one rejected round, one guard cut-in, two child
  streams, companion presence, folded thoughts, tool one-liners.
- **T2 — AESTHETIC.** Replace W23's A1 with the calm-first §3 clause; update §4 moments and §9
  interaction law (inline expansion is the detail mechanism; `:` command line for detail views;
  no `Ctrl+N`/`Ctrl+P` tab rails). Supersession is already recorded in `DIRECTION.md`.
- **T3 — Keymap/control.** Update `design/keymap.md` rows (drop nav/inspector toggles or re-point
  them), update `design/check-keymap.py`'s pinned set, keep all keymap controls green.
- **T4 — Lexicon/audit/matrix.** Re-verdict cut panels as `cut` in `design/realism-audit.md`
  (they are deleted, not staged); refresh `design/lexicon.md` and `design/incumbent-matrix.md`
  rows for the new inline entries.
- **T5 — Control.** `design/check-calm.py`: in the default-state DOM there is no `<aside>`, no
  nav/inspector column, no `<table>` view; the status line carries mode/model/context/spend/live
  streams; an inline entry is one line until expanded. Red when a persistent column or table is
  reintroduced.
- **T6 — Review.** Two adversarial reviews from non-GLM families, different from the
  implementer; the mock is judged against this brief and `AESTHETIC.md` §1 (structure through
  type and rule), with concrete objections only.

## 5. Acceptance

- No persistent column or table exists in the default state; `check-calm.py` green and
  demonstrated red-on-removal.
- Every visible string is plain or glossed (`check-language.py` green); every key rendered
  resolves (`check-keymap.py` green).
- The Evolver/receipts inline forms are legible in ≤1 line collapsed and readable expanded.
- Both reviews recorded with a disposition per objection; no unaddressed objection.

## 6. Proof

None (surface wave, no Rust). `docs/PROOF.md` unaffected.

## 7. Out of scope

Implementing the surface in Rust (that is W03′/W12+); changing any mechanism's meaning; the
Evolver algebra (`docs/EVOLVER.md`); receipt schema (`docs/RECEIPTS.md`).

## 8. Owner addendum 2026-09-25

Concept E is approved as the default surface. A single general **Log** (pop-up/overlay covering
Evolver rounds, receipts, tools, and stream history) and a **Settings** menu are W30, layered on
this wave: W29 MUST leave the seams (a status-line/command hint, no persistent panel) so W30 can
add the overlays without reworking the surface. The config/settings approach follows
`docs/study/config-ux.md` and `design/settings-design.md` (W30 brief:
`docs/waves/w30-config-and-overlays.md`).
