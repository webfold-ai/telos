# Margin architecture (as-planned)

Implements docs/tameion-build-brief.md. This file tracks what is real vs stubbed.

```
                ┌────────────────────────────────────────────────┐
                │              ARC TESTNET (USDC)                │
                │  budget envelope contract · receipt anchors    │
                │  agent wallet · x402 payments · USDC transfers │
                └───────────────▲────────────────────────────────┘
                                │ arc-adapter
┌───────────────┐   ┌───────────┴────────────────────────────────┐
│  MATTERMOST   │◄──┤            control-plane                    │
│  /margin ...  │   │  OBSERVE→RECONCILE→DIAGNOSE→GENERATE→       │
└───────────────┘   │  RESEARCH→SIMULATE→SELECT→AUTHORIZE→        │
                    │  EXECUTE→VERIFY→ATTRIBUTE→LEARN             │
                    └───┬─────────┬─────────┬─────────┬───────────┘
                        │         │         │         │
                 ledger │   planner   policy    capability-gateway
              (event-   │  (portfolio   │      (describe/quote/preflight/
               sourced, │   under P&L   │       execute/verify/compensate)
               double-  │   constraints)│
               entry)   │               │
        ┌───────────────┴───┐   ┌──────┴──────────────────────────┐
        │ memory-adapter    │   │ attribution                     │
        │ (fold memoryfold) │   │ (holdout/AB/matched/reconcile)  │
        └───────────────────┘   └─────────────────────────────────┘

policy = on-chain contract → Cedar (default-deny) → GoRules ZEN → P&L gates → planner.
Planner selects; it can never override the layers above.
```

## Layer status

| Layer | Status | Implementation vehicle |
|---|---|---|
| Web/doc ingestion | **exists** (fold webfold+transcode; c1 campaign numbers) | capability adapter over existing crates |
| Memory | **exists** (fold memoryfold) | memory-adapter service |
| Routine compilation | **exists** (fold autofold: guard + distilled GBM) | invoked by capability-gateway on stable paths |
| Ledger | **core landed** (invariants live; Postgres+DuckDB persistence next) | `services/ledger` — rust_decimal event-sourced double-entry |
| Policy | **core landed** (Cedar default-deny + ZEN bands + P&L gates) | `services/policy` — cedar-policy + gorules zen Rust + constraint engine |
| Planner | **core landed** (constructive submittability; solvency before commercial) | `services/planner` — constrained portfolio selection |
| Control-plane | **core landed** (loop: plan→authorize→execute→verify→post→receipt; idempotent actions; unverified ⇒ compensated) | `apps/control-plane` — Executor port (arc-adapter in prod) |
| Attribution | build | holdout/AB/matched-control/reconciliation |
| Arc adapter | build | Circle CLI + agent wallets + x402 + contracts |
| Interfaces | build | Mattermost bot; Evidence-style dashboard |

## Control hierarchy (non-negotiable ordering)

1. On-chain treasury contract — max exposure, recipient rules, velocity, pause
2. Cedar — may this identity invoke this capability on this resource in this context
3. GoRules ZEN — mutable commercial decisions (pricing bands, campaign limits, vendor terms)
4. P&L constraint engine — solvency, downside, evidence, unit economics, attribution
5. Planner — best remaining action
6. Human emergency stop — stop, never per-action approve

## Canonical money rules

- Decimal strings, never floats, in every ledger path.
- realized ≠ committed ≠ forecast ≠ capital. Posting forecast as realized is an invariant failure.
- Bootstrap budget and earned budget are separate accounts; earned unlocks only from realized profit.
- Every execution emits a decision receipt: observed state, alternatives, forecasts, rule versions,
  Cedar decision, wallet/contract checks, tools, outputs, external verification, accounting entries,
  next action. Hash → canonical JSON → Merkle root → anchored on Arc.
