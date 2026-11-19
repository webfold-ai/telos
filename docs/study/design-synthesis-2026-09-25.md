# Design + mechanism synthesis — 2026-09-25 (evidence)

> Evidence — not normative (`docs/RFC-KEYWORDS.md` §4). Normative forms live in
> `DIRECTION.md`, `ARCHITECTURE.md`, `AESTHETIC.md`, `DIAGNOSTICS.md`, `RECEIPTS.md`,
> `ROADMAP.md`. This file preserves the detail behind the owner decisions of 2026-09-25 so
> wave briefs can be written without re-deriving it.

## 0. Reconciliation

Sources: design review of `design/*.html` + `w22-plain-language.md` (contradictions C1–C12,
staging verdict); mechanism design for time / streams / loop-visibility (types, markers,
controls); Reasonix extraction (`docs/study/reasonix.md`); RRSI benchmark protocol
(`docs/study/rrsi-protocol.md`); memory architectures (`docs/study/memory-architectures.md`).

Merged wave plan (the two agent proposals collided on W23–W25; this is the resolution):

| Wave | Owns | Controls |
|---|---|---|
| W22 | Plain language + realism (existing brief, amended) | `check-language.py` |
| W23 | Surface interaction law (density, keymap, modal cut-in queue, view state) | `check-keymap.py` |
| W24 | Time awareness (clock triad, markers, duration stats, calibration) | C-T1…C-T5 |
| W25 | Model switching + role registry (per-task models, priced switches, eval freeze) | switch/refusal fixtures |
| W26 | Non-blocking streams (dispatch, caps, cancel, digests, resume/fork) | C-O1…C-O7 |
| W27 | Loop-visibility contract + harness-wide measurement | C-L1…C-L5 |
| W28 | Operator rails, staged per mechanism (tab→datasource registry) | registry/empty-state snapshots |
| W03′ | TUI v0 amendment: composer + steer/queue + timestamps/durations + keymap layer | existing + W24 markers |
| W05′ | Prefix discipline gains frozen runtime snapshot + `CacheHash` (Reasonix) | byte-stability + guard |
| W06′ | Suite registry + estimator invariants (RRSI protocol) | missing=0, weighted S, δ provenance |
| W20′ | Cache guard + shape-derived break attribution + `lineage_key` + capability table | 90% tail-average guard |

## 1. Design review — contradictions and resolutions

- **C1 AESTHETIC §3 "no third sidebar" vs D's nav+inspector.** Resolution: **one surface, two
  densities** — Sovereign (default; rails collapsed) and Operator (rails out), one keystroke
  apart. §3 reads "one *visible* rail at the calm density".
- **C2 calm vs always-on telemetry.** Stage every chip behind its mechanism wave; unregistered
  datasource ⇒ panel MUST NOT render.
- **C3 stacked cut-ins.** Modal cut-in queue: priority guard > plan > evolution result; one visible;
  rest as one-liners.
- **C4 keymap collision (`a` = allow/approve/ask).** Keys MUST be scoped to the focused cut-in
  with a visible focus owner; normative keymap in W23. Misbound approval = security bug.
- **C5 scene default.** W13's single scene is the self-improvement curve; constellation is not
  the default.
- **C6 modebar.** Render as session launcher, not a mid-session ModeProfile toggle.
- **C7/C8/C9** (time, switching, feedback absent) → owner decisions + W24/W25/W27.
- **C10 vacuous panels.** W28's tab→datasource registry structurally prevents fabricated
  numbers (`DIAGNOSTICS.md` §0 applies to the TUI).
- **C11 steel usage.** Provider-role bars are gold/ember; steel stays for external systems only.
- **C12 W22 scope holes.** Add `design/index.html`; pin the common-word list; reviewer models
  become "two families per ROADMAP §5".

Staging verdict: D is an M5 surface; M1–M2 ship the minimal slice = A's spine + D's composer +
W24 time surfaces + W23 keymap. No rails, inspector, scenes, or metric chips before their
mechanism waves.

## 2. Time awareness (W24) — essentials

Clock triad per event: `mono_us` (anchored monotonic, in-run durations only), `boot_us`
(boot-relative, cross-run active time within one `boot_id`), `wall_unix_ms` (display/offline
only). Invariants: durations MUST be monotonic differences; wall MUST NOT be differenced except
for cross-boot/offline intervals, which carry `wall_uncertain` and MUST NOT be scored for
calibration; suspend = wall advances > boot by >60 s; violations emit `clock_step`.

Model-visible markers (appended to turn tails/tool suffixes only — never the frozen prefix):
- M1 `[time] last user turn was 4h 12m ago; session was idle; host suspended 4h 02m;
  conversation resumed.` (+ `clock adjusted`, + calibration note when `n≥10`, throttled).
- M2 `[took 3m 21s]` / `[took 3m 21s, est 2m 00s, 1.6× over]` on tool results.
- M3 `[running] #a3 subagent 11m 04s (est 5m, over); #b1 bash 40s; 2 queued.`
- M4 `[task a3] done in 6m 12s (est 5m 00s, 1.2×): …; full: task_result("a3")`.
Live timers are TUI-only; the model sees time at step boundaries and the design MUST NOT
pretend otherwise.

Calibration: estimates optional (`expect_us` on `bash`/`task_start`, `estimate` tool that
returns the caller's own history on demand); scoring is log-ratio (`ln(actual/predicted)`),
`typical_factor = exp(mean_abs_log_err)`, interval coverage reported; **unknown estimate MUST
NOT score as zero error** (mirrors unknown-cost). Stats in `durations`/`estimates` tables,
rebuildable from raw, aggregate keys independent of wall clock and map order.

## 3. Multi-stream (W26) — essentials

Session = event log; stream = unit of work inside one session; a subagent is a child session
running the same loop code. `DispatchSpec { kind, prompt, model, tools, budget, expect_us,
worktree }`; `task_start` is a tool call through the single dispatch seam and returns the
**dispatch receipt immediately**. Pure scheduler `schedule_ready(views, caps, now)` with
priority Main > steered > Subagent > Task > EvalTrial; `StreamCaps { max_running=4,
max_queued=16 }`; overflow ⇒ typed `QueueFull`. Cancellation accepted-then-settled; never-orphan
holds across cancel. Depth cap 1 for v1.

Notification classes: progress ⇒ `Silent`; done/fail ⇒ `Digest` (coalesced, ≤1 per 60 s or step
boundary; 100 events ⇒ 1 digest); permission/budget decision ⇒ `Steer`; user/budget breach ⇒
`Interrupt`. Model harvests via `task_status`, `task_result`, `task_wait(timeout)` — the only
blocking primitive, capped and interruptible.

**Never-block invariant:** the main stream's step function contains no await on a child; child
results arrive as `TurnInput::ChildEvent` in the durable inbox. OpenCode's blocking limitation
is impossible by construction: the blocking tool is separate and capped; continuation is the
ordinary `TurnInput` path; streams are derived state so resume/fork reconstruct them.
`TurnInput = User | Steer | ChildEvent | ModelSwitch | Cancel | Scheduled`.

## 4. Loop-visibility contract (W27) — essentials

`TraceEvent::{Started, Finished { outcome, duration_us, usage, artifacts, sample }, Feedback}`;
`Feedback { source, subject, signal, attribution, split }` with
`Signal::Numeric|Categorical|Calibration|Steer`; provenance labels
(`provider_reported|estimated|counterfactual`); `SplitTag = Evolve|HeldOut|Ood|None`.

Eight requirements: emit through the one event seam (no side counters); subjects resolvable
from the raw log; stable `ErrorClass`; provenance on every numeric; feedback attributed and
split-tagged (held-out/OOD feedback MUST NOT be `Evolve`); predictions emit Calibration pairs
(unknown ≠ zero); no PII/file contents by default; version recorded, unknown refuses.

Measurement: coverage per component kind (pairing completeness = 1.0 for tool/request/stream/
eval); per-slice scores inside the same `evaluate`; receipts gain additive `slices`; per-slice
cost-per-accepted-edit; seeded-defect law — a component kind whose injected defect is invisible
in its slice MUST be marked not-loop-visible and its feedback MUST NOT feed selection.
User-steer feedback feeds the analyst report, never `S` directly.

## 5. Open decisions (resolved 2026-09-25 in `docs/EVOLVER.md` D1–D9; this list is the
historical prompt, retained for the rationale trail)

Resolutions: D1 constitution versions · D2 pessimistic unknown-cost bounds · D3 checkpoint-only
held-out veto · D4 per-class floors + Pareto · D5 meta-budget + fuse · D6 surprisal-weighted
trace selection · D7 hard ratchet + drift rebase · D8 wait charged to deadline · D9 fork
ownership + `shared` labels.

1. Constitution immutability (Ring 0 frozen even against the owner, new version invalidates
   comparability?) — algebra review.
2. Unknown-cost disposition in the band branch (bound-then-flag vs estimated-bound vs refuse
   outside Ring 1).
3. Held-out as veto (safety constraint) vs report-only.
4. Per-class no-regression + Pareto vs scalarised weights for "all users".
5. Meta-budget: rolling eval-tokens-per-accepted-edit ceiling.
6. Surprisal-weighted trace selection (first-class vs experiment).
7. Soft-decay ratchet `M ← max(S, (1−α)M)` as an option.
8. `task_wait` abuse: charge wait time against `StreamBudget`?
9. Fork cost attribution: shared stream costs labelled `shared` in branch views.

## 6. Control inventory (for wave briefs)

- C-T1 clock discipline (wall step fixture) · C-T2 suspend vs active gap · C-T3 unknown ≠ zero
  calibration · C-T4 marker goldens + append-only boundary · C-T5 duration rebuild determinism.
- C-O1 non-blocking dispatch ordering · C-O2 QueueFull at cap · C-O3 never-orphan under cancel
  · C-O4 digest coalescing (100→1) · C-O5 one-loop structural gate · C-O6 kill-resume requeue
  exactly once · C-O7 fork-under-children fold hash.
- C-L1 registry completeness · C-L2 provenance · C-L3 split tagging · C-L4 seeded-defect
  detection per kind · C-L5 Started/Finished pairing coverage.
