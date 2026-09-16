#!/usr/bin/env python3
"""
Reconciliation script for Margin A/B test.
Compares Arm-A vs Arm-B receipts and produces a delta report.

Usage:
  python3 reconcile.py --arm-a /tmp/run_A.jsonl --arm-b /tmp/run_B.jsonl --output /tmp/report.json
"""
import argparse
import json
from datetime import datetime
from typing import Iterator

def load_run(path: str) -> dict:
    with open(path) as f:
        return json.load(f)

def reconcile(arm_a: dict, arm_b: dict) -> dict:
    a_receipts = {r["event_id"]: r for r in arm_a["receipts"]}
    b_receipts = {r["event_id"]: r for r in arm_b["receipts"]}
    
    all_events = set(a_receipts.keys()) | set(b_receipts.keys())
    
    events_authorized_both = []
    events_authorized_arm_a_only = []
    events_authorized_arm_b_only = []
    events_denied_both = []
    events_denied_arm_a_only = []
    events_denied_arm_b_only = []
    
    for eid in sorted(all_events):
        a = a_receipts.get(eid)
        b = b_receipts.get(eid)
        
        a_dec = a["decision"] if a else "missing"
        b_dec = b["decision"] if b else "missing"
        
        if a_dec == "authorized" and b_dec == "authorized":
            events_authorized_both.append(eid)
        elif a_dec == "authorized" and b_dec != "authorized":
            events_authorized_arm_a_only.append(eid)
        elif a_dec != "authorized" and b_dec == "authorized":
            events_authorized_arm_b_only.append(eid)
        elif a_dec == "denied" and b_dec == "denied":
            events_denied_both.append(eid)
        elif a_dec == "denied" and b_dec != "denied":
            events_denied_arm_a_only.append(eid)
        elif a_dec != "denied" and b_dec == "denied":
            events_denied_arm_b_only.append(eid)
    
    # Calculate P&L deltas.
    # After counterparty_sim.py the feed events have settled_amount_usdc (not amount_usdc).
    # driver.py copies this to receipt.settled_amount_usdc AND event.settled_amount_usdc.
    # Use the receipt-level field so P&L is never 0 due to missing amount_usdc.
    def pnl_for_arm(receipts: dict) -> float:
        total = 0.0
        for r in receipts.values():
            if r["decision"] != "authorized":
                continue
            # Use receipt-level settled_amount_usdc (set by driver.py from counterparty response)
            amount = float(r.get("settled_amount_usdc") or r["event"].get("settled_amount_usdc", "0"))
            etype = r["event"].get("original_event_type", "")
            if "transfer.in" in etype or "paid" in etype or "renewed" in etype or "applied" in etype:
                total += amount
            elif "transfer.out" in etype or "invoice" in etype or "charge" in etype or "fee" in etype or "license" in etype:
                total -= amount
        return total

    a_pnl = pnl_for_arm(a_receipts)
    b_pnl = pnl_for_arm(b_receipts)
    
    return {
        "report_id": f"reconcile-{datetime.utcnow().strftime('%Y%m%d%H%M%S')}",
        "arm_a": arm_a["run_id"],
        "arm_b": arm_b["run_id"],
        "arm_a_event_count": arm_a["event_count"],
        "arm_b_event_count": arm_b["event_count"],
        "arm_a_authorized_count": sum(1 for r in arm_a["receipts"] if r["decision"] == "authorized"),
        "arm_b_authorized_count": sum(1 for r in arm_b["receipts"] if r["decision"] == "authorized"),
        "arm_a_denied_count": sum(1 for r in arm_a["receipts"] if r["decision"] == "denied"),
        "arm_b_denied_count": sum(1 for r in arm_b["receipts"] if r["decision"] == "denied"),
        "concordance": {
            "authorized_both": len(events_authorized_both),
            "authorized_arm_a_only": len(events_authorized_arm_a_only),
            "authorized_arm_b_only": len(events_authorized_arm_b_only),
            "denied_both": len(events_denied_both),
            "denied_arm_a_only": len(events_denied_arm_a_only),
            "denied_arm_b_only": len(events_denied_arm_b_only),
        },
        "pnl_delta": {
            "arm_a_pnl": round(a_pnl, 2),
            "arm_b_pnl": round(b_pnl, 2),
            "delta": round(b_pnl - a_pnl, 2),
        },
        "divergence_events": {
            "arm_a_advantage": events_authorized_arm_a_only,
            "arm_b_advantage": events_authorized_arm_b_only,
        },
    }

def main():
    parser = argparse.ArgumentParser(description="Margin A/B reconciliation")
    parser.add_argument("--arm-a", type=str, required=True, help="Arm-A run JSON")
    parser.add_argument("--arm-b", type=str, required=True, help="Arm-B run JSON")
    parser.add_argument("--output", type=str, default="-", help="Output file")
    args = parser.parse_args()
    
    arm_a = load_run(args.arm_a)
    arm_b = load_run(args.arm_b)
    
    report = reconcile(arm_a, arm_b)
    
    if args.output == "-":
        print(json.dumps(report, indent=2))
    else:
        with open(args.output, "w") as f:
            json.dump(report, f, indent=2)
        print(f"Wrote report to {args.output}")

if __name__ == "__main__":
    main()
