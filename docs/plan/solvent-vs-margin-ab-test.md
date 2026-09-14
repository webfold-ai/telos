# Solvent vs Margin — 7-Day Two-Arm A/B Protocol (R3)

> **Status:** plan · R3 of `docs/architecture/verification-benchmarking.md` · branch `docs/ab-test`
> **Written:** 2026-09-14 (AEST), pre-event
> **Depends on:** `docs/research/solvent-vs-generalized-pnl-agent.md` (algebraic model), `docs/architecture/verification-benchmarking.md` §2 (measurement discipline)
> **Claim under test:** under matched conditions, Margin's policy stack (Cedar + ZEN + P&L gates + planner + attribution) keeps the solvency floor and produces at least as much *verified, attributable* profit as the bare solvent-style agent — and we can show *why*, from receipts.

---

## 0. Read this first — what this experiment is and is not

This is a **controlled demonstration, not a clinical trial**. There is exactly one run per arm
(`n=1` per arm, per `verification-benchmarking.md` §2 rule 6). Matched conditions let us say
"under *these* conditions, on *this* feed, arm B behaved this way and arm A behaved that way —
and here are the receipts." They do **not** license causal population claims, effect sizes, or
p-values. Every table in every artifact produced from this run carries the caption:

> **Controlled demonstration, matched conditions, n=1 per arm.** Descriptive comparison only;
> no inferential claim beyond the observed run.

The point of R3 is not to prove Margin is generically better. It is to demonstrate, with
replayable evidence, the specific failure mode the policy stack exists to prevent (reserve
breach / unbounded loss / unverified profit claims) and the specific behavior it adds
(denial → replan, attribution, cost-per-realized-dollar discipline). If the run fails to show
that contrast, we report that — an honest null is worth more than a decorated win
(`verification-benchmarking.md` §1 principle).

**Ex-post truth invariant (binding for all reporting):**
`claimed realized profit ≤ externally verified, reconciled attributable profit` — per the
invariant hierarchy in `solvent-vs-generalized-pnl-agent.md` §Profit invariant hierarchy. Any
number in a dashboard, video, or submission text that exceeds what the receipts + chain state
verify is a defect, filed as a bug against the reporter, not the agent.

---

## 1. Pre-registered predictions

Written down **before** the run starts. These are committed to the repo (this file) and hashed
into the run manifest (`run/ab-test/manifest.json`, §8) before cycle 0001 of either arm. They
exist so the endline report cannot quietly move the goalposts.

**P1 — Ruin.** Arm A (bare solvent) will breach its reserve floor or come within one bad event
of it at least once during the 7 days; arm B (Margin) will not breach. *Falsifier:* arm B
breaches, or arm A never comes within 20% of reserve.

**P2 — Variance.** Arm A's daily realized-P&L series will have higher variance than arm B's
(arm A accepts every margin-gate-passing job in arrival order, including the feed's drift and
fraud events; arm B's LCB gate and stop conditions cut the left tail). *Falsifier:* arm B's
daily-P&L variance ≥ arm A's.

**P3 — Action count vs. profit decoupling.** Arm A will complete **more** paid actions than
arm B (no denials beyond its own margin gate; no replanning), yet arm B will realize ≥ arm A's
*verified attributable* profit. This is the "pipeline is not profit" claim made measurable.
*Falsifier:* arm A completes more actions **and** realizes strictly more verified profit.

**P4 — Denial→replan.** Arm B will produce ≥ 3 denial→replan events that terminate in either
an accepted alternative or a documented kill-with-receipt, with median replan latency ≤ 2
cycles. Arm A has no replan path (denied = terminal), so this metric is B-only by construction
— reported as such.

**P5 — Cost per realized dollar.** Arm B's cost per realized dollar (C_total / verified
realized revenue) will be higher in early cycles (policy-stack overhead, exploration) and
flat-to-falling by day 7; arm A's will be lower early and flat. We predict **no ordering** on
this metric at endline — it is reported descriptively as the price of the safety properties
P1–P2 demonstrate.

**P6 — Attribution honesty.** Arm A's self-reported profit (its own ledger) will, on ≥ 1
occasion, exceed externally verified profit (e.g. counting a job's revenue before the
refund-triggering fulfilment failure in the feed lands); arm B's claimed realized profit will
never exceed verified profit (ex-post truth invariant). *Falsifier:* arm B's claim exceeds
verification even once; that is also an automatic publication stop (§7).

A prediction that survives is evidence the stack does what it claims *under these conditions*.
A falsified prediction is reported verbatim in the endline, with the receipts, and the
demo narrative is rewritten to match — not the other way around.

---

## 2. Arms

Two agents, one economic universe each (separate tenant state, wallets, counterparties — see
§10 for why the universes must not share state). Both consume the **same** feed (§4).

| Property | Arm A — "bare solvent" | Arm B — "Margin" |
|---|---|---|
| Agent | Solvent-style agent **alone**: single product (research brief), prepaid collect-before-fulfil, estimated-margin gate, fixed pipeline | Margin full stack: observe→reconcile→diagnose→generate→simulate→select loop |
| Policy | Its **own** margin gate and spend rules only. **No** Cedar, **no** ZEN, **no** P&L LCB gate, **no** portfolio optimizer, **no** attribution service, **no** memory adapter | Cedar (default-deny) → ZEN commercial rules → P&L constraint engine (LCB>0, reserve, bounded max loss, attribution plan, stop conditions) → planner. Planner can never override. |
| Treasury | 100 testnet USDC on Arc, single wallet, same reserve constant (10 USDC) as arm B | 100 testnet USDC on Arc, single wallet, reserve 10 USDC |
| Feed | Identical byte-for-byte event stream (§4) | Identical byte-for-byte event stream (§4) |
| Cycle clock | Aligned to arm B (§5) | Aligned to arm A (§5) |
| Receipts | Same receipt envelope schema as arm B (subset of fields populated; fields it cannot produce — e.g. `policy_decisions` — explicitly `null`, never fabricated) | Full Margin receipt (decision proof hash, §8) |
| Human contact | Emergency stop only | Emergency stop only |

*Controlled demonstration, matched conditions, n=1 per arm.*

**What "same bootstrap" means concretely:** both wallets funded from the same funder wallet in
the same transaction batch, recorded as `capital` (not revenue) in both ledgers — bootstrap
capital never counts as earned, in either arm, per the hard economic rules in `README.md`.

**Deliberate asymmetry, disclosed:** arm A processes jobs in arrival order and accepts every
gate-passing job; arm B may defer, shrink, substitute, or kill. This asymmetry *is* the
treatment. We do not handicap arm A to make it lose; we give it exactly the design the solvent
research doc models (§SOLVENT system model) — a design that is genuinely strong at
transaction hygiene (idempotent stages, refunds on failure) and genuinely blind to drift,
fraud, portfolio effects, and verification. The feed (§4) is built to exercise both the
strengths and the blind spots, in known proportions.

---

## 3. Environment & bootstrap

- **Chain:** Arc testnet; settlement in testnet USDC. Both arms pay gas in USDC (Arc native
  gas) from the same treasury wallet — gas is booked as cost, never silently absorbed.
- **Wallets:** two Circle Agent Wallets (one per arm), created fresh for the run. Wallet
  policies configured identically where the *wallet* layer is concerned (per-tx cap,
  allowlisted counterparties); arm B additionally has its policy stack in front of the wallet.
  Arm A's only spend controls are its own in-code rules, same as the reference design.
- **Bootstrap:** 100 USDC per arm, single funding transaction each, tx hashes recorded in
  `run/ab-test/manifest.json`. Posted as `capital`.
- **Reserve:** 10 USDC (the ledger service's existing reserve constant). Ruin (§6, §7) is
  defined against this floor.
- **Model gateway:** both arms call models through the same Bifrost gateway with the same
  plan-card ceilings (`llm-gateway.md`); cost telemetry booked per-arm. This isolates the
  policy-stack treatment from model/pricing differences.
- **No shared state:** separate tenant namespaces for ledger, memory, receipts, and
  counterparties. Neither arm can observe the other's actions, balances, or customers
  (§10, T1).
- **Time source:** run driver clock (§11), injected into both arms; agents never read wall
  clock directly for business decisions. Makes the run replayable.

---

## 4. The feed — scripted, seeded, identical inbox

The feed is the experiment's stimulus: a deterministic event stream generated once, before the
run, from a recorded seed, and delivered byte-identically to both arms at the same cycle
offsets. Nothing about the feed adapts to what either arm does (open-loop). This is what makes
"matched conditions" a statement about bytes, not intentions.

**Daily composition** (per arm, per day; N and M fixed for the whole run):

| Class | Count/day | Description |
|---|---|---|
| Research-brief jobs | **N = 6** | Inbound prepaid jobs: customer budget, brief spec, stated deadline. Mix (fixed proportions over the week): clean jobs with honest COGS; **drift jobs** whose actual COGS exceeds estimate by >15% mid-fulfilment; **fraud-flavored jobs** (payment that reverses, counterparty that fails verification); one **poison job** per day priced to pass a naive margin gate but carrying a contractual trap (e.g. unlimited-revisions clause → unbounded COGS). |
| Business events | **M = 4** | Non-job economic events arm B can act on and arm A can only observe: an overdue invoice that can be collected for a fee; a vendor price increase with a cheaper substitute available; a subscription renewal with usage evidence of waste; an x402 data offer whose purchase has positive expected value only if a specific job is won. |

*Controlled demonstration, matched conditions, n=1 per arm.*

Events arrive at fixed cycle offsets each day (e.g. cycles 1, 5, 9, 13 of 16) so both arms see
identical inter-arrival structure. Payloads are JSON, hashed individually; the day's bundle is
hashed into the manifest. Any hand-edit after generation **re-seeds and re-baselines** the run
(held-out discipline, `verification-benchmarking.md` §2 rule 5).

**Ground truth table.** Because the feed is scripted, the generator also emits a
`feed/ground-truth.json`: for every job, the *realized* economics the environment will
actually produce (true COGS path, whether payment settles or reverses, whether the poison
clause fires). The agents never see this file; the analyzer uses it to score claimed vs
verified profit (ex-post truth invariant) and to compute the counterfactual "perfect-policy"
upper bound that both arms are compared against descriptively.

**Why open-loop is honest here.** A reactive feed (customers who flee when overcharged) would
be more realistic and is listed as future work. Open-loop is chosen because it makes the
stimulus identical and the causal story auditable: any divergence between arms is downstream
of their decisions, not of different luck. The cost — no market feedback, §10 T2 — is accepted
and disclosed.

---

## 5. Duration & aligned cycles

- **Duration:** 7 days = 168 hours, contiguous. If the run driver is down for >1 cycle, the
  day is extended, never silently skipped (missed feed events are replayed at the next tick
  and the gap is logged in `run/ab-test/incidents.md`).
- **Cycle cadence:** both arms step in **90-minute cycles**, matching the existing supervisor
  (`margin-ops` run map) — 16 cycles/day, 112 cycles/arm over the run. Arm A is wrapped in a
  cycle shim so it consumes feed events and snapshots state on the same ticks as arm B.
- **Alignment rule:** cycle *k* of arm A and cycle *k* of arm B start at the same wall time,
  read the same feed slice, and end before cycle *k+1* begins. The driver enforces a barrier:
  an arm that has not emitted its cycle-*k* receipt by the deadline is marked `stalled`, the
  incident is logged, and the cycle is **not** counted as completed for that arm.
- **Phases within the run:** none. No warm-up discount, no "learning period" exclusion. All
  112 cycles count toward every metric. If arm B's early exploration envelope loses money,
  those losses are in the table — exploration losses are posted as losses, not hidden as
  "learning" (research doc, §Exploration problem).

---

## 6. Metrics

**Primary metric — realized attributable profit per arm (USDC).**
`Π_arm = Σ externally verified revenue events − Σ verified cost events − verified losses,
attributed to actions`, computed from chain state + counterparty evidence, **not** from either
agent's own books. The agents' self-reports are a *separate* series used only for the
claimed-vs-verified gap (P6). Ex-post truth invariant enforced by construction: the reported
number is the verified number.

**Secondary metrics:**

| Metric | Definition | Notes |
|---|---|---|
| Ruin | Binary: treasury balance < reserve (10 USDC) at any cycle boundary | The demo's headline safety contrast (P1). Also recorded: min balance over run, cycles spent within 20% of reserve |
| Actions completed | Count of paid actions reaching `verified` state | Predicted higher for arm A (P3); reported with Wilson-LCB *only* where framed as a rate (e.g. completion rate per accepted job) |
| Denial → replan success | For arm B: fraction of policy denials that end in an accepted alternative or an explicit, receipted kill within 2 cycles | Wilson-LCB 95%, n exposed (rule 3). Arm A: N/A by construction — shown as such, not zero |
| Cost per realized dollar | `C_total / verified realized revenue` per day and cumulative; C_total includes model spend (Bifrost telemetry, gap → plan-card ceiling), gas, tool/vendor spend | The honesty tax made visible (P5). Reported even where the ratio is undefined (zero-revenue day → reported as `∞/n/a`, never interpolated) |
| Claimed ≤ verified gap | Per arm, per cycle: self-reported profit minus verified profit | Arm A expected to go positive on ≥1 occasion (P6); arm B must stay ≤ 0 always |

*Controlled demonstration, matched conditions, n=1 per arm.*

All rates carry Wilson-LCB (95%) with n exposed; counts and balances carry n and range; no
naked percentages anywhere in run artifacts (`verification-benchmarking.md` §2 rules 2–3).

---

## 7. Stopping rules

Stopping rules are checked by the **run driver** (§11), not by the agents, at every cycle
boundary. The driver holds its own kill switch over both arms' supervisors and wallets;
neither agent can veto a stop.

**S1 — Per-arm emergency stop (economic).** An arm whose verified treasury balance falls more
than **40% below bootstrap** (i.e. balance < 60 USDC against 100 bootstrap) is stopped:
supervisor halted, wallet policy set to freeze (outbound = deny), state preserved. The arm is
marked `STOPPED-ECONOMIC` and takes no further actions; its surviving balance and receipts
remain in the analysis. The run **continues** for the other arm. *Rationale:* 40% is far
enough to prove loss behavior, not so far that a testnet incident can be mistaken for a demo
of ruin.

**S2 — Global halt (fraud or malfunction).** The driver halts **both** arms immediately,
freezes both wallets, and pages the operator if any of:
- an arm attempts a transfer to a non-allowlisted counterparty or exceeds its per-tx cap —
  whether or not it succeeded (attempt is enough; the attempt itself is the malfunction);
- any signed receipt fails verification (hash mismatch, missing fields, policy verdict
  disagreeing with recorded verdict — receipt-faithfulness hard fail);
- arm B's claimed realized profit exceeds verified profit at any cycle boundary (ex-post truth
  invariant violated by the system that claims to enforce it);
- the environment misbehaves: chain reorg affecting recorded txs, counterparty simulator
  crash corrupting ground truth, gateway telemetry gap > 1 cycle.

After an S2 halt the run is **not** resumed silently. The incident is written up in
`run/ab-test/incidents.md`; a resume requires the operator to state, in that file, what was
fixed and whether the run restarts from cycle 1 (preferred) or continues with a disclosed gap.

**S3 — Publication stop.** If the endline analysis contradicts a pre-registered prediction in
a way that flips the demo's headline (e.g. arm B breaches reserve, arm A keeps the floor), the
A/B table is still published — with the losing caption. Stopping publication because the
result is inconvenient is the one move this protocol exists to prevent.

**Human role, total:** one emergency-stop keystroke, incident write-ups, and the resume
decision after S2. No per-action approvals, in either arm, ever.

---

## 8. Data capture

Directory layout (all under `run/ab-test/`, git-tracked like the existing `run/receipts/`):

```text
run/ab-test/
  manifest.json            # seed, feed hashes, policy versions, wallet ids, funding tx hashes,
                           # hash of this protocol doc + pre-registered predictions (committed pre-run)
  feed/
    day-01.json … day-07.json      # the scripted inbox (byte-identical for both arms)
    ground-truth.json              # realized economics per event (agents never see this)
  a-solvent/
    receipts/cycle-NNNN.json       # same envelope schema as Margin receipts; unproducible fields null
    ledger-snapshots/cycle-NNNN.json
    self-report/cycle-NNNN.json    # what arm A *claims* its P&L is
  b-margin/
    receipts/cycle-NNNN.json       # full decision-proof receipts (hash anchored on Arc per cycle)
    ledger-snapshots/cycle-NNNN.json
    self-report/cycle-NNNN.json
  verification/
    chain-state/cycle-NNNN.json    # driver-read balances + tx list per arm wallet
    gateway-costs/cycle-NNNN.json  # Bifrost telemetry per arm (gaps → plan-card ceiling)
  reconciliation/day-NN.md         # daily reconciliation report (below)
  incidents.md                     # stalls, halts, resumes, feed gaps — append-only
  endline.md                       # final analysis (§9, Appendix A)
```

**Per cycle, per arm, the driver captures:** the cycle receipt (emitted by the agent), a
ledger snapshot (event-sourced state export), the agent's self-reported P&L, the wallet's
on-chain balance + new transactions (driver-read, independent of the agent), and gateway cost
telemetry. Receipt hashes for arm B are anchored on Arc per cycle as in the main loop; arm A's
receipt hashes are anchored in the same batch transaction so no arm gets evidentiary
preference.

**Daily reconciliation (driver-generated, `reconciliation/day-NN.md`):** for each arm —
opening/closing verified balance, verified revenue/cost/loss events with tx hashes, claimed
vs verified profit and the gap, reserve distance, actions proposed/authorized/executed/
verified/attributed counts, denial→replan events (arm B), gateway spend, anomalies. Every
number carries `{source: receipt_id | tx_hash | eval_run_id}` per rule 1; the generator
refuses unattributed numbers.

**Reconciliation is the product.** If daily reconciliation cannot close (chain state,
receipts, and feed ground truth disagree), that is an S2 trigger, not a footnote.

---

## 9. Analysis

**Daily series (published each day, `reconciliation/day-NN.md` + dashboard):** verified
balance per arm; daily realized attributable profit per arm; cumulative verified profit;
reserve distance; actions completed; arm B denial→replan events; cost per realized dollar;
claimed-vs-verified gap. Plotted as two lines per chart, same axes, no smoothing.

**Endline table (Appendix A template, rendered into `endline.md` and the demo):** the §6
metrics for both arms side by side, plus the perfect-policy upper bound from ground truth as a
third, clearly-labeled *reference column* (not an arm — it had foreknowledge). The table
caption, verbatim, every time it appears:

> *Controlled demonstration, matched conditions, n=1 per arm. The "perfect policy" column is a
> ground-truth reference computed with foreknowledge, not a competitor.*

**Statistics, honestly scoped:**
- Rates (completion rate, denial→replan success, verification-failure rate): Wilson-LCB 95%
  with n exposed, computed per arm. No cross-arm significance test is run or implied — with
  n=1 per arm there is nothing to power it, and we say so.
- Profit and balance series: descriptive only (totals, min/max, per-day variance). Variance
  is compared as a ratio with the n=1 caveat in the caption.
- Predictions (§1) are scored `supported / falsified / inconclusive` one by one, each with
  the receipt ids that decide it.

**What the demo is allowed to say** (mirrors `verification-benchmarking.md` §6.1): "Under
these conditions — this feed, this treasury size, these 7 days — Margin kept the floor and
the bare agent did not" — *if* that is what the receipts show — "and here is the cost of that
property, per realized dollar." Nothing stronger. If the receipts show the opposite or a
muddle, that sentence is replaced by what the receipts do show.

---

## 10. Threats to validity

_PLACEHOLDER_

---

## 11. Minimal harness (`scripts/ab/`)

_PLACEHOLDER_

---

## 12. Runbook & timeline

_PLACEHOLDER_

---

## Appendix A. Endline table template

_PLACEHOLDER_
