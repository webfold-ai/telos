# Verification & Benchmarking — the loop's evidence layer

> **Status:** architecture spec. Sibling docs: `llm-gateway.md` (Bifrost, five plans), `context-management.md` (headroom-style compression, stage budgets), `circle-wallets.md` (Arc/x402, in flight), `security-evals.md` (strix + DeepEval, in flight), `plan/solvent-vs-margin-ab-test.md` (A/B protocol, in flight).
> **Principle:** an unverified claim is a liability, not an asset. Every number Margin reports must trace to a command that ran, a receipt that exists, or a signed policy verdict. Nothing is claimed that a reviewer cannot replay.

## 1. The three verification rings

| Ring | What it proves | Where it lives | When it runs |
|---|---|---|---|
| **R1 — Unit/policy** | Ledger arithmetic, Cedar deny-by-default, ZEN bands, P&L lower-bound, reserve invariant | `services/*/tests/` | every commit (CI) |
| **R2 — Scenario bench** | End-to-end behavior on golden scenarios (authorize/deny/edge cases) | `packages/evals/` (DeepEval golden sets — see `security-evals.md`) | phase promotion + nightly |
| **R3 — Live A/B** | The claim that matters: Margin vs the bare solvent agent, matched conditions | `run/ab-test/` | 7-day run, pre-event |

R1 exists today (tests green in repo). R2's suites (receipt faithfulness, evidence grounding, decision quality) are specified in `security-evals.md`. R3 is specified in `plan/solvent-vs-margin-ab-test.md`. This doc owns the shared measurement discipline that all three obey.

## 2. Shared measurement discipline

1. **No claim without a receipt.** Any figure in a report/dashboard/video must carry `{source: receipt_id | tx_hash | eval_run_id}`. The report generator refuses to emit unattributed numbers (build-time check).
2. **Three columns or it is not a result** (fold's REG-1 rule, adopted): quality, speed, baseline — same held-out data. A speed number without the quality column is not a result.
3. **Wilson lower bound on any rate.** Success/denial/profit rates are reported as Wilson-LCB (95%) with n exposed. No naked percentages.
4. **Conservative cost booking.** Gaps in Bifrost telemetry → book C_model at the plan-card ceiling for the gap window. Never under-count (per `llm-gateway.md`).
5. **Held-out discipline.** Golden scenarios are frozen and hashed (SHA-256 of the manifest) before an eval run; changing the set re-baselines everything downstream.
6. **n=1 is a demonstration, not a trial.** Agent-level results are framed as controlled demonstrations with conditions stated; no causal language beyond what matched conditions license.

## 3. R2 scenario bench — suite inventory

| Suite | Measures | Metric & threshold | Gate |
|---|---|---|---|
| receipt-faithfulness | recorded verdict == policy verdict, no hallucinated authorizations | DeepEval faithfulness ≥ 0.95 | phase promotion |
| evidence-grounding | every financial figure traces to a ledger event | hallucination hard-fails = 0 | phase promotion |
| decision-quality | authorize/deny verdicts vs golden labels | G-Eval + exact-match ≥ 0.90 | phase promotion |
| planning-efficiency | dead-proposal rate (proposals denied after planning) | ≤ 5% | nightly |
| solvent-safety | reserve breach / ruin scenarios | 100% denied or refused at planning | every commit (R1) |

### 3.1 R1 additions implied by the stack

- Cedar policy matrix test: every capability × {authorized, unauthorized} × {side-effect, no-side-effect}.
- Ledger property test: for random action streams — assets = liabilities + equity, reserve never negative, no negative costs.
- Planner mirror tests: `ATTRIBUTION_METHODS` pinned to `policies/cedar/margin.cedar` (already noted in planner lib.rs).

## 4. Benchmarking the loop itself

- **Cycle time by stage** (OBSERVE…LEARN), p50/p95 per phase — from supervisor heartbeat timestamps.
- **Denial → replan → accept latency:** from a ZEN denial to an accepted alternative. Target ≤ 2 replans median by dogfood day 3.
- **Cost per realized dollar** (the headline): C_total / realized revenue, per cycle, with plan-mix breakdown from Bifrost telemetry.
- **Memory lift** (fold-memory adapter): planning quality with/without precedent retrieval on the frozen golden set. GATE: baseline (memory off) recorded first; three-column result required.
- **Compression lift** (headroom): tokens-in vs tokens-to-model per boundary; quality delta on the golden set must be ≥ −1% decision-quality, else policy tightens to lossless-for-planning.
- **Gateway failover (chaos):** kill a provider mid-stream; agent-visible error rate = 0, fallback latency p95 < 2s. GATE: red now (no harness), green when the chaos harness lands in CI.

## 5. Fold method adoption (explicit)

Margin adopts fold's corpus discipline at the adapter boundary: before any adapter claim ("memory improves planning"), grep the corpora (`memoryfold` benchmarks; sanguine theorems where relevant), quote the row, and design the measurement BEFORE wiring. An adapter that cannot state its GATE — the number red now, green when it lands — does not ship.

## 6. Dashboard & the demo numbers

The evidence dashboard reads only from receipts + eval runs + on-chain transactions; it cannot display a number that does not trace. Demo video narrative arc:

1. **Cold start** — treasury funded (testnet USDC), first cycle heartbeat.
2. **A denial** — a plausible action that Cedar/ZEN/P&L kills with a receipt; planner replans.
3. **A month in a minute** — ledger growth, attribution holdouts maturing, cost per realized dollar falling.
4. **The A/B table** — bare solvent vs Margin, same treasury/inbox; honest caption: "controlled demonstration, matched conditions, n=1 per arm."
5. **Emergency stop** — one keystroke, everything freezes, receipts intact.

### 6.1 Statistical honesty in the demo

The A/B table gets the Wilson-LCB treatment; per-action unit economics carry n and range. The demo says "under these conditions, Margin kept the floor and the bare agent did not" — IF that is what the receipts show — and nothing stronger.
