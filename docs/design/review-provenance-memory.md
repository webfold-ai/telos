# Review-provenance team memory

Status: **design only** (Orca item 366, first slice). No implementation is proposed here beyond the
contract; no gate was run for this page.

Surface read at: `webfold-ai/telos` `main`, commit
`6fdc4c4ae5e49630773bccf263609584a42e25a2`, read on 2026-12-11. Every `file:line` below refers to
that tree. The iotaDB face is cited from `webfold-ai/iotadb` at
`522a72c8358f6ca5bc6e2d71ffc4c48c2736030f` (`src/http.rs`, `src/posting_durable.rs`), read the
same day.

## 1. The gap this closes

Team memory with provenance was the named gap in the item-360 competitor comparison. Two facts in
this tree explain it:

- The per-checkout memory CLI keeps its data inside the checkout: `<repo>/.ptyktos/memory.kvlog`,
  joined from the repository path at `src/store.rs:135-136` (layout at `src/store.rs:1-15`, in
  `webfold-ai/peregrine-agent`). A second checkout of the same repository is a second store.
- The shared memory the telos hook speaks to has `scope`, and the module says exactly what it is:
  "Scope is a namespace, NOT an access boundary" (`telos-hook/src/memory_tools.rs:15-16`). It is a
  label, not an identity, and nothing in a record says where the knowledge came from.

So review knowledge is stranded in the checkout that recorded it, and no record can answer "why do
we believe this?" or "who knows this file?". This design keeps the existing three tools and the
existing iotaDB posting face, and adds a provenance tuple that is required, keyed, recallable,
rankable and retractable.

## 2. The surface today

### 2.1 The tools (`telos-hook/src/memory_tools.rs`)

Registered in `telos-hook/src/telos_mcp.rs:314` (`memory_tools::specs()`) and dispatched at
`telos-hook/src/telos_mcp.rs:321-322`; `memory_tools.rs:57-60` is the name predicate.

| Tool | Arguments today | Reply today | Anchor |
| --- | --- | --- | --- |
| `memory_record` | `text` (required, 8 KiB), `scope` (default `global`, 128 B), `source` (256 B) | `{id, scope, durable: true}` after the face accepted the write | schema `:66-74`, body `:321-342` |
| `memory_recall` | `query` (required, 512 B), `scope`, `limit` (1..20, default 8) | `{memories: [{id, score, scope, source, ts, text}], truncated}`, plus `note` when a scope post-filter left fewer than `limit` | schema `:75-83`, body `:344-421` |
| `memory_forget` | `{text, scope?}` or `{id, scope}` | `{id, scope, forgotten, final: true}` | schema `:84-92`, body `:423-457` |

The record is the payload, not the row. `memory_record` computes
`id = memory_id(scope, text)` (`:333`, function `:48-55`) and sends one NDJSON line
`{id, text, payload}` (`:335`) to `POST /memory/posting/ingest` (`:337`); the payload is
`{scope, source, ts, text}` (`:334`). `memory_recall` asks `GET /memory/bm25` (`:365`) and rebuilds
its answer from the payload (`:409`). `memory_forget` posts `{id}` to `/memory/posting/delete`
(`:443`).

`memory_id` is the first 8 bytes of `SHA-256(scope ‖ 0x00 ‖ text)`, big-endian, masked to 53 bits
(`:48-55`), with pinned vectors in the tests (`:558-559`). The exact-repeat rule follows from it: the
same text in the same scope is the same id, so a repeat upserts the stored source and timestamp
rather than adding a record (module doc `:18-19`).

### 2.2 The face (`webfold-ai/iotadb`)

The memory tools are a thin client of a dedicated iotaDB instance: "No memoryfold store, no
per-session load, no new face" (the item-192 design note; `docs/MEMORY-192.md` is **not** in this
repository at the sha above, so the module doc at `telos-hook/src/memory_tools.rs:1-22` is the
in-repo record).

- A document is `PostingDoc { id: u64, text: String, payload: String }` - "the text that is
  tokenised and ranked, and an opaque payload returned with a hit" (`src/posting_durable.rs:55-59`).
- The store keys on the table name and the `u64` id: `upsert` by id (`src/posting_durable.rs:279`),
  `delete` by id (`:294`), journaled before it is applied.
- A ranked hit is `Hit { id, score, payload }` (`src/posting_durable.rs:63-66`) - **no text**. The
  HTTP route writes `{"id":…,"score":…,"payload":…}` (`src/http.rs:551-555`, handler
  `src/http.rs:556`).
- Routes: `POST /:table/posting/ingest` (`src/http.rs:800`), `POST /:table/posting/delete`
  (`:801`), `DELETE /:table/posting` (`:802`), `GET /:table/bm25` (`:803`),
  `GET /:table/search` (`:804`), `GET /:table/search_prefix` (`:805`). There is no get-by-id or
  scan route.

Two consequences shape this design: the face indexes `text` but returns only `payload`, and the only
bounded read of a posting table is BM25 (`k` 1..=1000, `src/http.rs:561-567`).

## 3. The provenance tuple

### 3.1 Definition and normalization

A review memory carries exactly five fields:

| Field | Meaning | Normal form (what enters the key) |
| --- | --- | --- |
| `repo` | the repository, independent of where it is checked out | `host/owner/name`, lowercased, from `git remote get-url origin`: `https://`, `ssh://` and scp-like forms all normalize to the same string, a trailing `.git` is stripped (e.g. `github.com/webfold-ai/telos`) |
| `pr` | the pull request | decimal string, no `#`, no URL (`"1234"`; a number is normalized to it) |
| `file` | the reviewed file | repo-relative POSIX path, no leading `./`, no `..` segment; an absolute path is refused |
| `reviewer` | who reviewed | the review login, lowercased |
| `date` | when the review was submitted | UTC calendar date, `YYYY-MM-DD` |

`repo` comes from the remote, never from the working directory: the same repository checked out at
two paths yields one `repo`. `file` is the opposite guard - it must be relative, because an absolute
path embeds the checkout path and would put the per-machine component straight back into the key.

### 3.2 The record contract

`memory_record` gains two optional arguments:

```
memory_record {
  kind?: "note" | "review",     // default "note": today's behaviour, unchanged
  text: string,                // required, as today
  provenance?: {               // REQUIRED when kind = "review"
    repo: string, pr: string, file: string, reviewer: string, date: string
  },
  scope?: string,              // ignored for review records: the scope is derived (section 4)
  source?: string              // optional, as today
}
```

- `kind: "review"` is the only path that may claim review provenance, and it is **refused** unless
  all five fields are present, non-empty and in normal form. The miner (the PR-review producer on
  the peregrine-agent side) always records with `kind: "review"`; a plain note keeps today's
  contract, id and payload, so no existing caller changes behaviour.
- The refusal names the field and makes no request:

  - `review memory refused: provenance is missing \`reviewer\`` (one message per missing field)
  - `review memory refused: provenance.repo must be host/owner/name, not a filesystem path`
  - `review memory refused: provenance.file must be repo-relative`
  - `review memory refused: provenance.date must be YYYY-MM-DD`

- The stored payload becomes
  `{scope, source, ts, text, provenance: {repo, pr, file, reviewer, date}}`; every recall hit that
  has provenance echoes it.

## 4. The key: how the tuple keys the record, and the second checkout

### 4.1 What changes in the key

| | Today | For a review record |
| --- | --- | --- |
| id preimage | `scope ‖ 0x00 ‖ text` (`memory_tools.rs:48-55`) | `"review" ‖ 0x00 ‖ repo ‖ 0x00 ‖ pr ‖ 0x00 ‖ file ‖ 0x00 ‖ reviewer ‖ 0x00 ‖ date ‖ 0x00 ‖ text` |
| id | `SHA-256(...)[0..8] & (2^53-1)` | the same truncation and mask over the wider preimage |
| scope label | caller-chosen (today's hook); the per-checkout CLI store has no scope | `repo:<repo>`, derived from the remote |
| store | per checkout: `<repo>/.ptyktos/memory.kvlog` (`peregrine-agent src/store.rs:135-136`) | the shared instance the hook already uses (`memory_tools.rs:1-4`) |

**The per-machine component that leaves the key is the checkout path.** In the checkout-bound store
the store itself is identified by the directory it sits in (`peregrine-agent src/store.rs:135-136`); in the shared
instance the only thing that could still tie a record to one machine is a path in the id or in the
scope. The new preimage contains no path: `repo` is the remote identity, `file` is relative, and the
scope is `repo:<repo>`. A second checkout of the same repository computes the same `repo` from the
same origin URL, therefore the same scope and the same id for the same tuple and text, and a scoped
recall against the shared instance returns the record. Nothing is copied between checkouts; the
record was never in one.

The fields are joined with `0x00` and each is validated to be non-empty and free of `0x00`, so the
preimage is unambiguous. Different tuples are different ids; the same tuple and text is one record
(an upsert, as today).

### 4.2 Why not put the tuple in `scope`

`scope` is capped at 128 bytes (`memory_tools.rs:36`), is matched exactly by the recall post-filter
(`:356-363`), and is returned as an opaque label. A tuple packed into it would not fit for a long
path, could not be filtered by one field (by file, by repo), and would have to be re-parsed by the
expertise query. The tuple lives in the payload and in the id; `scope` carries only the repository,
which is the one dimension that must be stable across checkouts.

Scope remains **not** an access boundary (`memory_tools.rs:15-16`): provenance is metadata, and the
memory key still reaches every scope.

## 5. Recall shapes

`memory_recall` accepts `provenance` as an alternative or an addition to `query`:

```
memory_recall {
  query?: string,              // at least one of query / provenance is required
  provenance?: { repo?, pr?, file?, reviewer?, date? },  // every given field must match exactly
  scope?: string,
  limit?: number
}
```

- **By tuple**: `provenance` with all five fields (optionally plus `query`). The record is found by
  exact match on the tuple.
- **By file**: `provenance: {repo, file}` (optionally plus `query`), across PRs and reviewers.
- **By repo**: `provenance: {repo}` (optionally plus `query`).

Implementation over the unchanged face:

1. For a review record the posting `text` becomes the **searchable projection**: the memory text
   followed by the provenance tokens (`repo`, `pr`, `file`, `reviewer`, `date`). The payload stays the record. This
   is invisible to callers because the face returns only the payload (`posting_durable.rs:63-66`)
   and `memory_recall` already rebuilds its answer from the payload (`memory_tools.rs:409`).
2. When `query` is absent, the client builds the BM25 query from the given provenance fields and
   uses `mode=and`; when it is present, the query is `query` and the provenance is a post-filter.
3. The face request stays `GET /memory/bm25?q=…&k=1000&mode=…` (`memory_tools.rs:365`), the face's
   maximum `k` (`:39`); with a provenance filter `k` is always 1000, never today's `4*limit`.
4. Every provided provenance field is then matched exactly against the payload, exactly as `scope`
   is matched today (`:356-363`). The reply keeps `{memories, truncated}` and gains the same kind
   of `note` when the post-filter left fewer than `limit` inside the top-1000 window
   (`:410-418`): a match ranked below the window is not shown, and the reply says so rather than
   pretending the set is complete.

The reply's hits are `{id, score, scope, source, ts, text, provenance}`, text cut at 2 KiB and the
whole reply capped at 32 KiB as today (`:40-41`).

## 6. Expertise query

A new tool beside the three, over the same face and the same key:

```
memory_expertise {
  repo: string,                // required
  file?: string,               // narrow to one reviewed file
  topic?: string,              // optional free text, folded into the BM25 query
  date_from?: string, date_to?: string,   // YYYY-MM-DD bounds on provenance.date
  limit?: number               // experts returned, default 8, max 20
}
```

One request over the projection (`q` = repo tokens + optional file tokens + topic, `mode=and`,
`k=1000`), the same exact post-filter, then a fold over the matching records grouped by
`reviewer`. The rank is a lexicographic order, stated here so it is reproducible:

1. distinct `pr` values reviewed, descending;
2. distinct `file` values reviewed, descending;
3. latest `date`, descending;
4. `reviewer`, ascending (a stable tie-break).

Each expert carries the records that justify the rank - not just the counts:

```
{experts: [{reviewer, rank: {prs, files, latest},
            records: [{id, pr, file, date, score}, ...]}],
 window: {scanned, matched, truncated}}
```

There is no materialized expertise index. The rank is a pure fold over the live records, so it
cannot disagree with what a recall returns.

## 7. Retract

`memory_forget` takes an id alone:

```
memory_forget { id }            // scope optional: echoed when given, never checked
  -> {id, retracted: bool, final: true}
```

It is the same `POST /memory/posting/delete` (`memory_tools.rs:443-445`), and the face reports how
many ids it deleted (`posting_durable.rs:294`; the client already maps that count at
`:446-455`). **Retract removes the rank contribution because the rank is computed on read**
(section 6): deleting the record deletes the only input to the expertise fold, so a later expertise
query cannot count it. This is why the design deliberately has no rank cache to invalidate.

Two honest differences are recorded:

- The checkout-bound CLI's `retract` appends a tombstone (`D rec:N`) that is replayed on load
  (`peregrine-agent src/cmd/memory.rs:187-201`); the shared face deletes the document, with no
  tombstone and no undo (`memory_tools.rs:15-16`, `:17`). This design keeps the face's final delete.
  If an audit trail is wanted later, it is a second table of tombstones, not a change to this key.
- An id-only delete is not checked against a scope; that is already documented (`memory_tools.rs:86`)
  and unchanged. Preferring `{text, scope}` when the text is known still recomputes the id from both.

## 8. Compatibility and migration

- Notes keep the current id preimage and payload; review records use the wider preimage. Both live
  in the `memory` table of the same instance, so a recall without a provenance filter returns both,
  and a provenance filter returns only review records.
- Existing memories in per-checkout `memory.kvlog` files are not migrated by this design. They are a
  different store with per-checkout ids; the producer side can re-mine the review knowledge from the
  PRs themselves, which is the only way to get provenance for them anyway.
- No face route changes, so no iotaDB release is required for the tools to keep their wire contract.

## 9. Non-goals and follow-ons

- The miner that reads PR reviews and calls `memory_record` with `kind: "review"` is the
  peregrine-agent side of item 366, not this page.
- If the top-1000 window proves too small for a busy repository, the follow-on is one generic face
  route - a bounded id-ordered scan, or get-by-id - not a payload-aware index. It is left out so
  this slice changes no face.
- Provenance is metadata, not an access boundary; per-scope isolation remains a separate question.

## 10. Acceptance mapping

| Done-means (Orca item 366) | Where this design answers it | Test |
| --- | --- | --- |
| a review memory carries `(repo, PR, file, reviewer, date)` and is refused without provenance | sections 3-4; the id preimage in 4.1 | T1 |
| a second checkout recalls it | section 4.1 (the checkout path leaves the key; scope is `repo:<repo>`) | T2 |
| an expertise query returns the reviewer with the records that justify the rank | section 6 | T3 |
| retract removes it | section 7 (and the rank is computed on read) | T4 |

The test plan, with one named test per contract and the crate and file each lands in, is
[`review-provenance-memory-test-plan.md`](review-provenance-memory-test-plan.md).
