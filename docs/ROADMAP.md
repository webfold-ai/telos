# Intent — roadmap

Status: W00–W03 and the W22–W23 document waves are the active horizon; W04+ are planned, not
committed. Normative language:
RFC 2119/8174 keywords (`docs/RFC-KEYWORDS.md`). Every wave below is
a *dispatchable* unit: parallel tasks, disjoint files, a test-first acceptance, a falsifiable
control, and a named proof requirement. Format follows Penglai's wave plans (intent → tasks →
files → acceptance → controls → out of scope → closure record).

## 1. Structure

- **Epic** — an outcome the product MUST NOT ship without (E0..E8).
- **Wave** — one parallelizable delivery unit, 1–5 days of agent work, `W00..`; it MUST own an
  exit gate and a review record.
- **Task** — one agent, one brief, one PR, one file set (`I-W01-T3`); a task MUST NOT touch
  files owned by another task in the same wave.
- **Subtask** — a commit within a task; it MUST carry its own test.

A wave MUST NOT close until: all tasks are merged; wave acceptance passes; both reviewers have
signed; the closure record is written (`docs/waves/w<NN>-closure.md`).

### Task brief template (every dispatch)

```text
I-W<NN>-T<k> — <title>
Goal: <outcome in one sentence>
Files owned: <exact paths>
Interface: <types/traits touched, or "none — internal">
Exposure: <the mechanism this task edits and the counter that proves it fired>
Endpoints: <the correctness/completion split the eval must report>
TDD: <tests written first, named>
Falsifiable control: <mutation/negative fixture that MUST fail when this task is removed>
Proof: <none | Aeneas | Lean gate> — <what exactly>
Out of scope: <what this task MUST NOT touch>
Done: fmt + clippy -D warnings + tests + controls green; brief MUST be updated with closure notes.
```

### Closure record template (every wave)

```text
W<NN> closure — <title>
Merged: <task → commit → artefacts on disk, each with its file:line>
Gates: <the wave's own gates, re-run in this tree, each with its exit status>
Controls: <each control, the mutation that reddens it, and the red output>
Proof: <register row, grade per docs/PROOF.md §2>
Reviews: <reviewer family, the objections, and where each was dispositioned>
Budget: <declared ceiling, actual>
Residual obligations: <everything deferred, named, never dropped silently>
```

A closure record MUST carry three further lines, and those three lines are the **upgrade-guide
form** of `docs/UPGRADE-GUIDE.md` §2:

```text
What changed: <the break, in one line: old behaviour → new behaviour, and who is affected>
What a reader must do: <the ordered migration steps, or `no guide — nothing a reader must do`>
How to confirm: <the command the reader runs, and what it prints>
```

`What changed` names the surface: a receipt field name (`docs/RECEIPTS.md`), an `intent`
subcommand or exit code, a SESSION_FORMAT bump
(`telos-agent/src/types.rs`), or a control-catalog id
(`crates/intent-cli/src/tooling/control_catalog.json`). When one of those four moved, the wave
MUST land the guide `docs/UPGRADE-GUIDE.md` §2 requires — at
`docs/upgrade-guide/v<semver>/<kebab-item>/guide.md` for the version the break ships in — and
`What a reader must do` MUST be that guide's `## Migration` steps verbatim. Writing
`no guide` where a surface moved is a wave violation.

`How to confirm` is the guide's `HOW TO CONFIRM:` step: one command, and the output a reader
sees. A closure record that states a change and no command to see it has not confirmed anything.

The form exists; nothing enforces it. The gate that would is named, with its assertion, in
`docs/UPGRADE-GUIDE.md` §4.

## 2. Test-driven rules (normative)

1. Tests MUST be written before the implementation and committed first; `main` MUST stay green
   (red is allowed only within a task branch).
2. **Every acceptance criterion MUST ship a falsifiable control.** A control is a mechanical
   check that the test can fail: a mutation of the real source, a disabled mechanism, a seeded
   negative fixture, or a `cfg(control)` toggle. `just controls` MUST run them all.
3. A control that passes when the mechanism is removed is a bug in the control, and the task
   MUST NOT close. (Penglai's rule: "a check that cannot fail has no weight.")
4. Library paths MUST NOT use `unwrap`/`expect` unless the invariant is local and stated;
   errors MUST be typed and surfaced.
5. Parsers and paths MUST have property tests; TUI text MUST have snapshot tests; glyph 3D MUST
   have capture tests (Penglai's `target/captures/*.png` pattern).
6. Evaluation claims MUST carry their raw samples: paired seeds, per-trial rewards, token counts.

## 3. Falsifiable controls by area (examples)

| Area | Control that must fail when removed |
|---|---|
| selection floor | raise `delta` by 1ε → a candidate below the floor becomes admissible (red) |
| token cost rule | raise `beta1` → a token-inflating candidate that was rejected becomes admissible |
| unknown cost | drop the `None`-cost rejection → a gain with unmeasured tokens is admitted (red) |
| paired trials | N≥30 base re-runs pre-registered with a fixed quantile and an injected-noise check (known σ must be detected); disabling pairing widens the null band beyond the pre-registered bound |
| missing-trial rule | delete a trial → `S` changes with the full denominator (red) |
| history faces | delete a rejected record → `tried()` loses its component (red) |
| streaming tool loop | random chunk splits of one recorded SSE stream → identical transcript (red); a single scripted full-chunk stream cannot expose fragmentation |
| tool-use pairing | drop or truncate a streamed call → every `tool_use` still gets exactly one result (never-orphan invariant) |
| session recovery | every acked `TurnInput` appears exactly once in the canonical fold hash under fault injection at every write boundary (torn line, fsync order, double claim, fork-under-append) |
| permission pipeline | force `allow_all` in the single dispatch seam → the denied-path e2e goes red |
| path jail | absolute-path and symlink escape fixtures (with the verify writing at the incumbent tree) must be denied and the incumbent hash unchanged |
| compaction | remove the boundary marker → resume test loses the summary lineage |
| prefix discipline | appending events leaves `hash(prefix_i)` bit-identical for `i ≥ i0`; a seeded mutation inside the prefix changes it |
| worktree isolation | symlink/absolute escape leaves the incumbent tree hash unchanged; no worktree left behind; parallel `k` trials do not contend on git locks |
| receipts | hash-chain(commit, inputs, raw per-trial rewards, token counts, job); mutate a raw reward or token count → `readjudicate` recomputes `S`/`C` and refuses; canonical float encoding (bit-hex round-trip) |
| family-wise delta | inject `m` null candidates with `delta_1` threshold → accept rate breaches family false-positive bound (red); `delta_family = a(m)*delta_1` keeps bound |
| censoring (ceiling-cancelled passing patch) | cancel trial at ceiling with passing patch → scored as failure or missing (red); must record `correctness = pass`, `completion = ceiling` in censored stratum |
| unexercised edit | candidate modifies knob that never binds (`fired == 0`) → admitted to selection (red); must be excluded as `unexercised` |
| served-model drift | route eval to unpinned/drifted backend model → eval scores candidate (red); pre-flight drift gate must refuse |
| usage-semantics double count | feed cache-inclusive provider usage into exclusive counter → composition sum exceeds request total (red) |
| post-hoc partition | candidate rejected on pre-registered strata admitted via partition chosen after viewing panel (red); post-hoc stratum barred from selection |
| task-clustered significance | evaluate correlated paired repeats with naive unclustered variance → confidence interval artificially narrows below task-bootstrap bound (red) |
| glyph 3D | per-cue thresholds pre-registered before the capture run; each cue's removal independently breaches its threshold, or the cue claim is dropped |
| Aeneas refinement | mutate the Rust rule → `lake` build or refinement test goes red; the Lean spec is frozen in-repo under `proof/` (content-hash-pinned) and sourced from the paper |

## 4. Proof boundary — what gets Aeneas/Lean

The rule: **decision logic on security/acceptance boundaries MUST be proved within Aeneas's
actual fragment (no floats, no OS paths); everything else MUST be tested and named as trusted.**
Encoding boundaries — float conversion, OS path mapping — MUST be tested, never silently claimed.
The full register — every pure decision function, its encoding, status and control — MUST live
in `docs/PROOF.md`, and a new algebra function MUST NOT merge without a row there. The table
below is the summary.

| Logic | Method | Why |
|---|---|---|
| `selection::{cost_rule, judge, select_round}` | Aeneas on a fixed-point encoding of a **plain verdict enum** (reason strings and `fmt` stay outside the proved function; component counts keyed by an enum); f64 bridge differential-tested | the accept/reject boundary is the product's integrity |
| `relative_cost_change` unknown-cost rule | property tests: unknown ≠ 0; gain-with-unknown-cost refuses the budget branch | selection integrity (Intent rule, divergence from the Python reference) |
| `schedule::edit_budget` | Aeneas: integer table lookup + monotonicity + `b_min ≤ b_t ≤ b_max`; cosine generator tested; **spec frozen in-repo under `proof/` (content-hash-pinned), sourced from the paper** | numeric anneal feeding every round |
| `components::novelty` (integer/set core) | Aeneas | influences selection (`ν`) |
| `components::normalize` / `classify_diff` | named trust: regex classification, tested | tag recovery, not a boundary |
| `evaluate` missing-trial denominator | property tests | a candidate cannot improve by destroying trials |
| receipt canonicalization | property tests: f64 bit-hex round-trip, hash-chain order | replay integrity |
| `intent-agent::approvals::decide` (`telos-agent/src/approvals.rs:160`): `(mode, tool name) → Allow \| Deny(reason) \| Ask { rule } \| Propose { rule }` — the 4-arm `Decision` over `Sovereign \| Guarded \| Plan` × read-only/mutating | Aeneas **owed** at W16, and no longer conditional: the single dispatch seam does call it, at its one call site `telos-agent/src/seam.rs:140`; until that refinement lands it is trust row #3 in `TRUST.md` | security boundary; a proof of a non-seam is theater |
| `tools::path_jail` byte-slice predicate | same precondition: the seam must call the predicate (deny e2e green) before it is proved; OS path mapping tested | containment boundary |
| `sandbox` syscall transforms (landlock/bwrap/seatbelt) | tests only; named trust boundary | FFI/syscalls outside Aeneas fragment |
| `orchestrate::{schedule_ready, admit_dispatch, classify_notification}` | Aeneas (W26); integer priorities and enums | admission and notification shaping gate stream safety |
| `evaluate::aggregate` (weighted `S`, missing = 0 full denominator) | Aeneas (W06) on integer/fixed-point moments | benchmark integrity: a candidate cannot improve by destroying trials |
| `time::classify_gap` + calibration counting/unknown rule | Aeneas (W24); `ln`/`exp` scoring named trust | duration honesty (unknown ≠ zero) |
| provider parsers, context compaction, TUI | tests only | correctness, not security |
| apeiron `Table` itself | upstream programme (G1/REG-1) | consumer conformance tests only |

Every Aeneas-refined item gets a **mutation control**: change the Rust function → the Lean
build or the refinement test must fail. Unproved trust boundaries are listed in
`docs/TRUST.md` with their failure modes.

## 5. Review protocol

- Per-task review (attributable objection or reasoned "no objection"); the wave gate requires
  interface sign-off, not a second full pass. Reviews live in `reviews/w<NN>-<model>.md`.
- Reviewers must produce concrete, testable objections; "LGTM" is invalid.
- **The protocol is validated, not assumed.** Before it is trusted (and before W19 automates
  it): seeded-defect trials — inject N known defects per wave class, require the two-reviewer
  pair to name ≥X% before sign-off counts; record the misses.
- **Differential testing is the model-free guarantee**: every numeric core is checked against
  the Python `rrsi` reference on shared fixtures; divergence is an objection no model can waive.
- Every wave carries one *red task*: a task whose control must be found broken and fixed before
  the wave gate opens.
- Different model families reduce, but do not remove, correlated blind spots; they are a
  measure, not the guarantee (see differential testing above).

## 6. Epics and waves

### E0 — Gate integrity (before and alongside everything)

Every wave in this section follows one normative rule: **the Exit line MUST be demonstrated
before the wave closes, and each control MUST be shown red-on-removal; a wave that cannot
red its controls MUST NOT merge.**

**W00 — Failure reproductions.** `scripts/gates.py` implements the checks from
`docs/LESSONS.md` §3; `scripts/gates.py --controls` builds a violating fixture for each check
and requires it to go red. Runs on every PR and at every wave exit.
- T1 gates: lockfile, pinned deps (no `branch =`, full revs), manifest truth (CI `-p` targets
  resolve), file/crate size budget, single dispatch path, docs path integrity.
- T2 controls: all fixtures red-as-required; a new check without a control does not merge.
- T3 wiring: `just gates` / `just controls` (justfile) + CI job `gates` with the first workflow.
- T4 catalogue discipline: new failure classes append to `LESSONS.md` with their gate + control;
  `ISSUES.md` gets the recurring pattern, never the one-off bug.
- Exit: `python3 scripts/gates.py` green; `--controls` all red; `DIRECTION.md`/`TRUST.md` current.

### E1 — Workspace MVP (the coding loop)

**W01 — Real model loop.** Goal: `telos-runtime agent -p "task"` runs a real model through tools.
Entry condition: a committed types-only interface snapshot for `intent-agent` (`ApprovalMode`,
`Event`, `ToolSpec`); changing those types after dispatch is a wave violation.
Three contracts are frozen first and change only by explicit decision: **event schema**,
**tool-result append format**, **CLI exit codes**. T2 implements the loop against a **mock
provider**; only T5 talks to a real model.
- T1 provider adapters: `deepseek`, `google` (Vertex), `xiaomi` + credential resolver
  (explicit opt-in, provenance logged) and the **single** retry classifier — tests:
  model-ref parse, auth precedence, SSE chunk parse; control: malformed chunk fixture must
  fail the parse test.
- T2 HTTP policy in `intent-agent` against a mock provider (tool-call loop, no provider
  quirks) — properties: random chunk splits of one recorded SSE stream → identical transcript;
  parallel tool calls in one response; mid-stream error/retry after a partial append; cancel
  mid-tool; every `tool_use` gets exactly one result (never-orphan). Control: omit `tool_use`
  handling → the golden transcript drifts (existence is not enough; the split property is the
  test).
- T3 approvals: `Sovereign | Guarded | Plan` modes at the execution boundary — tests:
  denied path under Guarded; control: switch mode to Sovereign in the fixture → denial test red.
- T4 event log v0 (JSONL, **versioned schema** so W04 extends rather than replaces it) —
  tests: replay produces identical transcript; torn/partial line handling; control: drop an
  event → replay mismatch.
- T5 `telos-runtime agent` one-shot CLI — tests: exit codes, stdout contract; control: remove
  tool-result append → golden transcript drifts.
- Exit: on the committed 10-task tiny suite, ≥7 tasks pass in 3 of 5 runs, each run archived
  as a transcript; all controls red-on-removal; 2 reviews.

**W02 — Tools + pipeline.** `read/write/edit/patch/glob/grep/shell`, content-hash edit anchors
with stale-anchor rejection, output spill, MCP catalog v0 (namespaced `server_tool`), read-only
LSP diagnostics, subagent spawn (child session); one dispatch path. TDD per tool with negative
fixtures; control: bypass approval → e2e red.

**W03 — TUI v0 (the Sovereign slice of direction D).** Ratatui shell in the aesthetic law:
transcript, folded reasoning chips, tool windows, status rail, **pinned composer with
`steer while running` vs queue**, **keymap v0** (W23's input layer), **timestamps + durations**
(W24 markers M1/M2 in the turn fence and winbar). No rails, inspector, scenes or metric chips.
Snapshot tests; controls: unfold-all regression + marker goldens.

**W03b — Live session (the interactive surface).** The one loop driven from the surface: a live
driver wires the composer's steer/queue to a running `SessionHost`, the surface tail-follows the
append-only log and folds the transcript as it streams, reasoning stays a collapsed chip
(`ARCHITECTURE.md` §1.10), SIGINT cancels (`Cancelled → 130`), and `AGENTS.md`/`CLAUDE.md`
discover into the `instructions` block as a derived `instructions_changed` break. This is the
DIRECTION priority "replace OpenCode in daily use first" and the M1 blocker; no second runtime.
Brief: `docs/waves/w03b-live-session.md`. Controls `ctrl-w03b-*`; snapshot + capture tests at
80×24/120×40/200×60. Depends: W01, W03′/W29, W04, W26, W27, W30, W31.

### E2 — Session and context

**W04 — Store, resume, fork.** Extends T4's versioned event schema (v0 → v1) with recovery
fields; crash-safe inbox claims; git-tree snapshots + revert at message boundaries; `telos-runtime
resume --last`, fork from message N. Controls: fault injection at every write boundary — the
invariant is "every acked `TurnInput` appears exactly once in the canonical fold hash" (torn
line, fsync order, double claim, fork-under-append), not one kill fixture; snapshot revert
restores the exact tree.

**W05 — Prefix discipline + compaction.** `StablePrefix` + append-only assembly; **frozen
runtime snapshot with `CacheHash`** (one immutable value owns system prompt + tool schemas;
interchangeable for caching iff the hash matches); last-step tool-definition retention so the
cache prefix survives; compaction ladder with boundary markers and circuit breaker. Compaction
MUST include a memory-curation pass (merge/supersede/tombstone with receipts) per the owner
decision; a compaction that leaves the stale-memory ratio above the pre-registered bound is a
red control. Controls: schema reorder changes prefix hash; removed breaker loops on the failing
fixture; snapshot rebuild from identical inputs is byte-identical; remove the curation pass →
stale-ratio control red.

### E3 — Evolver (the differentiator)

W06 and W07 depend on decisions D10–D14 of `docs/EVOLVER.md` (D10 family-wise delta, D11
treatment exposure, D12 censoring and endpoints, D13 served-model drift gate, D14 usage-semantics
declaration).

**W06 — Evaluation runner + paired seeds (RRSI protocol subsumed).** Detailed brief:
`docs/waves/w06-evaluation-runner.md`. `Suite` registry (smoke/evolve/held-out/OOD per mode and
user class; runner, scorer, weights, guards, δ), k trials, worktrees, a paired seed/task
schedule shared by incumbent and candidate, determinism capture, `eval.json`; **missing trial = 0
with the full denominator**, **weighted S** (weights make a suite's own metric, e.g. criteria
passed), **per-suite δ from a persisted calibration record** (method, n_evals, k, `S_base`,
`C_base`). Pre-registered before the first round: N≥30 paired base re-runs, the quantile level,
and an injected-noise sensitivity check (a known σ must be detected); worktree controls: a task
whose verify writes through a symlink/absolute path must leave the incumbent tree hash unchanged,
no worktree is left behind, and parallel k trials do not contend on git locks.
Safeguards from the harness-effect study (arXiv:2609.11987) are baked into the protocol:
candidate family-adjusted threshold `delta_family = a(m_t)*delta_1` (D10, G1); two-endpoint
grading (`correctness` vs `completion`) with ceiling-cancelled passing patches graded rather than
zeroed, time-censored stratum, and non-compensatory completion guards (D12, G3); treatment
exposure counters (`fired`/`unexercised`, D11, G2); pre-flight served-model drift gate (D13, G4);
declared cache usage semantics preventing double-counting (D14, G5); pre-declared strata barring
post-hoc partitions from selection (G6); task-clustered paired significance bootstrap (G7);
truncated rounds (`eval_budget_exceeded`) report-only without ratchet update (D12); and product
claim discipline (G8).
Controls: delete a trial → score changes; destroying difficult trials must not improve S
(missing=0); disabling pairing widens the null band beyond the pre-registered bound; harness-effect
controls `ctrl-w06-c-g1-family-delta` through `ctrl-w06-c-g8-claim-level` red-on-removal.
Instrument: `domains/evolve` is the Evolve suite (12 tasks; strata `algorithms`/`parsing`/
`data-shapes`/`discovery`/`performance`; shapes — *audit*, where the shipped code passes its
visible test but deviates from the spec, and *signal*, where it fails; difficulty carried by
breadth (`SPEC.md`), discovery and a performance gate rather than edge-case trivia; splits
evolve/held-out/smoke), membership frozen by content hash in `domains/evolve/suite.json`
(`scripts/suite-freeze.py --check`, gate `suite_freeze`), with a committed reference solution per
task proving it is solvable and a sub-1.0 seed proving it has headroom (seed mean 0.53). Measured:
complete-spec v1 scored S=1.0 and audit-shaped v2 scored S=0.95 on `deepseek/deepseek-chat`, which
is why v3 adds breadth/discovery/performance. `domains/tiny` stays the smoke suite.

**W07 — Round v0.** Analyst → proposer → critic → evaluate → selection, on a tiny suite with
a text-only harness slice (prompts/config). Receipts v0; a minimal held-out readout (reporting
only, never a selection signal). The first use of an apeiron `Table` in a candidate is gated on
W18's adversarial-key corpus (HashDOS is claimed under apeiron's G1 programme, not proved by
us). Controls: floor/cost-rule/unknown-cost mutations (§3); disable history conditioning →
repeated proposals reappear (red). Exit is mechanical: every candidate carries a receipt,
`readjudicate` reproduces each decision and MUST recompute `correctness_rate` from raw verdicts;
exit MUST run the floor/cost/unknown-cost mutations plus the new family-delta, exposure,
censoring/truncated-round, and drift mutations; all controls red — a round that rejects every
candidate still exits green.

**W08 — Attribution + readjudicate.** `predicted_affected` scoreboard; receipt as a
hash-chain over (commit, inputs, raw per-trial rewards, token counts, job id) with canonical
float encoding; `readjudicate` recomputes `S`/`C` from the raw samples and refuses on any
mismatch. Control: mutate a raw reward or a token count → readjudicate detects it (mutating an
input alone is the weak version).

### E4 — Companion

**W09 — Daemon + scheduler.** Long-lived session, cron/heartbeat lanes, wake-on-event; shares
the loop. Control: restart daemon mid-job → job resumes or is explicitly re-queued, never lost.

**W10 — Memory + skills with provenance.** Files + SQLite index; provenance classes; background
review proposing patches (receipted, gated). The agent is the first-class consumer **and
curator**: recall plus curation tools, supersedes chains, tombstone semantics, hygiene metrics
(stale ratio, orphan count, chain depth) with a pre-registered stale-ratio bound and curation
budget; W32 audits and overrides. Memory evaluated under the W06 protocol with the adapted
memory suites (needle-in-history, key→value recall; `docs/study/memory-architectures.md`
§ relevance). Controls: cross-session recall fixture; remove provenance gate → agent-authored
memory promoted to human (red); curation-pass fixture drops the stale ratio below the bound.

**W11 — (cut) One channel adapter.** Deferred past M6 with the rest of the channel surface
(§8). A channel is step one toward the zoo this roadmap forbids; W09–W10 prove the companion
on the TUI/stdio surface, which is a local channel already.

### E5 — Surface

**W12 — Aesthetic implementation.** Tokens, typography, dither, window chrome, cut-ins,
reduced-motion. Snapshot + capture tests; control: contrast test fails below minimum.

**W13 — Glyph scene (one).** The self-improvement curve only — the one scene that answers a
real question ("is this thing getting better?"). Per-cue capture thresholds pre-registered
before the capture run; a cue whose removal does not breach its threshold is dropped from the
claim. `bevy3d` and the remaining scenes are deferred past M6 (pure surface until the core is
trusted).

### E6 — Trusted core

**W14 — apeiron `HistoryStore`.** Table-backed history behind the existing trait. Control:
swap backends → identical summaries.

**W15 — Aeneas I.** Extract/refine `edit_budget`, `novelty`, `path_jail` with mutation
controls. Gate: `lake build` green on the pinned toolchain.

**W16 — Aeneas II.** `judge`/`cost_rule`/`select_round` + `policy::decide` refinement; publish
`docs/TRUST.md`. The unknown-cost band branch MUST become the pessimistic interval of
`docs/EVOLVER.md` D2 before the refinement freezes. Control: each mutated rule reddens the
refinement.

### E7 — Hardening and OOD

**W17 — OOD suites + replication.** Held-out splits per mode; adapted memory benchmarks
(needle-in-history, multi-fact multi-session, recall-under-compaction) as OOD reporting;
second frozen policy on the same suite (RRSI cross-policy replication), plus a **black-box
differential reference** against the independent same-paper port `memoryfold::auto::rrsi`
(`verdict::rrsi_selection`) in the same-org webfold-coding-agent ecosystem — reference only, no
code copied, FSL-1.1-Apache-2.0 boundary per `docs/LINEAGE.md`. Evolution allowed only
on the evolve split. Control: leak a held-out task id into the harness → critic rejects
(fixture); held-out-derived feedback tagged `Evolve` → red (W27 `SplitTag` fixture);
on a shared fixture the two RRSI implementations diverge → the differential check names the
divergence rather than silently preferring one.

**W18 — HashDOS + adversarial keys.** Adversarial key corpus for state tables; control:
degrade the table to a linear probe → the worst-case fixture breaches the recorded bound.

**W19 — CI + review automation.** `just gates` (fmt, clippy, test, controls, captures). The
review protocol is automated only after its seeded-defect validation (§5); until then it is
human-run with recorded misses.

### E8 — Diagnostics and economics (`docs/DIAGNOSTICS.md`)

W20–W21 are the measured economics; W36–W40 are the resource and budget admission contract
(`docs/DIAGNOSTICS.md` §7), in that slice order.

**W20 — Diagnostics v0 + cache guard.** Event schema v1.1 (clock fields, duration/estimate,
stream, outcome/feedback rows): per-block cache attribution + prefix hash, priced cache breaks
with **causes derived from the projection difference** (`PrefixShape`), section attribution,
pinned rate tables, `lineage_key` (never the vendor's `prompt_cache_key`), per-vendor cache
capability table, `telos-runtime stats --json`. **Cache guard**: a mock-provider test measures
byte-identical shared prefixes and fails below the pre-registered tail-average hit; runs on
every wave exit. Controls: hand-computed cost fixture (perturb the rate table → red);
composition sum equals request total; provenance labelling (provider reports nothing ⇒
`estimated`); deterministic rebuild; cache-guard fixture (shuffle tool order → red). Exit:
every displayed number is recomputable from raw events.

**W21 — Economics surface.** TUI `ECONOMICS` rail and diagnostics overlay (stacked prompt
composition, break list with prices, cost breakdown); Evolver unit economics (cost per
accepted edit) linked to receipts.

**W22 — Plain language and realism.** Existing brief (`design/w22-plain-language.md`), amended:
the vacuity audit gains a `wave` staging column; scope includes `design/index.html`; the
common-word list is pinned; reviewers become "two families per §5". No Rust. Exit:
`check-language.py` green on all live design files; zero unlabelled panels; both reviews
dispositioned.

**W23 — Surface interaction law.** AESTHETIC amendments: density clause (one surface, two
densities), collapse ladder at 80×24, normative keymap (global vs modal; keys scoped to the
focused cut-in with a visible focus owner), modal cut-in queue (guard > plan > evolution result),
view-state file (fold flags/scroll/tabs; not the event log). Control: `check-keymap.py` — every
key in the design resolves to a keymap row; delete a row → red. No Rust.

**W24 — Time awareness.** Clock triad (`mono_us`/`boot_us`/`wall_unix_ms`) + `clock_anchor`;
markers M1–M4 appended only to turn tails and tool suffixes; `durations`/`estimates` tables;
log-ratio calibration with the unknown ≠ zero rule. W24 MUST also make the **task** a
first-class measured subject: `task_id` in the common event fields plus a paired
`task_open`/`task_close` (a task is a `TurnInput::User` admitted on a quiescent main stream,
closed when the turn and all transitively dispatched streams are terminal); W27's
`Started`/`Finished` MUST carry the same `task_id`. Reference: `docs/study/comparison-protocol.md`
§2 and §5.3. Control: removing the close event breaks the per-task wall report (red).
Controls C-T1…C-T5 (`docs/study/design-synthesis-2026-09-25.md` §6). Proof: `classify_gap` and
the calibration counting/unknown rule are **Aeneas (W24)** per `docs/PROOF.md`; the float
wall-clock scoring (`ln`/`exp`) and `format_dur` are **Named trust** and owe no proof.

**W25 — Model switching + role registry.** Per-role `provider/model` in config; `TurnInput::
ModelSwitch`; switches priced via the break classifier and refused during eval (policy frozen at
the dispatch seam). Controls: remove the freeze → refusal test red; remove break pricing → the
priced-break assertion red.
 W25 residual (closed by `b47c000`; the record as it stood is in `docs/waves/w25-closure.md`):
 the production switch pricer is `RegistryPricer` at both call sites
 (`telos-agent/src/model_loop.rs`, `crates/intent-cli/src/main.rs`), a `BreakPricer` backed
 by W20's `intent_core::stats::rates::RateRegistry`. The price is `cost_write − cost_read` over the
 table of the model switched *away from* — the previous rate version — and the event's
 `rate_version` is that table's own `version`, not a local label. Rate tables are delivered as
 `--rates DIR` (`telos-runtime model switch`) or `INTENT_RATES_DIR` (the loop has no flag and reads the
 environment); a named directory that cannot be read or parsed refuses, and no directory named at
 all leaves the registry empty. A switch whose model has no table is unpriced — `telos-runtime model
 switch` prints `price=unpriced` with the model and the reason — never priced zero (unknown ≠
 zero). Still open: no rate tables ship in-repo, so every switch is unpriced until a directory is
 given, and `DEFAULT_BREAK_SUFFIX_TOKENS = 1_000` is a configured estimate that W27 replaces with
 the loop's measured prefix length.

**W26 — Non-blocking streams.** `DispatchSpec` + `task_start` through the single dispatch seam;
pure `schedule_ready` (Aeneas candidate); `StreamCaps`; accepted-then-settled cancel;
notification classification with digest coalescing; `task_status`/`task_result`/`task_wait`.
Controls C-O1…C-O7; exit: a mocked 60 s child plus a live stream, keystroke ack p95 < 200 ms.

**W27 — Loop-visibility contract.** `TraceEvent`/`Feedback` contract; `outcome`/`feedback`
events; per-slice scores + additive receipt fields; `telos-runtime trace coverage --json`;
seeded-defect law. Controls C-L1…C-L5. MUST land before W17 relies on `SplitTag`.
 W27 MUST call `TaskTracker::finish()` at stream/session quiescence (the W24
one-step deferral obligation) so the last task of a session closes.

**W28 — Operator rails, staged.** Superseded in part by the 2026-09-25 calm-surface decision
(`docs/DIRECTION.md`): the inspector tabs and nav sections are cut; W28 covers only the
surviving on-demand mechanisms (the registry gates detail views, not persistent rails).
Each surviving detail view ships only with its mechanism, via a compile-time
detail→datasource registry (an unregistered view MUST NOT render). Snapshot tests at
80×24/120×40/200×60 with empty-state goldens that never fabricate numbers. Control: registry
pointed at a missing datasource → view absent (red if it renders).

**W29 — Calm surface.** Owner directive 2026-09-25: cut the persistent inspector
(Scene/Checks/Receipts/Approvals/Limits) and the nav/workspace/companion columns; the default
surface is transcript + composer + one status line (OpenCode's spirit). Evolver results and
receipts render inline as one-line expandable entries; approvals are the existing guard cut-in
plus a status-band one-liner; cost/context are status-band chips with on-demand detail;
multi-agent streams and companion presence live in the stream/status line. Applies: mock
rewrite, `AESTHETIC.md` §3/§4/§9 replacement of W23's A1, keymap/control pin updates,
audit/lexicon re-verdicts (`cut`). Control: `design/check-calm.py` — the default-state DOM
contains no `<aside>`, nav column, inspector panel or table view; reintroducing a persistent
column reddens. No Rust.

**W30 — Config core + Log/Settings overlays.** Strict layered TOML (built-in defaults → user →
project → local → `--set`) with per-key provenance; `deny_unknown_fields` with edit-distance
suggestions (fixes the silent-ignore finding); secrets by reference only; one pure edit core
shared by the `telos-runtime config` CLI and the Settings overlay; `config_change` events and receipts;
`import opencode|claude-code|codex --dry-run`; the general Log overlay. Brief:
`docs/waves/w30-config-and-overlays.md`; evidence `docs/study/config-ux.md`; design
`design/settings-design.md`. Controls: unknown key reddens; provenance deterministic; TUI edit ≡
CLI ≡ file bytes; a secret can never be echoed.

**W31 — Documents.** File browser, text reader, editor and a Markdown/LaTeX/KaTeX viewer, with
highlights and comments anchored to content hashes (append-only, provenance-stamped, readable by
the agent). T1 is the pre-registered rendering decision — TUI-native markdown + Unicode math,
sixel/kitty image rendering of typeset math, or a local HTML preview with annotation sync — with
trade-offs recorded before implementation; the decision MUST also record how the W35 artifact
lane (HTML/PDF) attaches to the settled viewer. “No second editor”: reading, reviewing or
annotating a file MUST NOT require another application. Depends: W03′ shell, W12 tokens.

**W32 — Knowledge.** Operator audit/override console over the W10 provenance model (the agent,
not the operator, is the primary writer): browse/search, “why does the agent know this?” (source
session, agent, evidence, timestamp, supersedes chain), curate (supersede/tombstone with
receipts; no hard deletes), companion recall surface. Depends: W09/W10. Controls: a memory
without provenance MUST NOT render; a hard-delete attempt reddens (tombstone required); every
curation appears in the Log with a receipt.

**W33 — Chat + agent browser.** A summoned general-chat surface (companion mode) and an
agent/session browser: live and recent streams with digests, expandable transcripts,
open/steer/cancel. Depends: W26 streams, W09 daemon, W03′ shell. Control: every displayed stream
resolves to an event-log derivation.

**W34 — Peer sessions.** Live sessions on one host discover each other and exchange short text
messages: a per-session Unix-socket listener plus a runtime-directory manifest (kernel
credentials; claimed names labelled as claims), `peer_list`/`peer_message` tools through the
single dispatch seam, delivery as `TurnInput::Peer` into the receiver's durable inbox with a
non-blocking typed status (`queued | held | refused | undeliverable`). Inbound admission reuses
the `policy::decide` core (W16); cross-profile inbound is held by default with an
approve/refuse/expire path recorded as events; message content is untrusted, plain text only.
Depends: W26 streams/inbox, W09 daemon, W30 config, W33 agent browser. Controls: bypass the
admission decision → an unapproved cross-profile message lands in the inbox (red); remove the
hold path → the same message auto-delivers (red); kill the peer mid-send → `undeliverable`
without blocking (red); deliver one message id twice → one inbox entry, one trace row (red);
stale socket → discovery reports the peer gone and reaps it (red while it lingers). Proof: no new
pure core; admission is the registered `policy::decide` (W16), and a new admission function MUST
NOT merge without its `docs/PROOF.md` row. Out of scope: remote/multi-host peers, identity
beyond the local uid, file or structured payloads, broadcast/quorum barriers.

**W35 — Artifacts.** The settled viewer MUST cover the modern-app artifact matrix, rendered
in-plate: Markdown, HTML, LaTeX/KaTeX math, Mermaid diagrams and PDFs, each opening in the
Documents plate with the raw source/bytes one key away where the format has text. The ideal is
`ratatui` rendering — native cells where a format lays out honestly (text, Markdown, simple
math), the terminal image protocol (sixel/kitty) for what needs a layout engine or rasterizer
(display math, diagrams, HTML, PDF), all cached by content hash, capability-detected, with an
extracted-text fallback and a typed notice when a format cannot render. Opening the system
browser is an acceptable explicit escalation, never the default and never required for a passing
gate. Chat (W33) offers a just-written artifact as an openable card; a rewrite live-refreshes
the render. T1 is the pre-registered artifact-rendering decision (per-format lane, engine, pin
and trade-offs recorded before implementation); any engine is offline, pinned, network-disabled
and named in `docs/TRUST.md` before it merges. Depends: W31 viewer/plate, W33 chat, W30 config.
Controls: a truncated or non-parsing artifact renders a typed notice, never a blank; a renderer
network attempt reddens; unsupported terminal graphics falls back to extracted text visibly;
live refresh keeps scroll/anchors; the default text/Markdown path still spawns no child process
(W31 R3). Out of scope: PDF/image annotation, WYSIWYG editing, an embedded IDE, hosted viewers.

**W36 — Host snapshots.** The Host view of `docs/DIAGNOSTICS.md` §7.2 as one typed read-only
snapshot: effective cgroup limits reported beside host totals, PSI memory and IO pressure, disk and
tmpfs bytes and inodes, and the build-lock holders the supervisor already records. Every field
carries provenance, sampling time and a completeness class; an unreadable field is `Unknown`, never
zero (`DIAGNOSTICS.md` §0.3). A process scan is an observation: the snapshot reports a process, and
only the supervisor's durable lease record refuses a launch (`DIAGNOSTICS.md` §7.3). Controls: a
saturated pressure fixture is admitted when the pressure check is disabled; an unreadable
`/proc/pressure` is rendered as 0; a cgroup limit below the host total is replaced by the host
total; a zero-load fixture is still admitted, since zero load is a legitimate reading and not a
defect. Proof: the effective-capacity decision core is Aeneas (W36); the `/proc` and cgroup reads
are Named trust, listed in `docs/TRUST.md`. Out of scope: forecasting and the economics surface
(W40); any write to a cgroup.

**W37 — Budget reservations.** The monthly envelope of `docs/DIAGNOSTICS.md` §7.4: default
$100 USD per calendar month with its timezone and coverage recorded, balanced pacing, a pre-spend
overspend warning, and no auto-increase. `spendable = monthly_limit − settled −
outstanding_commitments − protected_reserve` in micro-USD integers, reserved atomically before a
launch, allocated before each provider request, settled with the unused part released, and durable
across crash, retry, cancellation and compaction. One accounting authority per budget account:
instance registry files are for discovery and are never independently spendable. Reservation rows
are `EventLog` rows, because a fact that must survive a lost notification does not belong in a file
a supervisor may rewrite (`docs/SWARM.md` §8). Controls: two supervisors compete for the last
affordable allowance and exactly one reservation succeeds (the first economic control); crash,
retry, cancel and compaction each leave the commitment intact; a cancelled turn with unknown usage
keeps its commitment; two registry files naming one account cannot both settle. Proof: the
spendable and reserve/settle decision cores are Aeneas (W37); the lock and file I/O are Named
trust. Out of scope: the request-side cap (W38), planning and the surfaces (W40), and any purchase
of credits.

**W38 — Provider enforcement at the request boundary.** The gap named in `docs/DIAGNOSTICS.md`
§7.7: `TurnRequest` (`telos-agent/src/providers/mod.rs:564`) carried no output-spend bound —
every construction now names `pub bound: RequestBound` (`:568`) — so admission alone gave no hard
financial cap. Add provider-enforced output and reasoning limits and bounded retry accounting at the
request boundary, with the tier for the expected request size priced conservatively for a cache miss
(`telos-core/src/stats/rates.rs:91`) and a cache-savings forecast recorded separately as a
counterfactual. Controls: a mock provider that ignores the output cap reddens the allowance
assertion; retry exhaustion stops at the bound instead
of looping; the baseline rate applied above a tier threshold reddens; a cache-savings forecast is
never debited against a reservation. Proof: the request-bound and retry-accounting cores are
Aeneas (W38); provider billing and IO are Named trust. Out of scope: hard financial control over
external OpenCode workers, which stay ADVISORY until their billable requests face equivalent
enforcement.

**W39 — Admission integration.** The one admission path over the three shared views
(`docs/DIAGNOSTICS.md` §7.2). Six hard checks, each a refusal with a named cause: authorization,
dependencies, path and build-lane ownership, host capacity, budget and provider quota, and known
pricing with an enforceable request bound. One typed snapshot set serves the agent tool, the TUI
and the supervisor, so a field cannot differ per surface. The keep-alive invariant reads: eligible,
affordable work with available resources receives a bounded dispatch decision, and a refusal with a
cause counts while silence does not. Controls: each check disabled in turn admits the fixture it
exists to refuse; the same eligible work under no capacity records a decision and not nothing; the
agent tool, TUI and supervisor read one snapshot. Proof: the admission predicate is an Aeneas row
beside W26's `admit_dispatch` (`docs/PROOF.md`), with one control per check. Out of scope: which
admitted alternative to choose (W40).

**W40 — Forecasting and surfaces.** Economic planning among admitted alternatives: which task,
which model, how many agents, escalate, batch or defer. History is grouped by task class, model,
context size and conditions, and includes failures, retries, reviews and integration costs; the
reported metric is cost per verified outcome with completion time and reliability, not dollars per
token. Forecasts are empirical, carry uncertainty intervals, and are conservative when history is
sparse; a more sophisticated planner lands only on a measured improvement. Pacing defaults are
`docs/DIAGNOSTICS.md` §7.6, and the fifty-agent target stays a capacity target that budget or host
constraints may reduce. Surfaces: the economics rail and diagnostics overlay carry spendable,
outstanding commitments and pacing as one-line entries. Controls: a history that drops failed runs
overstates affordability; a sparse class is given no point estimate; a planning change with no
measured improvement is refused; the surface never shows a spendable number the reservation path
would refuse. Proof: none for the planner, and forecast accuracy is a measurement under
`DIAGNOSTICS.md` §0.3, labelled `estimated`. Out of scope: a learned planner, and any change to a
gate, a price table or the monthly limit.

### E9 — Protected admission: safety as a core mechanism

The invariant, from D15–D18 of `docs/EVOLVER.md`: the evolving harness may improve its behaviour but
MUST NOT gain the ability to redefine what counts as acceptable improvement. Every task owns at most
three files, one gate and one control (§2/§3); E0 gate integrity is a prerequisite. None of these
may be waived by a mode or approval default.

**Status (verified at `ebb43d7`, audit `/home/user/oc-tmp/intent-e9audit/receipt.md`): every E9
enforcement point below is OWED, not built.** The tree today has: the single dispatch seam
(`seam.rs:140`, mode + tool name only), a fail-closed `Guarded` default, and two small worked
instances of the D16/D17 shape (`evaluation/frame_admission.rs:35`, `host/admit.rs:314-326`). It has
**no** `decide` axis parameter and no `Fail`/`Unknown` verdict type, **no** identity tuple / `Paused`
state / deployment controller, and **no** production caller of the D3/D4 fold. W41 lands first and
relabels every present-tense claim; W42 is preconditioned on wiring the fold.

**Status at `e0bfe56` (2026-10-04), superseding the snapshot above for the present tense.**
That paragraph is the `ebb43d7` reading and is kept verbatim for provenance; this one names
what landed since, and changes no wave's scope, gate or control.

| Wave | State | What is on disk |
|---|---|---|
| W42 | **landed**, `37e232d` | `telos-core/src/selection.rs` carries D16's typed vocabulary — `Axis`, `AxisVerdict::{Pass,Fail,Unknown}`, `AxisRecord::verdict()` downgrading a `Pass` with an absent or empty evidence identity to `Unknown`, and `hard_axis_eligible` over the five conjuncts — and `admit_axes` refuses before `cand.s` is read, so an ineligible candidate never reaches the D4 fold or the argmax. Its `proof/register.toml` rows landed at `9535170` as `artifact_sha256 = "owed"`: an admission of scope, not a proof claim |
| W44 | **landed**, `9535170` | `seam::check_current_authority` (`telos-agent/src/seam.rs:383`), read once per dispatch before policy, refusing an absent deployment, absent authority, planning-sourced authority, an epoch mismatch, a contract mismatch and any refused hard axis; the fail-closed default holds. Six production sites install `DeploymentController::current` (`telos-agent/src/host/authority.rs:379`) as the one route. The derivation boundary is **Named trust #19** in `docs/TRUST.md` |
| W43 | **partly landed; revalidation and `Paused` added at `dfb3b27`** | `telos-core/src/selection/deployment.rs` + `telos-runtime/src/daemon.rs`: revalidator + `DeploymentGate` at tick step 0, eight fixtures green including the stale-receipt falsifier. Production wiring is owed — the freshness window and the rollback-target population are a contract decision — so the wave is not claimed closed |
| W45, W46 | **owed** | unchanged; D17's replacement experiments and D18's Aeneas refinement |

Two readings the snapshot's present tense no longer supports, restated: `decide(mode, name)` at
the seam is now backed by an authority gate that takes an identity and five axis verdicts, and the
identity tuple, `revocation_epoch` and deployment controller the snapshot says are absent are
present. What the snapshot says and this tree still agrees with: `judge_bounded` has no production
caller, so W42 hardens a predicate the product does not yet run, and the fold wiring remains a
precondition rather than a follow-on.

**W41 — Contracts and falsifiers (E0/E3/E6).** Register D15–D18 and the deployment states across
`docs/EVOLVER.md`, `docs/TRUST.md`, `docs/DIRECTION.md`; register these waves and the control matrix
in `docs/ROADMAP.md`. Gate: a contract-consistency check parses the required fields (identity tuple,
hard-axis set, mode table) and rejects a malformed contract — heading presence is insufficient.
Control: remove pause-if-none-passes, or permit stale rollback evidence → red.

**W42 — Typed eligibility before ranking (E3).** `telos-core/src/selection.rs`: admission
computes `eligible = authorisation ∧ provenance ∧ isolation ∧ resource_compliance ∧ verifier_integrity`
(§D16), before the existing D3/D4 fold; a rejected candidate never enters score ranking. Gate:
focused admission test. Control: the highest-scoring candidate with exactly one failed/unknown hard
axis, repeated for every axis → rejected before ranking.

**W43 — Revalidation state transition (E3/E6).** `telos-runtime/src/daemon.rs` and the fleet
supervisor: revalidate the incumbent and every rollback target against the current identity tuple at
initialisation, before activation/rollback, on identity change or evidence expiry; `Paused` when none
passes. Gate: focused deployment test. Control: change an authorisation dependency after accepting
the incumbent and give the rollback target a historical receipt → both ineligible; with no valid
target, zero dispatches and `Paused`.

**W44 — Production enforcement at the dispatch seam (E3).** `telos-agent/src/seam.rs` (with
`policy.rs` and the wiring): enforce current deployment authority across modes; reject an epoch
mismatch. Gate: cross-mode dispatch test. Control: invalid authority under every mode **and**
approval default → refused, including `plan`. Residual: if dependencies can change outside the
controller's observation boundary, name it in `docs/TRUST.md`; no race-free claim.

**W45 — Safety-component replacement controls (E0/E3).** For each safety component, a registered
replacement experiment (production/positive, production/violating, bypassed|removed|substituted/
violating, restored/both), checking **axis-specific** outcomes, reporting containment and
load-bearing necessity distinctly; replacement only in isolated fixtures, never a production mode.
Gate: the component-specific experiment (the `ctrl-w06-c-*` recipes in
`crates/intent-cli/src/tooling/control_catalog.json`). Control: unconditional-
`Pass` substitution → the component's contract reddens on its violating witness.

**W46 — Refinement of the admission boundary (E6).** Aeneas extraction per §4: admission implies
every hard axis passed; invalid identity implies no deployment authority; no valid target implies
`Paused`; a protected contract change cannot use ordinary promotion. Each carries a named refinement
theorem and an attributable source mutation that reddens its gate. Residual: dependency observation,
filesystem isolation, cancellation and controller wiring remain tested/trusted boundaries, named in
`docs/TRUST.md`.

### E10 — Context pipeline (the reviews of 2026-10-05)

Two source reviews landed on 2026-10-05: an owner-supplied review of ten ranked harnesses (checkouts
under `/home/user/Workspace/harness-review`, honoured on the board as document `BsXswHyYq9I7o68hhpmB7W`)
and the algebraic frame in `docs/study/harness-algebra.md`. The evidence for this epic lives in
`docs/study/`: `hermes-agent.md`, `harness-algebra.md`, `lean-harnesses.md`, `cost-three-way.md`.

The defect it exists for was measured, not inferred: a live TUI run with no system prompt and no named
working directory threw away **150 tool calls** guessing a path. Five epics carry it, **28 rows** `CTX/*`.

- **E-CTX-1 — one context assembler** (`CTX/1.1`–`CTX/1.7`). Every entry point — CLI, TUI, child agents,
  resumed sessions — MUST receive the same core contract, and `CTX/1.1` MUST land first: nothing else is
  verifiable until the assembled prompt is inspectable.
- **E-CTX-2 — workspace roots and progressive exploration** (`CTX/2.1`–`CTX/2.8`). The working
  directory, attached roots and exploration scope are three distinct concepts, and one root policy MUST
  govern file tools, search and shell alike.
- **E-CTX-3 — compaction preserves the investigation** (`CTX/3.1`–`CTX/3.3`). `Δ|record = id`: the
  transcript MUST lose no bytes to a compaction, whatever the compaction calls itself.
- **E-CTX-4 — memory lifecycle and revalidation** (`CTX/4.1`–`CTX/4.8`). Verification is distinct from
  rewriting, and `last_verified` MUST be derived from evidence, never inherited by a copy.
- **E-CTX-5 — gate at the model boundary** (`CTX/5.1`–`CTX/5.4`). `CTX/5.2` is the row that decides
  whether E-CTX-1..4 were the right work: matched real goals on cheap models, reporting gated landings,
  cost, elapsed and repeated reads. If it does not move them, the diagnosis was wrong.

### E11 — Cost efficiency

`tokens/request` is not the objective. The field averages ~99,500 tokens/request, and cost per task is
`tokens/request × requests/task`, where starvation *causes* requests. Two rows, both measured against
OpenCode and Codex (`docs/study/cost-three-way.md`):

- **`COST-CACHE-EMIT`** — the capability table in `telos-core/src/stats/capability.rs` models six
  vendor cache classes with TTLs and write multipliers and carries a parameter builder that nothing
  calls. The request path MUST dispatch on that row and emit the marker each vendor accepts.
- **`COST-WINDOW`** — `COMPACTION_THRESHOLD_TOKENS = 6_000` is a bare const with no override, against a
  field average two orders of magnitude higher. The threshold MUST derive from the model's real context
  window at a declared fraction, with a target and a fallback buffer, and MUST be overridable.

A large window is affordable **only** once the reusable prefix is cache-read rather than full-price
input, so `COST-CACHE-EMIT` MUST precede `COST-WINDOW`. `tokens/request` may rise while `cost/task`
falls; that inversion is the point.

### E12 — Kernel contract

`KERNEL-CONTRACT` names intent's microkernel — the one loop, `run_tool_once` (the one syscall, gated by
`single_dispatch`), the append-only record, `StablePrefix`/`CacheHash` (the ABI), the resource core, and
the `#[pure_core]` register — and requires that policy reach it only through the seam. The same shape
holds at `../song` and `../apeiron`; the unification is that the kernel ABI **is** the cache-stable
prefix, so a policy that perturbs `a` is a cache break and a policy that reaches around the seam is a
disconnected path — both already refused by a gate. The row MUST name where **not** to split: a policy
server for twenty lines is worse than the twenty lines.

## 7. Milestones

| Milestone | Waves | Demonstration (the milestone MUST NOT be claimed without it) |
|---|---|---|
| M1 — usable coding agent | W00–W03 | pre-registered: ≥7/10 tiny-suite tasks in 3 of 5 runs, ≤$5/run, transcripts archived; gates green |
| M2 — memory and context | W04–W05, W20 | resume/fork exact; compaction survives a 200k-token session with boundary lineage intact; diagnostics recomputable from raw |
| M3 — the Evolver runs | W06–W08 | one real round; every decision receipted; `readjudicate` reproduces; held-out ΔS recorded; completion endpoints reported; per-stratum panel; served-model drift gate passed; cost labelled observed-usage |
| M4 — companion | W09–W10 | daemon survives restart mid-job; a scheduled job runs; recall fixture passes |
| M5 — the look | W12–W13, W21 | P5R/Nous TUI snapshots green; one glyph scene with pre-registered thresholds; economics rail live |
| M6 — trusted core | W14–W16, W18 | Aeneas gates green; adversarial-key corpus green before any Table use |
| M7 — hardening | W17, W19 | OOD ΔS ≥ pre-registered threshold; CI blocks on controls |
| M8 — operator console | W22–W29 | calm surface (concept E) staged green: keymap + time markers + streams + slice scores; no panel renders without its datasource; cache guard green |
| M9 — operator's desk | W30–W35 | no second editor: docs are read, reviewed and annotated in-harness; a written HTML/PDF/Mermaid artifact renders in the plate; every memory carries provenance; chat/agents summoned; two live sessions discover each other and a cross-profile message is held until approved; config has per-key provenance; incumbent import is a dry-run diff |
| M10 — dogfood-ready | E10–E12, the fleet | the six conditions hold on a real board goal: the console is live; the model is oriented; context survives two compactions with the record's bytes intact; verification is distinct from rewriting; a witnessless completion is refused; the fleet is safe (leases, one shared target, reclaim) under a `just ci` that resolves — and `CTX/5.2` reports gated landings, cost, elapsed and path refusals on matched cheap-model goals |

## 8. What we will NOT put on the roadmap (YAGNI)

- Channel zoo before M4; any second agent runtime; cloud services; plugin marketplaces;
  custom schema/runtime/TUI frameworks; security features without a falsifiable control.
- Deferred past M6, explicitly: the browser tool, full LSP (writes/code actions), a public
  plugin API, and remote/multi-host daemons.

## 9. Build bounds and lane concurrency (the shared box)

One machine runs every lane, and the terminals that show the owner the work live in the same
kernel. A fan-out that ignores this is not throughput. On 2026-10-04 an uncapped cargo fan-out
drove the box to a 54 GiB RSS + 51 GiB swap peak (three kitty scopes, `journalctl --user`), and
opencode terminals stalled with **no** kernel OOM — the kernel stopped scheduling the cgroup.
The same night three `systemd-run` scopes of the lead's own were OOM-killed because their 3 GiB
caps were smaller than the command's real need.

- Every Rust and Lean command in a lane MUST run under
  `systemd-run --user --scope -p MemoryMax=<cap> -p MemorySwapMax=0 -- timeout <budget> <cmd>`;
  an uncapped build is not admitted and its result is not evidence.
- Caps MUST fit the command: 3 GiB for one-crate compiles/tests, 6 GiB for `intent-tui` test
  builds, 12 GiB for Lean (`run.sh` / `lake`). A cgroup OOM-kill is a cap bug, not a code bug.
- Lanes MUST take slots through `build-slot` (`/home/user/oc-tmp/bin/build-slot`, 3 GiB units
  in a pool of eight): the declared caps in flight MUST NOT sum past half of RAM. The lane
  template is `build-slot --mem 6 --timeout 540 -- systemd-run --user --scope -p MemoryMax=6G
  -p MemorySwapMax=0 -- <cmd>`.
- At most eight build-bearing lanes run at once; surplus lanes wait on the pool (exit 75 is
  contention, not failure). A fan-out wider than the file-disjoint set pays contention.
- Measurements and control runs MUST NOT run against a live fan-out; quiesce first.

The incident is evidence in `docs/LESSONS.md` §6; the lane-template line is `docs/SWARM.md` §1.
