# Policy lookup source

The gateway-status lookup in `telos-policy/src/policy/gsm.rs` is original
repository code. It accepts caller-owned rules through `GsmLookup`; it does
not bundle a third-party implementation or connector-rule database. The
native API preserves issuer-first matching and connector fallback. Callers
use `telos_policy::policy::gsm` for its data types and store interface.
