# WO-002: Inbox Dogfooding — Soft Blocker, Build Mocks Instead

**Venture:** Margin internal development
**Stage:** experiment / dogfood
**Emitted:** 2026-09-15
**Author:** clay (via Hermes framework audit)
**Status:** open

## Background

Hermes is requesting access to a real inbox to "dogfood invoicing." This is a **Soft Blocker** (class 2) — useful for later integration, not required for the current stage.

The scripts/ab/ pipeline already provides a complete sandbox for counterparty simulation and arc-adapter dogfooding.

## Classification: SOFT BLOCKER

Dogfooding the invoice/payment flow with a real inbox is a **soft blocker**. The current stage can proceed using:
- Mock counterparty responses (already implemented)
- Sandbox arc-adapter with Circle USDC (already wired)
- The full A/B simulation pipeline with receipts

## Existing Dogfooding Infrastructure

### scripts/ab/ — Complete A/B Simulation Sandbox

The pipeline simulates the full counterparty lifecycle without any real credentials:

```bash
# Full pipeline
bash scripts/ab/run_ab.sh A   # → generates feed, simulates counterparty, runs arm-A driver
bash scripts/ab/run_ab.sh B   # → same for arm-B
python3 scripts/ab/reconcile.py --arm-a run/ab/run_A.json --arm-b run/ab/run_B.json
python3 scripts/ab/analyze.py  --arm-a run/ab/run_B.json --arm-b run/ab/run_B.json
```

**What the pipeline produces:**
- `run/ab/run_A.json` — 50 receipts (34 authorized, 3 denied, 13 skipped)
- `run/ab/run_B.json` — 50 receipts (36 authorized, 4 denied, 10 skipped)
- `run/ab/reconciliation.json` — event-level diff
- `run/ab/analysis.json` — P&L delta, margin value add %, statistical significance

**Feed event types already supported:**
- `subscription.renewed` (revenue, counterparty accepted)
- `license.charge` (cost, counterparty acknowledged)
- `refund.reversed` (revenue reversal)
- `vendor.invoice` (cost)
- `hosting.fee` (cost)
- `transfer.in` / `transfer.out` (direct movement)

**Counterparty status already modelled:**
- `accepted` → authorize (revenue credited, costs debited against P&L)
- `acknowledged` → same as accepted
- `declined` → deny revenue, deny cost
- `skipped` → skip (no counterparty action)

### arc-adapter — Sandbox USDC with Circle CLI

The arc-adapter (`services/arc-adapter/`) is wired to the Circle CLI which operates on USDC on Arbitrum Sepolia (testnet). No real money. No real inbox required.

## Required Actions

1. **Stop requesting inbox access** as a precondition.
2. **Use scripts/ab/run_ab.sh** to validate policy changes, new event types, or Arm-B algorithm changes.
3. **To add a new event type** to the sandbox:
   - Add to `scripts/ab/feed.py` `EVENT_TYPES` list
   - Add `simulate_counterparty()` branch in `scripts/ab/counterparty.py`
   - Add driver logic in `scripts/ab/driver.py` `run_arm_a/b()`
4. **To dogfood the arc-adapter** with a real Circle USDC payment:
   - The Circle CLI (`circlecli`) is already installed at `/home/hermes/.npm-global/bin/circle`
   - Run `circlecli wallet unblock` to fund test wallet
   - Use `scripts/ab/arc_dogfood.sh` (create if missing) to exercise the full arc-adapter loop

## Explicitly Not Required
- Real email inbox access
- Real invoicing credentials
- Real Stripe or payment processor credentials
- Production financial accounts

## Real Inbox Access — When It Becomes Required

A real inbox (for dogfooding Accounts Receivable/collections) would be needed only when:
- Margin is sending real invoices to real customers
- Margin is receiving and parsing real payment notifications
- The venture has reached the `operate` stage with actual paying customers

For the current experiment and diligence stages, it is not required.

## Next Action
Continue current work order using the sandbox pipeline. If the current work order's objective genuinely requires real financial email (not indicated yet), emit a separate work order with explicit justification.
