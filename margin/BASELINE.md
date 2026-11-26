# BASELINE.md — pre-event state (2026-09-12)

Tameion judges only the during-event delta. This records what exists **before** Sept 27.

## Exists pre-event (do not claim as delta)

- **Web extraction** (fold webfold/transcode): stratified verification campaign c1 complete —
  2,496 sampled / 2,145 fetched / 1,831 hard-gate PASS, <0.14% fail rate @ 95% conf, zero crashes;
  6 root-caused fix classes landed as regression tests (see fold benchmarks/wvr README).
- **Agent memory** (fold memoryfold): episodic retrieval crate, benchmarked.
- **Workflow compiler** (fold autofold in modelfold/src/auto): AGI-compiler restood with
  admission guard + distilled GBM, honest-refusal floor.
- **Bizops/P&L surfaces** (fold opsfold), agent guard/transport (fold bedrock).
- This repo skeleton + build brief ingested.

## Delta targets (what "built during Tameion" means)

1. Arc/Circle settlement layer: agent wallet, x402 purchase, budget/receipt contract on testnet.
2. Policy stack: Cedar default-deny + ZEN commercial rules + P&L constraint gates, wired.
3. Event-sourced ledger service + canonical schemas (economic event, action, decision receipt).
4. One real dogfood tenant connected, baselines validated, ≥1 autonomous revenue action and
   ≥1 cost action executed and reconciled during the event window.
5. Reviewer dashboard + Mattermost interface + <3min demo.
