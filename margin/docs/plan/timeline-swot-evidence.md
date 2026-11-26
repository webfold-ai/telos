# Margin — Project Timeline, SWOT & Evidence Inventory

> **Written:** 2026-09-14 (AEST) · pre-event day −13
> **Event:** Tameion Agents Hackathon (Canteen × Circle) — **Sep 27 → Oct 10, 2026**; submission due **Oct 10, 11:59 PM ET** (= Oct 11 03:59 UTC). Public repo + video <3 min required; live reviewer link strongly encouraged; judging is asynchronous. Multiple submissions allowed — **submit early, resubmit as metrics improve** (build brief).
> **Companion viz:** `apps/evidence-dashboard` (web GUI :3210, `/metrics` for Grafana, `/markdown` for Mattermost/Slack).

---

## 1. Evidence inventory (what verifiably exists today)

| # | Artifact | Evidence | Status |
|---|---|---|---|
| E1 | Repo skeleton (brief, ARCHITECTURE, schemas, cedar/jdm, capability contracts) | commit `97a9052` on `gitlab/main` | ✅ |
| E2 | Ledger core — 7 invariants + idempotency + 10-USDC reserve gate | commit `b95e147`, `services/ledger`, `cargo test` 9/9 green (re-verified independently) | ✅ |
| E3 | Decision receipts, append-only, versioned | `run/receipts/cycle-0001.json`, `cycle-0002.json` (tracked after `.gitignore` fix in `b95e147`) | ✅ |
| E4 | `margin-supervisord` daemon — 90-min cycle loop (OBSERVE→AUTHORIZE→EXECUTE→VERIFY→TELEMETRY) | pid 498300 live, heartbeat `~/.hermes/cron/output/margin-heartbeat.json`, phase machine build/dogfood/scale/submit vs `START_EPOCH` 2026-09-27T00:00Z | ✅ running |
| E5 | Operator judgment layer | cron `margin-agent-operator` (5f5fa8ae0b5d), every 3h, skill `margin-operator` | ✅ running |
| E6 | Watchdog | cron `margin-watchdog`, daily 08:00, no-LLM (pidfile + 26h git-freshness) | ✅ running |
| E7 | Normative research specs | `docs/research/solvent-vs-generalized-pnl-agent.md` (commit `1d23933`), `docs/research/matraitx-trueforge-layer-model.md` (commit `2ea8bad`) | ✅ |
| E8 | Legal/compliance risk model AU/EU/US | `docs/compliance/legal-risk-model.md` (commit `1b2887d`) | ✅ |
| E9 | Evidence dashboard (this viz layer) | `apps/evidence-dashboard` — HTML GUI, `/api/status.json`, `/metrics`, `/markdown`, `--export` for Pages | ✅ v1 |
| E10 | Policy service (Cedar + ZEN + statistical gate) | — | ⬜ next |
| E11 | Planner (constrained portfolio) | — | ⬜ |
| E12 | Arc adapter (Circle testnet wallet, x402) | — | ⬜ |
| E13 | Control plane | — | ⬜ |
| E14 | Dogfood traction (real invoices → extract→ledger→receipt→reconcile) | `run/dogfood/` empty; budget 50 USDC untouched; `ledger_usdc` blank | ⬜ **the traction gap** |
| E15 | Public GitHub mirror + video + submission | blocked on GitHub token repo-create (escalation item) | ⬜ **hard requirement** |

**Build completeness: 2/6 planned services.** Money has not moved. Traction evidence is currently zero — that is the metric the next 13 days must change.

---

## 2. Timeline

### Layer 1 — pre-event sprint (Sep 14 → Sep 26, 13 days)

Goal: enter event day 0 with all six services landed and dogfood already rehearsed, so the event itself generates traction evidence instead of infrastructure.

| Window | Deliverable | Owner | Exit criterion |
|---|---|---|---|
| Sep 14 (done) | Research specs + compliance model + dashboard v1 | Hermes (this session) | commits `1d23933`, `1b2887d`, `2ea8bad`, dashboard serving :3210 |
| Sep 15–17 | **Policy service**: Cedar default-deny, GoRules ZEN (JDM), Wilson-LCB statistical gate, combined decision algebra `Admissible(a,t)` | operator cron | failing tests first; deny paths tested; ZEN returns signed versioned decision |
| Sep 18–19 | **Planner**: constrained portfolio selection over admissible set, reserve-aware | operator cron | cannot override layers 1–4 (tested); picks portfolio on dogfood data |
| Sep 20–21 | **Arc adapter**: Circle testnet agent wallet, policy-bound spending limits, first x402 test payment, tx evidence into receipts | operator cron | testnet USDC moves end-to-end, receipt carries tx hash |
| Sep 22–23 | **Control plane** + dashboard v2 (Grafana-ready metrics live) | operator cron | 6/6 services present in supervisor scan |
| Sep 24–25 | **Dogfood dry-run**: 3–5 real TWN invoices through extract→ledger→receipt→reconcile; write `run/dogfood/reconciliation.json` deltas | operator cron + Clay (invoice access) | ≥1 fully reconciled invoice with honest delta |
| Sep 26 | Freeze + **submission v0** (submit early) | **Clay decision gate: GitHub mirror** | public repo live, v0 submitted |

### Layer 2 — event execution (supervisord phases, already coded)

| Phase | Event days | Dates | Focus (from supervisor) | Key proof for judges |
|---|---|---|---|---|
| build | d0–4 | Sep 27 – Oct 1 | harden services; wire adapters; first autonomous economic actions on testnet | receipts with tx hashes; actions executed vs denied |
| dogfood | d4–9 | Oct 1 – 6 | TWN tenant live; baselines; first revenue + cost actions reconciled | `reconciliation.json` deltas vs actuals — **genuine traction** (synthetic doesn't count per Tameion) |
| scale | d9–12 | Oct 6 – 9 | attribution holdouts; portfolio re-rank; earned budget unlocked **only from realized profit** | bootstrap→earned budget transition in ledger |
| submit | d12–14 | Oct 9 – 10 | public repo, demo video, live reviewer link, checklist | **Oct 10 11:59 PM ET deadline** |

### Clay decision gates (the only human-blocked items)

1. **Before Sep 26** — GitHub mirror: token repo-create for `Ptyktos/margin` (or manual repo creation; then mirror push is trivial). Hard submission requirement.
2. **Before Oct 1** — Arc/Circle testnet funding: confirm wallet funded; escalate if exhausted mid-event.
3. **Oct 8–9** — video: <3 min, async-judging-optimized (system explains itself).
4. Anytime — emergency stop: `margin-supervisord emergency-stop`.

---

## 3. SWOT

### Strengths
- **Invariant-first money core.** Ledger landed with 7 invariants + idempotency + reserve gate before anything else; tests caught a real double-entry bug (`b95e147`). Forecast≠committed≠realized enforced at the append boundary — exactly what survives judge scrutiny.
- **Autonomous cadence is real, not slideware.** 90-min supervisord cycles with append-only receipts + git telemetry, 3h operator judgment layer, daily watchdog — running now (E4–E6).
- **Normative specs versioned.** Profit-invariant hierarchy, EconomicAction protocol, ZEN/Cedar/statistical-gate separation, Wilson-LCB gates, 7-state promotion ladder — the policy service implements a written algebra, not vibes.
- **Receipts = judge evidence by construction.** Tameion weights agentic sophistication and traction equally; every cycle emits decision/receipt/commit evidence automatically.
- **Compliance model done pre-emptively** (custody-avoidance architecture, sanctions P0) — rare depth for a hackathon, and a differentiator for the "compliance RFB".
- **TWN asset reuse:** webfold/memoryfold/autofold become capability adapters (ARCHITECTURE layer table), and TWN itself is an MSP — the build brief's "first deployed tenant" is in-house.

### Weaknesses
- **4/6 services unbuilt** (policy, planner, arc-adapter, control-plane); attribution not started.
- **Zero traction today:** no invoice through the pipe, no USDC movement, `run/dogfood/` empty. Judges score traction; we currently have infrastructure.
- **Single-VM deployment:** daemon, dashboard, and repo all on one box; no Postgres/DuckDB persistence yet (file-backed).
- **Pre-event over-build risk:** 13 days of building before the event even starts could burn capacity that dogfooding deserves; the brief says submit early — v0 must not wait for perfection.
- **Complexity budget:** Cedar + ZEN + statistical gates + Arc contracts is a lot of surface for 27 days; each layer must be judge-visible or it's dead weight.

### Opportunities
- **Head start converts to traction:** if dogfood is rehearsed pre-event, event days 0–4 produce *real reconciled invoices* while others are still scaffolding.
- **Earned-budget narrative** (bootstrap 50 → realized profit → unlock earned) is a differentiated demo arc vs "agent with many tools".
- **The evidence dashboard doubles as the live reviewer link** Tameion strongly encourages — viz work is submission infrastructure, not overhead. Grafana can point at `/metrics` whenever wanted.
- **RFB coverage:** treasury, AP/AR, vendor spend, compliance — one closed economic loop crosses all four.
- **Post-hackathon product path:** Margin-as-MSP-CFO for TWN's client base; the compliance model already scopes AU/EU/US production gates.

### Threats
- **GitHub mirror blocked** on token repo-create (E15) — without it there is no submission. Earliest killable risk; needs Clay.
- **Arc testnet funds/key availability** mid-event — could stall dogfood; escalation path exists but latency is the risk.
- **Attribution overclaiming** — the weakest demo failure mode is claiming profit without holdouts/controls; the statistical-gate spec exists precisely to prevent this; it must actually run in scale phase.
- **Contention for Clay's attention** (parallel TWN work) at exactly the decision gates above.
- **Simpler competitors shipping faster** on lablab-style Arc hackathon stacks; our moat is verified receipts + real traction, so the timeline protects exactly those.

---

## 4. Rendering / visualization architecture (built today)

```
run/receipts/*.json ─┐
margin-heartbeat.json ─┤→ apps/evidence-dashboard (zero-dep Node, :3210)
git log (repo)       ─┤     ├─ /            HTML dashboard (auto-refresh 60s)
services scan        ─┘     ├─ /api/status.json   machine-readable full state
                           ├─ /metrics      Prometheus text → Grafana-ready
                           ├─ /markdown     Mattermost/Slack digest (paste or webhook)
                           └─ --export dir  static snapshot → GitHub Pages (workflow included)
```

- **Mattermost/Slack:** `curl :3210/markdown` → paste, or wire a webhook/cron (script stub at `scripts/mattermost-digest.sh`). Same artifact works for Slack incoming webhooks.
- **Grafana:** add a Prometheus datasource scraping `:3210/metrics` (daemon_up, cycle_count, actions counters, budget, services_present, days_to_submission). No Grafana installed on this box yet (no docker); standalone binary or remote scraper both work.
- **GitHub:** `.github/workflows/dashboard.yml` publishes an exported snapshot to Pages on every push once the public mirror exists.
