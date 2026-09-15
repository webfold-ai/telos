#!/usr/bin/env python3
"""
Dogfood runner — processes a JSONL feed through the Arm-A SolventAgent logic,
produces receipts and a ledger snapshot.

Mirrors services/solvent/src/agent.rs deterministically in Python.
Run:
  python3 dogfood_runner.py --feed /tmp/dogfood_feed.jsonl --output /home/hermes/projects/margin/run/dogfood/dogfood_trace.json
"""
import argparse
import json
import sys
import uuid
from dataclasses import dataclass, field
from datetime import datetime, timezone
from decimal import Decimal, ROUND_HALF_UP
from pathlib import Path

# ── constants (must match Rust solvent agent) ──────────────────────────────────
RESERVE_FLOOR_CENTS = 10_00   # $10.00 USDC protected reserve
BOOTSTRAP_CENTS = 50_00      # $50.00 bootstrap capital

# ── event types (mirror FeedEvent in agent.rs) ────────────────────────────────
FEED_EVENT_TYPES = {"job_new", "job_payment_received", "job_fulfilled", "job_fulfilment_failed"}


def cents_to_dec_str(cents: int) -> str:
    """Convert cents to 2dp decimal string (mirrors Rust cents_to_dec_string)."""
    d = Decimal(cents) / Decimal(100)
    return str(d.quantize(Decimal("0.01"), rounding=ROUND_HALF_UP))


@dataclass
class Job:
    job_id: str
    customer: str
    customer_budget_cents: int
    estimated_cogs_cents: int
    vendor_id: str
    stage: str = "new"      # new → awaiting_payment → in_progress → completed / failed
    actual_cogs_cents: int = 0


@dataclass
class LedgerEntry:
    event_id: str
    account: str   # cash | earned | reserved
    debit: int = 0  # cents
    credit: int = 0
    currency: str = "USDC"
    event_type: str = ""


@dataclass
class Receipt:
    receipt_id: str
    event_id: str
    action_id: str
    cycle_id: str
    decision: str   # authorized | denied | skipped
    reason: str
    treasury_before: int
    pnl_delta_cents: int
    forecast_profit_cents: int
    job_stage: str
    canonical_hash: str = ""


class SimpleLedger:
    """Simplified double-entry ledger mirroring margin-ledger."""
    def __init__(self, tenant_id: str):
        self.tenant_id = tenant_id
        self.cash_cents = BOOTSTRAP_CENTS
        self.earned_cents = 0
        self.reserved_cents = RESERVE_FLOOR_CENTS
        self.entries: list[LedgerEntry] = []
        self._next_eid = 0

    def _eid(self) -> str:
        e = f"ev-{self._next_eid:04d}"
        self._next_eid += 1
        return e

    def inject_capital(self, amount_cents: int):
        self.cash_cents += amount_cents
        self.entries.append(LedgerEntry(
            event_id=self._eid(), account="cash", debit=amount_cents,
            event_type="capital_injected"
        ))

    def post_revenue(self, amount_cents: int, source: str):
        self.cash_cents += amount_cents
        self.earned_cents += amount_cents
        self.entries.append(LedgerEntry(
            event_id=self._eid(), account="earned", credit=amount_cents,
            event_type=f"revenue:{source}"
        ))

    def post_cost(self, amount_cents: int, source: str):
        self.cash_cents -= amount_cents
        self.entries.append(LedgerEntry(
            event_id=self._eid(), account="cash", credit=amount_cents,
            event_type=f"cost:{source}"
        ))

    def snapshot(self) -> dict:
        return {
            "tenant_id": self.tenant_id,
            "cash_cents": self.cash_cents,
            "reserved_cents": self.reserved_cents,
            "earned_cents": self.earned_cents,
            "pnl_cents": self.earned_cents - (BOOTSTRAP_CENTS - self.cash_cents),
            "entries": [
                {"event_id": e.event_id, "account": e.account,
                 "debit": e.debit, "credit": e.credit,
                 "currency": e.currency, "event_type": e.event_type}
                for e in self.entries
            ],
        }


class SolventAgentPy:
    """
    Python mirror of services/solvent/src/agent.rs (SolventAgent).
    Deterministic: same input → same output as the Rust version.
    """
    def __init__(self, tenant_id: str = "twn-dogfood-001", bootstrap_cents: int = BOOTSTRAP_CENTS):
        self.tenant_id = tenant_id
        self.ledger = SimpleLedger(tenant_id)
        # Bootstrap capital — booked as capital, never revenue (per SOLVENT §Cash)
        self.ledger.inject_capital(bootstrap_cents)
        self.jobs: dict[str, Job] = {}
        self.pending: list[dict] = []
        self.spend_24h_cents = 0
        self.receipts: list[Receipt] = []
        self._cycle_count = 0

    def enqueue(self, event: dict):
        self.pending.append(event)

    def _margin_gate(self, job: Job) -> tuple[bool, str]:
        """
        Arm-A margin gate: accepts if profit margin > 0.
        margin = budget_cogs >= estimated_cogs  (profit = budget - cogs)
        Also requires treasury_after >= reserve_floor.
        """
        profit_cents = job.customer_budget_cents - job.estimated_cogs_cents
        if profit_cents <= 0:
            return False, f"margin_non_positive: {profit_cents}c"
        treasury_after = self.ledger.cash_cents - self.ledger.reserved_cents
        if treasury_after + profit_cents < RESERVE_FLOOR_CENTS:
            return False, f"reserve_breach: would leave {treasury_after + profit_cents}c < {RESERVE_FLOOR_CENTS}c"
        return True, f"margin_ok:{profit_cents}c"

    def _on_job_new(self, event: dict, cycle_id: str) -> Receipt | None:
        job_id = event["job_id"]
        job = Job(
            job_id=job_id,
            customer=event.get("customer", "unknown"),
            customer_budget_cents=event["customer_budget_cents"],
            estimated_cogs_cents=event["estimated_cogs_cents"],
            vendor_id=event["vendor_id"],
        )
        self.jobs[job_id] = job
        treasury_before = self.ledger.cash_cents
        passed, reason = self._margin_gate(job)
        if passed:
            job.stage = "awaiting_payment"
            forecast_profit = job.customer_budget_cents - job.estimated_cogs_cents
            self.spend_24h_cents += job.estimated_cogs_cents
            decision = "authorized"
        else:
            decision = "denied"
            forecast_profit = 0
        receipt = Receipt(
            receipt_id=f"rcpt-{uuid.uuid4().hex[:12]}",
            event_id=event.get("event_id", job_id),
            action_id=job_id,
            cycle_id=cycle_id,
            decision=decision,
            reason=reason,
            treasury_before=treasury_before,
            pnl_delta_cents=0,
            forecast_profit_cents=forecast_profit,
            job_stage=job.stage,
        )
        self.receipts.append(receipt)
        return receipt

    def _on_payment(self, event: dict, cycle_id: str) -> Receipt | None:
        job_id = event["job_id"]
        job = self.jobs.get(job_id)
        if not job:
            return None
        if job.stage != "awaiting_payment":
            return None  # idempotent
        treasury_before = self.ledger.cash_cents
        # Revenue: customer paid the budget amount
        self.ledger.post_revenue(job.customer_budget_cents, f"payment:{job_id}")
        job.stage = "in_progress"
        receipt = Receipt(
            receipt_id=f"rcpt-{uuid.uuid4().hex[:12]}",
            event_id=event.get("event_id", f"pay-{job_id}"),
            action_id=job_id,
            cycle_id=cycle_id,
            decision="authorized",
            reason="payment_received",
            treasury_before=treasury_before,
            pnl_delta_cents=job.customer_budget_cents,
            forecast_profit_cents=job.customer_budget_cents - job.estimated_cogs_cents,
            job_stage=job.stage,
        )
        self.receipts.append(receipt)
        return receipt

    def _on_fulfilled(self, event: dict, cycle_id: str) -> Receipt | None:
        job_id = event["job_id"]
        job = self.jobs.get(job_id)
        if not job:
            return None
        if job.stage != "in_progress":
            return None
        actual_cogs = event.get("actual_cogs_cents", job.estimated_cogs_cents)
        treasury_before = self.ledger.cash_cents
        self.ledger.post_cost(actual_cogs, f"fulfillment:{job_id}")
        job.actual_cogs_cents = actual_cogs
        job.stage = "completed"
        actual_profit = job.customer_budget_cents - actual_cogs
        receipt = Receipt(
            receipt_id=f"rcpt-{uuid.uuid4().hex[:12]}",
            event_id=event.get("event_id", f"fulf-{job_id}"),
            action_id=job_id,
            cycle_id=cycle_id,
            decision="authorized",
            reason=f"fulfilled_cogs:{actual_cogs}c",
            treasury_before=treasury_before,
            pnl_delta_cents=-actual_cogs,
            forecast_profit_cents=actual_profit,
            job_stage=job.stage,
        )
        self.receipts.append(receipt)
        return receipt

    def _on_failed(self, event: dict, cycle_id: str) -> Receipt | None:
        job_id = event["job_id"]
        job = self.jobs.get(job_id)
        if not job:
            return None
        treasury_before = self.ledger.cash_cents
        job.stage = "failed"
        receipt = Receipt(
            receipt_id=f"rcpt-{uuid.uuid4().hex[:12]}",
            event_id=event.get("event_id", f"fail-{job_id}"),
            action_id=job_id,
            cycle_id=cycle_id,
            decision="skipped",
            reason=f"fulfilment_failed:{event.get('reason', 'unknown')}",
            treasury_before=treasury_before,
            pnl_delta_cents=0,
            forecast_profit_cents=0,
            job_stage=job.stage,
        )
        self.receipts.append(receipt)
        return receipt

    def process_cycle(self, cycle_id: str) -> list[Receipt]:
        """Process all pending events in FIFO order."""
        receipts = []
        while self.pending:
            ev = self.pending.pop(0)
            etype = ev.get("type", "")
            if etype == "job_new":
                r = self._on_job_new(ev, cycle_id)
            elif etype == "job_payment_received":
                r = self._on_payment(ev, cycle_id)
            elif etype == "job_fulfilled":
                r = self._on_fulfilled(ev, cycle_id)
            elif etype == "job_fulfilment_failed":
                r = self._on_failed(ev, cycle_id)
            else:
                continue
            if r:
                receipts.append(r)
        return receipts

    def summary(self) -> dict:
        authorized = [r for r in self.receipts if r.decision == "authorized"]
        denied = [r for r in self.receipts if r.decision == "denied"]
        return {
            "tenant_id": self.tenant_id,
            "total_events": len(self.receipts),
            "authorized": len(authorized),
            "denied": len(denied),
            "skipped": len([r for r in self.receipts if r.decision == "skipped"]),
            "revenue_cents": sum(r.pnl_delta_cents for r in authorized if r.pnl_delta_cents > 0),
            "cost_cents": abs(sum(r.pnl_delta_cents for r in authorized if r.pnl_delta_cents < 0)),
            "net_pnl_cents": sum(r.pnl_delta_cents for r in authorized),
            "jobs": {jid: j.stage for jid, j in self.jobs.items()},
            "ledger_snapshot": self.ledger.snapshot(),
            "receipts": [
                {
                    "receipt_id": r.receipt_id,
                    "event_id": r.event_id,
                    "action_id": r.action_id,
                    "cycle_id": r.cycle_id,
                    "decision": r.decision,
                    "reason": r.reason,
                    "treasury_before_cents": r.treasury_before,
                    "pnl_delta_cents": r.pnl_delta_cents,
                    "forecast_profit_cents": r.forecast_profit_cents,
                    "job_stage": r.job_stage,
                }
                for r in self.receipts
            ],
        }


def load_events(path: str) -> list[dict]:
    if path == "-":
        return [json.loads(l) for l in sys.stdin]
    events = []
    with open(path) as f:
        for line in f:
            line = line.strip()
            if line:
                events.append(json.loads(line))
    return events


def main():
    parser = argparse.ArgumentParser(description="Dogfood runner — SolventAgent Python mirror")
    parser.add_argument("--feed", default="/tmp/dogfood_feed.jsonl", help="Input JSONL feed")
    parser.add_argument("--output", default="/tmp/dogfood_trace.json", help="Output JSON trace")
    parser.add_argument("--tenant-id", default="twn-dogfood-001")
    args = parser.parse_args()

    events = load_events(args.feed)
    agent = SolventAgentPy(tenant_id=args.tenant_id)

    # Group events by cycle
    by_cycle: dict[int, list[dict]] = {}
    for ev in events:
        ev_data = ev.get("event", ev)
        cycle = ev.get("cycle", ev_data.get("cycle", 1))
        by_cycle.setdefault(cycle, []).append(ev_data)

    all_receipts = []
    for cycle_num in sorted(by_cycle.keys()):
        cycle_id = f"df-{cycle_num:04d}"
        for ev in by_cycle[cycle_num]:
            agent.enqueue(ev)
        receipts = agent.process_cycle(cycle_id)
        all_receipts.extend(receipts)

    summary = agent.summary()
    summary["pipeline"] = {
        "feed": args.feed,
        "total_input_events": len(events),
        "cycles_processed": len(by_cycle),
    }

    Path(args.output).parent.mkdir(parents=True, exist_ok=True)
    with open(args.output, "w") as f:
        json.dump(summary, f, indent=2)

    print(f"Wrote {len(all_receipts)} receipts to {args.output}", file=sys.stderr)
    print(f"P&L: {summary['net_pnl_cents']}c | Authorized: {summary['authorized']} | Denied: {summary['denied']}", file=sys.stderr)
    print(f"Ledger: cash={agent.ledger.cash_cents}c earned={agent.ledger.earned_cents}c", file=sys.stderr)


if __name__ == "__main__":
    main()
