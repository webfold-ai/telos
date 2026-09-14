# Domain Onboarding Packs

> **Status:** v0.1 structure + two exemplar packs. Packs teach the DIAGNOSE and GENERATE stages what a top-decile operator knows: which profit levers exist in a domain, what a healthy number looks like, which plays are available, and the default economics of each play.

## What a pack is

Each pack lives in `packages/domain-packs/<domain>/` and contains:

| File | Contents | Consumed by |
|---|---|---|
| `PACK.md` | Expert narrative: levers, diagnostic questions, failure modes, benchmarks with sources | LLM context (DIAGNOSE/GENERATE stages) via context-management compression ladder |
| `patterns.json` | Machine-readable play templates: default forecast params, attribution plan, stop conditions, kill/scale thresholds — everything a planner needs to draft a `SpendIntent` | `services/planner` (typed load at cycle start) |
| `golden-checks.json` | Falsifiable pack assertions ("given state X, a Y play must be generated / must be denied") | `packages/evals` golden runner (R2 ring) |

## Principles

1. **Packs bias, policy decides.** A pattern's default economics are *draft* parameters for the planner. The authority stack (Cedar → ZEN → P&L gate) remains the only thing that can authorize. A pack can never widen a spend band.
2. **Every number carries provenance.** Benchmarks cite a source or are marked `assumption: true`. Assumptions get replaced by tenant-observed data as the loop runs (LEARN writes back).
3. **Packs key into the real policy surface.** `purpose` values match `rules/jdm/commercial-rules.json` exactly (research, marketing, tooling, settlement). A pattern with a purpose that doesn't exist in the JDM tables is dead at ZEN — the loader validates this at startup and fails loudly.
4. **Falsifiable or it doesn't ship.** Each pack's `golden-checks.json` runs in CI; a pack whose checks fail is a bug in the pack (or the planner), not a tolerance.

## Pack inventory

| Domain | Type | Status |
|---|---|---|
| `collections-ar` | revenue | v0.1 exemplar — full |
| `saas-subscriptions` | cost | v0.1 exemplar — full |
| `vendor-procurement` | cost | planned (dogfood phase) |
| `marketing-spend` | growth | planned (scale phase) |
| `data-purchase-x402` | input | planned (research phase) |

## How the planner consumes patterns (contract)

```rust
// services/planner — pack loading (typed, validated at startup)
let packs = domain_packs::load_all("packages/domain-packs")?;
for p in &packs {
    for purpose in p.purposes() {
        ensure_jdm_band_exists(purpose)?; // fail-fast: dead purposes refuse to load
    }
}
// DIAGNOSE surfaces state facts -> GENERATE matches facts against pattern triggers
// -> each match drafts a SpendIntent with the pattern's default economics,
//    tenant-adjusted where LEARN has written back observed outcomes.
```

The full JSON shape is normatively defined by `packages/domain-packs/schema/pattern.schema.json` (draft 2020-12, aligned with `packages/schemas` conventions).
