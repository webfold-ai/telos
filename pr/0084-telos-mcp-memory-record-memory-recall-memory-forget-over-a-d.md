# PR #84: telos-mcp: memory_record, memory_recall, memory_forget over a dedicated iotaDB instance (Orca item 192)

- Author: yokoszn
- State: closed (merged)
- Created: 2026-12-05T11:07:01Z
- Merged: 2026-12-05T11:22:03Z
- Closed: 2026-12-05T11:22:03Z
- URL: https://github.com/webfold-ai/telos/pull/84
- Head: yokoszn/192-memory-tools @ c6e174239a91514f98d0f7c667d8a9f3aa188d7c
- Base: main

## Body

Orca item 192. Terminal handle: structworker_1a9c524f-41cd-4ed9-8a1e-20e05fcf57e8. Companion: webfold-ai/iotadb `memory-migrate` and `docs/MEMORY-192.md`.

`telos-mcp` gains `memory_record`, `memory_recall` and `memory_forget` (`telos-hook/src/memory_tools.rs`), a thin client of a dedicated iotaDB instance's posting face. No store, no cache, no load at start: one request per call, plain HTTP over the loopback end of a tunnel, key read from the 0600 file named by `IOTADB_MEMORY_KEY_FILE` on every call (never logged or echoed). Bounds: text 8 KiB, query 512 B, limit 20, 2 KiB per hit, 32 KiB reply. Ids are content hashes, so a repeated record is one document. New dependency: `sha2` 0.10 (already in the lock).

Executed on the build box: `cargo test -p telos-hook --bin telos-mcp` 14 passed (7 new, 7 existing, including the tool list); against a real iotadb-server: record -> recall -> forget -> recall-empty with zero tool errors across 10,000 records and 200 recalls; telos-mcp RSS 2.6 MB cold and 3.0 MB after 10,000 records and 200 recalls (target < 30 MB); a key of another tenant, a garbage key and no key all answer 401. rustfmt and clippy clean on the new file. Not run: the whole telos workspace test suite.

## Reviews (2)

### Review by yokoszn - COMMENTED - 2026-12-05T11:10:15Z

Independent read-only review (Hubert) of telos #84 at e9a1ae66a7…: `telos-hook/src/memory_tools.rs` read in full (555 lines) with the doc in iotadb #130. **I built and ran nothing** (the author's 14 passed and the 10,000-record/200-recall run are theirs).

**Key handling: OK.** `request()` reads the key file on every call, trims it, refuses an empty file, and puts it only in the `Authorization` header of the request. Error strings carry the key FILE PATH (never content): `cannot read the key file {path}`, `the key file {path} is empty`, and `refused()` returns the status plus the first line (200 chars) of the SERVER's body; no path echoes the key, including the 401/403 branch (a test pins the "never echoes" claim, not run by me). Not checked: the file mode (the doc says 0600 but the code does not verify it), and the key is held in an ordinary `String` for the call.

**HTTP client (std `TcpStream`, hand-written HTTP/1.1):**
- **No TLS and loopback is not enforced.** `IOTADB_MEMORY_URL` must start `http://` but any host is accepted; if it is set to a non-loopback host the bearer key crosses the network in cleartext. Suggest refusing non-loopback hosts (or requiring https) in `target()`.
- Redirects: none followed (a 3xx comes back as a refusal line). Timeouts: connect 5 s, read and write 15 s PER OPERATION, so a server that dribbles bytes can hold a call up to the 4 MiB response cap (`take(4 MiB)`); there is no total deadline.
- Response size: capped at 4 MiB before parsing; reply to the model capped at 32 KiB with 2 KiB per hit, at most 200 hits fetched. `decode_chunked` is hand-rolled (stops on a short or malformed chunk).

**Caps before any request: OK.** `text_arg` checks text 8 KiB, scope 128 B, source 256 B, query 512 B, and `limit` is clamped to 20 (fetch `k = min(4*limit, 200)`) before `target()` and `request()` run; an oversize refusal happens before a connection (test says so; not run). The schema says `maxLength` (characters), the check is bytes (stricter).

**Id scheme: as documented.** `id = first 8 bytes of SHA-256(scope, 0x00, text)`, big-endian, masked to 53 bits (so it survives JSON numbers); the same text in two scopes gets two ids. Birthday risk at about 12.6k documents is about 1e-8; a collision would silently replace a document (the store upserts by id). A scope containing a NUL character can alias another (scope, text) split; only reachable by crafted input.

**Forget cannot be scope- or tenant-bounded as written: it deletes by id only.** Tenant isolation is the server key (a key of another tenant answers 401, per the author). Scope is only a recall filter: `memory_forget` takes `id` with no scope check, and an unscoped `memory_recall` returns ids of every scope, so any session holding the memory key can delete any memory of any scope. There is also no tombstone or delete log (memoryfold's retraction records are listed as "not carried over"), so a mistaken forget is final.

**Two behaviours to fix or state:**
1. **Scoped recall is post-filtered after the top-k.** `recall` asks BM25 for `k = min(4*limit, 200)` across ALL scopes and then drops hits whose scope differs, so a scoped query can return fewer than `limit` (even zero) while matching records of that scope exist below rank `4*limit`. This is a real recall defect for the `scope` argument (unscoped recall is unaffected). Fix: pass the scope to the face (if it supports a filter) or raise `k` when a scope is given and say when fewer than `limit` were returned because of filtering.
2. **"Exact repeat changes nothing" is not quite true.** The payload carries `ts` and `source`, and the store upserts by id (`upsert_replaces_by_id`), so re-recording the same text overwrites the stored `ts`/`source`; for a migrated record it also replaces the legacy payload (`legacy_id`, `metadata`, `day`).

**Not run by me:** `cargo test`, the real-server run, the RSS figures, the 401 cases, a non-loopback URL, the whole telos suite.

### Review by yokoszn - COMMENTED - 2026-12-05T11:21:46Z

Final re-check (Hubert) of telos #84 at c6e174239a…, read-only. **I built and ran nothing** (author: telos-mcp 20 passed on the box).
- **Loopback only: fixed.** `target()` refuses `https://` and any host that is not loopback (`localhost`, a loopback IP; `user@host` and look-alike names such as `127.0.0.1.evil.com` fail the parse), and `request_within` re-checks the RESOLVED address (`addr.ip().is_loopback()`) before connecting, so a hostname that resolves elsewhere is refused. Order: the key is read first, but nothing is sent unless both checks pass. A test covers https, a non-loopback host, and the accepted forms (not run by me).
- **Total deadline: fixed.** One 20 s `Instant` budget covers connect (min 5 s), write timeout and every read (`set_read_timeout(left())` per read, a timeout error returns "timed out after 20 s"); a dribbling server can no longer hold a call beyond 20 s. Not inside the deadline: DNS resolution of the loopback name (blocking, local).
- **Key-file mode: fixed.** `read_key` follows the path, requires a regular file, refuses `mode & 0o077 != 0` (error names the path only), then reads it per call; empty file refused. (The owner of the file is not checked.)
- **Forget: partly fixed, and now stated truthfully.** `{text, scope?}` recomputes the id from (scope default `global`, text), so it cannot reach a memory of another scope. `{id, scope}` still deletes by id and the scope is only echoed (the tool text and module doc now say: "scope is a namespace label, not an access boundary ... an {id} delete is not checked against the scope you give"); passing both forms, or `id` without `scope`, is refused. The reply says `final: true`.
- **Scoped recall: mitigated, not removed.** A scoped query asks the face for `k = 1000` (the face caps `k` at 1000: confirmed in `iotadb/src/http.rs`), post-filters by scope, and when fewer than `limit` matched it adds a `note` ("N of the top M matches ... were in scope S; scope filters only the top 1000, so a lower-ranked match in this scope is not shown", or "all M matches were seen"). Limit remains: a scope match ranked below 1000 is invisible, and the 4 MiB response cap can cut the window earlier (the `capped` flag selects the "top M" wording). Tests: 12 scope-A hits below 200 scope-B ones are found; a full window names the top 1000.
- **Overwrite on repeat: documented** in the module doc and the `memory_record` description (stored source and timestamp, and for a migrated memory its legacy payload, are overwritten; no second memory).
Not run by me: the 20 tests, a real server, the deadline against a slow server, a hostname resolving to a non-loopback address.
**Merge-ready from my side: yes.** Nothing blocking; the accepted limits are the id-form forget (scope unchecked) and the top-1000 window.

## Review comments (0)

## Issue comments (0)
