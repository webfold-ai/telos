# Margin Operations Runbook

> Autonomous two-week operator run for the Tameion Ventures event window.
> Covers A/B pipeline, supervisor daemon, dogfood protocol, thresholds, and escalation.

**Repository:** `/home/hermes/projects/margin`
**Output dir:** `/home/hermes/.hermes/cron/output/`
**Event start:** 2026-09-27T00:00:00Z (`START_EPOCH = 1_790_467_200`)

---

## 1. A/B Pipeline

### Purpose
Compare **Arm A** (bare solvent) vs **Arm B** (Margin-full) on 50 synthetic feed events to produce a delta report: authorization counts, P&L delta, statistical significance.

### Scripts

| Script | Role |
|---|---|
| `scripts/ab/feedgen.py` | Generates 50 synthetic feed events (revenue / cost / transfer) as JSONL |
| `scripts/ab/counterparty_sim.py` | Simulates counterparty accept/decline/acknowledge responses |
| `scripts/ab/driver.py` | Runs Arm A or Arm B decision logic against the feed, emits receipts |
| `scripts/ab/reconcile.py` | Produces event-level concordance report (authorized_both, arm_a_only, arm_b_only, denied_both) |
| `scripts/ab/analyze.py` | Chi-square significance test, P&L delta, value-add %, recommendation |

### Usage

```bash
# Full compare (runs A, B, reconcile, analyze in sequence)
./scripts/ab/run_ab.sh compare

# Individual arms
./scripts/ab/run_ab.sh A
./scripts/ab/run_ab.sh B

# Outputs land in run/ab/
#   feed_A.jsonl / feed_B.jsonl       — raw synthetic events
#   run_A.json / run_B.json            — receipts with decisions
#   reconciliation.json                — concordance matrix
#   analysis.json                      — significance + P&L + recommendation
```

### Arm A vs Arm B Decision Logic

| Condition | Arm A (bare solvent) | Arm B (Margin-full) |
|---|---|---|
| Revenue — counterparty accepted | Authorize | Authorize |
| Cost — P&L after spend ≥ reserve floor ($10) | Authorize | **Deny if P&L after spend < reserve × 1.20** (20% buffer) |
| Revenue — counterparty declined | Deny | Deny (unless LTV override, 10% of cases) |
| Cost — projected P&L < reserve floor | Deny | Deny |
| No counterparty response | Skip | Skip |

### Recommendation Logic (`analyze.py`)

```
if chi2 significant (p < 0.05, n >= 30) AND arm_b auth > arm_a auth  →  "adopt_margin"
if not significant                                                     →  "require_more_data"
if significant but arm_b auth <= arm_a auth                            →  "margin_not_significant"
```

---

## 2. Supervisor (`margin-supervisord`)

### Binary
```
/home/hermes/projects/margin/target/debug/margin-supervisord
```

### Run Modes

| Command | Behaviour |
|---|---|
| `margin-supervisord daemon` | Foreground 14-day run. Loop: sleep 5400 s (90 min), run cycle. |
| `margin-supervisord cycle` | Run one cycle now, write receipts + heartbeat, exit. |
| `margin-supervisord status` | Print current heartbeat JSON to stdout and exit. |
| `margin-supervisord emergency-stop` | Write stop flag, daemon exits at next checkpoint. |

### Cycle Loop (5400 s = 90 min)

Each cycle executes **Observe → Authorize → Execute → Verify+Attribute → Telemetry**:

1. **OBSERVE** — git commit count, dirty worktree, unpushed commits
2. **AUTHORIZE** — policy gates: `budget_remaining > 10.0 USDC` AND `!stopped`
3. **EXECUTE** — phase-appropriate work (see Phase Work below)
4. **VERIFY+ATTRIBUTE** — write append-only receipt to `run/receipts/cycle-XXXX.json`
5. **TELEMETRY** — git add/commit/push receipts to GitLab, update heartbeat

### Phase Schedule

| Phase | Event Days | Focus |
|---|---|---|
| `build` | day 0 – 4 | Ledger + policy + arc adapter wired; schema enforcement |
| `dogfood` | day 4 – 9 | TWN dogfood tenant connected; baselines; first revenue+cost actions reconciled |
| `scale` | day 9 – 12 | Portfolio selection; attribution holdouts; earned budget unlocked |
| `submit` | day 12 – 14 | Public repo, demo video, live reviewer link, submission checklist |

**Pre-event (day < 0):** clamped to `build`.
**Post-event (day ≥ 14):** `submit` phase stands through deadline.

Day is computed as `(now_unix - 1_790_467_200) / 86400.0` (signed float; pre-event days are negative).

### Phase Work Units

- **`build`:** Scans for presence of 6 planned services (`services/ledger`, `services/policy`, `services/planner`, `services/arc-adapter`, `apps/control-plane`, `apps/evidence-dashboard`). Emits counts of present vs missing.
- **`dogfood`:** Counts reconciled events in `run/dogfood/*.json`.
- **`scale`:** Placeholder for attribution holdouts + earned budget unlock check.
- **`submit`:** Submission readiness checklist.

### Heartbeat File
```
/home/hermes/.hermes/cron/output/margin-heartbeat.json
```

Fields: `started_at`, `last_cycle_at`, `cycle_count`, `phase`, `phase_day`, `ledger_usdc`, `actions_executed`, `actions_denied`, `push_failures`, `pid`, `stopped`

### Counters File
```
/home/hermes/.hermes/cron/output/margin-counters.json
```

Fields: `actions_executed`, `actions_denied`, `push_failures` (cumulative across cycles).

---

## 3. Dogfood Protocol

### Principle
**No real credentials required at this stage.** The full A/B simulation pipeline (`scripts/ab/`) plus the sandboxed Circle USDC arc-adapter on Arbitrum Sepolia provide complete coverage.

### Sandbox Components

| Component | What it does |
|---|---|
| `scripts/ab/` | End-to-end counterparty lifecycle simulation — no external APIs |
| `services/arc-adapter/` | Circle CLI on Arbitrum Sepolia testnet — real USDC minting, no real money |
| `run/dogfood/*.json` | Reconciled dogfood events written by phase_work during `dogfood` phase |

### Real Inbox Access — Not Required
Real inbox access (Gmail, Mattermost, Stripe webhooks) is a **soft blocker** class 2. It becomes required only when:
- Margin is sending real invoices to real customers
- Margin is receiving and parsing real payment notifications
- The venture has reached `operate` stage with actual paying customers

### Adding a New Event Type to the Sandbox

1. Add to `scripts/ab/feedgen.py` `REVENUE_TYPES` or `COST_TYPES` lists
2. Add branch in `scripts/ab/counterparty_sim.py` `simulate_counterparty()`
3. Add decision logic to `scripts/ab/driver.py` `run_arm_a()` / `run_arm_b()`

### Arc-Adapter Dogfood (Circle USDC on Testnet)

```bash
# Fund test wallet
circlecli wallet unblock

# Exercise full arc-adapter loop
# (create scripts/ab/arc_dogfood.sh if missing — see wo-002 soft-blocker doc)
```

---

## 4. Thresholds

### Budget & Reserve

| Threshold | Value | Checked In |
|---|---|---|
| Protected reserve (Arm A) | **$10.00 USDC** | `driver.py run_arm_a()` — cost denied if `projected_pnl < 10.0` |
| Protected reserve + 20% buffer (Arm B) | **$12.00 USDC** | `driver.py run_arm_b()` — cost denied if `projected_pnl < 10.0 × 1.20` |
| Authorization floor (supervisor) | **$10.00 USDC** | `supervisord` — cycle authorized only if `budget_remaining > 10.0` |
| Min reserve for daemon start | **$10.00 USDC** | `supervisord` — checked against heartbeat ledger_usdc at each cycle |

### Policy Gate (Rust)

- `services/solvent/src/gate.rs` — `margin_gate(budget_cents, estimated_cogs_cents)`: `budget_cents - estimated_cogs_cents > 0`
- `services/policy/src/engine.rs` — `protected_reserve` check; `worst_case_cash_after >= protected_reserve` required for cost proposals

### A/B Statistical Threshold

- **Significance:** chi-square p-value < **0.05** with **n ≥ 30** events
- Minimum sample for `require_more_data`: **n < 30**

### Supervisor Authorization Matrix

```
budget_remaining > 10.0  AND  !stopped   → authorized (actions_executed++)
budget_remaining ≤ 10.0  OR   stopped    → denied     (actions_denied++)
```

---

## 5. Escalation

### Emergency Stop

```bash
# From any host with access to the output dir:
margin-supervisord emergency-stop
```

Effect: writes `/home/hermes/.hermes/cron/output/margin-EMERGENCY-STOP` with ISO timestamp. Daemon reads this at next cycle top and exits cleanly. All subsequent cycles are denied with reason `"emergency_stop_flag"`.

### Reserve Breach (Budget Exhaustion)

- If `ledger_usdc` falls to or below **$10.00** at cycle start, the `authorize` check fails.
- Daemon logs: `"cycle NNNN [  build] authorized=false ... reason=reserve_breach"`
- Supervisor continues cycling (denied actions accumulate in `actions_denied`), but **no work is executed**.
- Recovery: agent must replenish the ledger (top up > $10.00), then next cycle auto-resumes.

### Push Failure Escalation

- `push_failures` counter in heartbeat increments each time `git push gitlab HEAD:main` returns non-zero.
- No automatic stop on push failure — counter surfaces the problem in status output.
- To diagnose: `cd /home/hermes/projects/margin && git status && git push gitlab HEAD:main` manually.

### Phase Transition Failures

| Transition | Trigger | Behaviour |
|---|---|---|
| `build` → `dogfood` | day ≥ 4.0 | Automatic — no gate, time-driven |
| `dogfood` → `scale` | day ≥ 9.0 | Automatic — requires `run/dogfood/*.json` events to exist |
| `scale` → `submit` | day ≥ 12.0 | Automatic — reviewer dashboard + Mattermost bot must be live |

If phase work returns empty/missing artifacts, the cycle still completes but the phase does not advance. Manual inspection required.

### Status Command Output

```bash
margin-supervisord status
```

```json
{
  "started_at": "2026-09-14T00:59:47Z",
  "last_cycle_at": "2026-09-15T00:27:26Z",
  "cycle_count": 21,
  "phase": "build",
  "phase_day": -11.98,
  "ledger_usdc": "",
  "actions_executed": 21,
  "actions_denied": 0,
  "push_failures": 0,
  "pid": 507189,
  "stopped": false
}
```

### Panic / Crash Recovery

- PID file: `/home/hermes/.hermes/cron/output/margin-supervisord.pid`
- If daemon dies uncleanly, PID file may still be present — remove it before restart.
- Receipts are **append-only** (`run/receipts/cycle-XXXX.json`) — no data loss on crash, next cycle continues from last written receipt.
- Heartbeat and counters files are overwritten each cycle — last state is preserved in the most recent heartbeat.

---

## Quick Reference

```bash
# Check status
margin-supervisord status

# Force one cycle now
margin-supervisord cycle

# Emergency stop
margin-supervisord emergency-stop

# Run A/B compare
./scripts/ab/run_ab.sh compare

# View heartbeat
cat /home/hermes/.hermes/cron/output/margin-heartbeat.json

# View counters
cat /home/hermes/.hermes/cron/output/margin-counters.json

# View recent cycles
tail -20 /home/hermes/.hermes/cron/output/margin-supervisord.log
```
