# W05 — Prefix discipline + compaction

Status: filed, dispatchable. Parent: `docs/ROADMAP.md` W05. RFC 2119/8174 (`docs/RFC-KEYWORDS.md`).

## Goal
The prompt is an append-only assembly with a byte-stable frozen head (`StablePrefix` +
`CacheHash`), a compaction ladder that records boundary lineage, and a hook where compaction
performs the owner-mandated memory-curation pass.

## Entry
W01 (versioned event log), W02 (tools + wire schemas), W24 (clock/task fields) merged.

## Files owned
`telos-agent/src/prompt/**` and `telos-core/src/cache/**` (both new), plus tests.
No `types.rs` edits without coordinating with W20/W25; no `stats` (W20); no TUI.

## Tasks
- **T1 `StablePrefix` + `CacheHash`.** One immutable runtime snapshot owns system prompt + tool
  schemas; prefix bytes are append-only; two snapshots are cache-interchangeable iff their
  `CacheHash` matches. Property tests: rebuild from identical inputs is byte-identical.
- **T2 Last-step tool-definition retention.** A tool-set change mid-turn must not invalidate the
  already-sent prefix; the retained definition is recorded.
- **T3 Compaction ladder.** Boundary markers on the event stream; the circuit breaker stops a
  runaway compaction loop on the failing fixture; boundary lineage survives resume (with W04).
- **T4 Memory-curation hook.** Define the `CurationPass` interface invoked at compaction (W10
  implements it). When the pass is absent or over budget, emit `memory_curation_skipped`; the
  stale-ratio bound itself is pre-registered with W10.
- **T5 `PrefixShape`.** Expose which blocks changed between consecutive requests (the derived
  cause input for W20's priced breaks). W05 owns this type in `intent-core/src/cache`.

## Controls
1. Schema reorder changes the prefix hash (red on removal of the hash tie).
2. Removed breaker loops on the failing fixture.
3. Snapshot rebuild from identical inputs is byte-identical.
4. Remove the curation hook ⇒ `memory_curation_skipped` control reddens (stale-ratio proper: W10).

## Acceptance
Controls red-on-removal; `cargo fmt/clippy/test`, gates and all control families green; the
`CacheHash`/`PrefixShape` interfaces documented for W20 with a frozen shape example.

## Proof
Encoding boundary: hashing is not in the Aeneas fragment (property tests only). If any decision
function emerges (e.g. breaker thresholds as integers), register it as a `#[pure_core]` candidate.

## Out of scope
`stats.db`/attribution (W20); provider cache APIs; memory storage (W10).
