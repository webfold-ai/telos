# Upstream source snapshots

| Directory | Upstream | Revision | License used by Telos |
| --- | --- | --- | --- |
| `decision-engine` | `https://github.com/juspay/decision-engine` | `d6468f0` | `crates/gsm` only (its manifest declares Apache-2.0); nothing else from the repository is kept |

The decision-engine repository as a whole is AGPL-3.0 (its README and root LICENSE).
Only the `crates/gsm` library is kept here: its `Cargo.toml` declares `license = "Apache-2.0"`
and it is a separate workspace member with no dependency on the server. The rest of the upstream
tree (the AGPL server, deployment files, docs and website) was removed on 2026-11-12, so no AGPL
file remains in this repository. GSM maps connector errors to retry/default decisions; it does
not implement the server's full routing algorithm. Upstream ships no separate LICENSE file for
the crate: if that provenance is not acceptable, replace `gsm` with an in-house lookup (the
surface used is `GsmLookup`, `GsmErrorInfo`, `GsmInfo` and `lookup_from_error_info`, in
`telos-policy/src/policy/routing.rs`).

`prism` (`https://github.com/juspay/hyperswitch-prism`, Apache-2.0 `sdk/rust`)
is deferred to a follow-up PR — the PSP-call wiring
(`telos_policy::policy::routing::prism::execute`, an authorization adapter
around Prism's `HttpClient::execute`) is not part of this change.
