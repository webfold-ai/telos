# W20b closure — loop emission + the pinned tokenizer

Status: **closed 2026-09-25** (merge `37320da`, wave commits `99e2fab`…`aa0e708`). The loop now
emits `request`/`prompt_block`/`response` rows for real runs, and every displayed diagnostics
number is recomputable end-to-end. Reviews follow the no-wait policy (`docs/DIRECTION.md`).

## Merged commits

- `99e2fab` T1: pin `tiktoken-rs =0.12.0` / `cl100k_base` as the offline tokenizer.
- `5ae4034` T2–T5: emit `request`/`prompt_block`/`response` rows; live composition sum.
- `101803d` T6: seeded emission controls + `just controls` wiring.
- `aa0e708` the end-to-end stats receipt in the e2e test.

## Deliverables

- **Pinned tokenizer (pre-registered).** `tiktoken-rs` 0.12.0 / `cl100k_base`, pure Rust with
  encodings embedded at compile time (a run never fetches); every per-block count carries
  `source:"estimated"` + `tokenizer:"cl100k_base@0.12.0"`. Trade-off recorded in
  `docs/DIAGNOSTICS.md` §5.1: the encoding is not vendor BPE, so per-block counts are estimates;
  provider-reported totals win on the `response` row. The alternative (per-block unknown only)
  was rejected because the composition-sum and per-section attribution are W20 deliverables.
- **T2 `request`**: `attempt` (model-call ordinal, distinct from `retries`), `request_hash` over
  the ordered block ids, `queue_ms` (unmeasured ⇒ omitted), `ttft_ms`, `stream_ms`, `retries`, a
  typed `abort` class.
- **T3 `prompt_block`**: ordered kind/tokens+source+tokenizer/bytes/`cache_status`/per-index
  `prefix_hash`/`ttl_ms`; a time marker cannot enter the frozen prefix (tail-invariance pinned).
- **T4 `response`**: in/out/reasoning + source, finish reason, tool calls, cache read/write, and a
  version-gated `cost{usd, rate_version}`; a missing version or unknown bucket refuses rather than
  approximating.
- **T5 live composition sum**: `verify_sum` runs on the real rebuild (772/806 on the mock run);
  the composition is labelled `estimated`.
- **Read-side adjustment (recorded)**: `Composition::provenance()` follows the block
  `tokens_source` (it previously labelled every present number `provider_reported`); the meaning
  of the labels is unchanged and all 13 W20 controls stay red-as-required.

## Controls (quoted)

```
controls: all W20b controls red as required
```

`ctrl-w20b-dt1-emission-omitted` (a real mock run yields no rows), `dt2` composition-sum mismatch,
`dt3` missing provenance, `dt4` tokenizer-version mismatch, `dt5` a marker entering the frozen
prefix. T7 (move the swap-vs-append guard into `classify_change`) was recorded, not moved: the
guard cannot see shared length without a signature change, so the pipeline guard remains the owner.

## Integrator verification (merged `main`)

```
cargo fmt/clippy                    ok
cargo test --workspace              passed: 694 failed: 0
python3 scripts/gates.py            green; --controls all red as required
w20 / w20b / all control families   red as required
```

End-to-end (pre-merge evidence): `intent agent --mock` → `intent stats prompt --json` shows
`blocks=3 sum=772 / blocks=6 sum=806 provenance=estimated`, and `intent stats cost --json` with a
rate version recomputes `total_micro_usd = 300` with no refusals; without a version it reports
`refused_missing_rate_version: 2`, never a silent zero.

## Review

Dispatched to MiMo (session `ses_f286b7f0bffeH5gGp0aUvGWBdR`) fire-and-forget at merge; the
no-wait exception is recorded. A blocking finding becomes a dedicated fix pass plus recheck.

## Limits (reported, non-blocking)

- `queue_ms` is always omitted (no pre-dispatch queue instrumentation — unknown, not zero);
  `cost.aud` is never emitted (no FX source); `ttl_ms` is emitted but not surfaced read-side.
- Per-span cache attribution is coarse: a shared block is `read` only when the response reports
  `cache_read_tokens > 0`, else `miss`.
- F5 (dual `BreakCause` vocabularies) remains un-unified; `just` is not installed on this host, so
  the recipe line was validated by running the script directly.

## Fix pass (block, merge `d22edad`)

- `ee27c91` `prompt_block.bytes` is asserted end-to-end (each emitted block's bytes equal a
  recomputed projection and are non-zero) with a sixth seeded control (`ctrl-w20b-f1-bytes-zeroed`)
  that reddens when a length is zeroed.
- `648cd8d` the unknown gate now includes `reasoning_tokens`: a missing reasoning bucket refuses
  the cost object (no rate stamp) while the rows still emit; covered by a partial-usage fixture.
- `1d85b50` the abandoned-attempt abort class is tested through the real loop
  (`abort: Some("stream_fatal")`, `retries: 0`, no block/response rows).

F4 (`queue_ms` hard-coded `None`) stays a recorded instrumentation gap with no source today.
Verification on merged `main`: 710 tests / 0 failed; gates; w20/w20b/w31 controls all
red-as-required. Rechecks dispatched (`ses_f285395d0ffdnreGEbZJSQ19dG` W20b,
`ses_f285395d0ffeBcnE1Mh5sdQECo` W31).

## Recheck (unblock, 2026-09-25)

MiMo (`ses_f285395d0ffdnreGEbZJSQ19dG`, `design/reviews/w20b-xiaomi-recheck.md`) verified the
fixes with an independent out-of-suite probe: all ten emitted rows' `bytes`/`block_id`/
`prefix_hash`/`tokens`, both request hashes and totals (956/991) recomputed with
`0 mismatch(es)`; the reasoning-unknown gate refuses the cost object while rows emit; the abort
class is `stream_fatal` with hash and total and no block/response rows. 13/13 W20 controls, 6/6
W20b controls, gates green.

Recorded residual (for W21 hardening): the read side (`stats/sqlite.rs:473-479`) can price an
unknown bucket as 0 for a rate-stamped *hand-written* row (the run path is sealed by the emission
gate; a disagreement flag does not fire). `queue_ms` remains the instrumentation gap.
