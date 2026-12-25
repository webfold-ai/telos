# Changelog

All notable changes to `Peregrine/peregrine-coding-agent` are recorded here. The
format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/)
and Peregrine adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).
The state schema (`<repo>/.ptyktos/VERSION`) has its own version, recorded
in `src/store.rs::SchemaVersion`.

## [Unreleased]

### Changed
- **margin moved to telos.** `crates/margin` (with `docs/margin-in-the-harness.md` and
  `.github/workflows/margin-dashboard-export.yml`) is now `margin/` in `webfold-ai/telos`, history preserved
  (telos `MIGRATION.md` step (b)); removed here. The entry below records the original import.

### Added
- **`crates/margin`**: the `Peregrine/margin` repository (autonomous P&L business
  operator on Circle Arc) subsumed whole, imported @ 031339d with its 117-commit
  history rewritten under the prefix. Own Cargo workspace and lockfile, excluded
  from the root workspace (same precedent as `crates/intent`). The old repo is
  retired; `peregrine/margin-site` stays separate. An `evidence-dashboard` snapshot
  workflow was adapted as `.github/workflows/margin-dashboard-export.yml`.
- `docs/margin-in-the-harness.md`: how margin's gate stack, ledger and attribution
  map onto `peregrine-agent-harness` and the agent crates (design only).
- `docs/research/hakken-2609.04494.md`: review of arXiv:2609.04494 (Hakken) and
  what transfers to the harness; records that the ID is probably not the intended
  agent-harness paper.

### Fixed
- n/a

## [0.1.0] — 2026-09-25

Initial Peregrine-native fork of pi-coding-agent (omp.sh / oh-my-pi).
Everything in the public surface lands in this release.

### Added
- **Peregrine native module** (`native/`): `napi-rs` `cdylib` that pi loads
  in-process via `require('./peregrine.node')`. Seven `#[napi]` functions:
  `ping`, `memory_remember`, `memory_recall`, `gate_evaluate`,
  `event_append`, `ont_session_start`, `capture_create`. Per-op latency
  ~10 µs (recall, gate) and ~3 ms (remember — bottlenecked by iotaDB's
  full-store seal, see `native/bench.js`).

- **Peregrine daemon** (`peregrine serve`): one process that never closes,
  accepts forever on a Unix socket, holds the in-process Peregrine state,
  one fold dispatch per connection.

- **Peregrine CLI** (`peregrine`): `memory {remember|recall|retract}`,
  `checkpoint create`, `event append`, `gate bash`, `ont session-start`,
  `migrate {status|upgrade|downgrade}`, `version`. Daemon-or-fallback
  dispatch: if the daemon socket exists, the CLI forwards; otherwise it
  runs in-process.

- **State schema versioning** (`src/store.rs`, `src/migrate.rs`):
  per-repo `.ptyktos/VERSION` tracks the on-disk schema version. Cold-start
  reconciliation walks the migration chain (V0 → V1) and archives the
  pre-migration state under `.ptyktos/archives/<old>-<ts>/`. Forward
  compat (new binary, old state) auto-migrates at cold-start. Backward
  compat (old binary, new state) is blocked at daemon start; the operator
  must either upgrade the binary or run `peregrine migrate downgrade` to
  restore the most recent archive.

- **Peregrine extensions** (`extensions/`): `peregrine-capture.ts`,
  `peregrine-gate.ts`, `peregrine-ont.ts`. Each hooks a pi lifecycle event
  (`agent_start`, `tool_call`, `session_start`) and forwards to the
  Peregrine CLI. The gate has inline regex for the simple patterns
  (`rm -rf`, `sudo`, `chmod 777`) and escalates to `peregrine gate` for
  ambiguous cases.

- **RRSI substrate** (`memoryfold::auto::rrsi`): the harness search loop
  (Xia et al., arXiv:2609.24972) ported from the auto repo. Peregrine's
  rebase uses `modelfold::auto::AutoUnit` as the harness substrate and
  `verdict::rrsi_selection` for the selection side. Calibration is
  modelfold's responsibility; the search loop consumes `delta: f64` from
  a JSON file via `Evaluator::from_calibration`.

- **PeregrineCoding adapter** (`peregrine-coding-agent/src/rrsi_peregrine_coding.rs`):
  the first concrete `Domain` instance, pointing the RRSI search loop
  at the Peregrine-native pi-coding-agent runtime. Hardcoded task-id
  leakage denylist (RegexScopeCheck on `TASK_NAME = 'peregrine-cli-help'`,
  etc.) — leakage → `B/U` rejected candidate.

- **JEV-as-a-Judge eval** (`evals/jev-as-judge/`): bench against
  `modelfold::auto::AutoUnit` per the JEV-as-a-Judge paper methodology
  (Li/Miao/Krishnan/Padman, arXiv:2609.26550). Four splits (HHH alignment,
  fact verification, derivation-check, elaborate-wrong-answer).
  Headline numbers from the run: macro-F1 0.8861, admitted-acc 0.8856,
  ECE 0.1892, baseline 0.4722.

- **Tests**: `tests/longmemeval_smoke.rs` (longmemeval-style smoke),
  7 in-tree tests for the schema version + migrate chain.

### Build
- `peregrine-coding-agent/Cargo.toml` — peregrine binary + peregrine-cli lib
- `native/Cargo.toml` — `peregrine-napi` cdylib (separate crate, depends
  on `peregrine` as path dep)
- `evals/jev-as-judge/Cargo.toml` — bench crate (separate, empty
  workspace, path-dep on modelfold)
- Rust 2021 edition, MSRV 1.94

### Substrate
- `apeiron` (path), `wirefold` (path), `kleis` (path), `iotadb` (path),
  `memoryfold` (path), `modelfold` (path, via memoryfold), `verdict`
  (consumed via memoryfold's RRSI), `telos` (referenced for Phase 2
  gate escalation, not yet wired), `conduit` (referenced for the event
  ledger wire format)

### Notes
- Peregrine extension install: `cp extensions/peregrine-*.ts ~/.pi/agent/extensions/`
  (or use `--extension <path>` on the pi command line).
- Peregrine CLI discovery: `peregrine` is expected in `$PATH`, or set
  `PTYKTOS_BIN=/path/to/peregrine`.
- Peregrine daemon: `peregrine serve [socket-path]` — defaults to
  `$PTYKTOS_SOCKET` or `~/.ptyktos/peregrine.sock`.
- Peregrine state migration: `peregrine migrate --repo <path> {status|upgrade|downgrade}`.
- Peregrine in-place upgrade: `cargo install --path .` (rebuilds the binary
  with the new version; the next cold-start auto-reconciles state).
