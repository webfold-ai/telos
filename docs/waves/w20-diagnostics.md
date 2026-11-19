# W20 — Diagnostics v0 + cache guard

Status: filed, dispatchable. Parent: `docs/ROADMAP.md` W20. RFC 2119/8174 (`docs/RFC-KEYWORDS.md`).

## Goal
Every displayed number is recomputable from raw events: per-block cache attribution, priced
breaks with causes derived from the prefix projection difference, a typed `stats.db`, and a cache
guard that runs on every wave exit.

## Entry
W01/W04 (schema v1), W24 (clock fields) merged. W05 defines `PrefixShape` in
`intent-core/src/cache` concurrently — consume it; if it is not present yet, code against the
documented shape behind a local trait and record the merge point. Do not create files in
`intent-core/src/cache/`.

## Files owned
`telos-core/src/stats/**` (new), a new `stats_cmd.rs` under `crates/intent-cli/src/`, a new `cache_guard.py` under `scripts/`,
`docs/DIAGNOSTICS.md` status rows only where the schema is already specified.

## Tasks
- **T1 Attribution.** Per-block cache attribution + prefix hash emitted/derived; composition sums
  equal the request total; a missing provider number is `estimated`, never zero.
- **T2 Priced breaks.** Cause = the `PrefixShape` projection difference; price each break from the
  versioned rate table (micro-USD integers); `lineage_key` is internal and MUST NOT be sent as the
  vendor's `prompt_cache_key`.
- **T3 `stats.db`.** Typed SQLite columns (no JSON in hot queries); deterministic rebuild from raw
  JSONL; `intent stats --json`.
- **T4 Provider cache capability table.** Per-vendor capabilities documented and used to label
  provenance; nothing vendor-specific leaks into the loop.
- **T5 Cache guard.** a new `cache_guard.py` under `scripts/` runs a mock provider, measures byte-identical
  shared prefixes, and fails below the pre-registered tail-average hit; wire as `just guard` and
  leave the `gates.py` line as a requested integrator edit.

## Controls
Hand-computed cost fixture (perturb the rate table ⇒ red); composition sum = request total;
provenance labelling (`estimated` when the provider reports nothing); deterministic rebuild;
cache-guard fixture (shuffle tool order ⇒ red).

## Acceptance
Every displayed number recomputable from raw events; controls red-on-removal; guard runs green
with the pre-registered bound; schema rows updated in `docs/DIAGNOSTICS.md` where already specified.

## Proof
Integer cost math may be a `#[pure_core]` candidate (register owed); float→micro-USD is an
encoding boundary with property tests.

## Out of scope
Evolver economics UI (W21); compaction itself (W05).
