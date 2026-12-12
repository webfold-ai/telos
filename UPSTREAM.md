# Upstream provenance

House pattern: one row per thing taken from upstream, with the exact commit it was read at and what
changed here.

| Where in telos | Upstream | Commit read | What changed |
|---|---|---|---|
| `agentvfs/crates/agentvfs`, `agentvfs/crates/agentvfs-cli`, `agentvfs/tests`, `agentvfs/docs`, `agentvfs/assets` | [webfold-ai/agentvfs](https://github.com/webfold-ai/agentvfs) (Apache-2.0) | `90893f33b49ee06abab1c6fc47264c4f57a19488` (main, 2026-12-09) | Moved from the standalone repository into this workspace as two members. The Rust source is unchanged except one test fixture path in `crates/agentvfs/tests/local_sessions.rs`, changed from the owner's home-directory spelling to the `/home/user` placeholder so the exposure scan stays clean; and the `github`, `lakehouse` and `ferrousgate` features name the `reqwest` dependency their code already calls (they named `transport`, which those modules do not use) so the workspace builds; the two manifests inline the fields the standalone workspace supplied, and `telos-shell` is taken by path from this repository instead of from the telos git tag. `LICENSE`, `NOTICE`, `ATTRIBUTION.md`, `THIRD-PARTY-LICENSES.md` and the fixture notices are kept verbatim. The standalone repository's CI and release files (`.github/`, `cliff.toml`, `release-plz.toml`, `deny.toml`, `.cargo/audit.toml`, its own `Cargo.lock`, `DCO`, `CONTRIBUTING.md`, `SECURITY.md`) were not moved; this repository's equivalents apply. |
