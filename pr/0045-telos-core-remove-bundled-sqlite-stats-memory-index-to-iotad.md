# PR #45: telos-core: remove bundled SQLite (stats + memory index to iotadb-log), gate the graph (RUSTSEC-2026-0459)

- Author: yokoszn
- State: closed (merged)
- Created: 2026-11-29T06:46:52Z
- Merged: 2026-11-29T06:58:48Z
- Closed: 2026-11-29T06:58:48Z
- URL: https://github.com/webfold-ai/telos/pull/45
- Head: yokoszn/no-bundled-sqlite @ 005c27619900cd57ec1aa66e28c0ceed190e6a54
- Base: main

## Body

## What

Removes bundled SQLite from every telos dependency graph (RUSTSEC-2026-0459 / CVE-2026-119375, `libsqlite3-sys` < SQLite 3.54.0). Per the owner rule — SQLite is test-only and is removed, not version-bumped — `rusqlite` is gone, not upgraded. Durable derived state now lives in `iotadb-log`, the crate `telos-harness` already stores keyed harnesses in (same rev, `d3b8214`).

Terminal handle: Hubert worker `eceff5bd` (task `task_3a7f8aaf6633`). Operately task: none yet.
Branch: `yokoszn/no-bundled-sqlite`, based on main `10c702f8` (after #42/#43/#44 merged). Does not touch `telos-policy`; dependency changes are in separate commits (headroom, then telos-core, then the gate, then the #44 exception).

## Evidence — `cargo tree`, before and after (build box, same seed lock)

Before (main `c28a7c1`, `cargo tree --workspace -i libsqlite3-sys -e normal,build`):

```
libsqlite3-sys v0.30.1
└── rusqlite v0.32.1
    └── telos-core v0.1.0
        ├── telos-agent v0.1.0
        │   └── telos-runtime v0.1.0
        └── telos-runtime v0.1.0
```

After (this branch): `cargo tree --workspace -i libsqlite3-sys -e all` -> `error: package ID specification libsqlite3-sys did not match any packages`. `telos-core`'s normal+build deps now include `iotadb-log` and no SQLite crate.

`cargo deny check advisories` (cargo-deny 0.20.2, default config; the repo has no deny.toml): `RUSTSEC-2026-0459` appears on main (2 hits, `libsqlite3-sys`) and **0** on this branch. The remaining advisory errors are identical on both and unrelated (two `rsa` timing/Marvin vulnerabilities; `chrono`, `chrono-tz`, `humantime`, `smartstring` unmaintained).

## Map of every SQLite use in telos

| Where | Was | Now |
|---|---|---|
| `telos-core/src/stats/sqlite.rs`, `sqlite/retain.rs` (stats store, retention, reclaim) | `rusqlite` bundled | typed ordered tables + one `iotadb-log` file (`derived_log.rs`, `stats/table.rs`) |
| `telos-core/src/memory/index.rs` (derived memory index) | `rusqlite` bundled | `BTreeMap` rows + one `iotadb-log` file |
| `telos-runtime .../intent/stats_cmd.rs` | read SQL columns | reads typed rows (`StatsStore::rows`) |
| `headroom/` (own workspace) `ccr/backends/sqlite.rs` | optional `rusqlite 0.40` bundled behind the non-default `sqlite` feature, no caller | backend, feature and dependency deleted |
| `telos-agent/src/bin/telos-session.rs` (#44) | runs the system `sqlite3` CLI, no linking | unchanged; its gate's `telos-core` exception is now empty |
| `telos-policy/vendor/prism` | vendored, own lock | does **not** link SQLite: its `Cargo.lock` has no `libsqlite3-sys`/`rusqlite`; the only hit is a docker-compose comment. It is excluded from the workspace, so not in the shipped graph |
| `margin/*` locks | — | no `libsqlite3-sys` in either committed lock |

## Migration of existing user data: none needed (and why)

Both SQLite files were **derived**: `intent stats` runs `rebuild` (which drops all nine tables first) from `--events` on every call, and the memory index states it is rebuildable from the authoritative `.jsonl` files. So no `sqlite3` child-process import was written — there is nothing in those files that is not recomputed. An old `stats.db` is detected by its magic bytes: `StatsStore::open` replaces it, `open_read_only` refuses it by name without touching it; the memory index replaces it on open. SQLite is never read or linked.

## Behaviour kept, behaviour changed

- Kept: the canonical dump is byte-identical in format (tables in PK order, explicit nulls) and the file store and in-memory store dump identical bytes (test). Rebuild order-independence, refusal-not-approximation, session payload measurement (bytes, `NULL` = 0), `receipts` never deleted by a ceiling, `search` is a literal case-insensitive substring match with the empty needle refused.
- Replaced: `VACUUM`/freelist semantics. `StoreBytes` is now `{file, dead}`; `dead` is superseded/deleted payload bytes (the freelist analogue). `reclaim_idle` takes an exclusive advisory `flock` (retried 500 ms) and rewrites live rows to a sibling file then renames; every open holds the lock shared, so an open store refuses the reclaim as `NotIdle`. `NothingToReclaim` now carries `reclaimable_bytes`. Still an operator precondition: a process that ignores `flock`.
- Removed public API: `StatsStore::connection()`, `StoreBytes{page_size,page_count,free_pages}`. **Downstream impact:** repos that pin telos by rev and call these will not compile when they re-pin (nothing in this repo outside `telos-core` used them; I did not audit other repos).
- `session_payload_plan` no longer reports `EXPLAIN QUERY PLAN`; it states the range-scan access path, and a test (`a_session_scan_is_a_key_range_…`) shows `s1` does not read `s10`'s rows.

## Tests

- `cargo test -p telos-core`: 397 lib tests (127 in `stats::`/`memory::` before adding mine; new: file-store replay = memory dump, legacy SQLite file replaced / refused, delete→dead bytes→reclaim only when idle→nothing-to-reclaim, session scan is a key range, a bad batch appends nothing) + all integration tests pass.
- **Gate**: `telos-core/tests/no_sqlite_in_the_graph.rs` — `cargo metadata --all-features`, walks `normal`+`build` edges from every workspace member (dev-only edges allowed, so a test-only SQLite fixture remains possible), for the root workspace and for `headroom/`; plus a self-test that the walk sees normal/build edges and skips dev edges. It is a plain `cargo test -p telos-core` test (the repo has no CI workflows or `deny.toml`). The #44 manifest-scan gate still passes with an empty exception list.
- Control catalog: `ctrl-w32-k8-needle-becomes-a-pattern` re-aimed at the new matcher; `ctrl-w20-ct4-rebuild-determinism` lost its "no primary-key order" edit (PK order is structural now) and takes `store.reset()` removal instead, and the determinism test now includes two tool rows so that dropping the `seq` sort is actually caught (I checked the old test did **not** catch it once PK order became structural). Path/argv sets are unchanged, so the frozen registration digest is unchanged. I did not run the control runner itself.

## What I could not verify

- `telos-runtime` does not compile on main **or** on this branch (`missing field gateway_base_url` in `EndpointCtx`, 4+1 errors, identical counts at base), from floating git dependencies — unrelated. So `stats_cmd.rs` (rewritten to read typed rows) type-checks with no new error but its own tests could not run.
- `Cargo.lock` is not committed; builds used a seed lock from the box (`telos-base`) because `Ptyktos/modelfold` HEAD no longer builds. The lock will change (iotadb-log added to `telos-core`'s edges, `rusqlite`/`libsqlite3-sys`/`cc`-for-sqlite dropped). **Sequencing with the AGPL history purge** (new tip `9b939f4f`): this PR is based on `10c702f8`; if the purge lands first, rebase rather than merge — the diff is confined to files the purge does not touch.
- A single log record is capped at 1 GiB by `iotadb-log`; the rewrite chunks to 32 MiB, but one `rebuild` commit is one record (a rebuild of events that large would be refused loudly, not corrupted).

## Merged is not delivered

main head before: `10c702f8da1d0b939f1ef2afd9161a7d03ef0a59`. Not merged; re-read main's head after merge.

🤖 Generated with [Claude Code](https://claude.com/claude-code)

## Reviews (0)

## Review comments (0)

## Issue comments (0)
