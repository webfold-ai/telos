# Source snapshots

`telos-policy/vendor/prism` is a snapshot of
[`juspay/hyperswitch-prism`](https://github.com/juspay/hyperswitch-prism).
Its original licence texts and notices remain in that directory. It is kept
for design reference and is not a dependency of `telos-policy`.

The gateway-status lookup in `telos-policy/src/policy/gsm.rs` is original
repository code. It accepts caller-owned rules through `GsmLookup`; it does
not bundle a third-party implementation or connector-rule database. The
native API preserves issuer-first matching and connector fallback. Callers
use `telos_policy::policy::gsm` for its data types and store interface.
