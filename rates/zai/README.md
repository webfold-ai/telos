# zai rate tables

`RateTable` for `telos-core/src/stats/rates.rs`, micro-USD per 1,000,000 tokens.
The schema is `#[serde(deny_unknown_fields)]`; the vendor citation lives here,
not in the JSON (a `note` field is a refusal).

## The figures

Read once, by the coordinator, from the provider's own pages on 2026-12-16.
The fetched copies are kept on the build box (the lane's cache), not in this
repository; their sha256s are recorded so a later reader can check the same
bytes.

| Source | sha256 |
|---|---|
| <https://docs.z.ai/guides/overview/pricing> | `5361f408dab485bcb9abd6a8c3e56e61f8584b88c00070ecafd5f6aeeb6147d0` |
| <https://docs.z.ai/devpack/overview> | `95c694925f6f58041e2cf0bd5a15c49c274baa6a3a6b69e6bff7773fb3bc0f82f` |

API list prices, per 1M tokens, by the page's column order
(Input / Cached Input / Cache Storage / Output):

| Id | Input | Cached input | Cache storage | Output |
|---|---:|---:|---|---:|
| `zai/glm-5.4` | $1.40 | $0.26 | Limited-time Free | $4.40 |
| `zai/glm-5.3` | $1.40 | $0.26 | Limited-time Free | $4.40 |
| `zai/glm-5.3-flash` | $0.15 | $0.03 | Limited-time Free | $0.50 |

Field mapping, stated because the table's nine fields are narrower than the
page:

- `input` / `output` / `cache_read` are the page's Input / Output / Cached Input.
- `reasoning` = `output`: the page has no separate reasoning row and thinking
  tokens are billed as output.
- `cache_write` = the Cache Storage column. It is the only cache-write-side
  figure the page publishes; it reads **"Limited-time Free"** (0) on the read
  date, and that phrase and date belong beside the zero. When the promotion
  ends the row is re-read from the page - never inferred.
- `tiers` = `[]`: the page publishes one row, not a context ladder.

`effective_from` is the read date, not the day the promotion started.

## The convention the ledger uses (why these are SHADOW dollars)

The fleet's pool is a **coding plan**, not per-token billing: its cost is a fee
against credits. So:

- **(a) reconcile in tokens per id** against the provider's usage page for the
  window - the plan reports tokens and credits, not dollars. The pre-registered
  five percent comparison reads on tokens for the subscription pools.
- **(b) report dollars at the API list prices above as a LABELLED shadow price**
  (`shadow_usd_list`), never as the plan's cost.
- **(c) report plan credits alongside**, by the published rule
  `credits = (input x input_multiplier + cached x cached_multiplier + output x output_multiplier) / 10,000`
  (multipliers: `zai/glm-5.4` 4.6 / 1.1 / 16; `zai/glm-5.3` 6.9 / 1.7 / 24;
  `zai/glm-5.3-flash` 2.3 / 1.15 / 8). Which plan the fleet holds and what it
  costs is the owner's fact, not recorded here.
- **(d) the free route** (`opencode-go/subq-savant-1.4-free`) is USD 0 by fact
  with its tokens counted - free, not unpriced by omission.
- **(e) `zai/glm-5.3-flash`** prices at its list row above.

The models.dev snapshot (`conduit/data/models-dev-prices.json`, fetched
2026-11-27) is **superseded for these ids** by this paste; its `zai-coding-plan`
row for `zai/glm-5.4` prices every field at zero, which is the trap the ledger's
zero-row check records rather than sums.

## Tests

`telos-agent/tests/cost_rates.rs`: the committed tables load through
`RateRegistry::load_dir`; `zai/glm-5.3` prices 1M input + 1M output at exactly
5,800,000 micro-USD; an id with no table (`opencode-go/subq-savant-1.4-free`)
is absent, named and zero - never priced at a neighbour's rate.
