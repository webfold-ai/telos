#!/usr/bin/env python3
"""
Counterparty simulator for Margin A/B test.
Simulates how a real counterparty (customer or vendor) would respond to Margin's
authorization decisions.

Usage:
  python3 counterparty_sim.py --feed /tmp/feed.jsonl --output /tmp/counterparty.jsonl
  python3 counterparty_sim.py --feed /tmp/feed.jsonl --output /tmp/counterparty.jsonl --seed 42
"""
import argparse
import json
import random
import uuid
import sys
from datetime import datetime, timezone

# Revenue events: simulated acceptance/decline by customers
# Realistically, ~80% of invoices get paid within terms
REVENUE_ACCEPT_RATE = 0.80
# Cost events: vendors almost always acknowledge (they want to get paid)
COST_ACKNOWLEDGE_RATE = 0.99

def simulate_response(event: dict, rng: random.Random) -> dict:
    """Simulate counterparty response to a single event."""
    event_type = event.get("event_type", "")
    amount = float(event.get("amount_usdc", "0"))
    
    if "transfer.in" in event_type or "paid" in event_type or "renewed" in event_type or "applied" in event_type:
        # Revenue event: customer pays (or doesn't)
        if rng.random() < REVENUE_ACCEPT_RATE:
            status = "accepted"
            settled_amount = str(amount)
            settled_at = datetime.now(timezone.utc).isoformat()
        else:
            status = "declined"
            settled_amount = "0"
            settled_at = None
    elif "transfer.out" in event_type or "invoice" in event_type or "charge" in event_type:
        # Cost event: vendor acknowledges the charge
        if rng.random() < COST_ACKNOWLEDGE_RATE:
            status = "acknowledged"
            settled_amount = str(amount)
            settled_at = datetime.now(timezone.utc).isoformat()
        else:
            status = "disputed"
            settled_amount = "0"
            settled_at = None
    else:
        status = "skipped"
        settled_amount = "0"
        settled_at = None
    
    return {
        "response_id": str(uuid.uuid4()),
        "event_id": event.get("event_id"),
        "status": status,
        "settled_amount_usdc": settled_amount,
        "settled_at": settled_at,
        "counterparty": event.get("counterparty"),
        "original_event_type": event_type,
        "simulated_at": datetime.now(timezone.utc).isoformat(),
    }

def load_events(path: str):
    """Load events from JSONL file or stdin."""
    if path == "-":
        for line in sys.stdin:
            yield json.loads(line.strip())
    else:
        with open(path) as f:
            for line in f:
                yield json.loads(line.strip())

def main():
    parser = argparse.ArgumentParser(description="Counterparty simulator for Margin A/B")
    parser.add_argument("--feed", type=str, required=True, help="Input feed JSONL file")
    parser.add_argument("--output", type=str, default="-", help="Output file (default: stdout)")
    parser.add_argument("--seed", type=int, default=None, help="Random seed for deterministic replay")
    args = parser.parse_args()
    
    rng = random.Random(args.seed)
    
    responses = []
    for event in load_events(args.feed):
        resp = simulate_response(event, rng)
        responses.append(resp)
        if args.output == "-":
            print(json.dumps(resp))
    
    if args.output != "-":
        with open(args.output, "w") as f:
            for resp in responses:
                f.write(json.dumps(resp) + "\n")
        print(f"Wrote {len(responses)} responses to {args.output}", file=sys.stderr)

if __name__ == "__main__":
    main()
