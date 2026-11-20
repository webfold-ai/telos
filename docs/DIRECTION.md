# Intent — direction

Status: programme authority. Where any other document disagrees with this one, this one wins.
Normative language: RFC 2119/8174 keywords (`docs/RFC-KEYWORDS.md`).
Companions: `ARCHITECTURE.md` (design law), `AESTHETIC.md` (surface law), `ROADMAP.md`
(delivery), `LESSONS.md` (evidence base).

## What we are building

One Rust-native agent harness with two modes — workspace coding agent and persistent
companion — whose defining property is **regularized self-improvement**: it gets better over
time under the RRSI discipline (proposal budget, screen, noise floor, cost rule, prune), with
receipts for every accepted change.

## Non-negotiables

1. Intent MUST have exactly one loop; workspace and companion MUST be profiles of it, and a
   second agent runtime MUST NOT be introduced.
2. Every tool call MUST pass the single dispatch seam, and policy MUST be asserted at that
   boundary (W01/W02; control in `ROADMAP.md` §3).
3. The Evolver MUST be a first-class subsystem; self-improvement MUST NOT be a feature flag.
4. A claim that cannot fail a gate MUST be labelled a note, not a contract.
5. The pure decision cores MUST be Aeneas-refined within Aeneas's fragment; every trust
   boundary MUST be named in `TRUST.md`.
6. The red family MUST remain Intent's; blue MUST denote external systems only.
7. Design MUST prefer SOLID/DRY/YAGNI/KISS and elegance over surface area.
8. Time MUST be first-class: every duration MUST derive from a labelled clock source (monotonic
   in-run, boot-relative across runs, wall only for offline/suspend reconstruction); the model
   MUST see gap/elapsed/estimate markers only at step boundaries; duration estimates MUST be
   calibrated, and an unknown estimate MUST NOT be scored as zero error (the unknown-cost rule
   of `selection.rs`, applied to time).
9. Concurrency MUST be streams of the one loop: a child is a session driven by the same loop
   code and dispatched through the single tool seam; the main stream MUST NOT await a child
   (never-block); user input, child events and scheduled ticks MUST be the same `TurnInput`
   union; per-task model selection MUST be trivial and every switch MUST be priced as a cache
   break.
10. Every component that executes work MUST be loop-visible (trace contract, per-slice
    measurement); a component kind whose seeded defect cannot be seen in its slice MUST NOT
    feed selection.
11. A durable, evidence-gated objective controller MUST govern what work may continue, what
    counts as progress, and whether completion is earned; provider completion, turn settlement and
    objective completion MUST be distinct, and an objective MUST close only on its required result
    witness (`ARCHITECTURE.md` §15).
12. Selection MUST be an ordered policy (highest impact; dependencies inherit; validated
    installation/verification debt before new ideas; difficulty within an impact tier), never a
    product of ratings; a missing impact rating MUST be preserved as unknown, never invented and
    never silently zero (`ARCHITECTURE.md` §15).
13. An agent MUST NOT autonomously promote a change to an objective's completion criteria,
    progress verifier, acceptance predicates, authority rules, or budget semantics; it MAY propose
    them, and only a separately authorised contract transition adopts them (`ARCHITECTURE.md` §15).
14. Approval has a default beyond the owner: a supervisor agent MUST decide inside a delegated
    envelope and raise only what exceeds it; an owner "away grant" MUST suspend blocking on the
    owner, route every deferred decision to one durable decision inbox (brief, recommendation,
    options, consequence of the default), and present a single return brief (`ARCHITECTURE.md` §15).
15. Every lane artefact (worktree, target, scratch, spill, snapshot) MUST be leased before it is
    created and reclaimed by one reaper on owner death or TTL; disk MUST be a declared budget,
    builds MUST share one cache, and an unreleased lease MUST block `Done` (`ARCHITECTURE.md` §16).

## Owner decisions

- 2026-09-25 — **Design direction D adopted for the operator console**: one surface, two
  densities (Sovereign default, Operator a keystroke away); `AESTHETIC.md` §3 amended
  accordingly; D ships staged — rails, inspector, scenes and metric chips arrive only with the
  mechanism waves that make their numbers true (W28).
- 2026-09-25 — **Cache-stability law** (Reasonix): a frozen runtime snapshot with a cache hash
  owns the system prompt and tool schemas; the stable prefix MUST be byte-stable; break causes
  MUST be derived from the projection difference, never declared by convention; the CI cache
  guard (tail-average hit ≥ pre-registered bound) is a wave acceptance.
- 2026-09-25 — **RRSI benchmark protocol subsumed**: `Suite` registry (smoke/evolve/held-out/
  OOD), missing trial = 0 with full denominator, weighted `S`, per-suite calibrated δ with
  provenance, non-compensatory guards, `readjudicate` (replay) distinct from `reevaluate`
  (re-measure).
- 2026-09-25 — **The nine open questions are resolved** in `docs/EVOLVER.md` (D1–D9) from the
  algebra basis, by owner delegation: constitution versions; pessimistic unknown-cost bounds;
  checkpoint-only held-out veto; per-class floors + Pareto; meta-budget + efficiency fuse;
  surprisal-weighted trace selection; hard ratchet with drift-triggered rebase; wait charged to
  the deadline; fork ownership with `shared` labels. Owner retains veto.
- 2026-09-25 — **Dispatch priority: replace OpenCode in daily use first.** The daily-driver
  spine (tools + sessions, time, streams, surface, diagnostics/economics) MUST lead the queue;
  Evolver mechanism waves MUST NOT block it. Comparison evidence is part of acceptance:
  wall-clock per completed task and token/cost against the incumbent harnesses, measured
  against the operator-usage baseline (`docs/study/operator-usage.md` + the machine-readable
  `docs/study/operator-usage-baseline.json`).
- 2026-09-25 — **GLM models are excluded from Intent work.** No `glm`/`glm-flash` dispatches,
  ever; an agent from that family MUST NOT be counted toward a wave's independent-review
  requirement. Output produced by GLM before this decision is advisory only: its findings
  MAY be reused when independently verified against the repository, but the artifact does not
  satisfy the review gate.
- 2026-09-25 — **Calm-first surface (owner).** The persistent inspector (Scene/Checks/Receipts/
  Approvals/Limits) and the nav/workspace/companion columns are **cut**. The default surface is
  the transcript + composer + one status line, in OpenCode's spirit; operational detail
  (cost/limits, checks, receipts, approvals) is on demand — inline one-line cards, expansion in
  place, or the command line — never a persistent tab rail or sidebar. Evolver results and
  receipts render inline, one line per event, expandable; no tables. Multi-agent streams and the
  companion live in the stream and status line, not in chrome. This supersedes W23's A1
  two-density clause; the calm-surface wave (W29) updates `AESTHETIC.md`, the mock, keymap/
  control pins and the audit.
- 2026-09-25 — **One workspace, one repository (owner).** Intent is the single `intent`
  repository; no `intent-*` satellite repos. The proof project lives at `proof/` inside it
  and is frozen by content hash (`docs/PROOF.md` §1); the Aeneas/Charon toolchain stays an
  external install under `~/Workspace/aeneas`.
- 2026-09-25 — **No wave waits on a review lane (owner).** Reviews run in parallel and MUST NOT
  block a wave's dispatch or closure. A wave closes when its blocking objections are addressed
  and at least one independent review is clean, with any missing family recorded as an explicit
  exception in the closure. The Xiaomi/MiMo lane is fire-and-forget: useful when it lands, never
  a scheduling dependency.
- 2026-09-25 — **Concept E approved; general Log + Settings required (owner).** The calm surface
  (transcript + composer + one status line) is the winner. Evolver/receipt/diagnostic history
  MUST live in one general **Log** surface summoned as a pop-up/overlay — never a persistent rail
  or a table on the default surface — and a **Settings** menu (overlay + CLI mirror, one config
  source of truth) MUST exist. W29 implements E; W30 owns Log + Settings on top of its seams; the
  config/settings approach follows `docs/study/config-ux.md` and `design/settings-design.md`
  (W30 brief: `docs/waves/w30-config-and-overlays.md`).
- 2026-09-25 — **Operator's desk surfaces (owner): Chat, Agents, Knowledge, Documents, Notes.**
  Five summoned surfaces MUST exist, never as persistent chrome: (1) **Chat** — general
  conversation with the agent outside a workspace task; (2) **Agent browser** — live and recent
  sessions/streams with digests, expandable transcripts, open/steer; (3) **Knowledge** — memories
  and skills with provenance and curation, answering “why does the agent know this?” (Claude
  Code's unaccountable memories are the explicit anti-pattern); (4) **Documents** — file browser,
  text reader, editor and a Markdown/LaTeX/KaTeX viewer for reviewing docs, memories and plans;
  (5) **Notes** — highlights with comments anchored to content hashes, stored append-only with
  provenance and readable by the agent, so review feedback is a first-class artifact. The
  “no second editor” rule: reading, reviewing or annotating a file MUST NOT require another
  application (VS Code today). W31–W33 own these; the rendering-fidelity decision (TUI-native vs
  image protocol vs embedded viewer) is W31's first pre-registered design task.
- 2026-09-25 — **Agent-first interfaces; memory curation is part of compaction (owner).** The
  agent itself is the first-class consumer and curator of Knowledge, Notes and Documents: it
  reads operator notes as work items, recalls memories as context, and curates memory as a
  regular activity — **as part of compaction** (W05) and on a pre-registered schedule (W10):
  merge duplicates, supersede outdated entries, tombstone dead ones, promote recurring facts,
  each operation receipted and visible in the Log. Hard deletes are forbidden (append-only +
  tombstones); the Knowledge surface (W32) is the operator's audit and override, not the primary
  writer. A stale-memory ratio bound and a curation budget are pre-registered with falsifiable
  controls. Claude Code's pile of unaccountable memories is the anti-pattern: 574 artifacts on
  this host, none linked to the evidence that justified them.
- 2026-09-27 — **Cross-session messaging in the design (owner).** Sessions live in different
  terminals/processes on one host and MUST be able to discover each other and exchange short text
  messages, delivered as `TurnInput::Peer` through the same loop and durable inbox as every other
  input — never a blocking send, never a tool-call side channel. Inbound admission is a policy
  decision at the receiving boundary (the Aeneas-refined `policy::decide` core, W16):
  cross-profile messages are held for the receiving operator's approval by default, claimed peer
  names are labelled as claims, and the local uid/pid is the only verified identity. v1 is local
  Unix sockets only — no broker, no second runtime, no remote or multi-host peers (W34).
- 2026-09-27 — **Artifacts are first-class (owner).** The agent MUST be able to produce Markdown
  documents, HTML pages and PDFs as ordinary workspace files, and the operator MUST view them
  in-harness: a written artifact opens in the Documents plate with a rendered view, a source
  toggle where the format has text, navigation/search/links, notes where anchoring is
  well-defined, and live refresh when the agent rewrites the file. Chat (W33) MUST offer the
  artifact the agent just wrote as an openable card, and putting an artifact in front of the
  operator MUST NOT require another application by default. The target is in-plate rendering in
  the ratatui viewer — HTML, Markdown, LaTeX/KaTeX, Mermaid diagrams and PDFs — with the system
  browser as an acceptable explicit fallback, not the required path. W31 settles the
  text/Markdown viewer; the artifact matrix and the modern-editor build-out are W35, whose first
  task is a pre-registered artifact-rendering decision — offline, pinned and capability-detected,
  with an external renderer or viewer only as an explicit escalation, never a mandatory
  dependency (design: `design/documents-design.md` §5.5).
- 2026-09-30 — **Harness-effect safeguards adopted (owner).** The Evolver's selection and
  evaluation protocol adopt five safeguards derived from the harness-effect study
  (arXiv:2609.11987): **D10** family-wise `δ_family(m_t) = a(m_t)·δ_1` calibrated on the
  max-over-`m_t` null; **D11** treatment exposure (`fired`/`unexercised` — an edit that never
  fired MUST NOT feed selection); **D12** censoring and endpoints (the oracle grades the patch
  at cancellation; `correctness` and `completion` are separate endpoints; a time-censored trial
  is its own stratum and MUST NOT score zero; an `eval_budget_exceeded` round is report-only and
  MUST NOT move the ratchet); **D13** a served-model drift gate verifying the served identifier,
  route and quantisation before any scored phase; **D14** a declared per-provider/SDK
  usage-semantics table (cache-inclusive vs exclusive) with unrecorded usage as an unknown lower
  bound. `docs/EVOLVER.md` now records eighteen decisions (D1–D14, plus D15–D18 added 2026-10-04);
  the nine of 2026-09-25 are unchanged and remain vetoed by the owner. Pre-registration values are
  fixed in `docs/EVOLVER.md` §pre-registration; a change to a pre-registered value is an owner
  decision that restarts the ratchet (mirroring D1).
- 2026-09-30 — **File cap, not crate cap (owner).** Size budgeting is per-file only: the
  1200-line file cap stands; the crate-wide total cap is removed. A crate total penalized honest
  growth (the vendored `agent_loop` loop plus one integration-test file per wave) without
  bounding any single file the reader actually holds. `scripts/gates.py check_budget` enforces
  the file cap; its control is unchanged.

- 2026-09-30 — **origin/main reconciled; foreign proofs leave the register (owner).** `origin/main`
  was 21 commits ahead (a `docs/LINEAGE.md` stack survey, a `Path.lean` build-status attempt, 11
  `[[foreign_core]]` rows appended to `proof/register.toml`, and a vendored `agent_loop/legacy`
  ELF experiment). The uncommitted W03b / W06 / W25 / D2 / proof-re-freeze work was merged in.
  Resolutions: the `stays_inside` register row stays **proved** (`Aeneas (W15b)`) because
  `Path.lean` compiles here — `lake build` completes **1711 jobs green** against `../../aeneas` @
  `557f7a15` (Lean `v4.31.0`), and a forced clean rebuild of the module regenerates it with no
  error — so origin's "term-broken / owed" note was wrong for this toolchain and its appended
  hold-back note was corrected; the 11 foreign-package proof rows moved out of
  `proof/register.toml` into `proof/FOREIGN.md`, because the register is the *intent* algebra
  register (closed status set `{Aeneas, Named trust, Encoding boundary}`, each with a
  red-against control) and a cross-repo proof cannot be validated from this checkout; and the
  proof lakefile is kept on `../../aeneas` (origin's `../../ptyktos-aeneas` fork path does not
  exist on this machine). `scripts/gates.py` is green and `scripts/gates.py --controls` all red
  after the merge.
- 2026-09-30 — **apeiron licence of record is MPL-2.0 (owner).** The substrate repo actually
  inspected (`lucas/apeiron`, remote `gitlab.tas.twn.network:lucas/apeiron.git`) ships **MPL-2.0**
  in its own `LICENSE` and `Cargo.toml` — file-level copyleft, direct linking permitted. The stale
  GPL-3.0 note in this repo's root `Cargo.toml` is corrected. The `FSL-1.1-ALv2` claim for
  `github.com/Ptyktos/apeiron` (carried by origin/main's `docs/LINEAGE.md`) is unverified against
  any checkout here and MUST NOT be relied on until that remote is confirmed; `docs/LINEAGE.md`
  records both facts.
- 2026-10-05 — **A durable objective controller governs the work (owner; escalated architecture
  review).** Adopted from `SOL-ARCH-DESIGN-ANSWER.md`: keep the one loop, the single dispatch seam
  and the canonical record, and add a durable, evidence-gated objective controller ahead of
  autonomous evolution — objective state with a revision, budgets and completion criteria; attempts
  as hypotheses with resolvable witnesses; an explicit continuation gate; a typed refusal sum; an
  ordered selection policy (never a product of ratings); independent artefact phase and disposition;
  four-valued effect outcomes; typed provenance; provider/turn/objective completion kept distinct;
  an escalation delivery protocol; and an acceptance envelope binding every decision-relevant field.
  `ARCHITECTURE.md` §15 is the design; the first cut is Wave A (executable evidence integrity),
  because the board currently marks the round's task Done on controls that never ran
  (`crates/intent-cli/src/round_cmd/w07_round.rs`).
- 2026-10-05 — **Intent owns prioritisation; the board is a sink (owner).** Operately's live-task
  API exposes no `priority`/`size` setter (the fields exist; the MCP exposes none), so intent MUST
  carry impact/difficulty and the ordering policy itself; the board receives only a derived order,
  and the harness MUST NOT invent a missing rating or treat the board as the source of truth.
- 2026-10-05 — **Budget exhaustion suspends; it does not kill (owner).** When a budget reaches its
  bound while the work is otherwise sound, the default MUST be a typed `BudgetExpired` suspension
  and a request to continue — never a destructive stop. Continuing MUST be a single low-friction
  authorised action (operator approval, or a pre-authorised extension policy), and the suspended
  attempt MUST resume from its preserved objective, revision and evidence rather than restarting.
  The harness MUST NOT discard the agent's state, evidence or session on exhaustion, and exhaustion
  MUST NOT be scored as failure (`ARCHITECTURE.md` §15).
- 2026-10-05 — **Away mode and a decision inbox (owner).** The owner MAY authorise an away window in
  which no agent blocks on a question for the owner; every such question is deferred to one central
  decision inbox — brief, recommendation, options, and the consequence of leaving it unanswered —
  answerable in one sitting, generalising plan approval to every blocked decision. On return the
  harness presents one brief: what happened and how it is witnessed, what is running now, the
  blockers, and the decisions needed. Approval authority itself is delegated: a supervisor agent
  decides inside a stated envelope and raises only what exceeds it (`ARCHITECTURE.md` §15).
- 2026-10-05 — **Resource ownership: lease, budget, reaper (owner).** Agents MUST NOT discard disk:
  every lane artefact is leased before creation and reclaimed by one reaper, disk is a declared
  budget beside tokens and cost, worktrees share one build cache, and a lane is not `Done` while it
  holds an unreleased lease. The leak is measured (28,984 entries, 136 worktrees, 2.55 TB on
  2026-10-05); `leaked_bytes` and `disk_per_landed_change` are loop-visible and the next
  self-improvement objective (`ARCHITECTURE.md` §16).

## How the direction changes

- Changing a non-negotiable MUST be an explicit owner decision recorded here with a date.
- Everything else MUST evolve through the wave protocol in `ROADMAP.md` §1: brief, tasks,
  tests, falsifiable control, adversarial reviews, closure record.
- The failure catalogue in `LESSONS.md` MUST stay append-only; a new failure class MUST arrive
  with the gate and control that would have caught it.
