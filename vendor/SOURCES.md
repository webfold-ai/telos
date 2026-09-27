# Upstream source snapshots

| Directory | Upstream | Revision | License used by Telos |
| --- | --- | --- | --- |
| `decision-engine` | `https://github.com/juspay/decision-engine` | `d6468f0` | Apache-2.0 (`crates/gsm` only) |

The decision-engine repository's server package `open_router` is AGPL-3.0 and
has no library target. `telos-policy` links only its separately licensed GSM
library. GSM maps connector errors to retry/default decisions; it does not
implement the server's full routing algorithm.

`prism` (`https://github.com/juspay/hyperswitch-prism`, Apache-2.0 `sdk/rust`)
is deferred to a follow-up PR — the PSP-call wiring
(`telos_policy::policy::routing::prism::execute`, an authorization adapter
around Prism's `HttpClient::execute`) is not part of this change.
