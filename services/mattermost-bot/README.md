# Mattermost Bot — `services/mattermost-bot`

Axum-based webhook/bot service that exposes Margin's planning and ledger
capabilities as HTTP endpoints. This is the **interaction surface** that a
Mattermost plugin (or any other client) calls.

## Endpoints

| Method | Path | Auth | Description |
|--------|------|------|-------------|
| `GET` | `/health` | None | Liveness probe. Returns `{"status":"ok","service":"mattermost-bot"}`. |
| `POST` | `/propose` | `MM_WEBHOOK_SECRET` | Accepts a `SpendIntent` JSON body, runs the Planner then the PolicyEngine, returns a `Decision`. |
| `POST` | `/events` | `MM_WEBHOOK_SECRET` | Appends an economic `Event` to the ledger, enforcing all invariants. |

## Configuration (env vars)

| Variable | Required | Default | Description |
|----------|----------|--------|-------------|
| `MM_WEBHOOK_SECRET` | **Yes** | — | Bearer token expected in the `Authorization` header. |
| `LISTEN_ADDR` | No | `0.0.0.0:8080` | TCP address to bind. |
| `REPO_ROOT` | No | derived from `CARGO_MANIFEST_DIR` | Path to the margin repo root (used to locate policy files). |
| `AGENT_BOOTSTRAP_BUDGET` | No | `50.00` | Bootstrap budget for the service's own agent identity (USDC string). |
| `AGENT_EARNED_BUDGET` | No | `0.00` | Earned budget for the service's own agent identity (USDC string). |

## Build

```bash
# Workspace build
cargo build -p mattermost-bot

# Run
MM_WEBHOOK_SECRET=my-secret cargo run -p mattermost-bot
```

## Test

```bash
cargo test -p mattermost-bot
```

## Design

```
HTTP client (Mattermost plugin / curl)
        │
        ▼
┌───────────────────────────────────────┐
│  Auth middleware (Bearer MM_WEBHOOK_SECRET) │
│  Trace layer (tracing)                 │
└───────────────────────────────────────┘
        │
        ▼
┌───────────────────────────────────────┐
│  AppState                              │
│    ├─ Arc<Planner<'static>>            │
│    ├─ Arc<PolicyEngine>                │
│    ├─ Arc<Mutex<Ledger>>               │
│    ├─ AgentContext                     │
│    └─ webhook_secret                    │
└───────────────────────────────────────┘
        │
        ├── POST /propose ──────────────► Planner::plan()
        │                                  ► PolicyEngine::authorize()
        │                                  ► Decision JSON
        │
        ├── POST /events ───────────────► Ledger::append()
        │                                  (all 7 invariants enforced here)
        │                                  ► Snapshot JSON
        │
        └── GET /health ─────────────────► {"status":"ok"}
```

## Ledger invariants enforced at the `/events` append boundary

1. **Decimal strings only** — `Dec::from_strict` rejects `50`, `1e2`, whitespace.
2. **Accounting class enforcement** — realized / committed / forecast are distinct.
3. **Append-only** — corrections are compensating entries (no in-place mutation).
4. **Arc ref required** — `payment.settled` / `payment.sent` must carry an on-chain Arc tx hash.
5. **Balance check** — Σ debits == Σ credits per tenant at every event boundary.
6. **Budget separation** — bootstrap and earned budgets are tracked separately; earned may only come from realized profit.
7. **Evidence required** — every event must reference at least one evidence UUID.

## Mattermost plugin integration

The Mattermost plugin (in `integrations/mattermost-plugin-margin/`) is a separate
Go + React project. It side-loads into a Mattermost server and registers:

- **Slash commands**: `/margin status`, `/margin actions`, `/margin stop`, `/margin help`
- **Custom post type**: `margin_receipt` — renders a decision receipt in the Mattermost UI
- **Interactive buttons**: emergency stop confirmation

The plugin calls this service over **localhost HTTP** with the shared
`MM_WEBHOOK_SECRET`. It never exposes this service to the public internet.

## Security notes

- `MM_WEBHOOK_SECRET` is a shared secret between the plugin and this service.
  Treat it like a password: never commit it, never log it.
- The service binds to `0.0.0.0` by default so the Mattermost plugin (running on
  the same host) can reach it. Do **not** expose this port to the public internet.
- The `Authorization` header is required on `/propose` and `/events`; `/health`
  has no auth (for Kubernetes/load-balancer probes).
