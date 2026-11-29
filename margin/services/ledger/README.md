# Ledger service — event-sourced double-entry

Status: **CORE LANDED** (cycle 3, build phase). `cargo test` → 9/9 invariants green.
In-memory event store with every invariant enforced at the append boundary.
Next: Postgres event store + DuckDB projection views, JSON-Schema wire validation.

## Invariants (the tests will be written first)

1. **Decimal strings only.** No float ever crosses a ledger boundary. (`rust_decimal`.)
2. `realized - committed - forecast - capital` are distinct realization classes; posting a
   forecast event as realized is an invariant failure, not a data quality issue.
3. Append-only. Corrections are compensating entries, never edits.
4. Every `payment.settled` / `payment.sent` event carries an Arc tx hash in
   `source.reference` — externally checkable by the reviewer dashboard.
5. `Σ debits == Σ credits` per tenant, per currency, at every event boundary.
6. Bootstrap and earned budget live in separate accounts. Earned budget is credited **only**
   from realized profit events (and validated savings), never from forecasts.
7. Every event references `evidence_ids`; an event with no evidence is invalid.

## Planned layout

```
services/ledger/
  src/lib.rs          # event store, projection engine
  src/accounts.rs     # chart of accounts, budget sub-ledgers
  src/decimal.rs      # decimal string parse/normalize (no float)
  src/project.rs      # P&L, cash, runway projections
  src/anchor.rs       # Merkle root of receipts -> Arc anchor
  tests/invariants.rs # the seven invariants above as property tests
```

Schemas: `telos-receipt/schemas/economic-event.schema.json` (the event) and
`telos-receipt/schemas/decision-receipt.schema.json` (the action record both sides of the ledger).
