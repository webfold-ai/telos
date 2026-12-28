# telos

![telos](assets/social-card.png)

> **Preview build.** Research code, not published to crates.io (`publish = false`), no stability, compatibility or support guarantee, results not peer reviewed.

Governance for agent completion loops: a policy gate that decides whether a tool call or a "done" claim is
allowed, a signed decision receipt for every decision, and a keyed per-task harness that records the constraints
a task must satisfy. The workspace also contains an agent loop and runtime (`telos-agent`, `telos-runtime`) and
the operations and context components described below. Telos is the product; these components are internal
parts of it. Their existing crate and Python import identities remain compatibility interfaces, not separate
products. See [component ownership and contracts](docs/COMPONENTS.md).
Agent communication guidance is defined once in
[TELOS-COMM-001](docs/communication/TELOS-COMM-001-v1.0.0.md);
[consumer bindings and source-only validation](docs/communication/README.md) distinguish instructions from enforced authority.

## Crates

| Crate | What it is |
|---|---|
| `telos-policy` | Policy stack: Cedar (identity) and GoRules ZEN decision-model rules, plus a P&L gate. Vendors parts of other projects (see `ATTRIBUTION.md`). |
| `telos-receipt` | `DecisionReceipt` (canonical-JSON keccak256) and its persistence trait |
| `telos-gate`, `telos-gate-core` | HTTP decision service for tool calls and its wire types / durable receipt log |
| `telos-client` | Facade for callers: `gate(...)`, `persist_receipt(...)` |
| `telos-harness` | Keyed per-task harness: constraint compiler, freshness, `authorize_action`; [native workspace coordination](docs/NATIVE-WORKSPACE.md) API and `telos-workspace` JSON adapter |
| `telos-hook` | Git and tool hooks for the agent loop |
| `telos-signature`, `telos-injection` | YARA-style signature scanning and local prompt-injection detection of agent-bound text |
| `telos-core`, `telos-pure-core`, `telos-agent`, `telos-runtime`, `telos-window`, `telos-workorder` | The core trial/attempt model, the agent loop and runtime, work orders |
| Operations domain (absorbed) | Policy and spend bands, decision and economic receipts, work orders — the canonical Telos crates above. The former operations services were removed with the deduplication (MIGRATION.md step (b)); no separate ledger, planner, control plane or supervisor exists. |
| Context components | Relevance adapters, compression transforms and original-content retrieval, with attributed upstream code and the existing Python binding |

Prior work this builds on is accounted for in [`docs/LINEAGE.md`](docs/LINEAGE.md) and [`ATTRIBUTION.md`](ATTRIBUTION.md).

## Conduit

`conduit/` is the resource and context aggregation middleware: MCP federation, the HTTP tool
catalog, the agent-session record, the inference gateway, hooks, code mode, artifacts and the
task bus/outbox. It is a nested workspace member excluded from the root build
(`Cargo.toml` `exclude`), built from its own directory. It consumes `telos-policy` and
`telos-harness` (the `worktrunk-backend` feature) by path, and `telos-agent`, `telos-runtime` and
`telos-hook` consume its `conduit-mcp` protocol core. See [`docs/CONDUIT.md`](docs/CONDUIT.md).

## Build

### Portable gate

[`telos-gate-worker`](telos-gate-worker/README.md) runs the canonical gate validation
and receipt boundary as Rust WebAssembly on workerd, with an OpenCompute-compatible
module build. It uses `telos-gate-core` without native features and persists receipts
in Durable Objects. The existing native Cedar/GoRules ZEN `PolicyEngine` remains the
authority through an authenticated service binding; this does not make the entire
native Telos workspace a Wasm target. Each gate deployment has one configured tenant.
See the component README for build commands, binding contracts and verification limits.

### Native workspace

```sh
cargo build --release          # workspace members only
```

The root `Cargo.lock` is committed. Several crates depend on git repositories under `webfold-ai` (`iotadb`, `servelet`,
`apeiron`, `transport`, `wirefold`, `talon`, `worktrunk`, `verdict`, and `peregrine-harness` for the optional
`telos-shell` session). Two of them were not public on 2026-12-08 (`iotadb`, `peregrine-harness`), so an outside build
fails until they are. Dependency licences: see [`THIRD-PARTY-LICENSES.md`](THIRD-PARTY-LICENSES.md).

## Licence, attribution, security

Apache-2.0, see [`LICENSE`](LICENSE) and [`NOTICE`](NOTICE). Third-party code in the tree keeps its notices; what was
taken from where, and under what licence, is listed in [`ATTRIBUTION.md`](ATTRIBUTION.md) (dependencies under `conduit/`
carry that directory's own `NOTICE`).
Security reports: [`SECURITY.md`](SECURITY.md). Contributing: [`CONTRIBUTING.md`](CONTRIBUTING.md).
