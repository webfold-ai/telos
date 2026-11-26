#!/usr/bin/env python3
"""
Feed generator for Margin A/B test harness.
Generates synthetic but realistic feed events (revenue/cost/transfer) for Arm-A vs Arm-B runs.

Usage:
  python3 feedgen.py --count 10 --arm A --output /tmp/feed.jsonl
"""
import argparse
import json
import random
import uuid
from datetime import datetime, timezone
from typing import Iterator

# Realistic event types from the ledger schema
REVENUE_TYPES = ["invoice.paid", "subscription.renewed", "refund.reversed", "credit.applied"]
COST_TYPES = ["vendor.invoice", "subscription.charge", "hosting.fee", "license.charge", "transfer.out"]
TRANSFER_TYPES = ["transfer.in", "transfer.out", "reserve.topup"]

# Realistic TWN/PTYKTOS vendor names
VENDORS = ["Cloudflare", "AWS", "GitHub", "Linear", "Notion", "Figma", "Vercel", "Supabase", "OpenAI", "Stripe"]
CUSTOMERS = ["Client Alpha", "Client Beta", "Client Gamma", "Internal/Operations", "Internal/Development"]

# Amount ranges in USDC (6 decimal places internally, decimal string externally)
REVENUE_RANGE = (50.0, 5000.0)
COST_RANGE = (5.0, 500.0)

def generate_event(event_type: str, arm: str, deterministic: bool = False) -> dict:
    """Generate a single feed event."""
    rng = random.Random(event_type) if deterministic else random.Random()
    
    if event_type == "revenue":
        amount = round(rng.uniform(*REVENUE_RANGE), 2)
        return {
            "event_id": str(uuid.uuid4()),
            "event_type": rng.choice(REVENUE_TYPES),
            "counterparty": rng.choice(CUSTOMERS),
            "amount_usdc": str(amount),
            "currency": "USDC",
            "timestamp": datetime.now(timezone.utc).isoformat(),
            "arm": arm,
            "metadata": {
                "source": "stripe" if rng.random() > 0.3 else "wire",
                "description": f"Payment from {rng.choice(CUSTOMERS)}"
            }
        }
    elif event_type == "cost":
        amount = round(rng.uniform(*COST_RANGE), 2)
        return {
            "event_id": str(uuid.uuid4()),
            "event_type": rng.choice(COST_TYPES),
            "counterparty": rng.choice(VENDORS),
            "amount_usdc": str(amount),
            "currency": "USDC",
            "timestamp": datetime.now(timezone.utc).isoformat(),
            "arm": arm,
            "metadata": {
                "source": "meteroid" if rng.random() > 0.5 else "manual",
                "description": f"Invoice from {rng.choice(VENDORS)}"
            }
        }
    elif event_type == "transfer_in":
        amount = round(rng.uniform(10.0, 200.0), 2)
        return {
            "event_id": str(uuid.uuid4()),
            "event_type": "transfer.in",
            "counterparty": "circle/faucet",
            "amount_usdc": str(amount),
            "currency": "USDC",
            "timestamp": datetime.now(timezone.utc).isoformat(),
            "arm": arm,
            "metadata": {"source": "circle_faucet", "description": "Testnet faucet topup"}
        }
    else:  # transfer_out
        amount = round(rng.uniform(1.0, 50.0), 2)
        return {
            "event_id": str(uuid.uuid4()),
            "event_type": "transfer.out",
            "counterparty": rng.choice(VENDORS),
            "amount_usdc": str(amount),
            "currency": "USDC",
            "timestamp": datetime.now(timezone.utc).isoformat(),
            "arm": arm,
            "metadata": {"source": "circle_wallet", "description": f"Wallet transfer to {rng.choice(VENDORS)}"}
        }

def generate_feed(count: int, arm: str, mix: dict = None) -> Iterator[dict]:
    """
    Generate a mixed feed of events.
    Default mix: 30% revenue, 50% cost, 10% transfer_in, 10% transfer_out
    """
    mix = mix or {"revenue": 0.3, "cost": 0.5, "transfer_in": 0.1, "transfer_out": 0.1}
    
    for i in range(count):
        r = random.random()
        cumulative = 0.0
        chosen = "cost"
        for k, v in mix.items():
            cumulative += v
            if r <= cumulative:
                chosen = k
                break
        yield generate_event(chosen, arm)

def main():
    parser = argparse.ArgumentParser(description="Margin A/B feed generator")
    parser.add_argument("--count", type=int, default=20, help="Number of events to generate")
    parser.add_argument("--arm", type=str, default="A", choices=["A", "B"], help="Arm label")
    parser.add_argument("--output", type=str, default="-", help="Output file (default: stdout)")
    parser.add_argument("--seed", type=int, default=42, help="Random seed for deterministic output")
    args = parser.parse_args()
    
    random.seed(args.seed)
    
    events = list(generate_feed(args.count, args.arm))
    
    if args.output == "-":
        for e in events:
            print(json.dumps(e))
    else:
        with open(args.output, "w") as f:
            for e in events:
                f.write(json.dumps(e) + "\n")
        print(f"Wrote {len(events)} events to {args.output}")

if __name__ == "__main__":
    main()
