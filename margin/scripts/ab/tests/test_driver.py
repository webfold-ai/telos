#!/usr/bin/env python3
"""
Regression test: credit.applied revenue events must be authorized, not denied.

Bug: run_arm_b() had an allowlist of revenue event types that bypass the LTV
override denial. "applied" (credit.applied) was missing, so Arm B incorrectly
denied credit.applied revenue events that the counterparty had already accepted.

Buggy condition (before fix):
  if "transfer.in" not in etype and "paid" not in etype and "renewed" not in etype:
      decision = "denied"   # <-- credit.applied hits this and is wrongly denied

Fixed condition:
  if "transfer.in" not in etype and "paid" not in etype and "renewed" not in etype and "applied" not in etype:
      decision = "denied"
"""
import sys, os
sys.path.insert(0, os.path.join(os.path.dirname(__file__), ".."))

from driver import run_arm_b, load_events


def test_credit_applied_accepted_routes_to_revenue_branch():
    """
    credit.applied with status=accepted must be recognized as revenue.
    Arm B adds it to P&L in the first (revenue) branch, not the cost branch.
    """
    events = [
        {
            "event_id": "evt-001",
            "event_type": "credit.applied",
            "counterparty": "Cloudflare",
            "amount_usdc": "100.00",
            "settled_amount_usdc": "100.00",
            "status": "accepted",
        },
    ]

    receipts = list(run_arm_b(iter(events)))
    assert len(receipts) == 1, f"Expected 1 receipt, got {len(receipts)}"

    r = receipts[0]
    # Must NOT be denied; should go through the revenue branch (pnl += amount)
    assert r["decision"] == "authorized", (
        f"credit.applied (accepted) should be authorized, got {r['decision']}. "
        f"Reason: {r['reason']}"
    )
    # Reason should indicate revenue policy, not cost policy
    assert "P&L=" in r["reason"] and "buffer" not in r["reason"], (
        f"Expected revenue-P&L reason, got: {r['reason']}"
    )
    print(f"PASS: credit.applied(accepted) → {r['decision']} | {r['reason']}")


def test_credit_applied_declined_routes_to_ltv_override():
    """
    credit.applied with status=declined must reach the LTV override branch,
    not be hard-denied by the early-deny condition.

    Bug: the early-deny condition checked:
      "transfer.in" not in etype and "paid" not in etype and "renewed" not in etype
    Since "applied" was absent, credit.applied hit early-deny and never reached
    the LTV override (10% approval chance for revenue events with positive LTV).

    Fix: "applied" added to the allowlist so credit.applied routes to LTV override.
    """
    events = [
        {
            "event_id": "evt-bug",
            "event_type": "credit.applied",
            "counterparty": "Cloudflare",
            "amount_usdc": "100.00",
            "settled_amount_usdc": "100.00",
            "status": "declined",
        },
    ]

    receipts = list(run_arm_b(iter(events)))
    r = receipts[0]

    # The fix ensures credit.applied reaches the LTV override branch.
    # Bug state: all calls return "no_override" (hard-deny path taken without LTV check).
    # Fixed state: at least some calls return "ltv_override" (LTV override branch reached).
    #
    # Run many iterations since LTV override approves only 10% of declined revenue.
    # With 10% approval rate:
    #   - Bug (never reaches LTV): always "no_override" → 0/100 "ltv_override"
    #   - Fix (reaches LTV): ~10% get "ltv_override" → 7-15/100 expected
    #   - Any ltv_override seen = fix is working (P < 1e-47 of bug producing even 1)
    approved_count = 0
    for _ in range(100):
        receipts = list(run_arm_b(iter(events)))
        if "ltv_override" in receipts[0]["reason"]:
            approved_count += 1

    # Bug produces 0/100; fix produces ~7-15/100. Any non-zero = fix confirmed.
    assert approved_count >= 1, (
        f"LTV override never reached for credit.applied(declined): 0/100 got ltv_override. "
        f"Bug: early-deny condition excludes credit.applied from LTV override branch."
    )
    print(f"PASS: credit.applied(declined) routes to LTV override: {approved_count}/100 authorized")


def test_invoice_paid_authorized():
    """invoice.paid is explicitly allowlisted — should always be authorized."""
    events = [
        {
            "event_id": "evt-002",
            "event_type": "invoice.paid",
            "counterparty": "Client Alpha",
            "amount_usdc": "1500.00",
            "settled_amount_usdc": "1500.00",
            "status": "accepted",
        },
    ]
    receipts = list(run_arm_b(iter(events)))
    assert receipts[0]["decision"] == "authorized"
    print(f"PASS: invoice.paid → {receipts[0]['decision']}")


def test_declined_cost_denied():
    """Counterparty-declined cost should be denied even by Arm B."""
    events = [
        {
            "event_id": "evt-003",
            "event_type": "vendor.invoice",
            "counterparty": "AWS",
            "amount_usdc": "500.00",
            "status": "declined",
        },
    ]
    receipts = list(run_arm_b(iter(events)))
    assert receipts[0]["decision"] == "denied"
    print(f"PASS: declined vendor.invoice → {receipts[0]['decision']}")


if __name__ == "__main__":
    test_credit_applied_accepted_routes_to_revenue_branch()
    test_credit_applied_declined_routes_to_ltv_override()
    test_invoice_paid_authorized()
    test_declined_cost_denied()
    print("\nALL DRIVER TESTS PASSED")
