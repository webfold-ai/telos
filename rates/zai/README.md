# zai rate tables

`RateTable` for `telos-core/src/stats/rates.rs`, micro-USD per 1,000,000 tokens.
The schema is `#[serde(deny_unknown_fields)]`; the vendor citation lives here,
not in the JSON (a `note` field is a refusal).

## What is here

| File | Name | Source |
|---|---|---|
| `glm-5.3.json` | `zai/glm-5.3` | the models.dev snapshot committed at `conduit/data/models-dev-prices.json` (fetched 2026-11-27), row `glm-5.3`, provider `tencent-tokenhub`: input $1.40, output $4.40, cache read $0.26 per 1M |
| `glm-5.3-flash.json` | `zai/glm-5.3-flash` | the same snapshot, row `glm-5.3-flash`: input $0.15, output $0.50, cache read $0.03 per 1M |

No figure was re-read from a vendor page by this lane; the snapshot is the
source and its fetch date is the `effective_from`. `cache_write` is not listed
in the snapshot, so it is priced as plain input (the conservative reading
`conduit/src/sessions/pricing.rs` documents), never as zero. `reasoning` is
priced as output, which is how every provider that reports it bills it.

## What is NOT here, and why

`zai/glm-5.4` - the main pool lane - has **no table** at this commit. The
snapshot's row for it (provider `zai-coding-plan`) prices input, output and both
cache counters at **zero**, and a zero row is worse than an absent one: the
cost comes back `0` with zero unpriced tokens, so a $0 total looks measured.
The row is corrected from the provider's own page, read once by the
coordinator, and only then committed. Until it lands the ledger reports the id
as `priced: false` with the reason naming the missing table (fail closed), and
E1's ±5 percent reconciliation is not read for it.

`opencode-go/subq-savant-1.4-free` has no row in the snapshot either; it is
reported unpriced with its reason, not assumed free.
