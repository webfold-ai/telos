# W38 — Provider enforcement at the request boundary

Status: filed; no implementation has landed, and the implementation slice lands under its own
tasks, each with its own gate. `TurnRequest` still carries three fields and the adapter
still sends no output cap, so the gap this wave names is open at the time of filing. This brief is
the contract and is not edited after dispatch (`docs/ROADMAP.md` §1, `AGENTS.md` §Brief). Design:
`docs/DIAGNOSTICS.md` §7.7 is the authoritative gap statement; this brief is the wave contract.
Parent: `docs/ROADMAP.md` W38. RFC 2119/8174 (`docs/RFC-KEYWORDS.md`).

## Goal

A hard financial cap at the request boundary. `TurnRequest`
(`telos-agent/src/providers/mod.rs:243`) carries a model, messages and tools and no
output-spend bound, and `build_body` in `telos-agent/src/providers/openai_compat.rs:87`
emits `model`, `messages`, `stream`, `stream_options` and an optional `tools` array with no
`max_tokens` field and no reasoning budget. One admitted turn can therefore exceed its allowance
after the check has passed, which is what `docs/DIAGNOSTICS.md` §7.7 records.

W38 closes it with three bounds and one accounting rule:

- **The output and reasoning caps are provider-enforced**, carried on the request and sent on the
  wire, so the ceiling is the provider's to honour and not the loop's to hope for.
- **Retries are accounted.** Every attempt is a billable request; each allocates from the
  reservation before it is sent, under a bound in micro-USD and in attempts.
- **A reservation is priced conservatively for a cache miss**, at the pricing tier for the
  expected request size (`telos-core/src/stats/rates.rs:91`), and a cache-savings forecast
  is recorded beside it as a counterfactual that never reaches the debit path.

## Entry

`docs/DIAGNOSTICS.md` §7 (frozen) and the two landed neighbours: W36's host snapshot and W37's
budget module at `telos-runtime/src/budget.rs`, whose `reserve` / `allocate` / `settle` /
`release` lifecycle and closed `Refusal` set this wave calls and does not re-open. Slice 3 of the
fixed order in §7.8; nothing in slice 4 starts before it.

W37 owns the account and the envelope. W38 owns what a *request* may cost: the bound it declares,
the price it is reserved at, and the attempts it may make. W39 joins the result to admission and
W40 to planning and the surfaces, so W38 lands as library types and adapter wiring with no new
CLI or TUI surface.

## Files owned

- `telos-agent/src/providers/mod.rs` — the `TurnRequest` bound field and its invariant,
  and the capability the adapter reports. 381 lines.
- `telos-agent/src/providers/openai_compat.rs` — the wire fields for the cap and the
  reasoning budget, and the adapter's `BoundCapable` report. 831 lines.
- `telos-agent/src/providers/mock.rs` — the fixture that ignores the cap, so the
  enforcement claim has an opponent. 232 lines.
- `telos-agent/src/providers/retry.rs` — read, not owned: the classifier stays the single
  retry decision (`docs/SWARM.md` rule 4) and W38 bounds the accounting around it.
- `telos-agent/src/model_loop.rs` — the allocate-before-send and the retry account at the
  `RetryDecision::Retry` branch (`telos-agent/src/model_loop.rs:401`). 973 lines.
- `telos-runtime/src/budget.rs` — the tier-aware frozen card and `rate_version` on the
  row. 1127 lines against the 1200-line per-file cap (`budget` check, `MAX_FILE_LINES` in
  `gates.rs`), so the pricing core lands in a `#[path]`-included sibling beside it, the arrangement
  W37 used for `telos-runtime/src/toml_io.rs`. Anything past that cap is a second file, not
  a larger one.
- `telos-core/src/stats/rates.rs` — read, not owned: `effective` at line 91 and `cost` /
  `cost_read` / `cost_write` are the settlement functions W38 calls. W38 does not re-derive the
  cost engine and does not change the micro-USD integer encoding.
- A `w38_*` test target under `telos-agent/tests/` and a `w38-*` control script under
  `scripts/`, plus the `controls:` recipe line in `justfile`. The two land in the same task:
  `scripts/check-control-wiring.py` refuses a script no recipe runs and a recipe line naming a
  script that does not exist.
- `docs/TRUST.md` — the provider billing and IO row this wave owes (see Proof).

## Tasks

- **T1 The bound is a field, not a convention.** `TurnRequest` gains a `RequestBound`
  (`output_tokens`, `reasoning_tokens`, both `u64`, zero is a refusal and not an unbounded
  request) and no request is constructed without one. That is twelve construction sites in four
  files: `telos-agent/src/model_loop.rs:336`, nine in
  `telos-agent/src/providers/openai_compat.rs` (from line 477),
  `telos-agent/src/providers/mock.rs:226` and
  `telos-agent/tests/providers_fixtures.rs:33`. Each names its figure; there is no default
  that silently means "no limit", because a default cap is a cap nobody chose.
- **T2 Enforcement at the wire, and an honest capability.** `build_body` carries the bound on every
  request, and each adapter declares `BoundCapable::{Enforceable, Declined}` naming the field it
  sent. Vendor spellings differ (`max_tokens` against `max_completion_tokens`, a reasoning budget
  against a thinking configuration), so the mapping lives in the adapter and the report is what
  the adapter can prove it sent. An adapter that reports `Enforceable` and whose provider drops
  the field is a defect at the billing boundary (Named trust, Proof); an adapter that reports
  `Declined` is honest and its requests are not hard-capped, so their financial-control label is
  **ADVISORY** (`docs/DIAGNOSTICS.md` §7.7). `Declined` is what keeps that label true rather than
  decorative.
- **T3 Bound arithmetic, closed refusals.** The bound is a ceiling the provider enforces, and its
  financial role is that the ceiling is declared and refused when unaffordable: a ceiling above the
  row's remaining held allowance returns `Refusal::AllowanceExhausted` naming both figures, and a
  ceiling with no ceiling at the provider is refused as unbounded. The reservation is not drawn to
  the ceiling on every turn; settlement uses the provider-reported actuals and an over-draw is
  refused, which is W37's T4 and T6 contract and is not re-litigated here. What is never done:
  raising a ceiling to make a budget work (`docs/DIAGNOSTICS.md` §7.6).
- **T4 Retries are accounted.** An attempt is a billable provider request, so each one allocates
  from the reservation before it is sent, against a per-model-call account holding both
  `attempts_used` / `attempts_bound` and `micro_usd_used` / `micro_usd_bound`. The existing
  `max_retries` count (`telos-agent/src/model_loop.rs:33`) stays and stays necessary: a
  micro-USD bound alone admits an unbounded number of tiny attempts, and a count bound alone admits
  one attempt far larger than the allowance. An attempt with nothing left to allocate is not sent.
  Exhaustion is a typed refusal naming attempts used and bound, emitted as the existing
  `StreamRetry`-then-stop shape, and never a loop. Whether a given error is retryable remains the
  classifier's decision and is untouched here.
- **T5 Conservative cache-miss pricing by tier.** The allocation figure for one request is a pure
  function of the frozen card, the expected total prompt tokens and the declared caps: select the
  tier by the largest `over_tokens` at most the expected total prompt tokens
  (`telos-core/src/stats/rates.rs:91`), then price the cache-miss composition — uncached
  input at the full `input` rate, a cache read credited nothing, a cache write charged the write
  premium — in `i128`, rounded half away from zero, with no `f64` anywhere in the core. Selecting
  by the largest matching threshold, rather than by the order the tiers appear in the JSON, is what
  makes the price conservative under any table ordering. Cost O(1) per request once the selected
  rates are in hand: one threshold scan over the tier list and five checked products, stated at the
  definition.
- **T6 The version is frozen across the whole turn.** The reservation records `rate_version`
  (`docs/DIAGNOSTICS.md` §0, principle 5) and settlement prices at the recorded version, never at
  the table current at settlement time. W37 already refuses a changed card at `allocate`
  (`Refusal::PriceChanged`); W38 adds the version to the row and the card, and the refusal names
  both versions rather than two prices.
- **T7 The cache-savings forecast is a counterfactual in its own record.** The read saving that
  would apply at the recorded version, computed by `cost_read`, carries provenance
  `counterfactual` (`docs/DIAGNOSTICS.md` §0, principle 3), is stored beside the response, and is
  not a field of the type the debit path reads. That is the structural claim: the forecast cannot
  be debited because the debit has no member to read it. A reservation therefore charges the
  conservative miss figure while the forecast sits beside it, and the two are reported as the pair
  `docs/DIAGNOSTICS.md` §2 requires rather than as "savings".
- **T8 The label is on the row.** A reservation for a `Declined` route records
  `financial_control: ADVISORY` and renders it; a HARD route is refused without one. The label is
  what §7.7's sentence about external OpenCode workers rests on, so it is recorded at the row that
  spends and not in a view.

## Controls

A `w38-*` script under `scripts/`, wired into `just controls` in the same task. No leg writes the
live tree: each runs in a scratch copy under a private `CARGO_TARGET_DIR`, bound to the live tree
by the sha256 of the copied sources and re-checked at exit, as W36's and W37's scripts do. Every
leg is named, its red is attributable to the mechanism it covers, and a compile error is not an
attributable red.

The four controls `docs/ROADMAP.md` W38 requires, each with the defect it must redden:

- **`ctrl-w38-mock-ignores-output-cap`** — a mock provider that ignores the cap and reports more
  output tokens than the bound. The allowance assertion reddens: the turn exceeds its bound with
  no refusal and the settlement draws above the bound's figure. This is the §7.9 row "request
  bound: a mock provider that ignores the output cap", and it reddens a bound that is declared on
  `TurnRequest` but never sent, as well as an assertion that was deleted.
- **`ctrl-w38-retry-exhaustion-stops`** — a provider that fails retryably on every call. The loop
  stops at the bound: the observed request count equals the attempts bound, never bound plus one,
  and the refusal names attempts used and bound. Reddens a loop that retries past the bound, and
  reddens an exhaustion that is silent. This is the §7.9 row "retry exhaustion under the bounded
  retry account".
- **`ctrl-w38-tier-baseline-above-threshold`** — expected total prompt tokens above a tier
  threshold price at the tier and not at the baseline, and the same table with its tiers in reverse
  order selects the same tier and the same figure. Reddens the baseline applied above the
  threshold, and reddens a selection that depends on JSON order. This is the §7.9 row "tier
  selection at the expected request size".
- **`ctrl-w38-forecast-never-debited`** — a request with a large cache read and a correspondingly
  large forecast: the forecast rises while the reserved charge is unchanged, and a seeded mutation
  that routes the forecast into the debit reddens it. This is the §7.9 counterfactual row: cache
  accounting is disabled rather than mis-debited otherwise.

A fifth leg answers the remaining §7.9 row this wave touches:
**`ctrl-w38-rate-version-pinned`** — a table re-versioned between reservation and settlement leaves
the settlement priced at the recorded `rate_version`, and the row names the version it was reserved
at. Reddens a settlement that re-prices at the new table.

Each of the four carries a seeded mutation restored byte-identically, in the style of
`seed-w37-stale-reread` and `seed-w37-release-returns-held`: one that drops the wire field from
`build_body`, one that moves the retry bound check after the send, one that prices at
`table.baseline()` instead of the selected tier, one that debits the forecast. The script falsifies
itself, as W36's does: with `admit`-equivalent enforcement removed, it exits 1 with named failures
rather than green.

## Acceptance

The gate set the implementation slice runs, each a command with an exit status. None of them has
been run for W38 at the time of filing, because no W38 artifact exists; the figures below are the
state read from the tree at filing, not results for this wave.

```sh
cargo test -p intent-agent --test w38_request_bound     # the wave's own target
cargo test -p intent-runtime --test budget_state        # W37's target, still green
cargo clippy --workspace --all-targets -- -D warnings
cargo fmt --all -- --check
python3 scripts/w38-controls.py
python3 scripts/check-control-wiring.py --justfile justfile
./target/debug/intent check                             # docs_paths, doc_roles, rfc_language
```

Acceptance criteria, each falsifiable by a named control: every request declares an output and a
reasoning bound and both reach the wire; a bound with no provider-side ceiling is refused rather
than sent; every attempt allocates before it is sent and an attempt with nothing to allocate is not
sent; retry exhaustion stops at the bound with a typed refusal; the allocation figure prices a
cache miss at the tier for the expected request size under any tier ordering; settlement uses the
recorded `rate_version`; the cache-savings forecast moves no money; a `Declined` route's row reads
ADVISORY.

The workspace test scope is open at filing and is not this wave's gate:
`docs/waves/w37-budget-reservations.md`
records `cargo test --locked --workspace --all-targets` passing 755 tests over 53 of 54 targets and
then exceeding a 300 s bound inside
`crates/intent-cli/tests/tooling_prototype.rs::warm_reuse_cycle_is_measured_and_route_classified`.
Re-run it at integration and attribute any failure before it lands on this wave.

## Proof

No proof claimed at filing. Grade `tested`: every figure comes from a test that executes the
adapter path and the budget module, and none from a kernel check. The two candidates named in
`docs/ROADMAP.md` W38 and in `docs/DIAGNOSTICS.md` §7.8 are the **request-bound** core (declared
bound, frozen card, expected size → conservative allocation figure, with the closed refusal set)
and the **retry-account** core (attempts used, attempts bound, micro-USD used, micro-USD bound →
permit or typed refusal). Whoever extracts them adds the `#[pure_core]` attribute and the
`[[core]]` row in `proof/register.toml` in the same task, which `scripts/proof-register.py`
enforces in both directions, plus a mutation control in the frozen artifact that reddens
`lake build`. No attribute is written at filing, so no register row is owed yet.

Extraction is not free here and the assessment is recorded so the next task does not discover it:
`RateTable` carries a `Vec<Tier>` and a `String` version, and `docs/PROOF.md` §4 records
`aggregate` and `resolve_role` as assessed-owed for exactly that reason (`Vec`, `String`, `Option`,
dynamic allocation outside the fragment). The cores are therefore stated over integer rates and an
integer version digest, with the JSON table and the version string at the encoding boundary. This
is an assessment, not a measured extraction result.

**Trust boundary.** `docs/DIAGNOSTICS.md` §7.8 and `docs/TRUST.md` name it: "provider billing and
IO are tested, not proved." `docs/TRUST.md` row 6 covers provider HTTP parsing and says nothing
about billing, so **this wave owes its own row**, with the enforcement point at the request that
carries the bound and the failure mode a provider that ignores the cap or reports usage that does
not match it. An unlisted boundary is a bug under that table's own rule.

Not established by anything here: that a provider honoured the cap; that a reported usage figure
is complete, or in the right bucket, or cache-exclusive where the adapter assumes it
(`docs/DIAGNOSTICS.md` §2.5's usage-semantics rule); that the gateway charged the prices in the
frozen table; that an adapter's field name reached the model that bills the request; that the
pinned tokenizer's expected size is the size the provider counts; and that a `Declined` route's
label keeps the spend inside anything.

## Out of scope

Hard financial control over external OpenCode workers: they carry the ADVISORY label
(`docs/DIAGNOSTICS.md` §7.7) until their billable requests face equivalent enforcement, and this
wave records the label rather than the control. The admission check that consumes a bound — §7.5's
sixth, price and request bound (W39); the planner, the economics rail and the diagnostics overlay
(W40); the host snapshot (W36); the monthly limit, the price tables and the reservation envelope
itself (W37's contract); the retryable/not-retryable classification in `classify`, which stays the
classifier's single decision (`docs/SWARM.md` rule 4); a change to the cost engine's integer
encoding or its versioned-JSON format; any new provider or model; and purchasing credits.