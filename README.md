# Margin — Autonomous P&L Business Operator on Arc

**One line:** an autonomous CFO/COO that is given a bounded testnet-USDC treasury and must earn
the right to keep spending by producing verified profit. Objective function: realized,
attributable operating profit — not completed tasks.

Tameion Agents Hackathon (Canteen × Circle) · Sept 27 – Oct 10 2026 · settled on Arc in USDC.

> Private while building. Public repo + <3min demo + live reviewer link required at submission.

## The loop

```
OBSERVE → RECONCILE → DIAGNOSE → GENERATE → RESEARCH → SIMULATE → SELECT
        → AUTHORIZE → EXECUTE → VERIFY → ATTRIBUTE → LEARN → REPEAT
```

Every paid action passes, in order: on-chain budget contract → Cedar authorization (default-deny)
→ GoRules ZEN commercial rules → P&L constraint engine (positive lower-bound contribution,
protected reserve, bounded max loss, attribution plan, stop conditions) → planner. The planner
can never override the layers above it. Denied → replan. Never ask a human for per-action
approval; the only human control is the emergency stop.

## What already exists (the stack we are NOT rebuilding)

We enter this event with a proven Rust substrate. The hackathon work is the Arc/Circle
settlement layer, the policy stack, and the dogfood tenant — not agent infrastructure.

| Piece | Source | What it gives Margin |
|---|---|---|
| Web extraction engine | fold `webfold` + `transcode` | Invoice/contract/filing ingestion that survives hostile HTML — stratified campaign over 2,496 URLs incl. 496 SEC filings, <0.14% hard-gate fail @ 95% conf, zero crashes, every failure class minimized to a regression test. This is the "read the invoice" layer RFB 2 asks for. |
| Agent memory | fold `memoryfold` | Episodic, entity/temporal retrieval (ADD-only store, hashed-feature retrieval fused lexical+semantic+entity+temporal) — the temporal business state the brief's Memory layer asks for, already built and benchmarked. |
| Workflow compiler | fold `autofold` (`modelfold/src/auto/`) | "Auto: The AGI Compiler" restood: distribution-free admission guard + distilled GBM that offloads witnessed, verified routines from the LLM — the brief's "RightNow AI auto-style compilation" row, already implemented in Rust. |
| P&L / bizops | fold `opsfold` | cap table, alerts, anomaly forecasting, collections — parts of the Observe/Reconcile layers. |
| Guard/transport | fold `bedrock` | agent tool-guard, capability provisioning, peer discovery. |
| Research orchestration | `references/OpenResearch` (vendored ref) | Parallel research agents in isolated worktrees — the Research layer. Read for patterns; adapter, not fork, per brief's tool-integration rules. |

Build on these via capability contracts (`describe/quote/preflight/execute/verify/compensate`),
never by importing whole products into the core.

## Repo shape (target)

```
/apps/control-plane        # the autonomous loop operator
/apps/evidence-dashboard   # reviewer-facing P&L/runway/actions/audit
/apps/mattermost-bot       # first interface: /margin status|explain|opportunities|audit
/services/ledger           # event-sourced double-entry, append-only, Arc tx refs
/services/planner          # portfolio selection under P&L constraints
/services/policy           # Cedar + ZEN + P&L gates
/services/attribution      # holdout / A/B / matched-control / reconciliation
/services/memory-adapter   # memoryfold adapter
/services/capability-gateway # tool adapters behind capability contracts
/services/arc-adapter      # Circle wallets, x402, contracts, USDC transfers
/packages/contracts        # JSON Schema contracts for every boundary
/packages/schemas          # canonical data model (event/action/receipt)
/packages/evals            # offline + online evals
/packages/sdk
/infra
/policies/cedar
/rules/jdm                 # GoRules ZEN decision models
/contracts/arc             # budget envelope + receipt anchor contracts
/docs
/demo
/references                # vendored upstream sources, read-only
```

## Hard economic rules (short form)

- Realized / committed / forecast / capital accounts are separate. Pipeline is not profit.
- Every paid action: `lower_confidence_bound(incremental_contribution_profit) > 0`,
  protected reserve intact, bounded max loss, attribution method, stop conditions, rollback plan.
- Initial allocation is bootstrap capital, not revenue. Earned budget unlocks only from
  realized profit / validated savings.
- Every action emits a signed append-only decision receipt; hash anchored on Arc.
- Tool success is never verification. Check external state.
- Synthetic personas never count as traction.

## Full brief

`docs/tameion-build-brief.md` — the complete build plan this repo implements, including the
master builder-agent prompt, the two-week execution plan, and acceptance criteria.

## Setup (pre-event)

```bash
# ARC CLI (includes Canteen-hosted Arc testnet RPC + agent context)
uv tool install git+https://github.com/the-canteen-dev/ARC-cli
# Circle CLI (agent wallets, x402, crosschain USDC)
npm install -g @circle-fin/cli
```
