# W20 closure — diagnostics v0 + cache guard

Status: **closed 2026-09-25** (merge `18a9056`). Every displayed number is recomputable from raw
events; the cache guard runs in `scripts/gates.py` as `ok cache_guard` and its own control is in
`--controls` (red as required). Reviews follow the no-wait policy (`docs/DIRECTION.md`).

## Merged commits

- `d11ff6a` typed stats core, derived priced breaks, the provider capability table, and the
  `intent stats` CLI (`telos-core/src/stats/**`, a new `stats_cmd.rs` under
  `crates/intent-cli/src/`, rusqlite dependency, additive schema row in `docs/DIAGNOSTICS.md`).
- `2e871a8` cache guard (mock provider, pre-registered tail-average bound) + `just guard`.
- `68b81a2` five falsifiable controls (`scripts/w20-controls.py`) and the schema row.
- `18a9056` merge, including the integrator edit: `scripts/gates.py` `check_cache_guard` with its
  own `--controls` fixture.

## Deliverables

- **Attribution**: per-block `prompt_block`/`response` rows; composition sums equal the request
  total; a number the provider did not report is labelled `estimated`, never zero.
- **Priced breaks**: cause derived from the `PrefixShape` projection difference
  (system/tools/prefix/context priority, first differing block kind); price from the versioned
  rate table in integer micro-USD (`i128`, no float money); a missing/unknown rate version yields
  `NULL` plus a `refused_missing_rate_version` count, never a silent zero.
- **`stats.db`**: typed SQLite columns (no JSON in hot queries); deterministic rebuild from raw
  JSONL audited through a key-ordered `canonical_dump` (SQLite's change-counter makes raw bytes
  differ); `intent stats --json`.
- **Capability table**: per-vendor cache capability documented and used only to label provenance;
  the internal `lineage_key` is never sent as the vendor's `prompt_cache_key`.
- **Cache guard**: `scripts/cache_guard.py` measures byte-identical shared prefixes over the tail
  pairs against the bound pre-registered in the script (90% over the last 4 pairs); canonical run
  98.7%, shuffle control 20.5% (red).

## Controls (quoted)

```
controls: all W20 controls red as required
```

`C-T1` cost fixture (perturb the rate table ⇒ panicked at `rates.rs:336`), `C-T2` composition sum
(`prefix.rs:394`), `C-T3` provenance (`prefix.rs:427`), `C-T4` rebuild determinism
(`sqlite.rs:658`), `C-T5` cache guard shuffle
(`FAIL cache guard [control(shuffle)]: tail-average hit 20.5% < 90.0% bound (prefix bytes drifted)`).
All source mutations are restored in `finally`; the control run leaves the tree clean.

## Integrator verification (merged `main`)

```
cargo fmt --all -- --check        ok
cargo clippy -D warnings          Finished (no warnings)
cargo test --workspace            passed: 498 failed: 0
python3 scripts/gates.py          green (10 checks incl. cache_guard)
python3 scripts/gates.py --controls  all red as required (incl. cache_guard)
python3 scripts/w20-controls.py   all W20 controls red as required
python3 scripts/cache_guard.py    tail-average hit 98.7% >= 90.0% bound
```

## Review

Dispatched to MiMo (session `ses_f28ca9a70ffemTryJVRPzkRnzR`) fire-and-forget at merge; per the
no-wait policy the integrator verification stands and this exception is recorded. Any blocking
finding becomes a dedicated fix pass plus recheck; non-blocking findings are recorded here when
they return.

## Residuals (non-blocking, owned)

- **Emitter wiring — discharged by W20b**: `intent-agent` does not yet emit the
  `prompt_block`/`response` rows; the stats read-side consumes them as a frozen contract and tests
  drive fixtures. Owner: W27 (loop visibility) emitting the rows, with W05 supplying the
  stable-prefix hash. Until then the CLI has no real event log to read end-to-end. *Discharged*:
  the rows are emitted on the production path (`telos-agent/src/model_loop.rs:371`
  request, `:385` blocks, `:386` response, `:423` abort), merged by W20b (`37320da`,
  `99e2fab`..`aa0e708`); gates and mutation control in INT-W27-R1 (this wave) and
  `docs/waves/w20b-closure.md`.
- **`#[pure_core]` register row for integer cost math** is owed (marked without a Charon/Aeneas
  artifact would fail the register gate). Candidate for W15b or a W20b slice.
- `econ_rounds` / `receipts` tables are created typed and intentionally unpopulated; consumers
  are W11/W21.
- The `just controls` line for `w20-controls.py` was accepted as an integration convenience
  beyond the authorized `just guard`.

## Fix pass (block, 2026-09-25, merge `f6a42a5`)

- `0e29a6a` per-request model identity derived from the events (session/dispatch model advanced by
  `model_switch.new`/`to`; a switch invalidates the prefix, shared=0); refusal labels split
  `missing_rate_version` vs `unknown_model`.
- `e4c882f` provenance carried through (`tokens_source()`); a recomputed cost is labelled
  `estimated`, a declared label is kept.
- `3000d87` an unknown suffix is `Option<i64>` (refused with a labelled count); the schema
  `cost.usd` is read exactly and validated against the recomputation (`cost_disagrees`); a
  non-schema `cost_micro_usd` is ignored and counted.
- `bdda16e` an absent `block_id` becomes a unique `unknown_block_id` sentinel; the aggregate hit
  rate carries `hit_rate_partial`; `verify_sum` runs on the live `rebuild` when the request
  declares `prompt_tokens`.
- `069ec25` the tests split into `stats/sqlite/tests.rs` to keep the module under the budget gate.

The `shape_of` overlap with W05's fix pass was reconciled at merge: W20's explicit
`is_frozen_prefix_kind` allowlist plus the tail-growth guard won over W05's denylist version, and
the W05 seam adapter continues to supply the same frozen semantics (a tail append derives
`content_appended` through both paths; a tail swap stays a rewrite).

Verification on merged `main`: 606 tests / 0 failed; gates; all control families green; 13 W20 controls
red-on-removal (12 seeded source defects plus the guard fixture). Recheck dispatched
(`ses_f288f538effeA9c4lSYWGUqZDZ`).

Residuals: the `prompt_block`/`response`/`prompt_tokens` emitter wiring is still unowned (natural
home W20b); `price_break_row` uses baseline rates while response costing applies tier selection
(review advisory); the break rate-version fallback prefers `cur` when `prev` is missing.

## Recheck (unblock, 2026-09-25)

MiMo's recheck (`ses_f288f538effeA9c4lSYWGUqZDZ`, `design/reviews/w20-xiaomi-recheck.md`) re-ran
the original probes: the mid-session switch derives exactly one `model_switch` break with each
response costed at its own model and refusals split (`unknown_model` vs `missing_rate_version`);
tail append gives `content_appended` with no priced break through both the CLI-derived and the
adapter paths while a tail swap stays a break; recomputed costs are `estimated`, a declared
`estimated` survives, and a declared `provider_reported` cost is kept with
`disagrees=True`/`disagreements_with_recomputation=1`; absent `block_id` derives
`tools_changed shared=0`; the hit rate is labelled `(partial…)`; the live `rebuild` refuses
composition-sum drift. 13 controls red-as-required, gates green, core tests green.

Ranked residuals: (1) swap-vs-append discrimination lives in the `derive_breaks` growth guard plus
`cache::diff`, not in `classify_change` alone (`stats/shape.rs` returns `content_appended` on a
swap — reachable only through the pipeline, recorded as advisory); (2) break pricing remains
baseline-rate only and model-vs-provider comparison unchanged; (3) the `rate_versions` map is dead
at `sqlite.rs:339,585`. The emitter wiring residual is now positively confirmed: **zero
`prompt_block`/`response` emission exists in `crates/intent-agent`**, so the loop-side end-to-end
path is still unproven — the next diagnostics slice (W20b) owns it, subject to the pinned-tokenizer
rule in `docs/DIAGNOSTICS.md` §5.

**That emitter residual is discharged** (the paragraph above is the state at this wave's recheck;
history is left intact). W20b (merge `37320da`, wave commits `99e2fab`…`aa0e708`) emits the rows
on the production loop path — `emitter.emit_request`/`emit_blocks`/`emit_response` at
`telos-agent/src/model_loop.rs:371-386` and the typed abort-row `emit_request` at `:423` —
and `docs/waves/w20b-closure.md` records the end-to-end receipt (`blocks=3 sum=772 / blocks=6
sum=806 provenance=estimated`; cost recomputed at a rate version, `refused_missing_rate_version`
without one). INT-W27-R1 re-verified it: gates green, `python3 scripts/w20-controls.py` exit 0,
`cargo test -p intent-core` green, and the seeded control `ctrl-w20b-dt1-emission-omitted` is the
mutation control (it reddens when emission is removed). No owner remains for this row; the
`price_break_row` baseline-rate and `rate_versions` residuals above are unaffected.
