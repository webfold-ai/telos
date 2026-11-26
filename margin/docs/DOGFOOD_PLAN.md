# DOGFOOD_PLAN.md — TWN Solvent Agent Dogfood

**Date:** 2026-09-15
**Stack:** Operately (projects.tas.twn.network) + ledger reconciliation + solvent agent on real IRIS Autotask ops events
**Workspace:** `/home/hermes`

---

## 1. Goal

End-to-end validation of the TWN agent stack against live IRIS MSP operational data:
connect the TWN Operately tenant, run the solvent (solvency-reasoning) agent on real Autotask ticket events, and reconcile the agent's conclusions against the IRIS billing ledger.

---

## 2. Scope

### 2.1 Connect TWN Operately Tenant

- Auth: `OPERATELY_API_TOKEN=opk_…` (already in `~/.hermes/.env`)
- Company: `twn-0bev`, space `general-ClnIxp39evSqVValhyZAzJ`
- Smoke test: `GET /api/external/v1/people/get_me`
- List projects, spaces, members — establish baseline state

### 2.2 Ingest Real Autotask Ops Events

- Source: `/home/hermes/iris-autotask-pipeline/` — parsed Autotask tickets, billing records, SLA metrics
- Key objects: tickets (`parse_autotask.py`), billing (`iris_billing.py`), import (`iris_import.py`)
- Events of interest: ticket status transitions, SLA breaches, billing line items, tech assignments
- Format: structured JSON/CSV in `iris-autotask-pipeline/`

### 2.3 Run Solvent Agent on Events

- Solvent agent: evaluates ticket-level solvency (can the work be done, is it profitable, will SLA hold)
- Input: one or more Autotask event records
- Output: per-ticket solvency verdict + reasoning trace
- Integration: invoke via `hermes agent` or direct Python subprocess; capture JSON verdict

### 2.4 Reconcile to Ledger

- Ledger: `iris-metrics/` or `iris-autotask-pipeline/` billing data
- Reconciliation checks:
  - Agent verdict vs. actual billing outcome (did ticket close at predicted margin?)
  - SLA prediction vs. actual resolution time
  - Resource forecast vs. actual tech hours
- Discrepancy report: `{ticket_id, predicted, actual, delta, severity}`

---

## 3. Sitemap / Test Pages

| Page | URL | What to verify |
|---|---|---|
| Operately home | `https://projects.tas.twn.network` | Login, company space visible |
| API get_me | `/api/external/v1/people/get_me` | Token auth, company identity |
| Projects list | `/api/external/v1/projects/list` | Empty or populated, correct shape |
| IRIS ticket feed | Local CSV/JSON in `iris-autotask-pipeline/` | Parsed, not empty |

---

## 4. Workflow

```
Phase 1 — Connect
  1. Source ~/.hermes/.env (OPERATELY_API_TOKEN)
  2. GET /api/external/v1/people/get_me  → confirm 200
  3. GET /api/external/v1/spaces/list   → confirm space visible
  4. GET /api/external/v1/projects/list → record state

Phase 2 — Ingest
  5. Read iris-autotask-pipeline/ parsed output
  6. Select 10 representative events (mix: new, SLA-at-risk, closed, billing dispute)
  7. Serialize to event feed JSON

Phase 3 — Solvent Run
  8. Invoke solvent agent on each event (subprocess or hermes tool)
  9. Collect verdict + reasoning trace per ticket
  10. Aggregate into summary table

Phase 4 — Reconcile
  11. Load iris_billing.py ledger for same tickets
  12. Compute delta: predicted_margin vs actual, predicted_sla vs actual
  13. Flag discrepancies where |delta| > threshold

Phase 5 — Report
  14. Produce DOGFOOD_REPORT.md: pass/fail per check, discrepancies, evidence screenshots
```

---

## 5. Outputs

- `DOGFOOD_REPORT.md` — structured report (see dogfood skill template)
- Screenshots: Operately API responses, agent output, ledger comparison
- Discrepancy CSV: `ticket_id, predicted, actual, delta, severity`

---

## 6. Acceptance Criteria

- [ ] Operately API token authenticates and returns company identity
- [ ] At least 5 Autotask events successfully loaded and fed to solvent agent
- [ ] Solvent agent returns a verdict for each event
- [ ] Ledger reconciliation computed for each event
- [ ] Discrepancies documented with severity (Critical/High/Medium/Low)
- [ ] Final DOGFOOD_REPORT.md written to `/home/hermes/`
