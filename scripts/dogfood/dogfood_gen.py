#!/usr/bin/env python3
"""
Dogfood feed generator — creates SolventAgent-format events from real TWN operational data.

Generates a realistic sequence of JobNew, JobPaymentReceived, JobFulfilled events
representing a TWN operations day, using Operately API when available (--live flag)
or hardcoded realistic mock data otherwise.

Usage:
  python3 dogfood_gen.py --output /tmp/dogfood_feed.jsonl
  python3 dogfood_gen.py --live --output /tmp/dogfood_feed.jsonl
  python3 dogfood_gen.py --mock --days 3 --output /tmp/dogfood_feed.jsonl
"""
import argparse
import json
import os
import sys
import uuid
from datetime import datetime, timezone
from pathlib import Path

OPERATELY_TOKEN = os.environ.get("KLEIS_MARGIN_OPERATELY_TOKEN", "")
OPERATELY_BASE = "https://projects.tas.twn.network/api/v1"


def load_operately_projects() -> list[dict]:
    """Fetch active projects from Operately."""
    import urllib.request
    req = urllib.request.Request(
        f"{OPERATELY_BASE}/projects",
        headers={"Authorization": f"Bearer {OPERATELY_TOKEN}", "Content-Type": "application/json"},
    )
    with urllib.request.urlopen(req, timeout=10) as resp:
        return json.loads(resp.read())


def make_job_new(job_id: str, customer: str, budget_cents: int, cogs_cents: int, vendor_id: str) -> dict:
    return {
        "type": "job_new",
        "job_id": job_id,
        "customer_budget_cents": budget_cents,
        "estimated_cogs_cents": cogs_cents,
        "vendor_id": vendor_id,
        "customer": customer,
        "timestamp": datetime.now(timezone.utc).isoformat(),
    }


def make_payment(job_id: str, payment_ref: str) -> dict:
    return {
        "type": "job_payment_received",
        "job_id": job_id,
        "payment_reference": payment_ref,
        "timestamp": datetime.now(timezone.utc).isoformat(),
    }


def make_fulfilled(job_id: str, actual_cogs_cents: int, vendor_id: str) -> dict:
    return {
        "type": "job_fulfilled",
        "job_id": job_id,
        "actual_cogs_cents": actual_cogs_cents,
        "vendor_id": vendor_id,
        "timestamp": datetime.now(timezone.utc).isoformat(),
    }


MOCK_TENANT_ID = "twn-dogfood-001"

# Realistic TWN operations day — 3 jobs across the day
MOCK_JOBS = [
    {
        "job_id": "job-df-001",
        "customer": "Beneiv",
        "budget_cents": 1300,   # $13.00
        "cogs_cents": 1105,     # $11.05 estimated
        "vendor_id": "vendor_research_alpha",
        "cycle_offset": 1,
    },
    {
        "job_id": "job-df-002",
        "customer": "LumenVault",
        "budget_cents": 3400,   # $34.00
        "cogs_cents": 2800,     # $28.00 estimated
        "vendor_id": "vendor_infra_beta",
        "cycle_offset": 4,
    },
    {
        "job_id": "job-df-003",
        "customer": "PlyBot",
        "budget_cents": 850,    # $8.50
        "cogs_cents": 620,     # $6.20 estimated
        "vendor_id": "vendor_research_alpha",
        "cycle_offset": 9,
    },
]

# Payment received 2 cycles after job_new
# Fulfillment received 3 cycles after payment
# (simulates realistic job lifecycle)


def generate_mock_feed(days: int = 1) -> list[dict]:
    events = []
    for day in range(days):
        for job in MOCK_JOBS:
            base_cycle = (day * 14) + job["cycle_offset"]
            events.append({
                "cycle": base_cycle,
                "event": make_job_new(
                    job["job_id"], job["customer"],
                    job["budget_cents"], job["cogs_cents"], job["vendor_id"],
                ),
            })
            # Payment 2 cycles later
            events.append({
                "cycle": base_cycle + 2,
                "event": make_payment(job["job_id"], f"tx-{job['job_id']}-paid"),
            })
            # Fulfillment 3 cycles after payment
            actual_cogs = int(job["cogs_cents"] * 1.05)  # slight overrun
            events.append({
                "cycle": base_cycle + 5,
                "event": make_fulfilled(job["job_id"], actual_cogs, job["vendor_id"]),
            })
    events.sort(key=lambda x: x["cycle"])
    return events


def generate_live_feed() -> list[dict]:
    """Pull real projects from Operately and generate matching job events."""
    projects = load_operately_projects()
    events = []
    cycle = 1
    for p in projects[:5]:  # cap at 5 projects per run
        name = p.get("name", "unknown")
        # Use project id as job_id proxy
        job_id = f"job-live-{p.get('id', uuid.uuid4().hex[:8])}"
        # Budget from name length * $0.10 hack — no real billing data in Operately
        budget_cents = max(500, len(name) * 10)
        events.append({
            "cycle": cycle,
            "event": make_job_new(job_id, name, budget_cents, int(budget_cents * 0.85), "vendor_twn_ops"),
        })
        events.append({
            "cycle": cycle + 2,
            "event": make_payment(job_id, f"tx-live-{job_id}"),
        })
        events.append({
            "cycle": cycle + 5,
            "event": make_fulfilled(job_id, int(budget_cents * 0.90), "vendor_twn_ops"),
        })
        cycle += 6
    events.sort(key=lambda x: x["cycle"])
    return events


def main():
    parser = argparse.ArgumentParser(description="Dogfood feed generator for SolventAgent")
    parser.add_argument("--output", default="/tmp/dogfood_feed.jsonl", help="Output JSONL path")
    parser.add_argument("--days", type=int, default=1, help="Days of mock events to generate")
    parser.add_argument("--mock", action="store_true", help="Use mock data (default if --live not set)")
    parser.add_argument("--live", action="store_true", help="Pull real data from Operately")
    args = parser.parse_args()

    if args.live:
        try:
            events = generate_live_feed()
            print(f"Loaded {len(events)} events from Operately", file=sys.stderr)
        except Exception as e:
            print(f"Operately unavailable ({e}), falling back to mock", file=sys.stderr)
            events = generate_mock_feed(args.days)
    else:
        events = generate_mock_feed(args.days)

    Path(args.output).parent.mkdir(parents=True, exist_ok=True)
    with open(args.output, "w") as f:
        for ev in events:
            f.write(json.dumps(ev) + "\n")

    print(f"Wrote {len(events)} events to {args.output}", file=sys.stderr)
    # Print summary to stdout for pipeline
    print(f"Cycles: {events[0]['cycle']}–{events[-1]['cycle']}", file=sys.stderr)
    by_type = {}
    for ev in events:
        t = ev["event"]["type"]
        by_type[t] = by_type.get(t, 0) + 1
    print(f"By type: {by_type}", file=sys.stderr)


if __name__ == "__main__":
    main()
