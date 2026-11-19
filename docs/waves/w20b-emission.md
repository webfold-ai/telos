# W20b — Loop emission + the pinned tokenizer

Status: filed, dispatchable (W20's read side is merged and rechecked; the emitter gap is the
positive residual). Parent: `docs/ROADMAP.md` W20; `docs/waves/w20-closure.md` recheck section.
RFC 2119/8174 (`docs/RFC-KEYWORDS.md`).

## Goal

Make every displayed diagnostics number real end-to-end: the loop emits `request`, `prompt_block`
and `response` rows (schema v1.1) for actual runs, and the composition sum equals the request
total. Per `docs/DIAGNOSTICS.md` §0, an `estimated` value requires a **pinned tokenizer version**,
so that decision is pre-registered first.

## Entry

W20 merged and rechecked (read side, 13 controls), W05 frozen-prefix hash + `PrefixShape`, W27
payloads/first-class reasoning, W25 per-request model dialing. The reviewer positively confirmed
zero `prompt_block`/`response` emission in `crates/intent-agent`.

## Files owned

`telos-agent/src/model_loop.rs`, a new `emission/**` module under
`telos-agent/src/`, additive usage plumbing in `telos-agent/src/providers/**`,
tests, a new `w20b-controls.py` under `scripts/`, and additive notes in
`docs/DIAGNOSTICS.md` §5 (the tokenizer decision). `telos-core/src/stats/**` only for an
adjustment the read side genuinely needs (record it; do not rewrite its controls).

## Tasks

- **T1 Pinned tokenizer (pre-registered decision).** Choose and record an exact, offline-capable
  tokenizer version (crate + encoding), pinned in `Cargo.toml`; every per-block token count is
  labelled `estimated (tokenizer @ version)` per §0.3. If no acceptable offline tokenizer exists,
  the alternative is recording per-block counts as **unknown** (never zero) and using only
  provider-reported totals — but the choice MUST be recorded with its trade-off before
  implementation, and the composition-sum acceptance weakens accordingly. Recommendation: pin a
  pure-Rust encoding-vendored tokenizer and keep `estimated` honest.
- **T2 `request` row.** attempt, `request_hash` over the ordered block ids, `queue_ms`,
  `ttft_ms`, `stream_ms`, retries, abort reason.
- **T3 `prompt_block` rows.** ordered blocks with kind, tokens + source, bytes, `cache_status`,
  `prefix_hash` (the frozen hash from W05), ttl; a marker/append MUST NOT enter the frozen prefix
  (the W24 control stays green).
- **T4 `response` row.** in/out/reasoning tokens + source, finish reason, tool-call count, cache
  read/write tokens, cost `{usd, aud, rate_version}` when the provider reports it; a missing rate
  version refuses rather than approximates (the read side already enforces this).
- **T5 Live composition sum.** With emission wired, `verify_sum` runs on a real `rebuild`:
  the sum of block buckets equals the request total when all counts share the tokenizer version;
  where a count is unknown the check reports unknown, never zero.
- **T6 Controls.** Seeded red-on-removal fixtures for: an emission omitted (CLI shows no rows on a
  real mock run), a composition-sum mismatch, a missing provenance label, a tokenizer-version
  mismatch, and a frozen-prefix violation by a marker. Wire `just controls`.
- **T7 (small).** If cheap, move the tail swap-vs-append guard into `classify_change` itself (the
  recheck's advisory: a direct call returns `content_appended` on a swap); otherwise record the
  limit with the pipeline guard as the owner.

## Acceptance

A mock-provider run through the real loop yields an `events.jsonl` from which
`intent stats cost|cache|prompt --json` recomputes the same numbers the run displayed; the
composition sum equals the request total (or is explicitly unknown); every value is labelled; the
W20 control family plus the new W20b controls are red-on-removal; `cargo fmt/clippy/test
--workspace` and `python3 scripts/gates.py` green.

## Proof

Emission is I/O (encoding boundary); tokenizer arithmetic is integer. If a pure decision function
emerges (e.g. the composition-sum check), register it as a `#[pure_core]` candidate; no Aeneas
claim without extraction.

## Out of scope

Changing the read-side schema or its 13 controls; AUD conversions beyond the recorded rate table;
the TUI economics rail (W21); per-vendor cache adapters.
