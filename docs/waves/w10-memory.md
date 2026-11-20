# W10 — Memory + skills with provenance

Status: filed, dispatchable. Parent: `docs/ROADMAP.md` W10; owner decisions in
`docs/DIRECTION.md` (agent-first curation at compaction, no hard deletes, hygiene budget).
RFC 2119/8174 (`docs/RFC-KEYWORDS.md`).

## Goal

Memory and skills live as append-only, provenance-stamped records the agent is the first-class
consumer **and curator** of: recall plus curation tools, supersedes chains, tombstones, hygiene
metrics under a pre-registered stale-ratio bound and curation budget, and the curation pass wired
into compaction. W32 audits and overrides; this wave is the store and the mechanism.

## Entry

W05 (compaction ladder + the `CurationPass` hook), W20b (pinned tokenizer for any measured
accounting), W27 (loop visibility), W09 (the scheduler, for the scheduled cadence; if W09 has not
merged, compaction is the mandatory cadence and the scheduled pass is recorded as a W09
obligation). The record shape, write-permission table and curation flows are specified in
`design/knowledge-design.md` §3, §6–§7.1 — that design is the spec.

## Files owned

A new `memory/**` module under `telos-core/src/`; a new `memory.rs` under
`telos-agent/src/tools/`; additive memory/skill event kinds; the compaction + curation
wiring in `telos-agent/src/model_loop.rs` and the prompt layer (the W05 hook); tests; a
new `w10-controls.py` under `scripts/`. No TUI (W32 owns the surface).

## Tasks

- **T1 Store.** Append-only records with the design §3 shape (ULID, kind, scope, body,
  class, author, origin, evidence, timestamps, `supersedes`, status, `promoted_by`, `receipt_id`,
  `body_hash`, tags); the files are authoritative, a derived SQLite index is rebuildable; the body
  stays readable by the `read` tool; `body_hash` uses the W02 revision-hash function.
- **T2 Provenance.** `class` and `origin` are derived from the write path, never writer-supplied
  (an agent cannot claim `human`; an import cannot claim `agent-authored`); every agent write or
  promotion carries a `receipt_id`; the write is a tool call refused at the policy seam with a
  reason, not by convention; no silent promotion (an agent-authored record MUST NOT become
  `human` without an operator decision).
- **T3 Tools + recall.** A `memory` tool exposing `search`/`add`/`supersede`/`retract` (agent
  writes gated and receipted); recall emits `memory_use` naming the memories used, and a memory
  write that changes the prefix is priced through the existing `prompt_block`/cache-break path
  (one pricing path only).
- **T4 Curation at compaction.** Implement W05's `CurationPass`: merge duplicates, supersede
  entries with outdated evidence, tombstone dead entries, promote recurring facts — each with a
  `memory_curated {op, from, to, reason, evidence}` receipt in the Log. Pre-register the
  stale-ratio bound and the per-compaction curation token budget; exceeding the budget records
  `memory_curation_skipped`, never a silent ignore. Wire the compaction ladder and the curation
  pass into the loop (W05's recorded T3/T4 loop-wiring residual).
- **T5 Hygiene metrics.** Stale ratio (evidence superseded or older than the retention window,
  over live entries), orphan count and chain depth, exposed for W32 and the Log summary; a
  compaction that leaves the stale ratio above the bound is a red control.
- **T6 Skills with provenance.** Skill records carry their file path and content hash
  (hash-verified baselines, `docs/ARCHITECTURE.md` §6); the same provenance and gate rules apply,
  and a skill change is receipted.

## Controls

Seeded red-on-removal fixtures: a cross-session recall fixture; a stale/duplicate/dead fixture
whose single curation pass drops the stale ratio below the pre-registered bound; removing the
curation step from compaction (stale-ratio control red); a hard-delete attempt (red — tombstone
required); removing the provenance gate (an agent-authored memory promoted to `human`, red); an
over-budget pass without `memory_curation_skipped`; every curation op appearing in the Log with a
receipt. Restore in `finally`; name each test.

## Acceptance

Recall works across sessions; every record carries provenance or MUST NOT render/write; no hard
delete exists; a curation pass meets the stale-ratio bound and is receipted; the compaction wiring
is live (not test-only); `cargo fmt/clippy/test --workspace`, `python3 scripts/gates.py` and the
W10 control script are green with every control red-on-removal.

## Proof

If a pure decision function emerges (the stale-ratio computation over integer counts, the
supersedes-chain validity predicate), register it as a `#[pure_core]` candidate; no Aeneas claim
without extraction and a frozen artifact.

## Out of scope

Vector databases or embeddings before a measured recall gap; auto-promotion; cloud memory; the
W32 audit surface; editing incumbent stores in place.
