# headroom/ — Ptyktos-vendored Rust port of Headroom CCR

The Rust port of Headroom (originally [headroomlabs-ai/headroom][upstream], Apache-2.0)
is vendored here as a subtree of `ptyktos-coding-agent`. The canonical Ptyktos
location is `ptyktos-coding-agent/headroom/`; the standalone `Ptyktos/headroom`
github repo was deleted and the source migrated in commit `a9810524ac`.

[upstream]: https://github.com/headroomlabs-ai/headroom

## What stayed, what went

Following the same pattern used when Ptyktos absorbed pi-coding-agent
(upstream `oh-my-pi` lives at `ptyktos-coding-agent/upstream/` as
git-subtree for attribution; Ptyktos replaces what's underneath):

| Kept | Removed |
|---|---|
| `crates/headroom-core/` — Rust CCR + transforms | `headroom/` Python package (1500 .py) |
| `crates/headroom-proxy/` — axum LLM proxy | `tests/` Python e2e suite (13 MB) |
| `crates/headroom-simulators/` — test simulators | `sbom/` CycloneDX/SPDX (8.4 MB, regeneratable) |
| `crates/headroom-parity/` — Rust↔Python parity harness | `plugins/`, `sdk/typescript/`, `examples/` |
| `crates/headroom-py/` — pyo3 binding | `docker/`, `Dockerfile`, `docker-compose.yml`, `deploy/`, `server.json` |
| `sql/` — proxy telemetry schema | `.github/` Python CI (replaced by Ptyktos supply-chain) |
| `Cargo.toml`, `Cargo.lock`, `rust-toolchain.toml`, `deny.toml` | `REALIGNMENT/` planning docs (9 files → this README) |
| `LICENSE` Apache-2.0 | `CHANGELOG.md` (486 KB, git log is the changelog) |
| `RUST_DEV.md` Rust port dev guide | `.claude/`, `.claude-plugin/`, `.codegraph/`, `.serena/`, `.harness/` IDE state |
| `.cargo/` cargo config | `.gitguardian.yaml`, `.gitleaks.toml`, `.pre-commit-config.yaml` (replaced by Ptyktos deny.toml + supply-chain) |

Reduction: **46 MB → 5.2 MB (89%)**, **2399 → 222 files (91%)**.

## Redundancy with Ptyktos substrate

| headroom piece | Ptyktos equivalent | Notes |
|---|---|---|
| `crates/headroom-core/src/relevance/{bm25,hybrid}.rs` | `memoryfold::FusionModel::with_bm25` | Ptyktos BM25 is the canonical scorer; headroom's relevance module can swap to a `memoryfold` path-dep. Tracked as a follow-up refactor. |
| `crates/headroom-core/src/ccr/backends/sqlite.rs` | `kleis::AOF` + `sangdb` | CCR cache is hash → original payload; kleis is the Ptyktos-native append-only KV log. SQLite backend could become a kleis-backed backend. Tracked as follow-up. |
| `crates/headroom-core/src/signals/` | `modelfold::auto::AutoUnit` decision signals | AutoUnit produces the "should-compress" decision; headroom's `signals/` is the upstream scoring layer. AutoUnit is the canonical decision substrate. |
| `crates/headroom-core/src/transforms/{smart_crusher,text_crusher}/` | `modelfold::spectral::Coupling::embed` + `wirefold::Table` | Ptyktos substrate provides the fold primitives for the transformation pipeline. Direct port retained until refactor lands. |
| `crates/headroom-proxy/` (axum proxy) | `ptyktos` daemon + napi | The Ptyktos daemon is the canonical subprocess host; headroom-proxy runs as a sidecar binary. |

These overlaps are the **real work** of integrating headroom into
Ptyktos: replace each headroom-X with a path-dep to the Ptyktos
substrate module that already does it. After that, the only
headroom-specific code left is the live-zone dispatch (which the
upstream `REALIGNMENT/04-phase-B-live-zone.md` identifies as the
only piece of the original architecture worth keeping).

## Crates

- **headroom-core** (1.9 MB, 84 src files) — `auth_mode`, `cache_control`,
  `ccr`, `compression_policy`, `relevance`, `signals`, `tokenizer`, `transforms`.
  Foundation crate consumed by `headroom-proxy` and `headroom-py`.
- **headroom-proxy** (2.8 MB, 51 src files) — axum-based transparent
  reverse proxy that applies CCR compression in front of Anthropic
  Bedrock, Vertex AI, and OpenAI APIs. Modules: `bedrock`, `cache_stabilization`,
  `compression`, `config`, `error`, `handlers`, `headers`, `health`,
  `observability`, `proxy`, `responses_items`, `sse`, `vertex`, `websocket`.
- **headroom-simulators** (76 KB, 6 src files) — local provider simulators
  for offline validation pipelines.
- **headroom-parity** (68 KB, 2 src files) — Rust-vs-Python parity harness
  (`parity-run` binary). Once Python is fully removed, this crate is
  the obsolete-test detector for the `headroom-py` pyo3 binding.
- **headroom-py** (92 KB, 1 src file + build.rs glibc-compat shim) — pyo3
  binding exposing `headroom-core` to Python as `headroom._core`. Built
  via `maturin develop`, not plain cargo.

## What this is NOT

- **Not a Python project.** The Python implementation is gone; if a downstream
  consumer wants `headroom._core` they build via `maturin` against `crates/headroom-py`.
- **Not a deployment artifact.** No Dockerfile, no docker-compose, no deploy/
  configs. The headroom-proxy binary is built by `cargo build --release -p headroom-proxy`.
- **Not a published crate.** `[workspace] publish = false` on all members.
  Distribution happens through this vendored subtree.

## Build

```bash
cd ptyktos-coding-agent/headroom
cargo build --release -p headroom-core        # library only
cargo build --release -p headroom-proxy       # the axum proxy binary
cargo build --release -p headroom-simulators  # offline provider simulators
```

`headroom-py` requires `maturin` (not in the standard Rust toolchain):

```bash
pip install maturin
maturin develop --release -m crates/headroom-py/Cargo.toml
```

## Migration provenance

- Upstream: <https://github.com/headroomlabs-ai/headroom>
- Vendored into: `ptyktos-coding-agent/headroom/` at commit `a9810524ac`
- Cleanup commit: `pending` — see `ptyktos-coding-agent` master history
- Ptyktos/headroom github repo: deleted (was a private fork)
