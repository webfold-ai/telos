# Intent — architecture

Status: authoritative design (2026-09-25; §1.11–13, §4, §15 amended 2026-10-05). Normative language: RFC 2119/8174 keywords
(`docs/RFC-KEYWORDS.md`). Supersedes `docs/DESIGN.md` where they differ; the per-harness
studies in `docs/study/` are the evidence base.
Companion documents: `docs/AESTHETIC.md` (surface law), `docs/ROADMAP.md` (delivery plan,
proof boundary, review protocol), `docs/DIAGNOSTICS.md` (economics).

## 0. Thesis

One Rust-native agent harness with **one loop and two mode profiles** — a workspace coding
agent and a persistent companion — whose distinguishing property is that it **self-improves
under regularization** (RRSI) instead of accumulating hand-written features. The trusted base
is apeiron's algebra/table; the pure decision cores are Aeneas-refined. Everything above that
is replaceable policy. SOLID/DRY/YAGNI/KISS: composition over configuration, one path per
concern, no god files.

## 1. Principles (normative, in priority order)

1. **One loop.** Workspace and companion MUST be the same session/loop/tool core with
   different `ModeProfile`s; a second runtime MUST NOT be introduced.
2. **Explicit state, explicit transitions.** Turns MUST be typed state machines with captured
   step context; `while(true)` + booleans MUST NOT be the control shape.
3. **One dispatch path.** Every tool call — native, MCP, skill, subagent — MUST pass one
   pipeline: validate → policy → sandbox → execute → record. Parallel dispatch stacks MUST NOT
   exist.
4. **Event-sourced sessions.** The session log MUST be append-only and typed; resume, fork,
   replay, and evaluation MUST all read the same record.
5. **Pure where it counts.** Admission/schedule/budget/selection MUST be pure functions over
   measured inputs — unit-testable, replayable, Aeneas-extractable.
6. **Self-improvement is a subsystem.** The Evolver MUST be a first-class crate with its own
   history, receipts, and evaluation protocol; it MUST NOT be a feature flag.
7. **Append-only context, frozen prefixes.** Prompt assembly MUST maximize provider cache hits;
   compaction MUST be the single sanctioned cache break.
8. **Security is layered but boring.** The default approval mode MUST be `Guarded`;
   `Sovereign` MUST be named explicitly for the current invocation, MUST NOT be persisted, and
   MUST NOT be recovered on reopen; policy MUST live at the executing boundary; unique failure
   modes MUST be named.
9. **No unverifiable claims.** A claim MUST carry its grade; if there is no syscall sandbox,
   the document MUST say so.
10. **Reasoning is a fold, not a feed.** Reasoning MUST collapse to chips by default; expansion
    MUST be explicit.
11. **A durable objective governs the work.** What may continue, what counts as progress, and
    whether completion is earned MUST be decided by a persistent, evidenced objective controller
    (§15), never by a model turn merely ending.
12. **Completion is a witness, not a claim.** Provider completion, turn settlement and objective
    completion MUST be distinct types; an objective closes only on its required result witness
    (§15), resolved against artefacts and registered checks.
13. **The actor cannot promote its own acceptance.** Completion criteria, the progress verifier,
    acceptance predicates, authority rules and budget semantics MUST change only by an authorised
    contract transition (§15); an agent MAY propose them and MUST NOT adopt them.

## 2. System map

Dependency direction is strictly downward; no cycles. Modes compose the agent, they do not
fork it.

```
intent-cli ─────────────┐
intent-tui ─────────────┤  surfaces
intent-runtime ─────────┤  modes: workspace | companion, scheduler, channels(adapters)
intent-evolve ──────────┤  RRSI driver: analyst/proposer/critic/eval/selection, worktrees, receipts
intent-agent ───────────┤  session log, actor loop, turns, tool registry, permissions, subagents
intent-context ─────────┤  prompt assembly, cache discipline, compaction, memory interfaces
intent-providers ───────┤  model adapters (Vertex/Deepseek/Xiaomi), usage & cost
intent-core ────────────┘  pure method + apeiron substrate adapters (Table faces, deterministic hash)
apeiron                   trusted base: R[x]/(x²−σ) cell + growable Table (+ Aeneas-refined cores)
```

| Crate | Owns | Explicitly not |
|---|---|---|
| `intent-core` | schedule/history/components/selection/admission; apeiron `Table` adapters; deterministic replay; the event-sourced store and the content-addressed snapshot tree (documented I/O edge) | models, git |
| `intent-providers` | provider adapters, streaming, retry classifier, usage/cost (cache-aware) | prompt shape |
| `intent-context` | system-prompt assembly, `StablePrefix`+`AppendOnlyLog`, compaction ladder, instructions discovery | loop state |
| `intent-agent` | session log + inbox/steering, turn state machine, tool registry + specs, permission pipeline, sandbox policy, subagents | surface, scheduling |
| `intent-evolve` | evaluation runner (tasks×k), candidate worktrees, history/frontier, receipts, readjudicate | the harness itself |
| `intent-runtime` | `ModeProfile`, companion daemon, cron/heartbeat, channel adapters, workspace project glue | tool implementations |
| `intent-tui` | ratatui surfaces, streaming markdown/diff, `bevy3d` search-space view | core logic |
| `intent-cli` | `intent run|agent|tui|evolve|companion` | — |

Reference implementations to lift (not copy) per study: codex actor `Op`/`EventMsg` and
`SessionTask`; omp `StablePrefix`; opencode durable inbox + permission-at-execution;
agent-loop `ToolLoopHost`/`PolicyGate`; hermes background review fork; openclaw lane queues,
skill workshop, provenance-gated memory.

## 3. The two modes

```rust
struct ModeProfile {
    toolset: Toolset,          // coding | companion
    approval: ApprovalMode,    // Sovereign | Guarded | Plan
    sandbox: SandboxPolicy,    // None | Namespace | Landlock | Seatbelt
    context: ContextPolicy,    // compaction thresholds, memory sources
    scheduler: Option<Scheduler>,
    surface: Surface,
}
```

- **Workspace** — a session bound to a git worktree; tools read/write/edit/patch/glob/grep/
  shell + LSP; worktree-per-task isolation as in the studies; surface = coding TUI; project
  instructions from AGENTS.md/CLAUDE.md-style discovery.
- **Companion** — a long-lived per-host daemon session; tools memory/skill/schedule/channels/
  browser/MCP; durable inbox so events survive restarts; surface = dashboard + channels;
  heartbeats and cron are `Scheduler` jobs, not a second loop. Every job enters the same
  session as a `TurnInput` (or a child session via the subagent path); lanes are rendering,
  not execution.

Both modes MUST write the same session records and MUST expose the same tool/permission
pipeline. A channel message and a TUI keystroke are both `TurnInput`; where they differ is
policy.

## 4. The Evolver (the differentiator)

This is what OpenClaw and Claude Code do not have: **regularized self-improvement over the
harness itself**, with the evidence trail to prove it.

```
traces (session logs) ─► analyst (three-lens report)
        │                        │
        │                 proposer (bounded edit budget b_t)
        │                        │
        │                 critic (leakage/degenerate screen)
        │                        │
        └────────► evaluate (tasks × k, paired seeds) ─► selection (floor + cost rule) ─► accept/prune
                                                              │
                                                        receipts + history (apeiron Table faces)
```

- **Both modes MUST feed it.** Workspace traces are the coding eval corpus; companion
  interactions are the companion corpus. Acceptance MUST be on the evolve split only (the
  paper's protocol); held-out and OOD suites are reporting gates per milestone, with a minimal
  held-out readout from W07 — never a selection signal.
- **What it edits first:** prompts, config, context policy, tool descriptions, skills, memory
  policy — text-level, cheap to evaluate. Code edits follow the same machinery inside the
  `intent-agent` tree.
- **Regularization (the paper's Algorithm 2, stated in full):** annealed edit budget `b_t`
  (cosine, `b_min..b_max`); history-conditioned proposals; stall flag with reserved slots
  (`m_draft` candidates per round `m` are reserved for untried components when stalled); critic
  screen before evaluation; prune window `n_prune`. Selection, per candidate measured on the
  evolve split with `k` trials (missing trial = 0 with the full denominator):
  `ΔS = S′ − S_t`, `ΔC = (C′ − C_t)/C_t`;
  if `ΔS > δ` the cost rule is `ΔC ≤ β0 + β1·ΔS`; otherwise (inside the band) it is
  `w_s·ΔS − w_c·ΔC + w_n·ν > 0`, where `ν` counts structural components never yet in a
  winning edit. Admissible iff the cost rule holds, `S′ ≥ S* − δ`, and every domain guard
  holds; winner = argmax `S′` among admissible; `S* ← max(S*, S_{t+1})` (the ratchet);
  if none is admissible, `H_{t+1} = H_t`.
  Intent rule (divergence from the Python reference, receipted and tested): an **unmeasured
  token cost cannot pay for a gain** — the reference maps a missing count to `dC = 0`, Intent
  refuses the budget branch when `dC` is unknown, while the within-band branch may still admit
  via `ν` and records `cost_unknown = true`.
  `δ` follows the paper's calibrator (`rrsi/calibrate.py`): `δ = z · sd(null ΔS)`, `z = delta_z`
  (2.0), estimated from repeated base evaluations or a trial bootstrap. A conformal-quantile
  variant (Angelopoulos–Bates `(n+1)` correction over paired nulls) is an explicit *change*,
  not the paper's rule, and ships only with its own receipt and control.
- **Receipts:** every decision MUST store inputs (`S, C, delta, ν, guards`), the fired rule,
  and the eval job — so `intent evolve readjudicate` is pure replay, never a re-run.
- **History on apeiron:** `L_t` as a `Table` keyed by edit with faces for latest/accumulated/
  attribution; `T_t/g_t/B_t/ν` are face queries. `HistoryStore` trait keeps the seam clean.
- **Learning tiers, explicitly separated:**
  1. *Inline memory/skills* (companion): background review proposes patches; they MUST be
     applied only under the policy gate and MUST be receipted.
  2. *Evolution rounds* (both modes): a change MUST clear the floor and cost rule on the evolve
     split before acceptance; held-out survival is reported, never a selection signal.
- **Metric of the project:** accepted edits per round, delta per round, held-out survival rate,
  tokens per accepted edit. The TUI MUST show this curve; it is the product.
- **Smallest credible sequence (evidence before autonomy).** A: make executable evidence integrity
  real — register the controls, refuse on a zero-match, bind every acceptance field to the envelope
  of §15; B: evaluate one real candidate from a supplied diff in an isolated worktree, applied so
  its measurements are its own; C: make analysis and proposal evidence-driven (bounded,
  digest-addressed traces in, a recorded proposal out); D: promote and recover one eligible winner
  with a rollback control; E: close the refinement proofs over the production decision path — not
  an extracted helper production no longer calls. "Fully formally verified Evolver" MUST remain an
  unavailable claim until E is discharged and the production-path binding is landed
  (`docs/PROOF.md`).

## 5. Providers

One OpenAI-compatible core (`chat/completions` + SSE) with per-provider adapters; provider
quirks MUST NOT enter the loop (study-wide anti-pattern). Model references MUST be
`provider/model`:

| Provider | Auth source | Notes |
|---|---|---|
| `deepseek` | `~/.local/share/opencode/auth.json` / `DEEPSEEK_API_KEY` | primary policy + search model (live-verified) |
| `google` (Vertex) | Vertex project (`sanguine-499103`), ADC/OAuth via opencode | Gemini models; OpenAI-compat endpoint |
| `xiaomi` | provider key | MiMo family |
| `openai`, `opencode-go`, `zai` | auth.json | already in the resolver |

Model **roles**: `policy` (frozen in eval), `proposer`, `critic`, `analyst`, plus cheap
`summarize`/`classify` roles. Cache-aware usage accounting (input/output/reasoning/cache-read/
cache-write) MUST flow into the Evolver's `C`.

Credential rule: reading another application's credential store (OpenCode's `auth.json`) MUST
be explicit opt-in per session, and the source used per request MUST be logged as provenance
(`provider=deepseek source=auth.json`); environment variables MUST take precedence, and a
configured `intent.toml` source SHOULD be preferred when present.

## 6. Security posture (practical depth, no theater)

- **Approval** MUST be asserted at the execution boundary in the one tool pipeline; modes
  `Guarded` (default), `Sovereign`, `Plan`. Denials MUST be data with a reason.
- **Mode authority** resolves per invocation at `approvals::mode_for_invocation`
  (`telos-agent/src/approvals.rs:136`) and reaches the pipeline through the one
  `approvals::decide` call at `telos-agent/src/seam.rs:140`. An invocation that names no
  mode runs `Guarded` whatever a record holds. `Sovereign` MUST be requested for the current
  invocation and MUST NOT be persisted: the grant is no field of the runtime `ModeProfile` and no
  field of an event payload, so a recorded `session_started.approval` states what a past run ran
  under and MUST NOT be read back as authority. A reopen absent a name therefore re-enters
  `Guarded`, so no death widens authority
  (`docs/reviews/opencode-lifecycle-postmortem.md:178-181`).
- **Wired — the rule above is the product, landed by `INT-LC-T2b`.** Every `SessionHost`
  constructor takes an `approvals::NamedMode` and resolves it inside the host:
  `telos-agent/src/host.rs:180`, `:207`, `:234`, `:252` and `:305` declare
  `named: crate::approvals::NamedMode`, and `telos-agent/src/approvals.rs:136-138` never
  reads the recorded mode, so an invocation naming none runs `Guarded`. No site answers
  `Sovereign` to an absent `--mode`: `crates/intent-cli/src/agent_cmd.rs:103-112` and
  `crates/intent-cli/src/daemon_cmd.rs:194-205` each resolve the absent case to the default, the
  reopen takes this invocation's own flag at `crates/intent-tui/src/main.rs:145`, and
  `telos-runtime/src/profile.rs:109` takes a `named` with no `Sovereign` in that file. The
  three `Sovereign` literals in `crates/intent-cli/src/suite_cmd.rs:295`, `:324` and `:343` are the
  evaluation harness, which names it explicitly per invocation at the call site.
- **Sandbox** MUST be one `SandboxPolicy` transform: `None` | `Namespace` (bwrap/unshare) |
  `Landlock` | `Seatbelt`. It MUST compose with, never replace, path/command rules.
- **Layers that MUST earn their keep:** path jail; command policy; secret/PII redaction before
  model/ledger; output truncation to a spill store; hash-verified skills/memory baselines;
  per-session grants with TTLs (openclaw expansion grants, simplified).
- **Trusted base:** apeiron is the table/algebra under state — deterministic, with HashDOS
  resistance *claimed under apeiron's G1 programme* (an open requirement there, not a property
  we inherit). Intent gates the first use of a `Table` in any candidate on its own
  adversarial-key corpus (W18).
- **Aeneas:** refine the pure cores — `admission`, `schedule::edit_budget`, `novelty`, and the
  policy decision — **within Aeneas's actual fragment** (no floats, no OS paths). Selection is
  re-encoded over integers/fixed point; `edit_budget` proves the integer table and its
  monotonicity, not the cosine generator; the path jail is a byte-slice predicate with a
  stated mapping to real paths. What refinement buys is exact: the refined fragment denotes
  its Lean specification, and a mutation of the Rust rule reddens the proof. The encoding
  boundaries (float conversion, OS path mapping) are tested and named in `TRUST.md` — not
  covered by the proof.
- **Song's security model** is on the reading list (per user note); only what is elegant MAY
  be adopted, and it MUST carry a control.

## 7. Prior art — what each column taught us

| Harness | Take | Refuse |
|---|---|---|
| codex (Rust) | actor `Op`/`EventMsg`, `SessionTask`/`StepContext`, `ToolRouter`, parallel gate, rollout/fork, streaming markdown TUI, sandbox transforms | 150-crate sprawl, feature-flag combinatorics, vendor coupling in core |
| opencode | durable inbox + write-ahead claims, permission-at-execution, snapshot=git tree, typed protocol | Effect-style abstraction, schema multiplicity, JSON-in-DB hot paths |
| oh-my-pi | `StablePrefix`/append-only context, tool descriptor as policy surface, JSONL session tree, content-hash edits | god files, provider quirks in loop, retry layering, custom schema/TUI stack |
| claude-code (leaked, reference only) | streaming tool executor + never-orphan-tool_use, compaction ladder with breakers, file-state cache, permission pipeline stages | UI types in core traits, feature() spray, global singletons; **unlicensed — ideas only** |
| hermes-agent | post-turn background review fork (cache parity), curator lifecycle, progressive tool disclosure, credential pools, one core many surfaces | mixin/file sprawl, cache dogma in architecture, compat-surface sprawl |
| openclaw | gateway/execution split, lane queues, transcript fencing, steering protocol, skill workshop, memory provenance | module sprawl, multi-runtime duplication, layered fallback folklore |
| syndesi | agent-loop seams, `PolicyGate`/`ToolLoopHost`, telos-style gating, spend ledger | `State` monolith, three dispatch paths, global seams, `allow_all` at gate |
| openclaw-superpowers | skill = dir + frontmatter + companion binary + state schema; guard ledgers; summary-DAG memory | prompt-level enforcement, no signatures, integration drift |
| webfold-coding-agent (same org, oh-my-pi fork) | a real external consumer of `intent status`/the eval artifact, and an independent same-paper RRSI port (`memoryfold::auto::rrsi` + `verdict::rrsi_selection`) usable as a **black-box differential reference** (W17); `webfold-parallel` vote/merge/cascade; `guardfold` split-conformal admission as the deferred conformal-δ variant | FSL-1.1-Apache-2.0 substrate → **no code copied**; absolute home-directory path deps; a reader that defaults a missing field to zero; pinning a reader to the reference `S/k/missing` shape rather than Intent's versioned artifact |

## 8. Roadmap

- **M1 — Workspace MVP:** real model policy in `intent-agent` (HTTP), tools read/write/edit/
  bash, approval modes, session log, `telos-runtime agent` one-shot + interactive TUI. Prove on the
  tiny suite and a real repo task.
- **M2 — Session + store:** event-sourced typed log, resume/fork, crash recovery via inbox
  claims, compaction ladder v0, stable-prefix assembly.
- **M3 — Evolver v0:** evaluation runner with git worktrees, baseline/round, selection with
  conformal delta, receipts, `readjudicate`. First real RRSI round on a coding suite.
- **M4 — Companion:** daemon, scheduler/heartbeat, memory + skills with provenance and
  background review, one channel adapter (start with a local one), dashboard surface.
- **M5 — TUI 3D:** `bevy3d` search-space + memory-graph scenes; Evolver dashboard showing the
  self-improvement curve.
- **M6 — Trusted core:** apeiron `HistoryStore` backend, Aeneas refinement of admission/
  schedule/budget with mutation controls, HashDOS + determinism test suites.

## 9. Non-goals (YAGNI)

- The core MUST NOT grow a channel zoo: channels are adapters on `intent-runtime`, each behind
  a feature.
- A second agent runtime MUST NOT be embedded: external harnesses (codex/claude CLI) MAY be
  driven as tools, never as alternative loops.
- Custom schema runtimes, TUI frameworks, and async runtimes MUST NOT be built: serde, ratatui,
  tokio.
- A cloud service MUST NOT be required; local-first, single binary, SQLite/JSONL files.
- Security claims that cannot be tested MUST NOT be made.

## 10. Time discipline

- Three clock quantities MUST be sampled together at every event append: `mono_us` (per-run
  anchored monotonic; the ONLY source of in-run durations), `boot_us` (boot-relative;
  cross-run active time within one `boot_id`), `wall_unix_ms` (display and offline
  reconstruction only). A `clock_anchor` MUST open every run.
- Durations MUST be monotonic differences. Wall time MUST NOT be differenced except for
  cross-boot/offline intervals, which MUST carry `wall_uncertain` and MUST NOT be scored for
  calibration. `mono_us` MUST be non-decreasing within a run; a violation MUST emit
  `clock_step` and MUST NOT silently reorder the log.
- The model sees time only at step boundaries: M1 turn gap, M2 tool duration, M3 in-flight
  digest, M4 child completion; markers MUST be appended to turn tails and tool suffixes and
  MUST NOT enter the frozen prefix. Live timers are TUI-only, and the design MUST NOT pretend a
  model can observe time mid-generation.
- Estimates are optional declarations; scoring is log-ratio (`ln(actual/predicted)`), and an
  unknown estimate MUST NOT be scored as zero error (the `selection.rs` unknown-cost rule
  applied to time). The platform monotonic mapping is a named trust boundary (`TRUST.md`);
  while the source is unknown, active-gap numbers MUST NOT be displayed.

## 11. Streams and orchestration

- A session is an event log; a stream is a unit of work owned by exactly one session. A child
  (subagent, task, eval trial) is a child session driven by the SAME loop code; the scheduler
  multiplexes I/O and MUST NOT become a second runtime.
- `task_start(spec)` is a tool call through the single dispatch seam and MUST return the
  dispatch receipt immediately. The main stream's step function MUST NOT await a child: child
  results arrive as `TurnInput::ChildEvent` in the durable inbox and are consumed at step
  boundaries. `task_wait` is the only blocking primitive — explicit, timeout-capped,
  interruptible.
- `TurnInput` MUST be the union `User | Steer | ChildEvent | ModelSwitch | Cancel | Peer |
  Scheduled`; a channel message, a peer message (§14), a keystroke, a child event and a cron tick
  MUST take the same path.
- Scheduling MUST be a pure function of stream views and caps (Aeneas candidate): priority
  `Main > steered > Subagent > Task > EvalTrial`; overflow MUST return a typed `QueueFull`;
  spawn MUST NOT be unbounded. Cancellation is accepted-then-settled, and the never-orphan tool
  pairing MUST hold across cancellation. Streams are derived state: resume/fork reconstruct
  them; an in-flight stream at crash MUST become `Orphaned` and be requeued or explicitly
  dropped.
- Per-task model selection is a `DispatchSpec` field; a main-stream switch is a `TurnInput` and
  MUST be priced as a cache break. Depth cap v1: children MUST NOT dispatch children.

## 12. Cache stability

- System prompt and tool schemas MUST live in a frozen runtime snapshot with a `CacheHash`;
  snapshots are interchangeable for caching iff the hash matches. Tool schemas MUST be
  canonicalized and sorted once at registration; registry-only tools MUST NOT enter the wire
  array. Model references and session identity MUST fold into a stable `lineage_key` (never
  sent as a vendor `prompt_cache_key`).
- The stable prefix MUST be byte-stable; volatile runtime state MUST be appended as a
  stable-first envelope (stable sections first, per-section digests, injected once per digest);
  compaction MUST declare its prefix break with cause and price. Break causes MUST be derived
  from the projection difference (`PrefixShape` compare), never declared by convention: a
  mutation path that forgets a declaration MUST still be detectable.
- Host-only metadata (receipts, durations, citations) MUST be persisted for the UI and MUST NOT
  enter wire bytes. A mock-provider cache guard MUST compare shared-prefix bytes and fail a
  wave below its pre-registered tail-average hit rate.

## 13. Loop visibility

- Every component that executes work MUST emit `Started`/`Finished` (outcome, monotonic
  duration, usage, artifacts, raw-sample pointer) through the one event seam; side counters
  MUST NOT exist. Feedback MUST carry attribution and a split tag (`Evolve|HeldOut|Ood|None`);
  held-out or OOD feedback MUST NOT be tagged `Evolve`. Numeric signals MUST carry provenance,
  and predictions MUST emit calibration pairs (unknown ≠ zero).
- The Evolver MUST measure per-slice scores (by component kind) inside the same
  evaluate/select/receipt machinery; receipts MAY carry an additive `slices` map. A component
  kind whose seeded defect is invisible in its slice MUST be marked not-loop-visible and MUST
  NOT feed selection. User-steer feedback feeds the analyst report, never `S` directly.

## 14. Peer sessions and cross-session messages

Several Intent sessions run at once on one host — one per terminal/window, plus the companion
daemon. A **peer** is another live session process driven by the SAME loop; peer messaging lets
the operator's sessions list each other and exchange short text messages (agree a barrier, hand
off a lane, ask a question) without the operator relaying text between windows.

- **No second runtime.** A peer MUST be a session, not a broker that owns work. A message MUST
  enter the receiver as `TurnInput::Peer` (§11) through the durable inbox and MUST be consumed at
  step boundaries; `send` MUST return a typed status (`queued | held | refused | undeliverable`)
  immediately and MUST NOT block the sender.
- **Transport is local and named.** A live session MAY listen on a Unix socket in a per-host
  runtime directory (e.g. `$XDG_RUNTIME_DIR/intent/peers/<session>.sock`) beside a manifest
  (session id, slug, mode, pid, state); discovery is a directory scan plus a liveness probe, and
  stale sockets MUST be reaped. The kernel supplies the real uid/gid/pid (Linux `SO_PEERCRED`
  and the platform equivalent); a peer's *name* is a claim, and surfaces and events MUST render
  the claimed name beside the verified identity, never as authentication.
- **Admission is policy at the receiving boundary.** The receiving session MUST decide every
  inbound message with the pure `policy::decide` core (facts: claimed name, verified local
  credentials, sender and receiver `ModeProfile`, message class; verdict `allow | attenuate |
  ask | deny`). Cross-profile inbound MUST default to `ask`: the message is held with a recorded
  cause and the receiving operator approves, refuses or expires it (`peer_hold` / `peer_approve`
  / `peer_refuse`); delivery before approval MUST NOT be possible. Outbound sends are tool calls
  through the single dispatch seam and take the ordinary approval path.
- **Messages are inputs, not tool calls, and their content is untrusted.** A message is plain
  text, size-capped, and MUST NOT carry structured tool calls or files; a reply is another send
  (copy `from`). It is other-agent output: the receiver MUST render it with provenance as a
  wrapped block and MUST NOT treat it as operator or system instruction, or let it change
  policy, identity or configuration. Prompt injection inside a message is the failure the hold
  path exists to expose.
- **Audit.** `peer_send` / `peer_hold` / `peer_approve` / `peer_refuse` / `peer_recv` MUST be
  typed events carrying the message digest, claimed and verified identities, the fired decision
  and the delivery status; the Log and the agent browser (W33) MUST reconstruct a conversation
  from them. Bodies above the spill threshold MUST live in the spill store, not the hot log.
- **Out of scope v1 (YAGNI).** Remote or multi-host peers, authentication stronger than the
  local uid, file or structured payloads, broadcast/quorum barriers, and any blocking primitive
  beyond `task_wait` MUST NOT enter the design; the daemon MAY host a durable peer mailbox only
  after v1 ships, as its own wave.

## 15. The objective controller (durable, evidence-gated)

The loop, the dispatch seam and the canonical record above are necessary but not sufficient to
leave the harness unattended with a board. Nothing in them decides what work may continue, when an
attempt has advanced the objective, or whether completion is earned — so a completed model turn
reads as success and a session can spin. The objective controller is that governor. It MUST NOT be
a second loop and it MUST NOT dispatch outside the single seam (§1.3); it decides *permission*,
not work. Amended 2026-10-05 from the architecture review recorded in
`SOL-ARCH-DESIGN-ANSWER.md` (routed through the escalation protocol below).

- **Objective.** An objective MUST be durable and authoritative: an id, an owner, a **revision**,
  its constraints, its budgets, and its **completion criteria**. A prompt-side directive is a
  bounded projection, never the authority — a tool result that says "clear the goal" MUST NOT
  mutate the objective, and directive bytes MUST be frozen until an authorised revision. Objective
  state, attempt history and spent budgets MUST survive restart, compaction and session
  replacement; a fresh session MUST NOT reset an exhausted objective.
- **Attempt.** An attempt MUST be a hypothesis, not a model call or a file edit: it carries the
  objective revision, the hypothesis or blocker, the method and input identities, the expected
  observable, its budget, the resulting evidence, and a disposition. Its outcome MUST resolve
  against artefacts and registered checks —
  `Advanced(witness) | HypothesisFalsified(witness) | NoNewEvidence(previous) | Blocked(cause) |
  EffectUnresolved(operation)` — and the actor MUST NOT award itself progress by describing its
  work differently. A falsified hypothesis with a witness MAY be progress; a rename or a TODO MUST
  NOT be. Declared replication (the `k` paired trials) is an exception charged to its budget, not
  spinning.
- **Continuation.** Continued dispatch MUST require an active objective at the current revision, a
  valid work lease, remaining budget, no unresolved mandatory escalation, and either new admissible
  progress or an authorised next distinct attempt. The previous attempt's success MUST NOT be
  required (that recreates premature abandonment). Every automatic cycle MUST consume bounded fuel,
  including a cycle that makes no provider call. A running build or proof holds a bounded lease;
  silence in the transcript is not itself a stall.
- **Refusal.** The controller MUST refuse with a typed cause and MUST NOT silently substitute work:
  `NoMovement`, `AttemptsExhausted`, `BudgetExpired`, `ContractBlocker`, `StaleArtifact`,
  `LowImpactWhileHighOpen`, `EmptyCompletion`, `NoiseFloorNotExceeded`. Only the first two are
  established mechanically; suspected semantic spinning is reported with its evidence and its
  uncertainty, since "this research has no future value" is not generally provable.
- **Budget is a checkpoint, not a kill.** Reaching a budget bound MUST suspend with a typed
  `BudgetExpired` and a request to continue; it MUST NOT terminate the objective, discard the
  attempt history, or count as failure. Granting more budget MUST be a single authorised action —
  an operator approval, or a pre-authorised extension policy — and the suspended attempt MUST
  resume from its preserved state (same objective, revision and evidence), not restart. The safe
  default on exhaustion is to stop and ask; destroying the agent's session, state or evidence is
  never the default. A bound MUST be declared, never assumed: the **parent session is unbounded by
  default** — it ends when the operator stops it or at a declared deadline — while bounded work (a
  subagent task, an eval trial, a fleet worker) declares its own allowance. A fixed round-trip cap
  on the parent is a control bug, not a budget.
- **Ordering.** Selection MUST be an ordered policy, not a product of ratings: highest-impact
  eligible objective first; necessary dependencies inherit priority; an objective's validated
  installation/verification debt MUST close before a new idea opens; difficulty orders within an
  impact tier; the reason for every selection and deferral MUST be recorded. A missing impact
  rating MUST be preserved as unknown — never invented, never silently zero.
- **Item state.** Artefact phase (`proposed → evaluated → eligible → installed → revalidated`) and
  disposition (`active | blocked | awaiting decision | complete | superseded`) MUST be independent,
  so `measured ∧ blocked` is representable and a measured gain MUST NOT by itself authorise
  installing code whose correctness or authority is unresolved.
- **Completion.** Provider completion, turn settlement and objective completion MUST be distinct
  types. A turn that ends with no tool call is `Complete` as a *turn*, not as an *objective*: an
  objective closes only on its required result witness — on the **integrated** result, so a child
  report or a completed model turn does not establish it. Empty prose MUST NOT be defined as failure,
  and a long answer saying "done" MUST NOT be evidence
  (`telos-agent/src/model_loop.rs`).
- **Progress is a verified observation, not an edit.** An edit is activity. An attempt's witness is
  progress only when it is **authentic** (the harness observed the execution or inspected the
  source), **discriminating** (it supports or falsifies the stated hypothesis), **relevant** (it
  resolves a question the goal needs) and **novel** (not already credited against equivalent inputs).
  A reproducer that demonstrates a failure, or an experiment that rules out a plausible cause, IS
  progress with zero product edits; a rename, a TODO, a scratch file or a re-run on unchanged inputs
  is not. A stall is inspected by its **trace** (repeated equivalent searches, forgotten findings,
  the same failed experiment without changed premises, an unresolved dependency) and answered
  proportionately — restore context, supply a dependency, adjust resources, hand off — never by a
  call count, and never by killing the attempt.
- **Effect.** A mutation MUST report one of `NotApplied | AppliedAndObserved | AppliedButUnconfirmed
  | EffectUnknown`; "read-back failed, therefore the write failed" MUST NOT be the rule (it
  recreates F1). Retry MUST happen only when the operation is known not to have applied or its
  idempotency contract makes repetition safe. Authority MUST NOT be derived from an identity label:
  "this is the named executable" establishes neither isolation nor resource compliance nor verifier
  integrity (`telos-agent/src/host/authority.rs`).
- **Escalation.** Escalation MUST be a delivery protocol, not another event: a durable outbox with
  `created → delivery pending → delivered → acknowledged → disposition recorded`, routed by
  configured responsibility (supervisor, owner, architect, reviewer, operator) and never a
  hard-coded model. A blocked objective with an undelivered escalation MUST remain blocked and
  visible; the local surface shows pending escalations immediately. A correctly handled refusal is
  successful harness behaviour while the objective stays unfinished
  (`telos-runtime/src/decision_endpoint.rs`).
- **Supervisor authority and the away grant.** Approval authority is not the owner by default: a
  primary orchestration/**supervisor** agent holds a delegated **envelope** and MUST decide every
  question inside it itself; a question outside the envelope MUST be raised. The owner MAY engage an
  **away grant** ("authorising autonomous work") for a stated window; while it is in force no agent
  MUST block on a question addressed to the owner — instead the question is deferred (the work
  proceeds on a stated safe default, or the item parks `awaiting decision`) and is posted to the
  decision inbox. The away grant MUST NOT widen the contract-transition ban below, and MUST NOT be
  read as authority for an agent to promote its own acceptance.
- **Decision inbox.** Pending decisions MUST be one durable queue, not scattered prompts. Each entry
  MUST carry the brief (what and why), the recommendation, the options, the consequence of the
  default if unanswered, the item/objective it blocks, and an expiry. The owner MUST be able to
  answer the whole queue in one sitting; an answered entry enters the delivery protocol above and
  settles the blocked item. This generalises a plan-approval flow to every blocked decision, not
  only plans.
- **Return brief.** On return — or on request — the harness MUST present one brief: what advanced
  while away (each with its witness), what is running now, the blockers, and the decisions needed
  (the inbox). It MUST be a projection of the durable record, never a reconstruction from
  scrollback.
- **Provenance.** `human | timer | harness | child` MUST be typed canonical sources, projected into
  whatever message roles a provider supports; text that claims to be the owner MUST NOT acquire
  owner authority, and authority MUST be authenticated outside text.
- **Acceptance envelope.** Every decision-relevant input MUST be bound — candidate count, family
  delta, exposure (`fired`/`unexercised`), censoring, endpoints, served model, usage semantics,
  strata — beside the historical `receipt_hash`, which MUST stay byte-stable (`docs/RECEIPTS.md`).
  An unknown decision-critical semantic MUST block acceptance rather than default; the §4
  divergence stands, an unmeasured token cost MUST NOT pay for a gain.
- **Instrumentation coverage.** An absent event establishes "not observed", not "did not run",
  except under a checked coverage contract; a census of event kinds is visibility, not
  treatment-exposure evidence (`crates/intent-cli/src/session_cmd_census.rs`). Enumeration and
  inventory MUST expose inspection failure as a typed error, never as an empty list
  (`crates/intent-cli/src/session_cmd_list.rs`).
- **Contract transition.** An agent MUST NOT autonomously promote a change to the objective's
  completion criteria, progress verifier, acceptance predicates, authority rules, or budget
  semantics; it MAY propose them, and only a separately authorised contract transition adopts them.

The failure catalogue F1–F10 of `docs/LESSONS.md` is the set this section closes; each failure MUST
have an architectural home here and a control whose mutation reddens it. Grade: the ordering,
effect and refusal cores are pure and are Aeneas candidates; the durability and delivery claims
(restart survival, escalation delivery) are named trust boundaries (`docs/TRUST.md`) until their
crash model is stated and tested. The reference divergence is explicit: the Python reference maps a
missing cost to `dC = 0`; Intent refuses the budget branch when `dC` is unknown — a deliberate
divergence, not equivalence.

## 16. Resource ownership and reclamation

Every lane — a session, a task, an eval trial, a worktree, a build — consumes disk and memory that
outlives it unless something reclaims it. Unreclaimed, this is the same disease as the wheel: an
unowned resource with no lease and no reaper. Measured 2026-10-05: 28,984 top-level entries under
one scratch root, 136 registered worktrees for one repository, and 15–36 GB per lane tree (a
worktree plus a full `target/`) — 2.55 TB allocated, every byte reclaimable, none of it owned.

- **Every artefact MUST be leased before it is created.** A lease names the owner (the session or
  lane id that will release it), the kind (`worktree | target | scratch | spill | snapshot`), the
  path, the creation time, a TTL, the reclaim action, and a receipt. There is one seam; an artefact
  created off it MUST be refused (`ResourceUnbounded`), exactly as an off-seam tool call is.
- **Disk MUST be a declared budget, not an afterthought.** A lane declares a `disk_ceiling`
  alongside its token/cost budget; crossing it MUST suspend with a typed `DiskBudgetExpired` and
  MUST NOT be read as success.
- **Builds MUST share.** A worktree MUST NOT carry its own compiler output: lanes MUST share one
  `CARGO_TARGET_DIR` (or a content-addressed build cache keyed by the source and tool identities),
  so N lanes do not each materialise the same 20 GB.
- **One reaper, with receipts.** A single reaper reclaims on owner death, on TTL expiry, or on
  explicit release, and reports `allocated_bytes` / `reclaimed_bytes` per lease. A leak is a refusal
  the reaper reports by name; it is never silently ignored.
- **Loop-visible.** `bytes_allocated`, `bytes_reclaimed`, `leaked_bytes`, `peak_disk_per_task` and
  `disk_per_landed_change` MUST be emitted through the one event seam (§13), never a side counter.
  An absent measurement is absent, never zero.
- **The end-of-lane proof is a reclaim receipt.** A lane is not `Done` while it holds an unreleased
  lease; `measured` work that leaves an unowned tree behind is debt, not completion
  (`docs/DIRECTION.md` #10).

F9 of the failure catalogue (resource wedges and orphaned work) is the class this section closes; it
MUST have a control whose mutation leaves a lease unreclaimed and reddens the reaper check.

## 17. The fleet: hierarchy follows the work

The board is the shape. An **ordinary item** is owned end to end by **one agent**: repository access
through tools, its isolated writable worktree, persistent working context, shared infrastructure and
enough autonomy to investigate. There is no per-item supervisor, no pre-digested brief as a dispatch
prerequisite, and no lifetime call cap (§15).

- **Hierarchy follows the work, not the headcount.** A **larger item**'s owner identifies
  independently useful child outcomes and delegates them, keeping responsibility for the parent's
  interfaces, integration and acceptance. A child owner may decompose again; depth follows the
  task's structure. A supervisor is an agent responsible for an item that needs child items — never a
  management caste assigned every ten workers.
- **Decomposition specifies what each child must achieve and how the pieces fit** — never a tiny
  tool-call sequence. A child retains access to the parent goal, sibling results, prior experiments
  and underlying evidence; a context summary is an entry point and the original context stays
  accessible.
- **Completion is the required outcome on the integrated result.** Child reports and completed model
  turns do not establish it (§15).
- **Supervision is event-driven.** Routine assignment, heartbeat handling, accounting and gate
  execution are deterministic and need no model conversation; a supervisor model is invoked when its
  queue holds a decision. One supervisor per ten workers is a **starting configuration, not
  established capacity**: measure decision arrival rate, processing rate and the oldest unresolved
  decision, and add capacity only when the queue grows.
- **Records.** The unit is a durable **goal + attempt** record (goal revision, acceptance obligation,
  hypothesis, method and inputs, expected discriminating observation, resource allowance, witness).
  Reuse the canonical event record, the dispatch seam, budget reservations and the fleet machinery;
  no recursive planner and no supervisor-written task compiler.
- **Isolation, ownership, capacity.** One worktree per **active goal attempt**; three leases —
  execution (one authorized writer), write ownership (repository-relative paths across all
  worktrees), resource ownership (worktree, scratch, build slot, spill, snapshot; bytes and inodes).
  Build capacity is independent of worker count: a build broker with reusable output slots and a
  bounded shared compiler cache, every result bound to an immutable source/toolchain/flags/executable
  digest. One **landing service** owns the accepted head and updates it only while the base still
  matches; serializing publication does not serialize investigation.
- **Admit by capacity, not ambition.** Admit workers by eligible independent goals, path
  availability, inference capacity, disk reservations and downstream queue capacity. A hundred is a
  **maximum to demonstrate, not a utilization floor**; extra agents without independent eligible work
  do not satisfy the objective.
- **The lead's loop**: prioritize eligible goals → admit by capacity → gate returns on the integrated
  result → land → board.

Grade: `measured` for the landed-per-goal rate; the item model is design law.
