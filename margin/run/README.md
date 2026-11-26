# Run directory — agent telemetry (gitignored)

- `receipts/` — append-only decision receipts, one per cycle (schema: ../packages/schemas/decision-receipt.schema.json)
- `dogfood/inbox/` — real TWN invoices/contracts to process during dogfood phase
- `dogfood/reconciliation.json` — extract→ledger→actuals deltas
- `margin-heartbeat.json` (in ~/.hermes/cron/output/) — live daemon state
