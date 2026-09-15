#!/usr/bin/env python3
"""
dogfood_gen.py — generate synthetic TWN operational events.

Writes FeedEvent JSONL to /tmp/dogfood_feed.jsonl.

Schema (from solvent/src/agent.rs):
  JobNew       → {type, job_id, customer_budget_cents, estimated_cogs_cents, vendor_id}
  JobPaymentReceived → {type, job_id, payment_reference}
  JobFulfilled → {type, job_id, actual_cogs_cents, vendor_id}

Usage:
  python3 dogfood_gen.py [--mock] [--seed UUID] [--output PATH] [--count N]
  --mock       : skip Operately API, use built-in mock data only
  --count N    : generate N events (default 20–30, i.e. 25)
  --seed UUID  : UUID seed for deterministic job IDs
  --output PATH: output file (default /tmp/dogfood_feed.jsonl)
"""

import argparse
import json
import os
import random
import sys
import uuid
from datetime import datetime
from urllib.request import urlopen, Request
from urllib.error import HTTPError

# ---------------------------------------------------------------------------
# Operately API client (mirrors ~/bin/operately.py approach)
# ---------------------------------------------------------------------------

ENV_PATH = os.path.expanduser("~/.hermes/.env")
CATALOG_PATH = os.path.expanduser(
    "~/projects/references/operately/cli/src/generated/api-catalog.json"
)


def load_env():
    env = {}
    if os.path.exists(ENV_PATH):
        for line in open(ENV_PATH):
            if line.startswith("OPERATELY_") and "=" in line:
                k, v = line.split("=", 1)
                env[k.strip()] = v.strip()
    missing = [k for k in ("OPERATELY_URL", "OPERATELY_API_TOKEN") if k not in env]
    if missing:
        return None, None
    return env["OPERATELY_URL"].rstrip("/"), env["OPERATELY_API_TOKEN"]


def api_get(base, token, path):
    """GET a path; returns parsed JSON or None on error."""
    url = base + path
    req = Request(url, headers={"Authorization": f"Bearer {token}"}, method="GET")
    try:
        with urlopen(req, timeout=15) as r:
            body = r.read().decode()
            return json.loads(body) if body else {}
    except HTTPError as e:
        return None
    except Exception:
        return None


def fetch_operately_data(base, token):
    """
    Pull real seed data from Operately API.
    Returns (projects_list, people_list) or (None, None) on any failure.
    """
    if not base or not token:
        return None, None

    projects = api_get(base, token, "/api/external/v1/projects/list")
    people = api_get(base, token, "/api/external/v1/people/list")

    # Normalise to list
    def to_list(data):
        if not data:
            return []
        if isinstance(data, dict):
            return data.get("projects") or data.get("items") or data.get("list") or []
        if isinstance(data, list):
            return data
        return []

    return to_list(projects), to_list(people)


# ---------------------------------------------------------------------------
# Mock data (realistic TWN ops)
# ---------------------------------------------------------------------------

MOCK_VENDORS = [
    "vendor_clipdrop",
    "vendor_remove_bg",
    "vendor_replicate",
    "vendor_openai",
    "vendor_runway",
    "vendor_descript",
    "vendor_heygen",
    "vendor_pexels",
    "vendor_shutterstock",
    "vendor_adobe_firefly",
    "vendor_stable_diffusion",
    "vendor_midjourney",
    "vendor_leonardo_ai",
    "vendor_gemini_vision",
    "vendor_anthropic_vision",
]

MOCK_CUSTOMER_COMPANIES = [
    "Apex Analytics",
    "Brightline Creative",
    "Cascade Digital",
    "DeltaForce Media",
    "EchoReach Agency",
    "FluxStudio",
    "Gridline Productions",
    "HarborView Partners",
    "Ironclad Ventures",
    "Jetstream Co",
    "Keystone Brands",
    "Lighthouse Campaigns",
    "Mosaic Labs",
    "Nexus Group",
    "Orbital Studios",
    "Parallax Media",
    "Quorum Consulting",
    "Redwood Strategies",
    "Stratum AI",
    "Titanium Works",
]

MOCK_PAYMENT_REFS = [
    "STRIPE-{rand}",
    "PAYPAL-{rand}",
    "WIRE-{rand}",
    "ACH-{rand}",
]


def rand_payment_ref():
    return random.choice(MOCK_PAYMENT_REFS).format(rand=random.randint(100000, 999999))


# ---------------------------------------------------------------------------
# Event generation
# ---------------------------------------------------------------------------

def generate_realistic_day(base_time, n_events, vendor_pool, _customer_pool=None):
    """
    Produce a list of FeedEvent dicts for a realistic TWN ops day.

    The solvent agent requires collect-before-fulfil: payment before fulfillment.
    We build each job's event sub-sequence (new → [payment → fulfilled]) in
    order, then interleave the sub-sequences by job arrival time.
    """
    existing_job_ids = set()
    all_events = []   # flat list of (job_arrival_minute, event_dict)
    open_jobs = []   # (job_id, estimated_cogs_cents)

    # Decide how many jobs to create
    n_jobs = max(3, round(n_events / 2.5))

    for i in range(n_jobs):
        job_id = uuid.uuid4()
        while str(job_id) in existing_job_ids:
            job_id = uuid.uuid4()
        existing_job_ids.add(str(job_id))

        budget = random.randint(50_00, 50_000_00)   # $50 – $50,000 in cents
        margin_pct = random.choice([0.15, 0.20, 0.25, 0.30, 0.35, 0.40, 0.50])
        cogs = max(int(budget * (1 - margin_pct)), 10_00)

        arrival_minute = i * 18  # stagger arrivals

        job_new = {
            "type": "job_new",
            "job_id": str(job_id),
            "customer_budget_cents": budget,
            "estimated_cogs_cents": cogs,
            "vendor_id": random.choice(vendor_pool),
        }
        all_events.append((arrival_minute, job_new))
        open_jobs.append((str(job_id), cogs))

    # Payment received for ~82% of jobs; fulfillment for ~90% of paid jobs
    for job_id, est_cogs in open_jobs:
        if random.random() < 0.82:
            payment_minute = arrival_minute + random.randint(2, 30)
            payment = {
                "type": "job_payment_received",
                "job_id": job_id,
                "payment_reference": rand_payment_ref(),
            }
            all_events.append((payment_minute, payment))

            if random.random() < 0.90:
                fulfill_minute = payment_minute + random.randint(3, 20)
                drift = random.uniform(0.80, 1.20)
                actual = int(est_cogs * drift)
                fulfilled = {
                    "type": "job_fulfilled",
                    "job_id": job_id,
                    "actual_cogs_cents": actual,
                    "vendor_id": random.choice(vendor_pool),
                }
                all_events.append((fulfill_minute, fulfilled))

    # Sort by (arrival_minute, type_order) to get true arrival order
    TYPE_ORDER = {"job_new": 0, "job_payment_received": 1, "job_fulfilled": 2}
    all_events.sort(key=lambda x: (x[0], TYPE_ORDER[x[1]["type"]]))

    return [ev for _, ev in all_events]


# ---------------------------------------------------------------------------
# Serialise
# ---------------------------------------------------------------------------

def write_jsonl(events, path):
    with open(path, "w") as fh:
        for ev in events:
            fh.write(json.dumps(ev) + "\n")


# ---------------------------------------------------------------------------
# Main
# ---------------------------------------------------------------------------

def main():
    parser = argparse.ArgumentParser(description="Generate TWN dogfood JSONL feed")
    parser.add_argument("--mock", action="store_true", help="Skip Operately API, use mock data only")
    parser.add_argument("--seed", type=str, default=None, help="Random seed (UUID string or integer)")
    parser.add_argument("--output", type=str, default="/tmp/dogfood_feed.jsonl")
    parser.add_argument("--count", type=int, default=25, help="Approximate event count (default 25)")
    args = parser.parse_args()

    # Seed RNG
    if args.seed:
        try:
            seed = int(args.seed)
        except ValueError:
            seed = int(uuid.UUID(args.seed).int & 0xFFFFFFFF)
        random.seed(seed)
        print(f"[dogfood_gen] Seed: {args.seed} → RNG seeded with {seed}")
    else:
        seed = random.randint(0, 2**31)
        random.seed(seed)
        print(f"[dogfood_gen] Random seed: {seed}")

    # Resolve vendor/customer pools
    if args.mock:
        print("[dogfood_gen] --mock set: skipping Operately API")
        vendors = MOCK_VENDORS
        customers = MOCK_CUSTOMER_COMPANIES
        api_note = "mock"
    else:
        base, token = load_env()
        if base and token:
            print(f"[dogfood_gen] Contacting Operately API at {base}")
            projects, people = fetch_operately_data(base, token)
            if projects or people:
                # Build pools from real data
                vendors = [p.get("id", f"vendor_{i}") for i, p in enumerate(projects)] if projects else MOCK_VENDORS
                customers = [p.get("name", c) for p, c in zip(projects or [], MOCK_CUSTOMER_COMPANIES)] if projects else MOCK_CUSTOMER_COMPANIES
                if projects:
                    print(f"[dogfood_gen] Real projects: {len(projects)}")
                if people:
                    print(f"[dogfood_gen] Real people: {len(people)}")
                api_note = "operately_api"
            else:
                print("[dogfood_gen] Operately returned empty data — falling back to mock")
                vendors = MOCK_VENDORS
                customers = MOCK_CUSTOMER_COMPANIES
                api_note = "mock (api_empty)"
        else:
            print("[dogfood_gen] No Operately credentials — falling back to mock")
            vendors = MOCK_VENDORS
            customers = MOCK_CUSTOMER_COMPANIES
            api_note = "mock (no_creds)"

    # Generate events for a "realistic ops day"
    base_time = datetime(2026, 9, 14, 8, 0, 0)  # a representative Monday morning
    events = generate_realistic_day(base_time, args.count, vendors, customers)

    write_jsonl(events, args.output)

    # Summary
    counts = {}
    for e in events:
        counts[e["type"]] = counts.get(e["type"], 0) + 1

    print(f"[dogfood_gen] Wrote {len(events)} events → {args.output}")
    for k, v in sorted(counts.items()):
        print(f"           {k}: {v}")
    print(f"[dogfood_gen] Source: {api_note}")
    print(f"[dogfood_gen] Seed: {seed}")


if __name__ == "__main__":
    main()
