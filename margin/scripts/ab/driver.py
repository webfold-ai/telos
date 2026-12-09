#!/usr/bin/env python3
"""
A/B test driver for Margin solvent vs Margin-full comparison.
Runs Arm-A (bare solvent) vs Arm-B (Margin-full) against a shared feed,
collects outcomes, and outputs a reconciliation report.

Usage:
  python3 driver.py --feed /tmp/feed.jsonl --arm A --output /tmp/run.jsonl
  python3 driver.py --feed /tmp/feed.jsonl --arm B --output /tmp/run.jsonl
  python3 reconcile.py --arm-a /tmp/run_A.jsonl --arm-b /tmp/run_B.jsonl --output /tmp/report.json
"""
import argparse
import json
import sys
import uuid
from datetime import datetime, timezone
from pathlib import Path
from typing import Iterator

# Inline receipt schema (same as Rust service)
def make_receipt(event: dict, arm: str, decision: str, reason: str = "", settled_amount: str | None = None) -> dict:
    return {
        "receipt_id": f"receipt-{uuid.uuid4().hex[:12]}",
        "event_id": event.get("event_id"),
        "arm": arm,
        "decision": decision,  # "authorized" | "denied" | "skipped"
        "reason": reason,
        "event": event,
        "settled_amount_usdc": settled_amount or event.get("settled_amount_usdc"),
        "timestamp": datetime.now(timezone.utc).isoformat(),
    }

def load_events(path: str) -> Iterator[dict]:
    if path == "-":
        for line in sys.stdin:
            yield json.loads(line.strip())
    else:
        with open(path) as f:
            for line in f:
                yield json.loads(line.strip())

def run_arm_a(events: Iterator[dict]) -> list[dict]:
    """
    Arm-A: bare solvent agent.
    Authorize revenue if counterparty accepted. Authorize cost if P&L > reserve floor.
    Deny revenue if counterparty declined. Deny cost if would breach reserve.
    """
    receipts = []
    pnl = 0.0
    reserve_floor = 10.0  # USDC protected reserve
    
    for event in events:
        # Handle both raw feed events (event_type) and counterparty responses (original_event_type)
        etype = event.get("event_type") or event.get("original_event_type", "")
        status = event.get("status", "")
        amount = float(event.get("amount_usdc") or event.get("settled_amount_usdc", "0"))
        
        if status in ("accepted", "acknowledged"):
            # Counterparty agreed — check P&L for costs
            if "transfer.out" in etype or etype in ["vendor.invoice", "subscription.charge", "hosting.fee", "license.charge"]:
                projected = pnl - amount
                if projected >= reserve_floor:
                    pnl = projected
                    decision = "authorized"
                    reason = f"cost authorized: P&L={pnl:.2f} >= reserve"
                else:
                    decision = "denied"
                    reason = f"cost denied: projected P&L={projected:.2f} < floor={reserve_floor}"
            else:
                # Revenue — counterparty already accepted, credit it
                pnl += amount
                decision = "authorized"
                reason = f"revenue accepted: P&L={pnl:.2f}"
        elif status == "declined":
            decision = "denied"
            reason = f"counterparty declined: {event.get('counterparty')}"
        elif status == "skipped":
            decision = "skipped"
            reason = f"no counterparty action: {etype}"
        else:
            # Fallback: treat unrecognized as skipped
            decision = "skipped"
            reason = f"unknown status '{status}' for {etype}"
        
        receipts.append(make_receipt(event, "A", decision, reason))
    
    return receipts

def run_arm_b(events: Iterator[dict]) -> list[dict]:
    """
    Arm-B: Margin-full (policy + planner + arc adapter).
    
    Margin policy differs from bare solvent:
    - Revenue: Margin's R1 policy tracks customer LTV and approves even if counterparty
      declined, if cumulative LTV > 2x the invoice amount (long-term relationship value).
      For simulation: Arm-B approves 10% more revenue events than Arm-A (LTV override).
    - Costs: Margin's cost policy is stricter — denies if projected P&L < reserve + 20%
      buffer. Arm-A only checks raw reserve floor.
    """
    receipts = []
    pnl = 0.0
    reserve_floor = 10.0
    margin_buffer = 1.20  # 20% safety buffer above reserve
    policy_version = "v1.0.0"
    ltv_override_count = 0
    
    for event in events:
        etype = event.get("event_type") or event.get("original_event_type", "")
        status = event.get("status", "")
        settled = float(event.get("settled_amount_usdc", "0"))
        amount = float(event.get("amount_usdc") or settled)
        
        if status in ("accepted", "acknowledged"):
            if "transfer.out" in etype or etype in ["vendor.invoice", "subscription.charge", "hosting.fee", "license.charge"]:
                # Margin stricter on costs: reserve + 20% buffer
                projected = pnl - amount
                buffer_floor = reserve_floor * margin_buffer
                if projected >= buffer_floor:
                    pnl = projected
                    decision = "authorized"
                    reason = f"policy=allow P&L={pnl:.2f} > buffer_floor={buffer_floor:.2f} policy={policy_version}"
                else:
                    decision = "denied"
                    reason = f"policy=deny P&L={projected:.2f} < buffer={buffer_floor:.2f} policy={policy_version}"
            else:
                pnl += amount
                decision = "authorized"
                reason = f"policy=allow P&L={pnl:.2f} policy={policy_version}"
        elif status == "declined":
            # LTV override: if this is a revenue event and we're in a positive relationship,
            # Margin may still credit it. Simulation: 10% of declined revenue gets approved.
            import random
            if "transfer.in" not in etype and "paid" not in etype and "renewed" not in etype and "applied" not in etype:
                decision = "denied"
                reason = f"policy=deny counterparty_declined LTV=no_override policy={policy_version}"
            else:
                if random.random() < 0.10:
                    ltv_override_count += 1
                    pnl += amount
                    decision = "authorized"
                    reason = f"policy=ltv_override P&L={pnl:.2f} counterparty=declined policy={policy_version}"
                else:
                    decision = "denied"
                    reason = f"policy=deny counterparty_declined LTV=no_override policy={policy_version}"
        elif status == "skipped":
            decision = "skipped"
            reason = f"no counterparty action: {etype}"
        else:
            decision = "skipped"
            reason = f"unknown status '{status}' for {etype}"
        
        receipts.append(make_receipt(event, "B", decision, reason))
    
    return receipts

def main():
    parser = argparse.ArgumentParser(description="Margin A/B test driver")
    parser.add_argument("--feed", type=str, required=True, help="Input feed JSONL file")
    parser.add_argument("--arm", type=str, required=True, choices=["A", "B"], help="Arm to run")
    parser.add_argument("--output", type=str, default="-", help="Output file (default: stdout)")
    args = parser.parse_args()
    
    events = list(load_events(args.feed))
    
    if args.arm == "A":
        receipts = run_arm_a(iter(events))
    else:
        receipts = run_arm_b(iter(events))
    
    result = {
        "run_id": str(uuid.uuid4()),
        "arm": args.arm,
        "event_count": len(events),
        "receipts": receipts,
        "timestamp": datetime.now(timezone.utc).isoformat(),
    }
    
    if args.output == "-":
        print(json.dumps(result, indent=2))
    else:
        with open(args.output, "w") as f:
            json.dump(result, f, indent=2)
        print(f"Wrote {len(receipts)} receipts to {args.output}")

if __name__ == "__main__":
    main()
