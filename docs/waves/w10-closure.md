# W10 closure — memory + skills with provenance

Status: **closed 2026-09-25** (merge `c60d2ae`, wave commits `3d51fa9`…`3b839cd`). Memory and
skills are append-only, provenance-stamped records the agent is the first-class consumer and
curator of; curation runs at compaction under a pre-registered stale-ratio bound and budget; W32
audits and overrides. Reviews follow the no-wait policy (`docs/DIRECTION.md`).

## Deliverables

- **T1 store** (`3d51fa9`): `intent-core/src/memory/{record,store,hygiene,index}.rs` — append-only
  JSONL (`.intent/memory.jsonl`) with a derived, rebuildable SQLite index (deterministic canonical
  dump), `body_hash` via the W02 revision hash (FIPS-pinned), bodies readable as files; skills
  carry `file_path` + a hash-verified baseline.
- **T2 provenance**: `class`/`author`/`origin` are a function of the `WritePath`, never
  writer-supplied; the tool refuses `class`/`origin`/`author`/`body_hash`/`promoted_by`; agent
  writes require a receipt; an agent cannot supersede or retract a `human`/imported record;
  promotion is operator-only with a receipt and never rewrites `class`.
- **T3 tools + recall** (`42deb05`): a `memory` tool (`search`/`add`/`supersede`/`retract`; no
  `promote`, no `delete`); `search` emits `memory_use` naming ids and prices the memory block only
  through the W20b `prompt_block`/cache-break path; the memory block is content-addressed (a
  stable-first block in the projection).
- **T4 curation at compaction**: the W05 `CurationPass` implemented (merge duplicates, supersede
  outdated evidence, tombstone dead, promote-proposal for recurring facts) with
  `memory_curated {op, from, to, reason, evidence, receipt_id}` receipts; the ladder + curation run
  at step boundaries in `model_loop` (the W05 T3/T4 loop-wiring residual is discharged); over the
  budget emits `memory_curation_skipped`.
- **T5 hygiene**: `stale_ratio_permille` (integer, registered as an `owed` `#[pure_core]`
  candidate), orphan count and chain depth; a `memory_hygiene` event at each boundary.
  Pre-registered: bound 250‰, retention 30 d, budget 32 ops / 8,000 tokens.
- **T6 skills**: the same store/tool/provenance path; `add_skill` verifies the content hash before
  writing.

## Controls (quoted)

```
controls: all W10 controls red as required
```

`ctrl-w10-recall`, `ctrl-w10-curation-step`, `ctrl-w10-curation-receipts`, `ctrl-w10-over-budget`,
`ctrl-w10-hard-delete`, `ctrl-w10-promotion-gate`, `ctrl-w10-writer-provenance` — each removes one
mechanism, reddens its named `ctrl_w10_*` test with an attributable panic, and restores in
`finally`. The compaction-wiring proof drives the production `run_session` with a prompt over the
threshold and asserts the stale ratio falls, `memory_curated`/`memory_hygiene` rows appear, and the
memory `prompt_block` is in the durable log.

## Integrator verification (merged `main`)

```
cargo fmt/clippy                    ok
cargo test --workspace              passed: 780 failed: 0
python3 scripts/gates.py            green; --controls all red as required
every control family                red as required
design checks                       calm / language / keymap green
```

## Integration notes (recorded)

- The merge of W09 + W10 exceeded the `intent-agent` crate budget (25,748 > 25,000). The fix moved
  `TurnInput` to `intent-core::turn` and the pure payload modules (`payloads.rs`,
  `memory/events.rs`) to `intent-core`, with agent-side re-exports so every public path
  (`intent_agent::types::*`, `intent_agent::payloads::*`, `intent_agent::memory::events::*`) is
  unchanged. The file cap (`types.rs` 1,204) was fixed by the same move.
- A `w10-controls.py` run interrupted by a server restart left the promotion-gate seed in the
  tree; the three W10-owned files were restored from the branch before the merge commit, and the
  family was re-run red-on-removal.
- The W27 control script was repointed to the moved payload file (`scripts/w27-controls.py`).

## Review

Dispatched to MiMo (session `ses_f27be4703ffeY6dNygNrkdnP19`) fire-and-forget at merge; the
no-wait exception is recorded. A blocking finding becomes a dedicated fix pass plus recheck.

## Residuals (non-blocking, owned)

- Scheduled curation cadence remains the W09 obligation; compaction is the mandatory cadence
  implemented here.
- Recall is agent-invoked (the design default MAG); no automatic injection.
- Promote-recurring lands as an agent-authored supersede proposal (no class change; `promoted_by`
  stays operator-only).
- The TUI touch is the additive arms for the four memory kinds (the exhaustive match required it);
  no W32 surface was built.
- The `stale_ratio_permille` row stays `owed` until a future extraction slice; its comment wording
  was corrected.
