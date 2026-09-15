# Dogfood Trace Report — twn-dogfood-001

Generated: 2026-09-15 (synthetic TWN operations day)

## Pipeline
- Feed: /tmp/dogfood_feed.jsonl
- Total input events: 9
- Cycles processed: 7

## Summary
| Metric | Value |
|--------|-------|
| Events processed | 9 |
| Authorized | 9 |
| Denied | 0 |
| Skipped | 0 |
| Revenue | $55.50 |
| Cost | $47.51 |
| **Net P&L** | **$7.99** |

## Jobs
| Job ID | Stage |
|--------|-------|
| job-df-001 | completed |
| job-df-002 | completed |
| job-df-003 | completed |

## Receipts
| Cycle | Decision | Job | P&L Delta (cents) | Reason |
|-------|----------|-----|-------------------|--------|
| df-0001 | authorized | job-df-001 | 0c | margin_ok:195c |
| df-0003 | authorized | job-df-001 | 1300c | payment_received |
| df-0004 | authorized | job-df-002 | 0c | margin_ok:600c |
| df-0006 | authorized | job-df-001 | -1160c | fulfilled_cogs:1160c |
| df-0006 | authorized | job-df-002 | 3400c | payment_received |
| df-0009 | authorized | job-df-002 | -2940c | fulfilled_cogs:2940c |
| df-0009 | authorized | job-df-003 | 0c | margin_ok:230c |
| df-0011 | authorized | job-df-003 | 850c | payment_received |
| df-0014 | authorized | job-df-003 | -651c | fulfilled_cogs:651c |

## Ledger Snapshot
- Cash: $107.99
- Earned: $55.50
- Reserved: $10.00
- Total ledger entries: 7

## Conclusion
All 3 jobs authorized and completed successfully. Combined P&L of +$7.99
confirms the solvent agent correctly accepts margin-positive jobs and books revenue at payment / COGS at fulfillment.
