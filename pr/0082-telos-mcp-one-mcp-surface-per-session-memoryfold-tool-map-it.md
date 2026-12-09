# PR #82: telos-mcp: one MCP surface per session; memoryfold tool map (item 187, PR 2)

- Author: yokoszn
- State: closed (merged)
- Created: 2026-12-05T09:56:25Z
- Merged: 2026-12-05T10:44:05Z
- Closed: 2026-12-05T10:44:05Z
- URL: https://github.com/webfold-ai/telos/pull/82
- Head: feature/telos-mcp-surface @ 4f1626fd8658dde0a5cdb919cbd27fc2bc99ce99
- Base: main

## Body

## Item 187 PR 2: `telos-mcp`, the one MCP surface per session (stacked on #81)

Base is #81's branch so the diff is only this PR. `telos-hook` gains a lib target (`telos_hook::harness`) and a `telos-mcp` binary: harness tools served in-process; `sessions_list|sessions_timeline|session_get|usage_summary|events_summary` forwarded to `conduit-sessions serve` (conduit `src/sessions/mcp.rs:86,:127`; it opens its store per call); `webfold_folder_search|webfold_index_file_search|webfold_index_stats|webfold_index_update` forwarded to `webfold-mcp` (`src/bin/webfold_mcp.rs:144,:326,:359,:336`). Children are spawned on the first call that needs them; `initialize` and `tools/list` use static schemas and start nothing. Env: `TELOS_MCP_SESSIONS_BIN`, `TELOS_MCP_WEBFOLD_BIN`.
`telos-harness/src/session_io.rs` and `tests/session_io_floor.rs` no longer tell agents to use `memoryfold.*`; they name `webfold_folder_search`, `webfold_index_update|file_search`, `conduit.sessions_list|session_get`, `telos-session import` + `conduit-sessions ingest`, and the telos memory tool.

### Where the 13 memoryfold tools go (iotadb `src/bin/memoryfold_mcp.rs` tools() :943)
| memoryfold tool (line) | served by | difference |
| session_search :975 | NOT served for transcripts | `webfold_folder_search` (path:line passages, bounded read) works over allowed folders, but telos-mcp REFUSES the session-transcript root (`~/.claude/projects`, see the path policy below), so what a past session said is reached through conduit `sessions_list`/`session_get` (metadata) and the agentvfs mount. Named gap: no turn-level transcript search through telos-mcp |
| doc_index :965, doc_search :986 | `webfold_index_file_search`, `webfold_index_stats` (read a prebuilt index) | ACCEPTED AS IS (custodian decision). Not served: building an index (`webfold_index_update` needs a `seed_url`, a crawl, and is NOT forwarded: no crawl on the workstation), PageIndex heading-tree retrieval, journaling, byte ranges. Named gap only |
| memory_record :946, memory_recall :956, memory_forget :996 | no replacement shipped | The telos `memory` tool (`telos-agent/src/tools/memory.rs:566`) is an agent-loop tool whose store `load()` returns every record in a `Vec` (`telos-core/src/memory/store.rs:119`): the same in-process shape as memoryfold's replay, so it is NOT offered. Proposed home: the shared iotadb face (remote call), a later item, not this PR |
| claim_add :1001, claim_evidence :1010, claim_publish :1020, claim_withdraw :1032, claim_status :1037, claim_predict :1042 | nothing | RETIRED with memoryfold-mcp (custodian decision, per the owner's no-separate-memory-stores rule). The 30-day usage count cannot be taken: the session-io floor refuses transcript reads. No action is assigned to anyone else |
| import_orphans :1051 | nothing | RETIRED with memoryfold-mcp (same decision) |
Also exposed by memoryfold but outside the 13: `session_import`, `session_archive`, `session_facts`, `operately_sync`.

### Executed on CT591 (flock a server path (removed), -j2, offline cargo home; nothing on the workstation)
- `cargo test -j2 --offline --no-fail-fast -p telos-harness -p telos-hook`: telos-harness lib 69 passed; `session_io_floor` 15 passed; telos-hook lib 20, main 17, `telos_mcp` 5 passed (lists harness+session+search tools without spawning a child; a missing child is a tool error, not a crash; an unknown tool is a protocol error); other suites pass. ONE failure: `telos-harness/tests/git_path_classification.rs::permission_denied_prefixes_fail_closed` (line 328): CT591 runs as uid 0, which ignores the 0o700 the test relies on. Not touched by this PR; not re-run as non-root.
- `cargo build --release --offline -p telos-hook`: Finished, `telos-mcp` 1,636,272 bytes.
- RSS (VmRSS from /proc, same box, one process, stdin held open): telos-mcp cold (initialize + tools/list) 2,720 kB; after one `harness_state` call 2,848 kB; `telos-hook harness-mcp` cold 2,616 kB, after the call 2,616 kB. Baseline memoryfold-mcp 1-2.3 GB (owner's measurement; I never ran it). NOT measured: the forwarded children (`conduit-sessions`, `webfold-mcp`) were not built on CT591, so RSS after a forwarded query is unmeasured; they are separate processes spawned on first use.

### Config change that removes memoryfold-mcp (the owner applies it; nothing edited here)
1. `~/.claude.json`: delete the `"memoryfold": { "type": "stdio", "command": "/home/ctown/.local/bin/memoryfold-mcp", ... }` block (line ~5894) and change the `telos` block's `"command": "/home/ctown/.local/bin/telos-hook", "args": ["harness-mcp"]` to `"command": "/home/ctown/.local/bin/telos-mcp", "args": []`.
2. `~/.codex/config.toml`: delete `[mcp_servers.memoryfold]` / `command = "/home/ctown/.local/bin/memoryfold-mcp"` (lines 158-159) and add `[mcp_servers.telos]` with `command = "/home/ctown/.local/bin/telos-mcp"`.
3. Install `telos-mcp`, `conduit-sessions` (from `conduit/`, `cargo build --release --bin conduit-sessions` on the cluster) and keep `webfold-mcp` on PATH. `conduit-sessions` is NOT installed today.
Do not apply until the owner accepts the retirements and gaps above.

### Retirement of `~/.local/share/memoryfold` (1.9 GB: `memoryfold.kvlog` 465 MB, `store.jsonl` 1.2 MB, `archive/`, `harness/`)
No deletion by this PR or by me. Plan: (1) on the build box, copy the kvlog by pipe and stream-decode it with the `iotadb-log` reader (never replaying into RAM, never running a memoryfold binary) into JSONL documents (id, text, scope, source, time, status); (2) verify: events read == documents written + superseded/retracted counted, per-record content hash recorded; (3) index the JSONL with `webfold_index_update`/`webfold_index_ingest_json` and check a labelled sample of recall queries returns the source record; (4) only then the owner retires the original, which stays read-only until then. Claims are excluded until their home is decided.

Co-authored with Claude Sonnet 5.5. 🤖 Generated with [Claude Code](https://claude.com/claude-code)


### Review fixes (independent review 358bb672; executed on CT591)
- F1 timeouts: every forwarded tool is now read-only, so there is no long call. `webfold_index_update` (the only one advertising `timeout_seconds` up to 1800) is not forwarded; the remaining calls use the 120 s per-call deadline. A call that times out drops the child and the next call starts a fresh one; since nothing is written, no store is left half-written.
- F2 (R-C: no crawl or download on the workstation): `webfold_index_update` is not offered at all. `webfold_folder_search(dir)`, `webfold_index_file_search(path)` and `webfold_index_stats(path)` go through a path policy first: the path is resolved (`~`, relative to the working directory, symlinks, `..`) and refused when under `~/.ssh`, `~/.aws`, `~/.gnupg` or `~/.claude/projects` (session transcripts), when any component looks like a secret (`.env*`, `*.pem`, `*.key`, `*.p12`, `*.pfx`, `credential`, `secret`), or when outside the allow roots (`TELOS_MCP_ALLOW_ROOTS`, default: the working directory, `~/orca`, `~/projects`). The refusal never starts the child. It does not inspect files inside an allowed directory. Because transcripts are refused, the session-io floor text no longer sends agents to `webfold_folder_search` over a transcript root; it names `conduit.sessions_list`/`session_get`, the agentvfs mount and `webfold_index_file_search`.
- R1 environment: the forwarded children (`conduit-sessions`, `webfold-mcp`) inherit telos-mcp's whole environment unchanged. R2: each child is driven under one `Mutex`, so calls to the same child are serialised (a slow call blocks the next one to that child); the front process is single-threaded stdio anyway.
- Tests (CT591, `cargo test --no-fail-fast -p telos-harness -p telos-hook`): `telos_mcp` 5 passed, including the path-policy table (allow root, relative path, symlink escape, `..`, deny list, secret names), a refused path that never starts the child, and `webfold_index_update` returning a protocol error and absent from `tools/list`. Same single unrelated failure as before (`git_path_classification`, uid 0). Not measured again: RSS of the forwarded children.


### Re-check residual R4 (358bb672; executed on CT591, `telos_mcp` 7 passed)
Results are filtered before they reach the model, not only the starting path: any result line whose leading `path[:first-last]` has a secret component (`.env*`, `*.pem`, `*.key`, `*.p12`, `*.pfx`, `*credential*`, `*secret*`), a `.ssh`/`.aws`/`.gnupg` component or `.claude/projects` is dropped together with its indented snippet lines, and a note `[telos-mcp: N result line(s) dropped ...]` is appended. webfold has no exclude parameter in its schema, so the filter is on our side. Tests: a table of dropped and kept lines (count 6), and an end-to-end test with a stand-in `webfold-mcp` child (a small sh fixture) that answers with `proj/.env:1-1 API_KEY=abc` from a real `proj/.env` inside an allowed root: the model-facing text contains `proj/src/lib.rs` and the drop note, and neither `API_KEY` nor `proj/.env`. Limit: only lines that start with a path are recognised; a secret in a snippet of an allowed file is not detected.


### Last small fix (358bb672; CT591, `telos_mcp` 7 passed)
After a denied result line, following lines are also dropped until the next line that starts with a path token (a token with `/` or `.`, optionally `:first-last`), so an UNINDENTED snippet line such as `API_KEY=abc` after a denied `.env` result no longer leaks (table test). Stated limit: the filter works on the reported NAME; a symlink with an innocent name that points at a secret, or a secret with a harmless name, is not recognised in results (only the starting directory is canonicalised), and a secret in the snippet of an allowed file is not caught.

## Reviews (3)

### Review by yokoszn - COMMENTED - 2026-12-05T10:02:12Z

Independent read-only review (Hubert, not the author) of telos PR #82 at head 79c991b2b7… (telos-mcp + telos-hook lib). **Nothing built or run by me** (author: CT591 tests incl. 3 telos_mcp, RSS 2.7-2.8 MB for telos-mcp; I did not re-measure). Verdict: **the design is sound and the 13-tool map is complete and honest; two real problems and two risks.**
Verified by reading: tools are static (`initialize`/`tools/list` spawn nothing; test asserts both children `None`); children (`conduit-sessions serve`, `webfold-mcp`) spawn on first use; a missing child is a tool error, an unknown tool a protocol error; a wedged child is dropped and respawned. Tool map vs the PR table: session_search -> folder_search; doc_index/doc_search -> index_update/file_search/stats (PARTIAL, PageIndex tree gap named); memory_record/recall/forget -> not offered (named); claim_* x6 and import_orphans -> gaps named: that is all 13 memoryfold tools, none hidden. The gaps are stated, not papered over.
Findings:
F1 timeout mismatch (bug): `StdioSpec.timeout_ms = 120_000` for every child call, but `webfold_index_update` advertises `timeout_seconds` up to 1800 (and depth 20, max_pages 10000). A crawl longer than 120 s makes `call_tool` return Err, the code then drops the child (`*guard = None`) killing the crawl mid-write of the JSONL artifact. Per-tool timeout, or cap the schema at what the transport allows.
F2 workstation fetch/crawl and path reach: `webfold_index_update` crawls an arbitrary `seed_url` from the workstation process, which is exactly what the new owner rule R-C (PR #83) forbids for shell commands, but MCP tools are not covered by the gate; and `webfold_folder_search(dir=...)` / `index_update(path=...)` take arbitrary directories/paths. I cannot tell from this PR whether `webfold-mcp` refuses secret files (.env, keys, ~/.ssh) or paths outside the project; the telos read floor does not see MCP calls. Please state that boundary or add an allow/deny list in telos-mcp before forwarding.
R1 (risk) both children inherit the full environment (`env: BTreeMap::new()` adds nothing but the spawn does not clear it) and are resolved through PATH (`TELOS_MCP_*_BIN` overrides); acceptable for a local tool, but name it.
R2 (risk) a Mutex is held across the blocking child call: two concurrent tool calls to the same child serialise, and a slow crawl blocks sessions queries only in the same child; fine, just be aware.
Note on the PR body: it assigns actions to "Hubert" (the 30-day claim usage count; data-migration verification by 06:00 Sun). I have not accepted those; ask me through an item if you want me to own them.
Not run by me: any build, test, RSS measurement, the forwarded children.

### Review by yokoszn - COMMENTED - 2026-12-05T10:16:09Z

Independent read-only re-check (Hubert) of telos PR #82 at head 288f8fab2d… against my earlier findings. **Nothing built or run by me** (author: telos_mcp 5 passed on CT591).
- F1 (120 s transport timeout vs a 1800 s crawl): RESOLVED by removal: `webfold_index_update` is no longer registered or forwarded (a test asserts it is absent and a call to it is refused), so no remaining tool advertises a duration beyond the 120 s child timeout. (`webfold_folder_search` with `semantic:true` on a very large folder could still exceed 120 s; then the child is dropped and respawned, as before.)
- F2 (arbitrary paths / crawl from the workstation): PARTLY RESOLVED. The crawl tool is gone, so telos-mcp no longer exposes a fetch from the workstation. `webfold_folder_search(dir)`, `webfold_index_file_search(path)` and `webfold_index_stats(path)` now go through `path_policy`: the path is resolved (`~`, relative to cwd, symlinks, `..`) and replaced by its canonical form before the child sees it, must lie under an allow root (cwd plus `TELOS_MCP_ALLOW_ROOTS`) and outside a deny list (`~/.ssh`, `~/.aws`, `~/.gnupg`, `~/.claude/projects`, names starting `.env`, `*.pem`, `*.key`, `*credentials*`, `secrets`). The author's test covers allow roots, the denied names, an out-of-root path and a symlink escape; I did not run it.
- REMAINING (the PR states it, so I am confirming it is real): the policy gates the ROOT path only; "it does NOT inspect what an allowed directory contains". A `.env`, key or credentials file INSIDE an allowed directory (for example `proj/.env` under the cwd) is still read by webfold's folder search and returned as a snippet, because the deny list never sees the files the child walks. If you want the deny list to hold for contents, filter the child's result lines (`path:first-last`) against the same deny rules in telos-mcp, or pass an exclude list to webfold if it supports one. Until then the secrets floor is enforced for the starting path, not for the search results.
- Named gap accepted: turn-level transcript search through telos-mcp is gone (the `~/.claude/projects` deny), floor text now points at conduit `sessions_list`/`session_get`, the agentvfs mount and `webfold_index_file_search`.
- #81 (separately): the body now carries the Cargo.toml path-dep/[patch] disclosure; that matches what I found.
Not run by me: any build, test, or the forwarded children.

### Review by yokoszn - COMMENTED - 2026-12-05T10:36:34Z

Final narrow re-check (Hubert) of telos #82 at 41aa8b061b…, read-only; **nothing built or run by me** (author: telos_mcp 7 passed).
- **R4 (results filtered): FIXED for the stated case.** The webfold child's output goes through `drop_denied_results` (applied to the forwarded webfold tools only; the sessions child is untouched). For each non-indented line it takes the first token, strips a trailing `:first-last`, and if the path contains `/` or `.` and is lexically on the deny list (secret-named component such as `.env*`/`*.pem`/`*.key`/`*credential*`/`*secret*`, `.ssh`, `.aws`, `.gnupg`, `.claude/projects`) it drops that line and the indented continuation lines that follow, then appends `[telos-mcp: N result line(s) dropped: ...]`. Tests: a mixed raw result (6 dropped, allowed lines and README kept, nothing dropped means no note) and an end-to-end case through the fake child where `proj/.env:1-1 API_KEY=abc` never reaches the model.
- **Limits I see, beyond the stated one (secret inside an allowed file's snippet):** (1) the filter is lexical on the REPORTED name: a symlink with an innocent name inside an allowed root that points at a secret is not recognised (webfold reports names, not targets; the root-path check canonicalises, the result filter does not). (2) A snippet continuation line that is NOT indented is treated as an ordinary line, so it ends the dropping and is kept: after a denied `proj/.env:1-3 ...` line, a snippet line at column 0 such as `API_KEY=abc` is not dropped (token has no `/` or `.`). The tests use indented snippets. (3) A result format that does not start with a path (e.g. a stats or JSON shape) is not filtered ("lines that do not start with a path are kept").
## Merge-ready from my side?
- **#83 (510742ff): yes, no blocking finding.** R1-R3 fixed as above. Two items to take or accept: `orchestration send` over the cap can re-open a worker; the `comm == "orca-provider-exec"` test is dead (15-char comm), harmless.
- **#82 (41aa8b06): yes, no blocking finding**, with the three result-filter limits above recorded as known (the stated one, symlink names, unindented continuation lines). If you want the filter to hold for contents, that is a separate change.
- **#81: I cannot say for this head.** I did not re-read #81 at 9bb94c90; my only check was the earlier body (the Cargo.toml path-dep / `[patch]` disclosure matched what I had found). Treat my merge-ready as #83 and #82 only.
Not run by me: any build or test of the telos crates, the hook binary, live tool calls, or #81's current diff.

## Review comments (0)

## Issue comments (0)
