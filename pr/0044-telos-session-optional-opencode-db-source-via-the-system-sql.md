# PR #44: telos-session: optional opencode-db source via the system sqlite3 CLI (no linked SQLite)

- Author: yokoszn
- State: closed (merged)
- Created: 2026-11-29T03:01:14Z
- Merged: 2026-11-29T03:12:46Z
- Closed: 2026-11-29T03:12:47Z
- URL: https://github.com/webfold-ai/telos/pull/44
- Head: yokoszn/opencode-db-source @ 96b6835d8983f17b7e8608aa75521d2fb3312c5b
- Base: main

## Body

Adds opencode's current store, `opencode.db`, as an **optional** `telos-session` source, read without linking SQLite. Stacked on #40 (base branch `yokoszn/codex-opencode-real-formats`: it reuses that PR's per-message conversion); retarget to `main` once #40 merges. Not merged.

Terminal handle: `orca_session_id:3de51650-80cc-47dd-8f49-46f6a468ebb8` (dispatch `ctx_677c6232d34c`). Operately task: none yet.

## What it does
- `telos-session discover --with opencode-db` adds one row per session in `~/.local/share/opencode/opencode.db` (`path` = `<db>#<session id>`); without the flag nothing changes (off by default). `telos-session import --from opencode-db --file '<db>#<id>'` emits the same canonical records as the legacy `storage/` importer (one `opencode_message` for both: the message and part JSON have the same shape in the files and in the `message.data` / `part.data` columns).
- The reader runs the system `sqlite3` as a child process: `-readonly -json`, FIXED queries (the only interpolated value is a session id that passed `[A-Za-z0-9_-]{1,128}`), no shell, argv elements only, the db path must be absolute, an existing `*.db` file, a 60 s timeout (child killed) and a 256 MiB output cap. It names only the `session`, `message` and `part` tables; the file also holds credential tables, which no query touches.
- No `sqlite3` on PATH: `discover` and `import` print `opencode-db: unavailable: sqlite3 not installed` and emit nothing, exit 0.
- Messages are read by selected fields (`json_extract`), not whole `data`: one real message row is 2.7 MB and `sqlite3 -json` needed 2m30s to quote it (the first version timed out on that session).
- Records go through the same redaction as every source: conduit redacts on write, fail-closed (this PR changes no service code).

## Gates
- Box: `cargo test -p telos-agent --bin telos-session` 23 passed; `cargo clippy -p telos-agent --bin telos-session --tests` no warnings. The box has no `sqlite3`, so there the synthetic-DB test prints `SKIPPED` (labelled). I ran the same test binary here where sqlite3 exists: the 3 DB tests pass, including a 3 MB message row that must import in under 10 s. (3 other tests in that binary fail only because it was built on the box and reads box paths; they pass on the box.)
- Gate against linking SQLite (`no_linked_sqlite_tests`): fails if any workspace manifest other than `telos-core` depends on `rusqlite`, `libsqlite3-sys` or another SQLite binding, or if this source file uses one.

## Finding that needs a decision
`telos-core` already depends on `rusqlite` with `features = ["bundled"]` (statistics in `stats/sqlite*.rs`, the memory index in `memory/index.rs`), and `telos-agent`, hence the `telos-session` binary, depends on `telos-core`. So SQLite IS linked into `telos-session` today, independent of this PR. That conflicts with the owner's rule to remove bundled SQLite from production dependencies; it is not removable in a small PR (it is the stats and memory-index store, and the manifest comment says peregrine-agent pins the same `rusqlite` 0.32). The gate therefore names `telos-core` as the one pre-existing exception so the set cannot grow; a "no rusqlite anywhere in the tree" test would fail at base.

## Real data (this machine; counts only)
| source | importer | local store | sessions on disk | sessions in `opencode.db` not in `storage/` | records | usage records | tokens parsed |
|---|---|---|---|---|---|---|---|
| opencode (legacy) | `--from opencode` | `~/.local/share/opencode/storage` | 772 | | | | |
| opencode-db (new) | `--from opencode-db` | `~/.local/share/opencode/opencode.db` | 18 | 18 (none overlap; 2026-11-24 to 2026-11-25) | 6,133 | 1,621 | 390,713,918 |

The 390,713,918 tokens equal the sum of the db's own assistant-message token fields (1,627 assistant messages; 1,621 have non-zero usage), checked with sqlite3 directly. The coordinator expected 2 newer sessions; there are 18.

## Not covered
- Tool output and message text are not size-limited per record here (the service and the ingest size cap handle it).
- Newer opencode versions' `session_message` table (empty here) is not read.

🤖 Generated with [Claude Code](https://claude.com/claude-code)

## Reviews (0)

## Review comments (0)

## Issue comments (0)
