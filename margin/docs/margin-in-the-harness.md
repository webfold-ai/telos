# Margin in the harness

> **Moved 2026-11-26** from `webfold-ai/peregrine-agent` `docs/margin-in-the-harness.md` into `telos` with the rest of
> margin. Where this document says "this repository" or "this tree", it means peregrine-agent as of 2026-10-23.
> The harness core is now `telos` (the fused core, `MIGRATION.md` step (a)), and the paths it names under
> `crates/intent/` are now `telos-core`, `telos-pure-core`, `telos-agent` and `telos-runtime`. Not re-verified.

Status: design, 2026-10-23. Nothing described here as a seam is wired. This
document records what `margin` (imported from `Ptyktos/margin` @ 031339d,
history preserved; the old repo is retired) can give the agent harness in this
repository, where the joints would go, and what must stay uncoupled.

Facts below were read from the code in this tree on the date above. Where a
claim is a proposal rather than a fact about existing code, it says so.

## 1. What margin is, in harness terms

Margin is an autonomous P&L operator: an agent that is given a bounded treasury
(testnet USDC on Circle Arc) and must earn the right to keep spending. Strip the
money and what is left is a **decision pipeline that sits between an agent's
intent and its side effects**, with a ledger and a receipt for every decision.
That is the same position the harness gate occupies for tool calls.

The pipeline (`margin/docs/ARCHITECTURE.md`, "Control hierarchy"):

| # | Margin layer | Where | Question it answers |
|---|---|---|---|
| 1 | On-chain budget envelope | Arc contract, called through `services/arc-adapter` | Is there treasury left; max exposure, recipient rules, velocity, pause |
| 2 | Cedar, default-deny | `policies/cedar/margin.cedar`, evaluated in `services/policy/src/engine.rs` (`eval_cedar`) | May this identity invoke this capability on this resource |
| 3 | ZEN commercial rules | `rules/jdm/commercial-rules.json`, per-purpose `SpendBand` | Pricing, per-action caps, vendor terms |
| 4 | P&L constraint engine | `PolicyEngine::authorize`, last block | Does the proposal carry `lower_bound_profit > 0`, stay above the protected reserve, have a screened counterparty and attached evidence |
| 5 | Planner | `services/planner` | Best remaining action; it can never override layers 1-4 |
| - | Human emergency stop | n/a | Stop, never per-action approve |

Two precision notes, because the README states the P&L rule as
`lower_confidence_bound(incremental_contribution) > 0`:

- In code, layer 4 consumes a **precomputed** `ActionProposal.lower_bound_profit`
  (`services/policy/src/proposal.rs`) and denies when it is `<= 0`. The bound
  itself is produced upstream (planner, solvent, attribution), not inside
  `authorize`.
- Layer 1 is the only layer that needs a chain. Layers 2-5 are plain Rust
  (`cedar-policy`, GoRules ZEN, `rust_decimal`) and do not import any Arc code.
  Arc/USDC enters through `services/arc-adapter` and `apps/control-plane`
  (`arc_executor.rs`) only.

Around the gate stack:

- **Event-sourced ledger** (`services/ledger`): append-only double-entry with
  seven enforced invariants, a protected reserve, idempotent appends, and a
  hash-chained JSONL journal with replay verification and tamper detection
  (`Journal`, `Ledger::open_journaled`, `journal_head`).
- **Decision receipts** (`apps/control-plane/src/receipt.rs`,
  `packages/schemas/decision-receipt.schema.json`): every executed or failed
  action emits a receipt with `canonical_hash = keccak256(canonical JSON)`.
- **Attribution** (`services/attribution`): holdout, A/B, matched control and
  direct reconciliation, each with a stated evidence requirement and a
  `realized_profit_lower_bound`; `verify_holdout_seed` re-derives arm
  assignment from a seed.
- **Events** (`services/events`): `EventPublisher` appends every state
  transition to a `kleis::kvlog` collection named `hcom`.
- **Evidence dashboard** (`services/evidence-dashboard`, `apps/evidence-dashboard`):
  read-only view over `run/receipts/`.
- **research-agent** (`services/research-agent`) and **diligence**
  (`services/diligence`): see section 3.

## 2. What the harness already has (the other side of each seam)

| Harness piece | Where | Role |
|---|---|---|
| Tool gate | `src/cmd/gate.rs` (`ptyktos gate <tool> <payload>`), `extensions/ptyktos-gate.ts` | Cedar via `telos-policy`, YARA via `telos-signature`, IFC labels; authoritative decision for bash/read/write/edit/web fetch |
| Risk tiers | `src/gate_risk.rs`, `extensions/ptyktos-gate-risk.ts`, reviewer in `extensions/ptyktos-gate-reviewer.ts` | `allow` / `ask` / `approve` over shell structure; says "how dangerous", not "is it permitted" |
| Gate decision log | `<repo>/.ptyktos/events.kvlog` | Each decision appended as a `gate_decision` event (kleis AOF `S\t<key>\t<kind>\t<body>`) |
| Constraint harness | `crates/ptyktos-harness` (own workspace, `exclude`d) | `generate` / `state` / `verify` / `phase`: rank-ordered numbered constraints, rank 0 = refusal, freshness check, per-repo `.harness/` |
| Session host | `crates/ptyktos-agentd` | Session inventory (`activity`), pi hosting over ACP (`host`), persistence seams (`sink`) |
| Parallel runs | `crates/ptyktos-parallel` | N pi sessions on one prompt, merge by `vote` / `merge` / `cascade`, one signed event per run to caretakerd |
| Done gate | `crates/ptyktos-telos-bridge` (README pointer; source lives in a sibling repo) | `Done{Completed}` passes `telos::gate()`; deny downgrades to `Done{Errored}` |
| Timeline | `crates/zoetrope` + `ptyktos-agentd::activity` | Session model / timeline wire types every view consumes |
| Skills | `crates/agent-skill` | Adapter for upstream SKILL.md schemas |
| Intent | `telos` (`telos-agent`, `telos-runtime`, `telos-core`) | RRSI agent core; moved out of this repo |

The harness gate decides **may this tool call run** (capability and information
flow). It has no notion of **what it costs** or **whether the cost was
worth it**. `cmd/gate.rs` also says outright that `telos-receipt`'s
`DecisionReceipt` is "margin/financial-shaped" and was deliberately not used for
gate decisions. Cost and justification are exactly what margin adds.

## 3. What margin provides to the harness

1. **A spend/risk gate.** A budgeted, default-deny decision over *cost*, ordered
   after the identity/capability layer. Concretely `crates/spend_rule`
   (`SpendAggregator`: per `(tenant_id, tool_name)` per ISO-week cap in
   micro-USD, `evaluate` returns `Allow` / `Deny` / `Exempt` / `NoCap`) and the
   `SpendBand` per-action caps in ZEN. `spend_rule`'s own doc says it was written
   for Ptyktos MCP traffic and to be called by a `conduit::telos_gate`
   middleware before the upstream call; that is this harness's use case, not
   treasury accounting.
2. **A ledger of agent actions with integrity properties.** Append-only,
   hash-chained, replay-verifiable, idempotent on action id, with compensating
   entries instead of edits. The harness's `events.kvlog` is append-only but has
   no chain and no replay check.
3. **Attribution and evals.** A way to answer "did this harness feature make
   results better, with a lower bound" using seeded holdouts, instead of
   anecdote. `packages/evals/golden` holds margin's own golden cases.
4. **Receipts.** A canonical-JSON hash over observed state, alternatives, rule
   versions, the Cedar decision, tools used, and external verification.
5. **Evidence discipline.** Layer 4 denies a proposal with no `evidence_ids`;
   "tool success is not verification" is a stated invariant of the control plane;
   `services/diligence` refuses unknown fields with an edit-distance suggestion,
   stores raw source text before deriving claims, and anchors each claim to a
   hash-verified quote.
6. **A research runner.** `services/research-agent` runs self-contained
   scenarios and writes `.BLOCKED.md` with the reason instead of fabricating
   output when a scenario cannot run.

## 4. Proposed seams

Rules for every seam: the joint is a **wire contract (JSON on stdin/stdout, or a
kvlog line)**, never a Cargo dependency from a harness crate onto a margin crate.
Margin keeps its own workspace and lockfile.

### Seam A: cost gate behind `ptyktos gate` (highest value)

- Where: `src/cmd/gate.rs` (after the Cedar/YARA decision, before returning
  `allow`), mirrored by the TS extension only as a pass-through; the Rust path
  stays authoritative, per the argument already made in `src/gate_risk.rs`.
- What: a `SpendSource` the gate calls with `{tenant, tool_name, estimated_cost_usd_micros,
  destructive, iso_week_ts}` and which answers a `SpendDecision`-shaped JSON
  document. Reference implementation: `margin/crates/spend_rule`.
  Transport: a small `margin-spend-gate` binary that margin would build
  (not written; it would live inside margin's workspace) invoked like
  `extensions/ptyktos-gate.ts` already invokes `ptyktos gate`.
- Cost inputs already exist on the harness side: `packages/agent/src/output-budget.ts`
  (token budget) and `extensions/ptyktos-telemetry.ts`. Map them to
  micro-USD per `ptyktos.agent_usage.v1` (the schema `spend_rule` cites).
- Failure semantics (decision, with reasons): the harness is not a treasury, so
  *no cap configured* stays allow (`NoCap`, as in `spend_rule`). But *a cap is
  configured and the aggregator errors, times out or returns unparseable
  output* must **deny**, because a spend control that fails open is not one.
  Record both outcomes as `gate_decision` events.
- Ordering: identity/capability first (existing Cedar), then information flow,
  then cost. Same order as margin's layers 2 then 3/4.

### Seam B: ledger of agent actions

- Where: `crates/ptyktos-agentd/src/sink.rs` (the persistence seams) and the
  existing `.ptyktos/events.kvlog` writer in `src/cmd/event.rs`.
- Both sides already sit on a `kleis` kvlog. Margin's `services/events` writes
  `hcom:{session}|{kind}|{agent}|{body_hash}` into the shared hcom lake
  (`$HCOM_LEDGER`, default `~/.syndesi/hcom.lake`); the harness writes
  `S\t<key>\t<kind>\t<body>` under `<repo>/.ptyktos/`. They are different key
  shapes in different files. Proposal: `ptyktos-agentd` publishes session-level
  transitions (session start, gate deny, parallel run finished, Done verdict) to
  the hcom lake in margin's key format so `ptyktos ops margin events tail`
  (`src/cmd/ops.rs`, already present) shows harness activity next to margin's.
- Do **not** route agent actions through `margin-ledger` double-entry. That
  ledger models money (realized / committed / forecast, reserve, earned vs
  bootstrap). The part worth borrowing is the *journal*: hash chaining and
  replay verification, as a property of the harness event log. Proposal:
  extract or copy that mechanism into the harness's own event writer rather than
  depending on `margin-ledger`.
- Only if agent spend becomes real money does `margin-ledger` apply, with token
  budgets as the "bootstrap" account and billed usage as "realized".

### Seam C: attribution and evals for harness features

- Where: `crates/ptyktos-parallel/src/main.rs` and the repo-root `evals/`.
- `ptyktos-parallel` already runs N agents on one prompt and logs a signed
  event. Add a `holdout` arm: sessions are assigned feature-on/feature-off
  (gate on/off, memory on/off, a prompt variant) by a recorded seed, reproduced
  with margin-attribution's `verify_holdout_seed` semantics. Output is
  `AttributionResult { realized_profit_lower_bound, ... }`, where "profit" is a
  harness metric (tests pass at lower token cost), not dollars.
- `cascade` is already a cost decision: spawn N-1 more only if the first answer
  is "not confident". Margin's rule is stricter and testable: escalate only when
  a lower bound on expected gain exceeds worst-case added cost. The repo already
  depends on `guardfold` (conformal admission), which is the natural source of
  that bound. Proposal only; `ptyktos-parallel` today uses a textual
  "not confident" marker.

### Seam D: receipts for gate decisions

- Where: `src/cmd/gate.rs` `gate_decision` events.
- Keep the current event body, add a `receipt_hash`: hash of canonical JSON over
  `{tool, normalized_args_digest, rule_versions, verdicts_by_layer}`, the
  analogue of `canonical_hash_of` in `receipt.rs`. This gives tamper evidence
  without taking on `DecisionReceipt`'s financial fields, which `gate.rs`
  rejects for good reason.
- Margin's `Decision` already carries per-layer `versions` (hash of the Cedar and
  ZEN sources). The harness gate should record the hash of the Cedar policy set
  it evaluated, so a decision can be replayed against the right rules.

### Seam E: evidence requirement at Done

- Where: `crates/ptyktos-telos-bridge` (Done gate) and `crates/ptyktos-harness`
  (`verify`).
- Borrow layer 4's last two checks as a Done-time rule: `Done{Completed}` is
  denied when no verification evidence ids are attached (test run id, diff
  hash), mirroring `evidence_ids.is_empty()` and "tool success is not
  verification". `ptyktos-harness verify` already has the notion of freshness;
  evidence ids would be one more constraint kind.
- `services/diligence` claim-anchoring is the model for any "final answer cites
  its sources" check: a claim without a hash-verified quote is not a claim.

### Seam F: research runs

- `services/research-agent`'s `.BLOCKED.md` convention (blocked scenarios say
  why instead of producing output) is a good contract for harness sub-agents
  that cannot complete: `ptyktos-parallel` should treat a blocked member as a
  recorded non-vote, not a failed or empty answer. Proposal.

## 5. What must not be coupled

1. **No Cargo dependency from any harness crate onto `margin/*`.** Keep
   `margin` excluded from the root workspace, with its own `Cargo.lock`.
   Its member list, edition (2021) and git dependencies are its own business.
2. **No Arc/USDC/Circle code in the harness path.** `services/arc-adapter`,
   `apps/control-plane/src/arc_executor.rs`, wallet handling and the
   `CIRCLE_API_KEY` / `ARC_KEY` environment contract
   (`docs/architecture/circle-wallets.md`) are out of bounds for the harness.
   Layers 2-4 reach the harness only through the spend contract in Seam A.
3. **No margin money types leaking out.** `Dec` and the chart of accounts stay
   inside margin. The wire uses integer micro-USD.
4. **No shared mutable stores.** The harness may *append* to the hcom lake in
   its documented key format; it never reads margin's ledger journal or
   `run/receipts/`.
5. **The harness gate remains authoritative for tool permission.** Margin's
   Cedar policy (`margin.cedar`) is about capabilities of a treasury agent; it is
   not merged into `telos-policy`'s rule set.
6. **No weakening of default-deny to fit the harness.** If a cap is configured
   and cannot be evaluated, deny (Seam A).

## 6. Migration risks (observed during the import)

| Risk | Evidence | Mitigation |
|---|---|---|
| `crates/spend_rule` does not compile | `E0204`: `#[derive(Clone, Copy, ...)]` on `ToolSpendCap`, `ToolCallCost`, `RunningSpend`, each holding `String` fields (`crates/spend_rule/src/lib.rs`, lines 45, 58, 76). Reproduced with stable rustc 1.97.0 (E0204 does not depend on toolchain version); present in the original repo at 031339d. This is the crate Seam A would reuse. | Not changed by the migration (verbatim import). Drop `Copy` from those three derives before anything depends on it. |
| Two margin crates cannot be resolved without credentials | `margin-control-plane` pins `memoryfold` to `https://gitlab.tas.twn.network/...` (TLS failure from this environment); `kleis` and `telos-client` pin `github.com/Ptyktos/*` revs. | Left verbatim. Whoever builds needs access, or a patch pointing `memoryfold` at its GitHub home. |
| Nested workspace changes tool defaults | Root `package.json` is `"type": "module"`; margin's dashboard `server.js` is CommonJS and failed with `require is not defined`. | Fixed with `margin/apps/evidence-dashboard/package.json` (`"type": "commonjs"`), verified by running `--export`. Other margin JS lives in `apps/marketing` with its own `package.json`. |
| Root CI/path triggers now see margin | `.github/workflows/nix.yml` and `bazel-cache-warm.yml` trigger on `crates/**`; `Dockerfile` copies `crates/*/Cargo.toml`. | Same exposure as any other in-tree `crates/` workspace. Accept, or add `paths-ignore: margin/**` later. |
| Margin's own workflow cannot run from a subdirectory | GitHub only reads root `.github/workflows`. The original force-pushed an orphan `gh-pages`. | Original kept inert under `margin/.github/`; an export-only adaptation lives at `.github/workflows/margin-dashboard-export.yml`. |
| Hardcoded operator paths | `/home/hermes/projects/margin` in `supervisor/src/main.rs`, `services/arc-adapter/src/circle_cli.rs`, `apps/evidence-dashboard/server.js`, dogfood scripts; `/home/ctown/...` in the tracked `.harness/` state. | Left verbatim; they are defaults, not secrets. Fix when margin is actually run from this tree. |
| Tracked build output | `apps/marketing/out/` (static export, under 350 KB per file) is in margin's history. | Imported as is; no file over 5 MB. |
| Unmerged work left behind | Three branches of the old repo are not on `main` (see `margin/README.md`). | Old repo must be archived, not deleted, until they are triaged. |
| Name clash risk | Both trees now hold a `.harness/`-style constraint artifact and a `gate` concept. | Keep terminology: "harness gate" (this repo) vs "policy stack" (margin). |

## 7. Suggested order of work

1. Fix `spend_rule` compile error in a margin-only change; add its tests to CI
   once a margin CI job can resolve dependencies.
2. Seam A behind a feature flag in `src/cmd/gate.rs`, default off, fail-closed
   when on and a cap is configured.
3. Seam D (receipt hash) because it is additive to an existing event body.
4. Seam B (publish to hcom lake) once `ptyktos ops margin events tail` has a
   non-margin producer to display.
5. Seams C, E, F as separate experiments; each needs a measurable claim before
   code (see `docs/research/hakken-2609.04494.md` for the staged-validation
   pattern worth copying).
