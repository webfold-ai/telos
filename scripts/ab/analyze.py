#!/usr/bin/env python3
"""
Statistical analyzer for Margin A/B test results.
Compares Arm-A (bare solvent) vs Arm-B (Margin-full) outcomes and produces
a structured delta report with significance testing.

Usage:
  python3 analyze.py --arm-a /tmp/run_A.json --arm-b /tmp/run_B.json --output /tmp/report.json
"""
import argparse
import json
import math
import sys
from datetime import datetime
from typing import Iterator

def load_run(path: str) -> dict:
    with open(path) as f:
        return json.load(f)

def chi_square_test(a_auth: int, b_auth: int, a_denied: int, b_denied: int) -> dict:
    """
    Simple 2x2 chi-square test for independence of arm and authorization outcome.
    Returns dict with chi2 statistic and p-value (approximation).
    """
    n = a_auth + b_auth + a_denied + b_denied
    if n == 0:
        return {"chi2": 0.0, "p_value": 1.0, "significant": False, "n": 0}
    
    # Row/column totals
    total_a = a_auth + a_denied
    total_b = b_auth + b_denied
    total_auth = a_auth + b_auth
    total_denied = a_denied + b_denied
    
    # Expected frequencies under null hypothesis
    e_aa = (total_a * total_auth) / n
    e_ab = (total_a * total_denied) / n
    e_ba = (total_b * total_auth) / n
    e_bb = (total_b * total_denied) / n
    
    # Chi-square statistic (Yates continuity correction)
    chi2 = 0.0
    for obs, exp in [(a_auth, e_aa), (a_denied, e_ab), (b_auth, e_ba), (b_denied, e_bb)]:
        if exp > 0:
            chi2 += (abs(obs - exp) - 0.5) ** 2 / exp
    
    # Approximate p-value using chi-square CDF with 1 degree of freedom
    # Using simple approximation: p = exp(-chi2/2) for chi2 > 0
    # More accurate: p = 1 - 0.5 * erfc((chi2-1)/sqrt(2))
    p_value = math.exp(-chi2 / 2) if chi2 > 0 else 1.0
    
    return {
        "chi2": round(chi2, 4),
        "p_value": round(p_value, 6),
        "significant": p_value < 0.05 and n >= 30,
        "n": n,
        "degrees_of_freedom": 1,
    }

def is_revenue_event(event: dict, receipt: dict) -> bool:
    """Revenue events: counterparty accepted + settled positive amount."""
    etype = event.get("original_event_type", event.get("event_type", ""))
    status = receipt.get("status", event.get("status", ""))
    settled = float(receipt.get("settled_amount_usdc", event.get("settled_amount_usdc", "0")))
    return (
        status in ("accepted", "acknowledged")
        and settled > 0
        and (
            "transfer.in" in etype
            or "paid" in etype
            or "renewed" in etype
            or "applied" in etype
            or etype == "invoice.paid"
        )
    )


def is_cost_event(event: dict, receipt: dict) -> bool:
    """Cost events: vendor invoice/charge/transfer.out acknowledged."""
    etype = event.get("original_event_type", event.get("event_type", ""))
    status = receipt.get("status", event.get("status", ""))
    return (
        status in ("accepted", "acknowledged")
        and (
            "transfer.out" in etype
            or "invoice" in etype
            or "charge" in etype
            or "fee" in etype
            or "license" in etype
            or "hosting" in etype
            or "subscription" in etype
        )
    )


def pnl_delta(receipts: list[dict]) -> float:
    """
    Calculate net P&L from authorized receipts.
    Revenue events CREDIT the account; cost events DEBIT it.
    Mirrors reconcile.py::pnl_for_arm — both must produce identical results.
    """
    pnl = 0.0
    for r in receipts:
        if r.get("decision") != "authorized":
            continue
        event = r.get("event", {})
        settled = float(r.get("settled_amount_usdc", event.get("settled_amount_usdc", "0")))

        if is_revenue_event(event, r):
            pnl += settled
        elif is_cost_event(event, r):
            pnl -= settled
        # else: skipped, declined, unrecognized type — no P&L impact
    return round(pnl, 2)

def analyze(arm_a: dict, arm_b: dict) -> dict:
    a_receipts = arm_a.get("receipts", [])
    b_receipts = arm_b.get("receipts", [])
    
    a_auth = [r for r in a_receipts if r.get("decision") == "authorized"]
    a_den = [r for r in a_receipts if r.get("decision") == "denied"]
    b_auth = [r for r in b_receipts if r.get("decision") == "authorized"]
    b_den = [r for r in b_receipts if r.get("decision") == "denied"]
    
    a_auth_count = len(a_auth)
    b_auth_count = len(b_auth)
    a_den_count = len(a_den)
    b_den_count = len(b_den)
    total = len(a_receipts)
    
    # Concordance matrix
    event_ids = set(r["event_id"] for r in a_receipts) | set(r["event_id"] for r in b_receipts)
    auth_both = sum(1 for eid in event_ids
                    if any(r["event_id"] == eid and r["decision"] == "authorized" for r in a_receipts)
                    and any(r["event_id"] == eid and r["decision"] == "authorized" for r in b_receipts))
    auth_a_only = sum(1 for eid in event_ids
                      if any(r["event_id"] == eid and r["decision"] == "authorized" for r in a_receipts)
                      and not any(r["event_id"] == eid and r["decision"] == "authorized" for r in b_receipts))
    auth_b_only = sum(1 for eid in event_ids
                      if not any(r["event_id"] == eid and r["decision"] == "authorized" for r in a_receipts)
                      and any(r["event_id"] == eid and r["decision"] == "authorized" for r in b_receipts))
    denied_both = sum(1 for eid in event_ids
                      if any(r["event_id"] == eid and r["decision"] == "denied" for r in a_receipts)
                      and any(r["event_id"] == eid and r["decision"] == "denied" for r in b_receipts))
    
    # P&L
    a_pnl = pnl_delta(a_receipts)
    b_pnl = pnl_delta(b_receipts)
    pnl_delta_val = round(b_pnl - a_pnl, 4)
    
    # Statistical test
    stats = chi_square_test(a_auth_count, b_auth_count, a_den_count, b_den_count)
    
    # Value add
    value_add_pct = round((b_auth_count - a_auth_count) / a_auth_count * 100, 2) if a_auth_count > 0 else 0.0
    
    # Denied events where B was more permissive
    b_more_permissive = []
    for eid in event_ids:
        a_denied = any(r["event_id"] == eid and r["decision"] == "denied" for r in a_receipts)
        b_authorized = any(r["event_id"] == eid and r["decision"] == "authorized" for r in b_receipts)
        if a_denied and b_authorized:
            b_more_permissive.append(eid)
    
    return {
        "report_id": f"ab-analysis-{datetime.utcnow().strftime('%Y%m%d%H%M%S')}",
        "arm_a_run_id": arm_a.get("run_id"),
        "arm_b_run_id": arm_b.get("run_id"),
        "total_events": total,
        "authorization_counts": {
            "arm_a_authorized": a_auth_count,
            "arm_b_authorized": b_auth_count,
            "arm_a_denied": a_den_count,
            "arm_b_denied": b_den_count,
        },
        "authorization_rates": {
            "arm_a": round(a_auth_count / total * 100, 2) if total > 0 else 0.0,
            "arm_b": round(b_auth_count / total * 100, 2) if total > 0 else 0.0,
        },
        "concordance": {
            "authorized_both": auth_both,
            "authorized_arm_a_only": auth_a_only,
            "authorized_arm_b_only": auth_b_only,
            "denied_both": denied_both,
        },
        "pnl": {
            "arm_a_pnl_usdc": a_pnl,
            "arm_b_pnl_usdc": b_pnl,
            "delta_usdc": pnl_delta_val,
            "arm_b_advantage": pnl_delta_val > 0,
        },
        "margin_value_add": {
            "additional_authorizations": b_auth_count - a_auth_count,
            "value_add_pct": value_add_pct,
            "description": f"Margin authorized {b_auth_count} vs Solvent {a_auth_count}: {value_add_pct}% more authorizations",
        },
        "b_more_permissive_events": b_more_permissive,
        "statistical_test": stats,
        "recommendation": "adopt_margin" if stats["significant"] and b_auth_count > a_auth_count
                          else "require_more_data" if not stats["significant"]
                          else "margin_not_significant",
        "generated_at": datetime.utcnow().isoformat() + "Z",
    }

def main():
    parser = argparse.ArgumentParser(description="Margin A/B statistical analyzer")
    parser.add_argument("--arm-a", type=str, required=True, help="Arm-A run JSON file")
    parser.add_argument("--arm-b", type=str, required=True, help="Arm-B run JSON file")
    parser.add_argument("--output", type=str, default="-", help="Output file (default: stdout)")
    args = parser.parse_args()
    
    arm_a = load_run(args.arm_a)
    arm_b = load_run(args.arm_b)
    
    report = analyze(arm_a, arm_b)
    
    if args.output == "-":
        print(json.dumps(report, indent=2))
    else:
        with open(args.output, "w") as f:
            json.dump(report, f, indent=2)
        print(f"Wrote analysis report to {args.output}")

if __name__ == "__main__":
    main()
