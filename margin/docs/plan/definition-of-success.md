# Margin — Definition of Success (DoS)

> **Status:** normative · written 2026-09-14 (AEST), pre-event day −13 · branch `docs/dos`
> **Binds:** `BASELINE.md` (delta targets) × `docs/plan/solvent-vs-margin-ab-test.md` §1 (P1–P6, pre-registered) × `docs/architecture/verification-benchmarking.md` §2 (measurement discipline) × `docs/plan/timeline-swot-evidence.md` (E1–E15, phases)
> **Rule zero:** this file is the contract. If a claim appears anywhere (dashboard, video, submission text, Mattermost) that no gate below licenses, that claim is a defect — filed against the reporter, not the agent.

---

## 1. The one-sentence definition

**Margin succeeds at Tameion iff the five BASELINE deltas are demonstrably true during the event window AND the A/B run's surviving predictions are reported exactly as they came out — with every number traceable to a receipt, tx hash, or eval run id.**

Not "impresses judges." Not "feels finished." The deltas true, the evidence replayable, the honesty intact. Anything beyond that is upside.

## 2. The gate table (the whole contract on one page)

Each gate is RED or GREEN, with the mechanical check that flips it. RED-now is expected and honest — the point is that nothing ships as GREEN without its check.

### 2.1 Delta gates (from BASELINE.md — what "built during the event" means)

| Gate | Delta (BASELINE) | Mechanical check | RED/GREEN (Sep 14) |
|---|---|---|---|
| **D1 Settlement** | Arc/Circle layer: agent wallet, x402 purchase, budget/receipt contract on testnet | ≥1 testnet tx hash present in a sealed receipt; budget contract deployed at recorded address | 🔴 E12 unbuilt |
| **D2 Policy stack** | Cedar default-deny + ZEN commercial rules + P&L gates, wired | R1 policy matrix test green (every capability × auth/unauth × side-effect); ZEN returns signed versioned decision | 🔴 E10 next |
| **D3 Ledger service** | Event-sourced ledger + canonical schemas | R1 property tests green (assets=liab+equity, reserve ≥0, no negative costs) on random action streams | 🟡 core green (E2, 9/9); schemas exist, service wrap pending |
| **D4 Dogfood traction** | ≥1 real tenant, ≥1 autonomous revenue action + ≥1 cost action executed **and reconciled** during window | `run/dogfood/reconciliation.json` contains a row whose |delta| is stated honestly against actuals; Tameion: synthetic doesn't count | 🔴 E14 — the traction gap |
| **D5 Reviewer surface** | Dashboard + Mattermost interface + <3min demo | dashboard live + reads only traceable sources; `/margin` command answers from live ledger; video ≤3:00 with arc per verification-benchmarking §6 | 🟡 E9 v1 live; bot + video not started (E15) |

### 2.2 Prediction gates (from A/B §1 — pre-registered, hash-locked before cycle 0001)

Predictions are not ship gates — they are **reporting gates**. Each P ends the run in exactly one state: SURVIVED / FALSIFIED / INCONCLUSIVE(n too small). The gate that matters is that the endline reports the state **verbatim**, goalposts unmoved (manifest hash proves pre-registration).

| Gate | Prediction (arm A bare vs arm B Margin) | Endline obligation | RED/GREEN (Sep 14) |
|---|---|---|---|
| **P1 Ruin** | A breaches/near-breaches; B never | report state + receipts; if B breaches → demo narrative rewritten, not excused | 🔴 not started |
| **P2 Variance** | A's daily realized-P&L variance > B's | descriptive only (n=1) — no p-values, ever | 🔴 |
| **P3 Decoupling** | A more actions, B ≥ verified profit | both columns side by side or the claim is not made | 🔴 |
| **P4 Denial→replan** | ≥3 replan events, median ≤2 cycles latency | B-only metric labeled as such | 🔴 |
| **P5 Cost/realized-$** | **no ordering predicted** | report descriptively as price of P1–P2 safety; do not spin | 🔴 |
| **P6 Attribution honesty** | B's claimed ≤ verified, always | **falsification = automatic publication stop** (A/B §7) — the one hard abort | 🔴 |

### 2.3 Discipline gates (from verification-benchmarking §2 — apply to every number everywhere)

| Gate | Rule | Mechanical check | RED/GREEN |
|---|---|---|---|
| **M1 Receipt-or-silence** | no figure without `{source: receipt_id \| tx_hash \| eval_run_id}` | report generator build-time check refuses unattributed numbers | 🔴 check not implemented |
| **M2 Three columns** | quality, speed, baseline on same held-out data | schema validation in report generator | 🔴 |
| **M3 Wilson-LCB** | rates reported as Wilson-LCB(95%) + n | lint in dashboard/report path | 🔴 |
| **M4 Conservative cost** | telemetry gaps → book at plan-card ceiling | Bifrost gap-window booker | 🔴 |
| **M5 Held-out frozen** | golden sets hashed (SHA-256) before eval runs | manifest hash recorded pre-run | 🔴 |
| **M6 n=1 framing** | every agent-level table carries the controlled-demonstration caption | template enforcement | 🟡 caption defined in A/B doc; enforcement manual |

## 3. Ship gates for submission (Oct 10, 11:59 PM ET)

Ordered; each includes its minimum honest fallback — the earliest submittable state, so "submit early, resubmit" (build brief) never blocks on perfection.

| # | Ship gate | Minimum honest fallback |
|---|---|---|
| S1 | Public GitHub mirror live (E15 — **Clay-blocked, earliest killable risk**) | none — hard requirement, escalate by **Sep 26** |
| S2 | D1–D3 GREEN (settlement, policy, ledger wired end-to-end) | D1 partial: budget contract on testnet + one tx, x402 marked "in flight" in README |
| S3 | D4 ≥1 reconciled real action pair (revenue + cost) | zero-traction submission is **not submittable** — this gate has no fallback; if unfunded by Oct 8, submit with traction gap stated plainly and A/B marked INCONCLUSIVE |
| S4 | A/B endline report with P1–P6 states verbatim + manifest hash | if run <7 days: report the days run, states as observed, "run truncated" in caption |
| S5 | Demo video ≤3:00 following the §6 arc (cold start → denial → month-in-a-minute → A/B table → e-stop) | dashboard walkthrough + recorded receipts, same honesty rules |
| S6 | Dashboard live-link reads only traceable sources (M1 enforcement landed) | static export snapshot, same rule |

**Publication stop conditions (from A/B §7, restated as DoS):** P6 falsified (claimed > verified, once) or any unattributed number discovered in a public artifact → freeze publication, fix the reporter, re-verify, then resume. Never publish around it.

## 4. Phase → gate mapping (how the supervisord phases close gates)

- **build (Sep 27–Oct 1):** D1, D2 GREEN; first tx-hashed receipts. P-gates stay RED by design (run hasn't started).
- **dogfood (Oct 1–6):** D4 closes only here — reconciliation rows with honest deltas. M-gates go GREEN as the report generator lands.
- **scale (Oct 6–9):** A/B runs to 7 days where the calendar allows; attribution holdouts mature; P1–P6 states finalize.
- **submit (Oct 9–10):** S1–S6 checklist; resubmit as metrics improve.

## 5. Anti-goals (explicitly NOT success)

- ❌ Green dashboards with no dogfood reconciliation (infra ≠ traction — E14 is the scoreable gap).
- ❌ Any "Margin beats solvent" language beyond what P1–P6 states + n=1 caption license.
- ❌ Claiming pre-event assets (BASELINE list: webfold campaign, memoryfold benchmarks, autofold AGI-compiler, opsfold, bedrock) as event deltas.
- ❌ Widening predictions after the manifest hash (goalpost-moving is the one unforgivable).
- ❌ Shipping a layer that isn't judge-visible (complexity budget — SWOT W5).

## 6. Maintenance

- This file changes only by commit with `DoS:` prefix; gate state changes require the mechanical check output pasted into the commit message (no self-reported GREEN).
- The operator cron (`margin-agent-operator`) reads §2 on each 3h pass and updates gate states in its heartbeat — RED/GREEN flips must cite the check that ran.
- Conflict resolution order: this doc > A/B protocol > verification-benchmarking > timeline/SWOT. A conflict between them is a bug in one of them; fix the doc, not the evidence.
