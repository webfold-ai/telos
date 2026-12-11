# Test plan: review-provenance team memory

Companion to [`review-provenance-memory.md`](review-provenance-memory.md) (Orca item 366, first
slice). Planned tests only: **no test was written or run for this slice** (design lane; gates not
run).

Surface: `webfold-ai/telos` `6fdc4c4ae5e49630773bccf263609584a42e25a2`, read 2026-12-11.

## Where the tests land

- **Crate `telos-hook`, file `telos-hook/src/memory_tools.rs`, `#[cfg(test)] mod tests`**
  (`telos-hook/src/memory_tools.rs:475-476`) - the same module as item 192's tests. Reuse its
  harness: the scripted face `serve()` (`:486`), `with_env()` (`:524`), `key_file()` (`:539`),
  `text_of()` (`:543`) and the payload builder `mk()` (`:595`).
- **No new test in the iotaDB face.** This design changes no face route or document shape: it uses
  `POST /:table/posting/ingest`, `POST /:table/posting/delete` and `GET /:table/bm25` as they are
  (`webfold-ai/iotadb src/http.rs:401-428`, `:513-517`, routes `:768-771`). The face's existing
  durability test already covers the round trip this design relies on (ingest, upsert, delete and
  ranked read across a SIGKILL and restart, `iotadb-server/tests/posting_restart.rs:72-83`).
- Unit tests of the pure key helpers (`canonical_repo`, `review_id`) also live in the same
  `mod tests`.

Every test below states the contract it defends and what a caller would observe if it regressed.

## T1 - refuse-without-provenance (five rows plus two validation rows)

`a_review_record_missing_any_one_provenance_field_is_refused_naming_it`

- Fixture: one complete tuple (`repo = github.com/webfold-ai/telos`, `pr = 12`,
  `file = telos-hook/src/memory_tools.rs`, `reviewer = octocat`, `date = 2026-12-10`). Five rows, one
  per field, each removing (or emptying) exactly that field.
- Call: `with_env("http://127.0.0.1:1", key, || call("memory_record", args))` - the URL points
  nowhere, so a record that tried to send would fail with a connection error; the assertion is that
  it fails earlier with the refusal.
- Assert per row: `isError`, and the message contains ``provenance is missing `<field>` ``.
- Two more rows: `file = /somewhere/telos/src/lib.rs` must say `must be repo-relative`, and
  `date = 2026-13-01` must say `YYYY-MM-DD`.
- Regression it catches: a record with no reviewer is stored and later ranks a phantom expert; an
  absolute path puts the checkout back into the key.

## T2 - the second checkout recalls it

`a_record_written_in_one_checkout_is_recalled_from_another`

- Unit half: `canonical_repo` over `https://github.com/webfold-ai/telos`,
  `git@github.com:webfold-ai/telos.git` and `ssh://git@github.com/webfold-ai/telos` returns one
  string; `review_id(provenance, text)` takes no path, so both checkouts compute the same id.
- Integration half: a scripted face with two replies - the ingest `{table, docs, upserted}`, then a
  BM25 body line carrying the same payload. Record from checkout A (the `repo` derived from A's
  remote), then recall from checkout B with `scope = repo:github.com/webfold-ai/telos`.
- Assert: the ingest line's `id` equals the id the recall side expects; the BM25 request line
  carries the same scope (and `k=1000` when the scope filter is present, as today `:356-363`); the
  reply contains the memory text and its provenance.
- Regression it catches: if a checkout path (or a per-checkout store) returns to the key, B's scope
  and id differ from A's and the recall returns nothing.

## T3 - the expertise query returns the reviewer with the records that justify the rank

`an_expertise_query_ranks_reviewers_and_carries_the_records_that_justify_the_rank`

- Fixture: one scripted BM25 body with four review records - reviewer `a` on 2 PRs over 2 files,
  `b` on 1 PR over 2 files, `c` on 1 PR over 1 file.
- Call: `memory_expertise {repo: "github.com/webfold-ai/telos"}` (plus one row with
  `file = telos-hook/src/memory_tools.rs`).
- Assert: the experts are ordered `a`, `b`, `c` by the stated comparator (distinct PRs, then
  distinct files, then latest date, then login); `a`'s `records` lists both of its ids with `pr`,
  `file` and `date`; the window counts are `{scanned, matched}` from the scripted body.
- Regression it catches: a rank that is returned without the records that justify it, or an order
  that does not follow the documented comparator.

## T4 - retract removes the record and its rank contribution

`retract_deletes_the_record_and_a_later_expertise_query_drops_its_rank_contribution`

- Fixture: a scripted face with two replies - `{table, deleted: 1, docs: 0}` for the delete, then an
  empty BM25 body.
- Call: `memory_forget {id}` (no scope), then `memory_expertise {repo}`.
- Assert: the delete request body is `{"id":N}`; the reply is `{id, retracted: true, final: true}`
  with no scope key; the expertise reply has no expert for that record. A second row runs the
  same sequence through `memory_recall` and asserts no memory is returned.
- Regression it catches: a rank cache that keeps counting a retracted record; or an id-only forget
  that still refuses without a scope.

## Compatibility tests

`a_note_keeps_the_item_192_id_and_payload`

- A `memory_record` without `kind` still uses `memory_id("global", "a fact")` and the pinned
  `5_360_928_627_262_043` (`telos-hook/src/memory_tools.rs:558-559`), and its payload still carries
  `{scope, source, ts, text}` with no `provenance`.

`the_review_id_changes_with_every_provenance_field`

- For each of the five fields, changing it changes the id; the same tuple and text is equal. No
  literal is pinned here: a pinned vector is added with the implementation, never before it.

## Round budget

One implementation round plus at most two fix rounds (`max_rounds: 2`), running only
`telos-hook`'s tests with `-p telos-hook`. This slice runs none of them.
