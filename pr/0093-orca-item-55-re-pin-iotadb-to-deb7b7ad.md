# PR #93: Orca item 55: re-pin iotadb to deb7b7ad

- Author: yokoszn
- State: closed (merged)
- Created: 2026-12-09T03:41:18Z
- Merged: 2026-12-09T03:41:41Z
- Closed: 2026-12-09T03:41:41Z
- URL: https://github.com/webfold-ai/telos/pull/93
- Head: hubert/55-iotadb-repin @ 8dc89ee62aadb6bea1a84f301475b9faeefe924a
- Base: main

## Body

## Orca items 55 and 101: telos iotadb re-pin

Dispatch `ctx_3dc4ffc7fbb1` (continuation of `ctx_0805a7aed5a7`). Operately task `orca-items-55-101-build-Dbq7pX9KqLciDcc1E2lAKe`.
Base: telos `main` at `95e0582701d8a2a02086b7ac04ec329ce4cf1bd7`. Branch: `hubert/55-iotadb-repin`.

### The four dead pins (receipts)

`gh api repos/webfold-ai/iotadb/commits/<sha>` returns HTTP 422 `No commit found for SHA` for every one:

| old rev | receipt |
|---|---|
| `036fc9b2a6adb6eb9eb4adc042e2fa0e9bcfc888` | 422 No commit found for SHA |
| `4a96b3a03a55f9c8117b87e99c109ba7beaccd43` | 422 No commit found for SHA |
| `d3b8214895e55d2e802be27a9a1aabf293271fb7` | 422 No commit found for SHA |
| `d91097192c2f07a8a90bdfd3c9e0faf85fcb0f07` | 422 No commit found for SHA |

They predate iotadb's history rewrite. iotadb main is `0b08e182c05932bba61398f540cdaa250d99ab83`.

### New pin

`deb7b7ad472ad5d3540c5e913e69f6f375e5cd8d` - the rev `webfold-ai/webfold-saas-api` main pins for `kleis` (`Cargo.toml:20`), confirmed present on the public iotadb repo. Packages used by telos still exist there under the same names (`iotadb`, `iotadb-log`, `iotadb-bm25`, `kleis`).

Changed:
- `telos-core/Cargo.toml:33`, `telos-harness/Cargo.toml:50` - `iotadb-log`
- `margin/apps/control-plane/Cargo.toml:26,35` - `iotadb`, `kleis`
- `margin/services/events/Cargo.toml:16` - `kleis`
- `telos-agent/Cargo.toml:39` - the separate `memoryfold` package no longer exists at the live rev; it is now `iotadb::memory::trace_ontology` (`telos-agent/src/trace_emit.rs:40`). Same five taxonomy types, smallest migration.

### Gates on the build box the build box

- `cargo build --locked -p telos-core -p telos-harness`: exit 0, 35.83 s.
- `cargo test --locked -p telos-core`: 439 passed, 0 failed.
- `cargo test --locked -p telos-harness`: 147 passed, 0 failed.
- `cargo check --locked -p telos-agent -p margin-control-plane -p margin-events`: exit 0, 1m36s (one pre-existing warning in margin-arc-adapter).
- `cargo clippy --locked -p telos-core -p telos-harness -p telos-agent`: exit 0; only pre-existing telos-harness warnings, none in changed files.
- `cargo fmt --all --check` is already red on main; the changed file is not in the fmt diff (parity).

### Remaining named blocker (not this lane)

`agentvfs` at `9c52ece202a89a0ec3f2072cd78dae8b58f2dc7c` (telos-harness optional `agentvfs-history`) pins `iotadb-native` to the dead `4a96b3a0...`. Cargo refuses a `[patch]` that points at the same source, and agentvfs main still carries that pin. So `Cargo.lock` still has two iotadb sources and `cargo fetch --locked` still fails on `4a96b3a0...`; the telos-hook build itself does not need agentvfs. peregrine-harness's `a5392c15...` pin belongs to the live item-283 lane (`ctx_8d62890a7cd7`).

## Reviews (0)

## Review comments (0)

## Issue comments (0)
