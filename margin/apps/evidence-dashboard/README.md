# Margin evidence-dashboard

Zero-dependency Node server that renders **live, evidence-grounded project state** for the Tameion run. No build step, no npm install — it reads truth directly:

| Source | What it proves |
|---|---|
| `run/receipts/cycle-*.json` | append-only decision receipts (git-tracked) |
| `~/.hermes/cron/output/margin-heartbeat.json` | supervisord liveness, cycles, denials, budget (local runtime) |
| `git log` | commit stream — telemetry actually pushed |
| services/apps presence scan | build completeness (mirrors supervisor's scan) |

## Run

```bash
node apps/evidence-dashboard/server.js            # serve on :3210
PORT=3200 node apps/evidence-dashboard/server.js  # other port
node apps/evidence-dashboard/server.js --markdown # print chat digest, exit
node apps/evidence-dashboard/server.js --export public  # static snapshot for Pages
```

## Endpoints

- `/` — HTML dashboard (dark, auto-refresh 60s). **This is the live reviewer link for Tameion.**
- `/api/status.json` — full unified state (machines, scripts, judges' curl).
- `/metrics` — Prometheus text format: `margin_daemon_up`, `margin_cycle_count`, `margin_actions_{executed,denied}_total`, `margin_push_failures_total`, `margin_services_present`, `margin_days_to_submission`, …
- `/markdown` — Mattermost/Slack-ready digest.

## Integrations

- **Grafana:** add a Prometheus datasource scraping `http://<host>:3210/metrics`. Suggested panels: daemon up/stale (stat), cycles & actions (timeseries), services present vs planned (gauge), days-to-submission countdown. No Grafana on the build box yet — standalone binary or a remote scraper both work unchanged.
- **Mattermost / Slack:** `curl -s :3210/markdown` → paste, or wire an incoming webhook / cron digest (see `scripts/mattermost-digest.sh`).
- **GitHub Pages:** `.github/workflows/dashboard.yml` runs `--export` on every push and publishes the snapshot — activates as soon as the public mirror exists.
- **Supervisor:** the daemon's own completeness scan counts this directory (`apps/evidence-dashboard`) toward the 6 planned services.

## Notes

- Heartbeat is local-runtime state (not git-tracked) — a Pages snapshot shows receipts/commits and marks daemon fields n/a.
- Receipts and commits are git-tracked, so exported snapshots remain verifiable evidence.
- The server never writes to the repo; it is read-only over the run.
