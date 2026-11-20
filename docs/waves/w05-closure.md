# W05 closure — prefix discipline + compaction

Status: **closed 2026-09-25** (merge `68063ce`). The prompt is an append-only assembly with a
byte-stable frozen head; compaction carries boundary lineage and the memory-curation hook;
`PrefixShape`/`CacheHash` are the interfaces W20 and W25 consume. Every control is seeded and
red-on-removal.

## Merged commits

- `5e7d0ac` T5 `PrefixShape` + cache-hash core (`telos-core/src/cache/{mod,shape}.rs`).
- `a15ea16` T1–T4 `StablePrefix`, last-step retention, compaction ladder, curation hook
  (`telos-agent/src/prompt/**`, additive event kinds, loop wiring for T1/T2).
- `b24a411` five green-side control scenarios (`telos-agent/tests/w05_controls.rs`).
- `2b67b83` fix pass: the seeded red-on-removal harness (a new `w05-controls.py` under `scripts/`)
  and explicit TUI arms replacing the catch-all `_ => {}`.
- `68063ce` merge; integration added the W20 adapter
  (`impl stats::shape::PrefixShape for cache::PrefixShape`, test-pinned).

## Deliverables

- **`StablePrefix` + `CacheHash`**: one immutable runtime snapshot owns the system prompt and tool
  schemas; the log is append-only; two snapshots are cache-interchangeable iff their hash matches;
  `block_id` is per kind and canonical bytes sort object keys. Tool registration order is
  preserved (significant), because both the W05 schema-reorder control and W20's cache-guard
  shuffle control require an order change to alter the prefix.
- **Last-step tool-definition retention**: a mid-turn tool-set change keeps the already-sent
  prefix intact and records `tool_retention` once.
- **Compaction ladder**: boundary markers, `BoundaryLineage` replay with W04, and a circuit
  breaker with an attempt budget and a no-progress trip.
- **Memory-curation hook**: `CurationPass` invoked at compaction; `memory_curation_skipped` when
  the pass is absent or over budget. The stale-ratio bound itself is W10's.
- **`PrefixShape` + `diff`** with the derived cause vocabulary and an honest fallback for
  undeclared rewrites (`RewriteVersionChanged`-class), consumed by W20 through the adapter.

## Controls

`python3 scripts/w05-controls.py` → `controls: all W05 controls red as required` (tree restored in
`finally`), four seeded removals with attributable test panics:

- `ctrl-w05-schema-reorder` — the tools-bytes hash tie removed ⇒ a schema reorder no longer
  changes the snapshot `CacheHash`.
- `ctrl-w05-breaker` — the no-progress trip removed ⇒ the failing fixture exhausts the ladder.
- `ctrl-w05-snapshot-rebuild` — a volatile nonce folded into the snapshot ⇒ rebuilds differ.
- `ctrl-w05-curation-skip` — the skip append removed ⇒ no `memory_curation_skipped` is recorded.

Plus `ctrl_w05_boundary_lineage` (W04 replay) and the mid-turn retention scenario.

## Integrator verification (merged `main`)

```
cargo fmt/clippy                    ok
cargo test --workspace              passed: 553 failed: 0
python3 scripts/gates.py            green; --controls all red as required
python3 scripts/w05-controls.py     all red as required
all control families                red as required (W02/W15/W20/W24/W25/W26/W30 + overlays)
design controls                     calm / language / keymap green; cache guard 98.7%
```

## Review

Dispatched to MiMo (session `ses_f28b24916ffeqmY1gD2gD0WHG9`) fire-and-forget at merge; the
no-wait exception is recorded. A blocking finding becomes a dedicated fix pass plus recheck.

## Residuals (non-blocking, owned)

- **T3/T4 are mechanisms, not loop-wired**: no pinned tokenizer exists and `docs/DIAGNOSTICS.md` §5
  forbids approximate counts, so `run_ladder` takes caller-supplied before/target tokens; loop
  wiring is W27's and the stale-ratio bound is W10's.
- The TUI handles the new kinds as explicit no-op arms (no catch-all): a future `EventKind` still
  fails to compile until the overlay handles it or opts out on purpose.
- No `#[pure_core]` claim: the breaker thresholds are integers and may become extraction
  candidates in a later slice.

## Fix pass (block, 2026-09-25, merge `e29fd74`)

The block was the integrator's adapter bug: it mapped W05's full assembly hash into a seam whose
tail-append arm requires a tail-invariant hash, so every append priced as an avoidable
intent-side break.

- `5e93ec2` `cache::PrefixShape` gains `frozen_prefix_hash` (stable-first kinds
  system/tools/instructions/memory/skill/summary; append-only history/tool_result excluded),
  computed at construction; the seam adapter maps to it, and `stats::sqlite::shape_of` builds it
  too so `derive_breaks` emits no row for a tail append. The frozen example gained the new value,
  re-derived with `python3 hashlib`.
- `d74491e` curation-hook wording honest (loop wiring is W27's).
- `411672f` fifth seeded control (alias filter), with the key-sort note.
- `f3e867b` the 64-hex `CacheHash` precondition documented.
- `5d2d0f4` F5–F7 residuals recorded (`design/reviews/w05-fixpass.md`).

Differential (before → after): tail growth
`rewrite_version_changed/is_break=true/is_intent_side=true` → `content_appended/false/false`;
compaction `compaction`; tools change `tools_changed`; undeclared rewrite
`rewrite_version_changed`. Verification: 592 tests, gates, all five W05 controls red. Recheck
dispatched (`ses_f28941415ffdPe5novwy0WBKaB`).

Residuals: F5 dual break-cause vocabularies (owner W20b), F6 multi-rung boundary keeps only the
last strategy (W05b/W27), F7 fork first-boundary `prev=None` acceptance and breaker reuse
(W05b/W27).

## Recheck (unblock, 2026-09-25)

MiMo's recheck (`ses_f28941415ffdPe5novwy0WBKaB`, `design/reviews/w05-xiaomi-recheck.md`) reran
the original differential probe against the merged code: tail growth through the adapter is
`ContentAppended/is_break=false/is_intent_side=false` (was `RewriteVersionChanged/true/true`);
the adapter matrix gives `Compaction`/`ToolsChanged`/`SystemChanged`/`ModelSwitch` correctly; and
`derive_breaks` over a tail-append sequence emits no rows (`breaks=0 breaks_refused=0`) while
compaction/system/model-switch derive their named causes. F2's wording is honest, the fifth control
reddens the alias-filter defect, all nine pinned shape values were independently recomputed
(`ALL MATCH`), and F5–F7 are recorded with owners. 5/5 controls red-as-required, gates green.
