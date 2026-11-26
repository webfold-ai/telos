> **Moved 2026-11-26 from `webfold-ai/peregrine-agent` `crates/margin` into `webfold-ai/telos` `margin/`, history preserved.**
> It is a nested Cargo workspace with its own `Cargo.lock`, excluded from the telos root workspace; build it with
> `cd margin && cargo test --workspace`. `telos-client` is a path dependency on the sibling crate; `kleis` comes from `iotadb`.
>
> **Migrated from Ptyktos/margin @ 031339d on 2026-10-23; the old repo is retired.**
> This directory is the whole margin repository, subsumed into
> `Ptyktos/ptyktos-coding-agent` with its 117 commits preserved under
> `crates/margin/` (`git log --follow -- crates/margin/<path>` works). It keeps its own Cargo
> workspace and `Cargo.lock` and is excluded from the root workspace, exactly like `crates/intent`.
> Build and test from this directory (`cd crates/margin && cargo test`). Three git dependencies
> (`kleis`, `telos-client`, `memoryfold`) need network/credentials for the Ptyktos GitHub org and the
> `gitlab.tas.twn.network` mirror. See `docs/margin-in-the-harness.md` at the repo root for how margin
> maps onto the agent harness, and `docs/research/hakken-2609.04494.md` for the paper review.
> Not migrated: `Ptyktos/margin-site` (the marketing site) stays its own repo. Three unmerged branches
> of the old repo (`feat/phase1-events-wiring` 8ff07c9, `yokoszn/agent-observability-stack` 45e58c8,
> `yokoszn/agent-scratch-gitignore` 6b34e48) were not part of `main` and are not imported.
> Original paths inside this README and the docs (`/home/hermes/projects/margin`, "this repo") are
> left verbatim as historical record.

# Margin — Autonomous P&L Business Operator on Circle Arc

**One line:** An autonomous AI business operator and conglomerate CFO/COO that is given a bounded testnet-USDC treasury on Circle Arc and must earn the right to keep spending by producing verified, realized operating profit. **Objective function:** realized, attributable net operating income — not completed tasks or synthetic vanity metrics.

Tameion Agents Hackathon (Canteen × Circle) · Sept 27 – Oct 10 2026 · settled on Arc in USDC.

> Private while building. Public repo + <3min demo + live reviewer link required at submission.

## The Operating Loop

```
DISCOVER → PACKAGE → MARKET → SCREEN (KYC) → SETTLE (ARC) → PROVISION → EXECUTE → VERIFY → ATTRIBUTE → RECONCILE → REINVEST
```

Every commercial action passes, in order: on-chain budget contract → Cedar authorization (default-deny) → GoRules ZEN commercial rules → P&L constraint engine (`lower_confidence_bound(incremental_contribution) > 0`, protected reserve intact, bounded max loss, attribution plan, stop conditions) → planner. The planner can never override the layers above it. Denied → replan. Never ask a human for per-action approval; the only human control is the emergency stop.

## The Sovereign Product Suite Margin Drives

Margin does not play with synthetic mock data or toy invoice scripts. **Margin actively drives, packages, markets, licenses, sells, engineers, and maintains the Ptyktos Sovereign Infrastructure Suite**:

| Sovereign Product | Native Engine | What it gives Margin & How Margin Commercializes It |
|---|---|---|
| **Glossa (Localization)** | `glossa` (Rust) | Autonomous multi-lingual expansion across 20 languages with 0 Git merge conflicts. Margin commercializes Glossa Managed Cloud ($29/dev/mo) and Sovereign Nodes ($499/org/mo) settled on Arc. |
| **Ptyktos-Fraud (KYC/AML)** | `ptyktos_qa::fraud` | 151,350 evals/s in-memory KYC/KYB, OFAC sanctions, impossible travel (>900 km/h), bot entropy (<0.20), and automated FinCEN/AUSTRAC SAR reporting. Screen all enterprise buyers at $0 token cost. |
| **Ptyktos-Flags (Feature Gating)** | `ptyktos_qa::flags` | 6.71M evals/s in-process static feature flags. Zero network hops and zero allocations. Margin uses it to dynamically activate enterprise tiers upon on-chain Arc USDC confirmation in 117 ns. |
| **Ptyktos-QA & Changes-Page** | `ptyktos_qa::visual`, `::dom` | 166 ops/s visual diffing with 3x3 AA edge filtering (0 font jitter), 661 WCAG AAA audits/s ($0 cost), and 3.07M API mock replays/s. Margin ensures zero visual or accessibility regressions before deploying. |
| **Ptyktos-Gateway (AI Proxy)** | `ptyktos_qa::gateway` | 2.43M cached req/s, 2.6 µs TTFT, 1,000-model EMA routing, and circuit breaker (0.0% err under 30% outage). Cuts Margin's internal inference bill by 40%+ via sub-microsecond prompt caching. |
| **Webfold (Extraction)** | `webfold` | 1,219 pages/s streaming DOM extraction (0 crashes over 2,496 hostile URLs). Margin runs continuous competitive scraping on Hacker News, Reddit, and GitHub to discover high-intent enterprise buyer leads. |
| **Sangsec (LSM Sandbox)** | `sangsec::agentsec` | 75 µs containerless Landlock Linux LSM sandboxing (16,666× faster than Docker). Margin safely executes customer webhooks, untrusted scripts, and sub-agents with 100% kernel-enforced containment. |
| **Agent Memory** | `memoryfold` | Episodic, entity/temporal retrieval (ADD-only store, hashed-feature retrieval fused lexical+semantic+entity+temporal) — continuous operational business memory. |
| **Workflow Compiler** | `autofold` | Distribution-free admission guard + distilled GBM that offloads witnessed, verified business routines from the LLM. |

## Repo shape (target)

```
/apps/control-plane        # the autonomous loop operator
/services/evidence-dashboard  # reviewer-facing P&L/runway/actions/audit (Rust)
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

## Rescued from margin's unmerged branches (2026-10-24)

Before Ptyktos/margin is archived, the unique files on its unmerged branches were copied here:

- `docs/INVESTOR-PRIMER.md` and `docs/GROK-CONDUIT-AIGATEWAY-TELOS-MEMORYFOLD-CARETAKERD-PTYKTOSAPI.md`
  from `yokoszn/agent-scratch-gitignore` (commits cf3b514, Clay Townsend, 2026-10-02; d3f10ea; 6b34e48).
- Already contained in `main`, nothing to copy: `feat/phase1-events-wiring`, `feat/telos-phase1`,
  `yokoszn/phase1-conduit-events` (trees identical to or fully merged into `main`).
- Deliberately not copied: `yokoszn/agent-observability-stack` (its `services/events` is an older version of what
  `main` has after the QC commit; the branch also deletes `crates/workorder`) and the `.gitignore` scratch lines
  (`.harness/` is tracked on `main`).

`crates/spend_rule` (margin-spend-rule) now compiles: the three structs that hold `String` no longer derive `Copy`
(E0204 as imported). Its 8 tests pass.
