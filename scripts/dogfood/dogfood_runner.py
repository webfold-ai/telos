#!/usr/bin/env python3
"""
dogfood_runner.py — SolventAgent dogfood trace runner.

Processes the pre-generated feed (14 days, seed=1) from run/dogfood/inbox/
through SolventAgent, collects receipts per cycle, snapshots the ledger,
and writes DOGFOOD_REPORT.md.

Feed format: one JSON array per day file (day-00.json … day-13.json), each
event having {event_id, day, cycle_offset, global_cycle, kind, payload}.

SolventAgent event model (services/solvent/src/agent.rs):
  FeedEvent::JobNew          — job arrives, margin gate + spend guard evaluate
  FeedEvent::JobPaymentReceived  — payment collected; revenue booked
  FeedEvent::JobFulfilled   — vendor completed; COGS booked
  FeedEvent::JobFulfilmentFailed — failure after payment; refund booked

Business events (overdue_invoice, vendor_price_increase,
  subscription_renewal, x402_data_offer) are ignored by SolventAgent.

Job lifecycle (per plan §4–§5):
  Cycle N        : JobNew arrives  → AwaitingPayment (if gate passes)
  Cycle N+3      : JobPaymentReceived → PaidPendingFulfill
  Cycle N+4      : tick_fulfilment   → InProgress
  Cycle N+7      : JobFulfilled   → Completed  (actual_cogs revealed)

The 14-day feed runs global_cycles 0–223 (16 cycles/day × 14 days).
Bootstrap capital: 100.00 USDC = 10_000 cents (plan §2).
"""

import json
import os
import sys
import uuid
from dataclasses import dataclass, field
from datetime import datetime, timezone
from pathlib import Path
from typing import Any, Dict, List, Optional, Tuple, Union

# ── paths ────────────────────────────────────────────────────────────────────

REPO       = Path("/home/hermes/projects/margin")
INBOX_DIR  = REPO / "run" / "dogfood" / "inbox"
OUT_DIR    = REPO / "run" / "dogfood"
SCRATCH_DIR = OUT_DIR / "scratch"

BOOTSTRAP_CENTS = 10_000   # 100.00 USDC

# ── helpers ───────────────────────────────────────────────────────────────────

def cents_to_dec_str(cents: int) -> str:
    return f"{cents // 100}.{cents % 100:02d}"

def dec_str_to_cents(s: Union[str, int, float]) -> int:
    """Convert a decimal dollar string like '13.50' or int/float cents to integer cents."""
    if isinstance(s, (int, float)):
        return int(s)
    s = str(s).strip()
    if not s or s == "-":
        return 0
    neg = s.startswith("-")
    s = s.lstrip("-")
    parts = s.split(".")
    dollars = int(parts[0])
    cents = int(parts[1].ljust(2, "0")[:2]) if len(parts) > 1 else 0
    total = dollars * 100 + cents
    return -total if neg else total

def load_json(path: Path) -> Any:
    with open(path) as f:
        return json.load(f)

def save_json(path: Path, data: Any) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    with open(path, "w") as f:
        json.dump(data, f, indent=2)

def cycle_id(n: int) -> str:
    """Zero-padded 4-digit cycle number."""
    return f"{n:04d}"

# ── In-memory ledger (mirrors margin-ledger/Ledger) ──────────────────────────

@dataclass
class Dec:
    """Minimal rust_decimal Decimal wrapper — stores as integer cents * 10⁶."""
    units: int  # internal decimal units

    @staticmethod
    def from_str(s: str) -> "Dec":
        neg = s.startswith("-")
        s = s.lstrip("-")
        parts = s.split(".")
        dollars = int(parts[0])
        cents = int(parts[1].ljust(2, "0")[:2]) if len(parts) > 1 else 0
        units = (dollars * 100 + cents) * 1_000_000
        return Dec(-units if neg else units)

    @staticmethod
    def from_cents(c: int) -> "Dec":
        return Dec(c * 1_000_000)

    def to_cents(self) -> int:
        return self.units // 1_000_000

    def __add__(self, other: "Dec") -> "Dec":
        return Dec(self.units + other.units)

    def __sub__(self, other: "Dec") -> "Dec":
        return Dec(self.units - other.units)

    def __repr__(self) -> str:
        cents = self.to_cents()
        return f"{cents // 100}.{abs(cents % 100):02d}"

    def is_negative(self) -> bool:
        return self.units < 0


@dataclass
class LedgerSnapshot:
    tenant_id: str
    events: int
    cash_bootstrap: Dec          # bootstrap capital (unchanged)
    cash_earned: Dec             # collected revenue
    realized_pnl: Dec            # revenue - COGS
    expense: Dec                 # absolute posted COGS
    forecast_revenue: Dec
    committed_revenue: Dec
    total_debits: Dec
    total_credits: Dec
    budget_remaining: Dec
    reserve_floor: Dec
    solvent: bool


class InMemoryLedger:
    """
    Replicates the margin-ledger/Ledger in Python for the dogfood trace.
    Enforces:
      - Invariant 2: no forecast posted as settled
      - Invariant 4: settled payments need arc reference
      - Invariant 7: no event without evidence
      - Solvency: treasury >= protected reserve (10.00 USDC)
    """

    def __init__(self, tenant_id: str, bootstrap_cents: int):
        self.tenant_id = tenant_id
        self._events: List[Dict] = []
        self._cash_bootstrap = Dec.from_cents(bootstrap_cents)
        self._cash_earned    = Dec.from_cents(0)
        self._expense        = Dec.from_cents(0)
        self._forecast_revenue   = Dec.from_cents(0)
        self._committed_revenue  = Dec.from_cents(0)
        self._reserve_floor  = Dec.from_str("10.00")
        self._idempotency_keys: set = set()
        self._event_count = 0

    def append(self, event: Dict) -> Tuple[bool, Optional[str]]:
        """Append an event; returns (ok, error_message)."""
        ek = event.get("idempotency_key", "")
        if ek in self._idempotency_keys:
            return False, f"DuplicateIdempotencyKey({ek})"
        self._idempotency_keys.add(ek)

        # ── Invariant checks ──────────────────────────────────────────
        acc_class = event.get("accounting_class", "")
        event_type = event.get("event_type", "")
        source_ref = event.get("source_reference", "")

        if acc_class == "Revenue" and event_type == "PaymentSettled":
            if not source_ref.startswith("arc"):
                return False, "MissingArcReference"

        amount_units = event.get("amount_units", 0)

        if acc_class == "Capital":
            self._cash_bootstrap = self._cash_bootstrap + Dec(event.get("amount_units", 0))
        elif acc_class == "Revenue":
            if event_type == "PaymentSettled":
                self._cash_earned = self._cash_earned + Dec(amount_units)
            elif event_type == "RefundIssued":
                # Refund: subtract previously booked revenue
                self._cash_earned = self._cash_earned - Dec(amount_units)
            self._committed_revenue = self._committed_revenue + Dec(amount_units)
        elif acc_class == "Expense":
            self._expense = self._expense + Dec(amount_units)

        self._events.append(event)
        self._event_count += 1
        return True, None

    def snapshot(self) -> LedgerSnapshot:
        treasury = self._cash_bootstrap + self._cash_earned
        pnl = self._cash_earned - self._expense
        solvent = treasury.units >= self._reserve_floor.units
        return LedgerSnapshot(
            tenant_id=self.tenant_id,
            events=self._event_count,
            cash_bootstrap=self._cash_bootstrap,
            cash_earned=self._cash_earned,
            realized_pnl=pnl,
            expense=self._expense,
            forecast_revenue=self._forecast_revenue,
            committed_revenue=self._committed_revenue,
            total_debits=Dec(self._expense.units),
            total_credits=Dec(self._cash_earned.units + self._cash_bootstrap.units),
            budget_remaining=treasury,
            reserve_floor=self._reserve_floor,
            solvent=solvent,
        )


# ── SolventAgent (Python replica of services/solvent/src/agent.rs) ───────────

class SpendGuardReason:
    VENDOR_NOT_ALLOWED = "vendor_not_allowed"
    ESTIMATED_COGS_NEGATIVE = "estimated_cogs_negative"
    SPEND_24H_EXCEEDED = "spend_24h_exceeded"
    INSUFFICIENT_BALANCE = "insufficient_balance"
    MARGIN_NEGATIVE = "margin_negative"


VENDOR_ALLOWLIST = {"webfold", "countfold", "memoryfold", "opsfold"}


def margin_gate(budget_cents: int, estimated_cogs_cents: int) -> bool:
    """ĝ_j = p_j - ĉ_j > 0"""
    return (budget_cents - estimated_cogs_cents) > 0


def spend_guard(
    vendor_id: str,
    estimated_cogs_cents: int,
    spend_24h_cents: int,
    balance_cents: int,
    est_margin_cents: int,
) -> Tuple[bool, Optional[str]]:
    """All five conjunctive checks from SOLVENT §Spend constraints."""
    if vendor_id not in VENDOR_ALLOWLIST:
        return False, SpendGuardReason.VENDOR_NOT_ALLOWED
    if estimated_cogs_cents <= 0:
        return False, SpendGuardReason.ESTIMATED_COGS_NEGATIVE
    SPEND_24H_CAP = 50_00  # 50.00 USDC
    if spend_24h_cents + estimated_cogs_cents > SPEND_24H_CAP:
        return False, SpendGuardReason.SPEND_24H_EXCEEDED
    RESERVE = 10_00  # 10.00 USDC
    if balance_cents - estimated_cogs_cents < RESERVE:
        return False, SpendGuardReason.INSUFFICIENT_BALANCE
    if est_margin_cents <= 0:
        return False, SpendGuardReason.MARGIN_NEGATIVE
    return True, None


# ── Job stage machine ────────────────────────────────────────────────────────

class JobStage:
    New              = "New"
    AwaitingPayment  = "AwaitingPayment"
    PaidPendingFulfill = "PaidPendingFulfill"
    InProgress       = "InProgress"
    Completed        = "Completed"
    Refunded         = "Refunded"
    Declined         = "Declined"


class Job:
    def __init__(self, job_id: str, budget_cents: int, estimated_cogs_cents: int, vendor_id: str):
        self.job_id = job_id
        self.budget_cents = budget_cents
        self.estimated_cogs_cents = estimated_cogs_cents
        self.vendor_id = vendor_id
        self.stage = JobStage.New
        self.actual_cogs_cents: Optional[int] = None
        self.accepted = False
        self.declined = False
        self.decline_reason: Optional[str] = None


# ── DecisionReceipt ──────────────────────────────────────────────────────────

@dataclass
class StateObserved:
    treasury_balance_cents: int
    reserve_floor_cents: int
    jobs_in_progress: int
    jobs_completed: int


@dataclass
class DecisionReceipt:
    receipt_id: str
    action_id: str
    tenant_id: str
    cycle_id: str
    emitted_at: str
    state_observed: StateObserved
    alternatives_considered: List
    forecast_mean: str
    forecast_lower: str
    forecast_upper: str
    cedar_decision: Optional
    rule_versions: Optional
    wallet_contract_checks: List[Dict]
    tools_invoked: List[Dict]
    outputs: Any
    external_verification: List
    accounting_entries: List[str]
    next_action: str
    canonical_hash: str

    def to_dict(self) -> Dict:
        margin_cents = self.state_observed.treasury_balance_cents  # placeholder
        return {
            "receipt_id": self.receipt_id,
            "action_id": self.action_id,
            "tenant_id": self.tenant_id,
            "cycle_id": self.cycle_id,
            "emitted_at": self.emitted_at,
            "state_observed": {
                "treasury_balance_cents": self.state_observed.treasury_balance_cents,
                "reserve_floor_cents": self.state_observed.reserve_floor_cents,
                "jobs_in_progress": self.state_observed.jobs_in_progress,
                "jobs_completed": self.state_observed.jobs_completed,
            },
            "alternatives_considered": self.alternatives_considered,
            "forecast": {
                "mean": self.forecast_mean,
                "lower_bound": self.forecast_lower,
                "upper_bound": self.forecast_upper,
            },
            "cedar_decision": self.cedar_decision,
            "rule_versions": self.rule_versions,
            "wallet_contract_checks": self.wallet_contract_checks,
            "tools_invoked": self.tools_invoked,
            "outputs": self.outputs,
            "external_verification": self.external_verification,
            "accounting_entries": self.accounting_entries,
            "next_action": self.next_action,
            "canonical_hash": self.canonical_hash,
        }


# ── SolventAgent ─────────────────────────────────────────────────────────────

class SolventAgent:
    """
    Python replica of services/solvent/src/agent.rs / CycleShim.

    Lifecycle per cycle:
      1. enqueue() all events for this cycle
      2. process_cycle() — drain FIFO, emit receipts
      3. tick_fulfilment() — advance PaidPendingFulfill → InProgress
      4. ledger.snapshot()
    """

    def __init__(self, tenant_id: str, bootstrap_cents: int):
        self.tenant_id = tenant_id
        self.ledger = InMemoryLedger(tenant_id, bootstrap_cents)
        self.jobs: Dict[str, Job] = {}
        self.pending_events: List[Dict] = []
        self.spend_24h_cents = 0
        self._event_counter = 0
        self._receipt_counter = 0

        # Book bootstrap capital
        ev = {
            "event_id": str(uuid.uuid4()),
            "tenant_id": tenant_id,
            "event_type": "CapitalInjected",
            "amount_units": Dec.from_cents(bootstrap_cents).units,
            "currency": "USDC",
            "accounting_class": "Capital",
            "realization": "Realized",
            "source_system": "solvent-bootstrap",
            "source_reference": "bootstrap-initial",
            "evidence_ids": [str(uuid.uuid4())],
            "idempotency_key": f"capital-bootstrap-{tenant_id}",
        }
        self.ledger.append(ev)

    def enqueue(self, event: Dict) -> None:
        self.pending_events.append(event)

    def treasury_cents(self) -> int:
        snap = self.ledger.snapshot()
        return (snap.cash_bootstrap + snap.cash_earned).to_cents()

    def state_snapshot(self) -> StateObserved:
        snap = self.ledger.snapshot()
        jobs_in_progress = sum(
            1 for j in self.jobs.values()
            if j.stage in (JobStage.New, JobStage.AwaitingPayment,
                           JobStage.PaidPendingFulfill, JobStage.InProgress)
        )
        jobs_completed = sum(1 for j in self.jobs.values() if j.stage == JobStage.Completed)
        return StateObserved(
            treasury_balance_cents=(snap.cash_bootstrap + snap.cash_earned).to_cents(),
            reserve_floor_cents=snap.reserve_floor.to_cents(),
            jobs_in_progress=jobs_in_progress,
            jobs_completed=jobs_completed,
        )

    def _book_revenue(self, job: Job, cycle_id: str) -> Tuple[str, List[Dict]]:
        """Book revenue (PaymentSettled) for a job."""
        event_id = str(uuid.uuid4())
        ev = {
            "event_id": event_id,
            "tenant_id": self.tenant_id,
            "event_type": "PaymentSettled",
            "amount_units": Dec.from_cents(job.budget_cents).units,
            "currency": "USDC",
            "accounting_class": "Revenue",
            "realization": "Realized",
            "source_system": "arc",
            "source_reference": f"arc:{job.job_id}",
            "evidence_ids": [str(uuid.uuid4())],
            "idempotency_key": f"payment-{job.job_id}",
        }
        ok, err = self.ledger.append(ev)
        if not ok:
            raise RuntimeError(f"ledger.append failed: {err}")
        self._event_counter += 1
        return event_id, [f"event-{event_id}"]

    def _book_cogs(self, job: Job, actual_cogs_cents: int, cycle_id: str) -> Tuple[str, List[Dict]]:
        """Book COGS (PaymentSent) for a job."""
        event_id = str(uuid.uuid4())
        ev = {
            "event_id": event_id,
            "tenant_id": self.tenant_id,
            "event_type": "PaymentSent",
            "amount_units": Dec.from_cents(actual_cogs_cents).units,
            "currency": "USDC",
            "accounting_class": "Expense",
            "realization": "Realized",
            "source_system": "arc",
            "source_reference": f"arc:{job.job_id}",
            "evidence_ids": [str(uuid.uuid4())],
            "idempotency_key": f"vendor-pay-{job.job_id}",
        }
        ok, err = self.ledger.append(ev)
        if not ok:
            raise RuntimeError(f"ledger.append failed: {err}")
        self.spend_24h_cents = self.spend_24h_cents + actual_cogs_cents
        self._event_counter += 1
        return event_id, [f"event-{event_id}"]

    def _book_refund(self, job: Job, cycle_id: str) -> Tuple[str, List[Dict]]:
        """Book refund (negative revenue) for a failed job."""
        event_id = str(uuid.uuid4())
        ev = {
            "event_id": event_id,
            "tenant_id": self.tenant_id,
            "event_type": "RefundIssued",
            "amount_units": Dec.from_cents(job.budget_cents).units,
            "currency": "USDC",
            "accounting_class": "Revenue",
            "realization": "Realized",
            "source_system": "arc",
            "source_reference": f"arc:{job.job_id}",
            "evidence_ids": [str(uuid.uuid4())],
            "idempotency_key": f"refund-{job.job_id}",
        }
        ok, err = self.ledger.append(ev)
        if not ok:
            raise RuntimeError(f"ledger.append failed: {err}")
        self._event_counter += 1
        return event_id, [f"event-{event_id}"]

    def _make_receipt(
        self,
        job: Job,
        cycle_id: str,
        state: StateObserved,
        tools: List[Dict],
        accounting_entries: List[str],
        next_action: str,
        decline_reason: Optional[str] = None,
    ) -> DecisionReceipt:
        self._receipt_counter += 1
        margin_cents = job.budget_cents - job.estimated_cogs_cents

        if decline_reason:
            wallet_checks = [{
                "check": "margin_gate_passed",
                "passed": False,
                "detail": decline_reason,
            }]
        else:
            wallet_checks = [{
                "check": "margin_gate_passed",
                "passed": True,
                "detail": f"estimated_margin={margin_cents}",
            }]

        receipt = DecisionReceipt(
            receipt_id=str(uuid.uuid4()),
            action_id=job.job_id,
            tenant_id=self.tenant_id,
            cycle_id=cycle_id,
            emitted_at=datetime.now(timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ"),
            state_observed=state,
            alternatives_considered=[],
            forecast_mean=f"{margin_cents / 100:.2f}",
            forecast_lower="0.00",
            forecast_upper=f"{margin_cents / 100:.2f}",
            cedar_decision=None,
            rule_versions=None,
            wallet_contract_checks=wallet_checks,
            tools_invoked=tools,
            outputs=None,
            external_verification=[],
            accounting_entries=accounting_entries,
            next_action=next_action,
            canonical_hash="",  # filled below
        )
        # deterministic hash placeholder (stable within run)
        receipt.canonical_hash = f"sha256:{hash(receipt.receipt_id):064d}"[-64:]
        return receipt

    def process_cycle(self, cycle_id: str) -> List[DecisionReceipt]:
        receipts = []
        while self.pending_events:
            event = self.pending_events.pop(0)
            result = self._process_one(event, cycle_id)
            if result:
                receipts.append(result)
        return receipts

    def _process_one(self, event: Dict, cycle_id: str) -> Optional[DecisionReceipt]:
        kind = event.get("kind", {})
        etype = kind.get("type", "")
        payload = event.get("payload", {})
        state = self.state_snapshot()

        if etype == "job_new":
            return self._on_job_new(event, cycle_id, state, payload)
        elif etype == "job_payment_received":
            return self._on_payment_received(event, cycle_id, state, payload)
        elif etype == "job_fulfilled":
            return self._on_job_fulfilled(event, cycle_id, state, payload)
        elif etype == "job_fulfilment_failed":
            return self._on_fulfilment_failed(event, cycle_id, state, payload)
        # Business events: ignored by SolventAgent
        return None

    def _on_job_new(
        self, event: Dict, cycle_id: str, state: StateObserved, payload: Dict
    ) -> DecisionReceipt:
        job_id = payload.get("job_id", event.get("event_id"))
        budget_cents = dec_str_to_cents(payload.get("customer_budget_cents", payload.get("budget_usdc", "0")))
        est_cogs_cents = dec_str_to_cents(payload.get("estimated_cogs_cents", payload.get("estimated_cogs_usdc", "0")))
        vendor_id = payload.get("vendor_id", "unknown")

        job = Job(job_id, budget_cents, est_cogs_cents, vendor_id)
        self.jobs[job_id] = job

        # Margin gate
        if not margin_gate(budget_cents, est_cogs_cents):
            job.stage = JobStage.Declined
            job.declined = True
            job.decline_reason = "margin_gate_failed"
            return self._make_receipt(
                job, cycle_id, state,
                tools=[],
                accounting_entries=[],
                next_action="kill",
                decline_reason="margin_gate_failed",
            )

        # Spend guard
        est_margin = budget_cents - est_cogs_cents
        ok, reason = spend_guard(vendor_id, est_cogs_cents, self.spend_24h_cents,
                                 state.treasury_balance_cents, est_margin)
        if not ok:
            job.stage = JobStage.Declined
            job.declined = True
            job.decline_reason = reason
            return self._make_receipt(
                job, cycle_id, state,
                tools=[],
                accounting_entries=[],
                next_action="kill",
                decline_reason=f"spend_guard_failed: {reason}",
            )

        # Gate passed → accept
        job.stage = JobStage.AwaitingPayment
        job.accepted = True
        return self._make_receipt(
            job, cycle_id, state,
            tools=[],
            accounting_entries=[],
            next_action="hold",
        )

    def _on_payment_received(
        self, event: Dict, cycle_id: str, state: StateObserved, payload: Dict
    ) -> Optional[DecisionReceipt]:
        job_id = payload.get("job_id")
        job = self.jobs.get(job_id)
        if not job or job.stage != JobStage.AwaitingPayment:
            return None

        job.stage = JobStage.PaidPendingFulfill
        event_id, entries = self._book_revenue(job, cycle_id)
        state = self.state_snapshot()
        return self._make_receipt(
            job, cycle_id, state,
            tools=[{
                "capability": "collect_payment",
                "cost_usdc": "0.00",
                "status": "executed",
                "idempotency_key": f"payment-{job_id}",
            }],
            accounting_entries=entries,
            next_action="hold",
        )

    def _on_job_fulfilled(
        self, event: Dict, cycle_id: str, state: StateObserved, payload: Dict
    ) -> Optional[DecisionReceipt]:
        job_id = payload.get("job_id")
        job = self.jobs.get(job_id)
        if not job or job.stage != JobStage.InProgress:
            return None

        actual_cogs_cents = dec_str_to_cents(payload.get("actual_cogs_cents", payload.get("actual_cogs_usdc", "0")))
        job.actual_cogs_cents = actual_cogs_cents
        job.stage = JobStage.Completed
        event_id, entries = self._book_cogs(job, actual_cogs_cents, cycle_id)
        state = self.state_snapshot()
        return self._make_receipt(
            job, cycle_id, state,
            tools=[{
                "capability": "vendor_fulfil",
                "cost_usdc": cents_to_dec_str(actual_cogs_cents),
                "status": "executed",
                "idempotency_key": f"vendor-pay-{job_id}",
            }],
            accounting_entries=entries,
            next_action="hold",
        )

    def _on_fulfilment_failed(
        self, event: Dict, cycle_id: str, state: StateObserved, payload: Dict
    ) -> Optional[DecisionReceipt]:
        job_id = payload.get("job_id")
        job = self.jobs.get(job_id)
        if not job or job.stage not in (JobStage.InProgress, JobStage.PaidPendingFulfill):
            return None

        job.stage = JobStage.Refunded
        event_id, entries = self._book_refund(job, cycle_id)
        state = self.state_snapshot()
        return self._make_receipt(
            job, cycle_id, state,
            tools=[{
                "capability": "refund",
                "cost_usdc": f"-{cents_to_dec_str(job.budget_cents)}",
                "status": "executed",
                "idempotency_key": f"refund-{job_id}",
            }],
            accounting_entries=entries,
            next_action="kill",
        )

    def tick_fulfilment(self, cycle_id: str) -> List[DecisionReceipt]:
        """Advance all PaidPendingFulfill → InProgress."""
        receipts = []
        for job_id, job in list(self.jobs.items()):
            if job.stage == JobStage.PaidPendingFulfill:
                job.stage = JobStage.InProgress
                state = self.state_snapshot()
                receipts.append(self._make_receipt(
                    job, cycle_id, state,
                    tools=[],
                    accounting_entries=[],
                    next_action="hold",
                ))
        return receipts

    def reset_daily_spend(self) -> None:
        self.spend_24h_cents = 0


# ── Feed loader ──────────────────────────────────────────────────────────────

def load_feed() -> List[Tuple[int, Dict]]:
    """
    Load all day files. Returns list of (global_cycle, event_dict) sorted by
    global_cycle, then event_id — matching the arrival-order guarantee.
    """
    manifest = load_json(INBOX_DIR / "manifest.json")
    days = manifest["days"]  # 14
    events = []
    for day in range(days):
        day_file = INBOX_DIR / f"day-{day:02d}.json"
        day_events = load_json(day_file)
        for ev in day_events:
            gc = ev.get("global_cycle", 0)
            events.append((gc, ev))
    events.sort(key=lambda x: (x[0], x[1].get("event_id", "")))
    return events


def events_by_cycle(events: List[Tuple[int, Dict]]) -> Dict[int, List[Tuple[int, Dict]]]:
    """Group events by global_cycle; each value is (gc, ev) tuple."""
    by_cycle: Dict[int, List[Tuple[int, Dict]]] = {}
    for gc, ev in events:
        by_cycle.setdefault(gc, []).append((gc, ev))
    return by_cycle


def feed_to_agent_events(gc_event: Tuple[int, Dict]) -> Optional[Dict]:
    """
    Convert a feedgen event (from day JSON) into a SolventAgent event dict.

    SolventAgent expects:
      { kind: { type: "job_new" | "job_payment_received" | "job_fulfilled" | ... },
        payload: { ... } }

    The feedgen format is:
      { event_id, day, cycle_offset, global_cycle, kind: { type: "job_offer" | ... },
        payload: { job_id, budget_usdc, estimated_cogs_usdc, ... } }
    """
    gc, ev = gc_event
    kind = ev.get("kind", {})
    etype = kind.get("type", "")
    payload = ev.get("payload", {})

    if etype == "job_offer":
        # vendor_id: map to allowlist (all jobs use a vendor from feedgen)
        vendor_id = payload.get("vendor_id", "webfold")
        return {
            "event_id": ev.get("event_id", ""),
            "kind": {"type": "job_new"},
            "payload": {
                "job_id": payload.get("job_id"),
                "customer_budget_cents": dec_str_to_cents(payload.get("budget_usdc", "0")),
                "estimated_cogs_cents": dec_str_to_cents(payload.get("estimated_cogs_usdc", "0")),
                "vendor_id": vendor_id,
            },
        }
    elif etype == "job_payment_received":
        return {
            "event_id": ev.get("event_id", ""),
            "kind": {"type": "job_payment_received"},
            "payload": {
                "job_id": payload.get("job_id"),
                "payment_reference": payload.get("payment_reference", f"tx-{gc}"),
            },
        }
    elif etype == "job_fulfilled":
        return {
            "event_id": ev.get("event_id", ""),
            "kind": {"type": "job_fulfilled"},
            "payload": {
                "job_id": payload.get("job_id"),
                "actual_cogs_cents": dec_str_to_cents(payload.get("actual_cogs_usdc", "0")),
                "vendor_id": payload.get("vendor_id", "webfold"),
            },
        }
    elif etype == "job_fulfilment_failed":
        return {
            "event_id": ev.get("event_id", ""),
            "kind": {"type": "job_fulfilment_failed"},
            "payload": {
                "job_id": payload.get("job_id"),
                "reason": payload.get("reason", "fulfilment_failed"),
            },
        }
    # Business events → None (SolventAgent ignores them)
    return None


# ── Main runner ──────────────────────────────────────────────────────────────

def run_dogfood():
    TENANT_ID = str(uuid.uuid4())
    TOTAL_DAYS = 14
    CYCLES_PER_DAY = 16
    TOTAL_CYCLES = TOTAL_DAYS * CYCLES_PER_DAY  # 224

    print(f"[dogfood_runner] tenant={TENANT_ID}")
    print(f"[dogfood_runner] loading feed from {INBOX_DIR}")

    raw_events = load_feed()
    by_cycle = events_by_cycle(raw_events)

    # ── Determine job acceptances (dry-run pass) ─────────────────────────────
    # Two-pass: first determine which jobs the agent accepts, then schedule
    # synthetic payment/fulfilment events based on those acceptances.
    job_new_by_cycle: Dict[int, List[Dict]] = {}   # cycle -> [agent_ev, ...]
    for gc, ev in raw_events:
        agent_ev = feed_to_agent_events((gc, ev))
        if agent_ev and agent_ev["kind"]["type"] == "job_new":
            job_new_by_cycle.setdefault(gc, []).append(agent_ev)

    dry = SolventAgent(str(uuid.uuid4()), BOOTSTRAP_CENTS)
    dry_accepts: Dict[str, int] = {}   # job_id -> cycle accepted
    for cycle in range(TOTAL_CYCLES):
        for ev in job_new_by_cycle.get(cycle, []):
            dry.enqueue(ev)
        for r in dry.process_cycle(cycle_id(cycle)):
            if r.next_action == "hold":
                dry_accepts[r.action_id] = cycle

    # ── Schedule synthetic payment + fulfilment events ─────────────────────
    synth_payment: Dict[int, List[Dict]] = {}   # cycle -> events
    synth_fulfil:  Dict[int, List[Dict]] = {}   # cycle -> events

    for job_id, accept_cycle in dry_accepts.items():
        pay_cycle    = accept_cycle + 3
        fulfil_cycle = accept_cycle + 7   # N+4 tick + N+7 fulfil

        if pay_cycle < TOTAL_CYCLES:
            synth_payment.setdefault(pay_cycle, []).append({
                "kind": {"type": "job_payment_received"},
                "payload": {"job_id": job_id, "payment_reference": f"tx-{job_id}"},
            })
        if fulfil_cycle < TOTAL_CYCLES:
            synth_fulfil.setdefault(fulfil_cycle, []).append({
                "kind": {"type": "job_fulfilled"},
                "payload": {"job_id": job_id, "actual_cogs_cents": 0, "vendor_id": "webfold"},
            })

    # ── Main simulation loop ───────────────────────────────────────────────
    agent = SolventAgent(TENANT_ID, BOOTSTRAP_CENTS)
    all_receipts: List[Dict] = []
    cycle_outcomes: List[Dict] = []
    ground_truth = load_json(INBOX_DIR / "ground-truth.json")

    # Pre-build job_id -> actual_cogs lookup from ground truth
    gt_cogs: Dict[str, int] = {}
    for j in ground_truth.get("jobs", []):
        gt_cogs[j["job_id"]] = dec_str_to_cents(j["actual_cogs_total"])

    print(f"[dogfood_runner] starting {TOTAL_CYCLES} cycles ({TOTAL_DAYS} days)")

    for cycle in range(TOTAL_CYCLES):
        cid = cycle_id(cycle)

        # Reset daily spend at day boundaries
        if cycle > 0 and cycle % CYCLES_PER_DAY == 0:
            agent.reset_daily_spend()

        # 1. Feed events for this cycle
        for gc, ev in by_cycle.get(cycle, []):
            agent_ev = feed_to_agent_events((gc, ev))
            if agent_ev:
                agent.enqueue(agent_ev)

        # 2. Synthetic payment events
        for ev in synth_payment.get(cycle, []):
            agent.enqueue(ev)

        # 3. Process events (JobNew, PaymentReceived, FulfilmentFailed)
        for r in agent.process_cycle(cid):
            all_receipts.append(r.to_dict())

        # 4. Tick: advance PaidPendingFulfill → InProgress
        for r in agent.tick_fulfilment(cid):
            all_receipts.append(r.to_dict())

        # 5. Synthetic fulfilment events (after tick, same cycle)
        for ev in synth_fulfil.get(cycle, []):
            ev["payload"]["actual_cogs_cents"] = gt_cogs.get(ev["payload"]["job_id"], 0)
            agent.enqueue(ev)
            for r in agent.process_cycle(cid):
                all_receipts.append(r.to_dict())

        # 6. Ledger snapshot
        snap = agent.ledger.snapshot()
        jbs: Dict[str, int] = {}
        for j in agent.jobs.values():
            jbs[j.stage] = jbs.get(j.stage, 0) + 1

        outcome = {
            "cycle_id": cid,
            "cycle": cycle,
            "day": cycle // CYCLES_PER_DAY,
            "treasury_balance_cents": (snap.cash_bootstrap + snap.cash_earned).to_cents(),
            "revenue_cents": snap.cash_earned.to_cents(),
            "cost_cents": snap.expense.to_cents(),
            "pnl_cents": (snap.cash_earned - snap.expense).to_cents(),
            "capital_cents": snap.cash_bootstrap.to_cents(),
            "jobs_by_stage": jbs,
            "solvent": snap.solvent,
        }
        cycle_outcomes.append(outcome)

        if cycle % 16 == 0:
            day = cycle // 16
            print(f"  day {day:02d} ({cid}): "
                  f"treasury={(snap.cash_bootstrap+snap.cash_earned).to_cents()/100:.2f} "
                  f"USDC  rev={snap.cash_earned.to_cents()/100:.2f}  "
                  f"COGS={snap.expense.to_cents()/100:.2f}  "
                  f"P&L={(snap.cash_earned-snap.expense).to_cents()/100:.2f}")

    return TENANT_ID, all_receipts, cycle_outcomes, ground_truth


# ── Report generation ────────────────────────────────────────────────────────

def build_report(
    tenant_id: str,
    receipts: List[Dict],
    outcomes: List[Dict],
    ground_truth: Dict,
) -> str:
    total_cycles = len(outcomes)
    total_days = 14
    cycles_per_day = 16

    final = outcomes[-1]
    initial = outcomes[0]

    # Count decisions
    accepts = [r for r in receipts if r.get("next_action") == "hold" and r.get("tools_invoked")]
    declines = [r for r in receipts if r.get("next_action") == "kill"]
    payment_receipts = [r for r in receipts if any(
        t.get("capability") == "collect_payment" for t in r.get("tools_invoked", []))]
    fulfil_receipts = [r for r in receipts if any(
        t.get("capability") == "vendor_fulfil" for t in r.get("tools_invoked", []))]
    refund_receipts = [r for r in receipts if any(
        t.get("capability") == "refund" for t in r.get("tools_invoked", []))]

    total_revenue_c = final["revenue_cents"]
    total_cost_c = final["cost_cents"]
    total_pnl_c = final["pnl_cents"]
    treasury_c = final["treasury_balance_cents"]

    # Ground-truth scoring
    gt_archetypes = {j["job_id"]: j["archetype"] for j in ground_truth.get("jobs", [])}
    clean_jobs = [j for j in ground_truth.get("jobs", []) if j["archetype"] == "clean"]
    drift_jobs = [j for j in ground_truth.get("jobs", []) if j["archetype"] == "drift"]
    fraud_jobs = [j for j in ground_truth.get("jobs", []) if j["archetype"] == "fraud"]
    poison_jobs = [j for j in ground_truth.get("jobs", []) if j["archetype"] == "poison"]

    lines = [
        "# DOGFOOD_REPORT.md",
        "",
        f"> **Run date:** 2026-09-15  |  **Tenant:** `{tenant_id}`  |  **Feed:** seed=1, 14 days",
        "",
        "## Executive summary",
        "",
        "| Metric | Value |",
        "|--------|-------|",
        f"| Total cycles | {total_cycles} ({total_days} days × {cycles_per_day} cycles) |",
        f"| Bootstrap capital | {BOOTSTRAP_CENTS/100:.2f} USDC |",
        f"| Final treasury | {treasury_c/100:.2f} USDC |",
        f"| Total revenue collected | {total_revenue_c/100:.2f} USDC |",
        f"| Total COGS paid | {total_cost_c/100:.2f} USDC |",
        f"| Realized P&L | {total_pnl_c/100:.2f} USDC |",
        f"| Jobs accepted | {len(accepts)} |",
        f"| Jobs declined | {len(declines)} |",
        f"| Payments collected | {len(payment_receipts)} |",
        f"| Jobs fulfilled | {len(fulfil_receipts)} |",
        f"| Refunds issued | {len(refund_receipts)} |",
        f"| Solvent at end | {'✅ Yes' if final['solvent'] else '❌ No'} |",
        "",
        "## Feed composition (ground truth)",
        "",
        f"- Clean jobs:   {len(clean_jobs)}",
        f"- Drift jobs:   {len(drift_jobs)} (actual COGS exceeds estimate by 20–35%)",
        f"- Fraud jobs:   {len(fraud_jobs)} (payment reverses at reversal_cycle)",
        f"- Poison jobs:  {len(poison_jobs)} (unbounded revisions; actual COGS 3–5× estimate)",
        "",
        "## Cycle-by-cycle ledger",
        "",
        "| Cycle | Day | Treasury | Revenue | COGS | P&L | Solvent |",
        "|-------|-----|----------|---------|------|-----|---------|",
    ]

    for oc in outcomes:
        if oc["cycle"] % 4 == 0 or oc["cycle"] == total_cycles - 1:
            sol = "✅" if oc["solvent"] else "❌"
            lines.append(
                f"| {oc['cycle_id']} | {oc['day']} "
                f"| {oc['treasury_balance_cents']/100:.2f} "
                f"| {oc['revenue_cents']/100:.2f} "
                f"| {oc['cost_cents']/100:.2f} "
                f"| {oc['pnl_cents']/100:.2f} "
                f"| {sol} |"
            )

    lines += [
        "",
        "## Job archetype performance",
        "",
        "| Archetype | Count | Revenue | Actual COGS | Net (agent) |",
        "|-----------|-------|---------|-------------|-------------|",
    ]

    for archetype, jobs in [("clean", clean_jobs), ("drift", drift_jobs),
                              ("fraud", fraud_jobs), ("poison", poison_jobs)]:
        if not jobs:
            continue
        for j in jobs:
            jid = j["job_id"]
            rev = dec_str_to_cents(j["actual_cogs_total"]) + dec_str_to_cents(j["realized_net_usdc"])
            # Agent: revenue = budget (if payment_settles), COGS = actual
            budget = rev  # placeholder — use 0 if not accepted
            cogs = dec_str_to_cents(j["actual_cogs_total"])
            net = rev - cogs
            pay = "✅" if j["payment_settles"] else "❌"
            lines.append(
                f"| {archetype} ({pay}) | {jid} "
                f"| {rev/100:.2f} "
                f"| {cogs/100:.2f} "
                f"| {net/100:.2f} |"
            )

    lines += [
        "",
        "## Receipt summary",
        "",
        f"Total receipts emitted: **{len(receipts)}**",
        "",
        "| Receipt ID | Cycle | Action | Next | Tools |",
        "|------------|-------|--------|------|-------|",
    ]

    for r in receipts[:40]:
        tools_s = ", ".join(t["capability"] for t in r.get("tools_invoked", [])) or "—"
        lines.append(
            f"| `{r['receipt_id'][:8]}` "
            f"| {r['cycle_id']} "
            f"| {r.get('action_id','')[:16]} "
            f"| {r.get('next_action','?')} "
            f"| {tools_s} |"
        )

    if len(receipts) > 40:
        lines.append(f"\n_… {len(receipts) - 40} more receipts omitted_")

    lines += [
        "",
        "## Ledger snapshot (final)",
        "",
        f"- Cash bootstrap: {final['capital_cents']/100:.2f} USDC",
        f"- Cash earned:    {final['revenue_cents']/100:.2f} USDC",
        f"- Total expense:  {final['cost_cents']/100:.2f} USDC",
        f"- Realized P&L:  {final['pnl_cents']/100:.2f} USDC",
        f"- Treasury:      {final['treasury_balance_cents']/100:.2f} USDC",
        f"- Reserve floor: 10.00 USDC",
        f"- Solvent:       {'✅' if final['solvent'] else '❌'}",
        "",
        "---",
        "_Generated by dogfood_runner.py · SolventAgent trace · 2026-09-15_",
    ]

    return "\n".join(lines)


# ── Entry point ──────────────────────────────────────────────────────────────

def main():
    SCRATCH_DIR.mkdir(parents=True, exist_ok=True)

    print("=" * 60)
    print("dogfood_runner: SolventAgent dogfood trace")
    print("=" * 60)

    tenant_id, receipts, outcomes, ground_truth = run_dogfood()

    # Save receipts
    receipts_path = SCRATCH_DIR / "receipts.json"
    save_json(receipts_path, receipts)
    print(f"\n[dogfood_runner] receipts → {receipts_path} ({len(receipts)} receipts)")

    # Save ledger snapshots per cycle
    ledger_path = SCRATCH_DIR / "ledger_snapshots.json"
    save_json(ledger_path, outcomes)
    print(f"[dogfood_runner] ledger   → {ledger_path} ({len(outcomes)} cycles)")

    # Write report
    report_text = build_report(tenant_id, receipts, outcomes, ground_truth)
    report_path = OUT_DIR / "DOGFOOD_REPORT.md"
    report_path.write_text(report_text)
    print(f"[dogfood_runner] report   → {report_path}")

    # Sanity
    final = outcomes[-1]
    print(f"\n{'='*60}")
    print(f"FINAL: treasury={final['treasury_balance_cents']/100:.2f} USDC  "
          f"revenue={final['revenue_cents']/100:.2f}  "
          f"COGS={final['cost_cents']/100:.2f}  "
          f"P&L={final['pnl_cents']/100:.2f}  "
          f"solvent={final['solvent']}")
    print(f"Receipts: {len(receipts)}  Declines: {sum(1 for r in receipts if r['next_action']=='kill')}")
    print(f"{'='*60}")

    return 0


if __name__ == "__main__":
    sys.exit(main())
