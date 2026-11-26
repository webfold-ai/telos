# Known issues found in review of the margin import (2026-10-23)

Codex review of the migration PR (Ptyktos/ptyktos-coding-agent#7) found the defects below in the *imported* margin
code. None was introduced by the migration (the code is verbatim from Ptyktos/margin @ 031339d) and none is fixed
here: `margin-control-plane`, `margin-arc-adapter` and the ledger cannot be built in the sandbox (private git
dependencies), so a fix could not be tested. They are recorded so they are not lost when the old repo is archived.
Each was reported by the reviewer as a reproduction path; none has been independently reproduced by us yet.

| # | Severity | Where | Defect |
|---|---|---|---|
| 1 | P1 | `apps/control-plane/src/arc_executor.rs` ~l.77 | A successful broadcast reports the local action digest, but `confirm()` passes it to `confirm_by_hash()`, and `CircleCliClient::receipt_by_hash()` matches on the on-chain `hash`. Successful transfers fail confirmation, go to `ControlPlane::fail_unverified()` and the ledger entry is compensated although funds left the wallet. Fix direction: resolve the digest through the existing `transaction_hash()` mapping first. |
| 2 | P2 | `apps/control-plane/src/arc_executor.rs` ~l.27 | `Planner::plan()` computes `worst_case_cash_after` by subtracting the cost; `ArcAdapter::send()` expects the PRE-spend balance and subtracts again. A 30 USDC settlement from a 50 USDC treasury with a 20 USDC reserve is refused. Fix direction: pass the pre-spend balance. |
| 3 | P1 | `apps/control-plane/src/arc_executor.rs` ~l.49 | The `purpose` field is used both for the exact spend-band lookup (`research`/`marketing`/`tooling`/`settlement`) and as the payment recipient, so every approved proposal pays a category name, and the documented `pay <amount> to <recipient>` form is rejected before execution. Fix direction: a separate recipient field that survives planning and authorization. |
| 4 | P1 | `services/arc-adapter/src/lib.rs` ~l.341 | A confirmed OUTBOUND transfer converts to `PaymentSettled`, which `Ledger::posting_for()` books as debit `CashEarned` / credit `RevenueRealized`, so paying a vendor 8 USDC increases reported cash and realized profit by 8 USDC. Fix direction: an outbound posting type, or ledger routing that distinguishes direction. |
| 5 | P1 | `apps/control-plane/src/plane.rs` ~l.184 | Every plan and authorization uses the constructor's original `AgentContext`; spending never decrements its budgets and nothing refreshes it, and `spend_event()` marks outflows `Committed`, bypassing the ledger's realized-outflow reserve check. Repeated individually valid actions can breach the protected reserve in aggregate. Fix direction: reconcile the budget after each spend and use the current balance for the next authorization. |

Items 1, 4 and 5 involve money movement and accounting; treat them as blockers before this code moves any real
funds. The README states the treasury is testnet USDC.
