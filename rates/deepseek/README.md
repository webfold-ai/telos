# DeepSeek rate tables

`RateTable` for `telos-core/src/stats/rates.rs` `RateTable`, micro-USD per 1,000,000
tokens. The schema is `#[serde(deny_unknown_fields)]` and carries exactly nine fields
(`version`, `currency`, `input`, `output`, `reasoning`, `cache_read`, `cache_write`, `tiers`,
`effective_from`), so a `note` or `vendor_quote` field is a refusal, not a comment. The vendor
citation lives here.

## Two names, one price row

| File | Name | Status |
|---|---|---|
| `deepseek-flash.json` | `deepseek-flash` | the currently sold SKU |
| `deepseek-chat.json` | `deepseek-chat` | the retired name, still accepted, served and billed at the Flash row |

The two files carry the same nine fields and identical price figures, byte for byte. They MUST
keep pricing identically: a campaign billed under one name and read back under the other would
otherwise hold two totals for one turn, and neither total would show the drift.

The control is `flash_and_retired_name_price_identically` in `telos-core/src/stats/rates.rs`.
It loads both files through `RateRegistry::load_dir`, asserts the two `baseline()`s are equal,
and prices one fixture through each:

```text
1M input + 1M output + 1M reasoning + 2M cache_read + 1M cache_write
```

Both totals are **3,012,000 micro-USD (`$3.012`)**, hand-derived from the peak row below:
`1M × $0.30 + 1M × $1.20 + 1M × $1.20 + 2M × $0.006 + 1M × $0.30`. Every bucket is a whole
number of millions of tokens, so a one-unit drift in **any** of the five prices moves a total by
at least one micro-USD, and the pinned figure catches a drift that moved both files together.

## The price row

Source: <https://api-docs.deepseek.com/quick_start/pricing>, read 2026-10-04 by the RATE-TABLE
lane. This lane copied a figure and changed none; it did not re-read the pages.

Vendor quote per 1M tokens, and the field it fills:

| Vendor row | Off-peak | **Peak (both tables)** | Field | micro-USD/1M |
|---|---:|---:|---|---:|
| 1M input tokens, cache hit | $0.003 | **$0.006** | `cache_read` | 6000 |
| 1M input tokens, cache miss | $0.15 | **$0.30** | `input` | 300000 |
| 1M output tokens | $0.6 | **$1.2** | `output`, `reasoning` | 1200000 |

Three fields the vendor does not publish separately, each priced at its conservative neighbour
rather than at an invented discount:

- `cache_write` = the cache-miss price (`input`, 300000). DeepSeek publishes no cache-write
  charge, only hit and miss.
- `reasoning` = the output price (1200000). Thinking tokens are billed as output tokens; the
  page says billing is on "the total number of input and output tokens by the model".
- `tiers` = `[]`. The vendor publishes one price row, not a context-size ladder, so there is
  nothing to tier on. `RateTable::effective` then leaves the baseline in place.

### Why peak

Peak hours are 01:00–04:00 and 06:00–10:00 UTC, Monday to Friday, excluding Chinese public
holidays. Every other hour, weekends and holidays included, is off-peak and billed at half. The
table carries one price per bucket and no time-of-day term, so it carries the upper bound: a run
that happened off-peak is priced at up to twice its true cost, never at less. The M1 row is a
ceiling (`≤$5/run`, 5,000,000 micro-USD), and a ceiling read off a price that under-counts is
the failure mode to refuse. Halve all five fields for an off-peak campaign.

### Version

`version` is `ds-2026-10-04-peak`, ISO-dated on the day the table was written. `RateRegistry::load_dir`
keys it as `(deepseek, deepseek-flash, ds-2026-10-04-peak)` and
`(deepseek, deepseek-chat, ds-2026-10-04-peak)`, `stats::sqlite::rebuild` and
`artifacts/m1-demo/report.py` `pick_table` read it back as `cost.rate_version` on a response row,
and `telos-runtime stats cost --rates rates/` prices the same log from the same table. The suffix keeps
`peak` in the identifier; a later table must carry a later date so the greatest-version pick
(`report.py` `pick_table`, `sorted(...)[-1]`) still resolves to the newest quote.

## What makes `deepseek-chat` price at this row

`deepseek-chat` has no row of its own on that page. Three vendor statements fix what the name
bills:

- Change log 2026-04-24: the legacy names `deepseek-chat` and `deepseek-reasoner` "will be
  discontinued in three months (2026-07-24)"; until then they pointed at the non-thinking and
  thinking modes of `deepseek-v4-flash`.
- Pricing page footnote 1 (2026-09-10 release): the retired names "are still accepted, but the
  corresponding models have been retired, their requests are served by the DeepSeek-V4.1-Flash
  model and billed at the Flash price."
- Change log 2026-09-10: from 04:00 UTC 2026-09-14 every `deepseek-v4-pro` request routes to
  V4.1-Flash at V4.1-Flash rates, and the news page records that pricing effective 04:00 UTC
  2026-09-10, which is this table's `effective_from`.

So the Flash row is the only published price that applies to the name. Its table is kept because
the archived rows carry that `(provider, model)` pair
(`runs/tiny-real-deepseek/t01-write-greeting/trial_0/events.jsonl`); a new campaign under
`deepseek-flash` prices from `deepseek-flash.json` and reaches the same figures.

## Grades

- `measured` — the vendor figures, read from the pages named above on 2026-10-04.
- `tested` — the loaders and the cost path: `cargo test -p intent-core` (the equality control
  and the sign refusals) and `python3 artifacts/m1-demo/report.py self-test` (12/12, of which
  three are the sign cases: two seeded negatives and the restored table they are read against).
- `inference` — that the retired `deepseek-chat` name bills at the Flash row, and that
  `deepseek-flash` names the SKU the vendor pages call `DeepSeek-V4.1-Flash`. The vendor states
  the routing and the billing rule; the mapping from either name to that row is the deduction,
  not a quote headed with that name. If DeepSeek revives a distinct `deepseek-chat`, or prices
  `deepseek-flash` apart from V4.1-Flash, the fix is a new file, not an edit.

## What the loaders refuse, and what they do not

A scratch copy of one of these tables with one field broken, read by both loaders
(`report.py load_rates` and `telos-runtime stats cost --rates`):

| Corrupted copy | `report.py load_rates` | `telos-runtime stats cost --rates` |
|---|---|---|
| `tiers[0]` without `cache_write` | refused, names the tier's five fields | exit 1, `missing field \`cache_write\`` |
| top-level `cache_write` removed | refused, `missing=['cache_write']` | exit 1, `missing field \`cache_write\`` |
| a tenth key `vendor_quote` | refused, `extra=['vendor_quote']` | exit 1, `unknown field \`vendor_quote\`` |
| `input: -300000` | refused, `rate table: negative price for input` | refused, `rate table: negative price for input` |

A negative price has no reading: priced, it lowers a total by exactly the deficit and nothing in
the total shows it — the seeded `-300000` took a 1,000,000-input fixture from 1,814,700 to
1,214,100 micro-USD with no refusal at all. `RateTable::negative_price_field` names the offending
field and `RateRegistry::load_dir` refuses on it (`telos-core/src/stats/rates.rs`);
`load_rates` refuses on the same text (`artifacts/m1-demo/report.py`). Both read the five price
fields in the same order (`PRICE_FIELDS`) and name a tier's price `tiers[i].<field>`. Tests:
`negative_price_is_refused_by_name`, `negative_price_field_names_the_first_offender`,
`negative_input_price_is_refused`, `negative_tier_price_is_refused`.

Two things are still not refused, stated because they are notes and not contracts. A table
inserted into a `RateRegistry` programmatically (`RateRegistry::insert`) is not sign-checked;
the enum that could carry the refusal is `StatsError` and it has no rate-table variant. And
`over_tokens` is a threshold, not a price, so a negative one is not a sign refusal here.

Read this file before changing a number in it.