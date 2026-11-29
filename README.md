# telos

> **Preview build.** Research code, not published to crates.io (`publish = false`), no stability, compatibility or support guarantee, results not peer reviewed.

Governance for agent completion loops: a policy gate that decides whether a tool call or a "done" claim is
allowed, a signed decision receipt for every decision, and a keyed per-task harness that records the constraints
a task must satisfy. The workspace also contains an agent loop and runtime (`telos-agent`, `telos-runtime`) and
`margin/`, a separate set of services that was merged in. This README makes no performance or accuracy claims; numbers in `docs/study/`, `docs/waves/` and `margin/` are internal working notes, not claims (no claim-register row, receipt, control or same-data baseline is linked).

## Crates

| Crate | What it is |
|---|---|
| `telos-policy` | Policy stack: Cedar (identity) and GoRules ZEN decision-model rules, plus a P&L gate. Vendors parts of other projects (see `ATTRIBUTION.md`). |
| `telos-receipt` | `DecisionReceipt` (canonical-JSON keccak256) and its persistence trait |
| `telos-gate`, `telos-gate-core` | HTTP decision service for tool calls and its wire types / durable receipt log |
| `telos-client` | Facade for callers: `gate(...)`, `persist_receipt(...)` |
| `telos-harness` | Keyed per-task harness: constraint compiler, freshness, `authorize_action` |
| `telos-hook` | Git and tool hooks for the agent loop |
| `telos-signature`, `telos-injection` | YARA-style signature scanning and local prompt-injection detection of agent-bound text |
| `telos-core`, `telos-pure-core`, `telos-agent`, `telos-runtime`, `telos-window`, `telos-workorder` | The core trial/attempt model, the agent loop and runtime, work orders |
| `margin/` | Services merged in from another project (ledger, planner, supervisor and others) |

Prior work this builds on is accounted for in [`docs/LINEAGE.md`](docs/LINEAGE.md) and [`ATTRIBUTION.md`](ATTRIBUTION.md).

## Build

```sh
cargo build --release          # workspace members only; vendored trees are excluded
```

There is no committed root `Cargo.lock`. Several crates depend on git repositories, including `webfold-ai/iotadb`,
`webfold-ai/conduit` and `webfold-ai/servelet` among others; some of them are **not public** at the time of this
audit, so an outside build fails until they are. Dependency licences are **UNVERIFIED**; see
[`THIRD-PARTY-LICENSES.md`](THIRD-PARTY-LICENSES.md).

## Licence, attribution, security

Apache-2.0, see [`LICENSE`](LICENSE) and [`NOTICE`](NOTICE). Third-party code vendored under `telos-policy/vendor/`
and `telos-agent/vendor/` keeps its own licence; see [`ATTRIBUTION.md`](ATTRIBUTION.md) and `vendor/SOURCES.md`.
Security reports: [`SECURITY.md`](SECURITY.md). Contributing: [`CONTRIBUTING.md`](CONTRIBUTING.md).
