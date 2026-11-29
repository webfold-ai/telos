//! Integration doc: hyperswitch-prism reference is at `vendor/prism/`.
//!
//! `vendor/prism/` is the Apache-2.0 hyperswitch-prism Rust workspace (cloned
//! for design parity, ~85MB, 30+ workspace crates). It is **not** path-deped
//! from telos-policy because the SDK pulls in `reqwest`, `tonic`, and
//! `uniffi` — three crates the Webfold substrate directive explicitly bans
//! ("transport replaces reqwest/hyper/native-tls/openssl"; apeiron/biota
//! replace uniffi).
//!
//! The PSP-call surface telos-policy actually needs is `authorize-then-POST`:
//! given a Cedar-permitted proposal, send a POST with a bearer token, read
//! the response bytes. `policy::routing::execute_psp` implements that on top
//! of `transport::http_client`, which is the substrate-approved equivalent.
//!
//! To upgrade to a full prism integration in the future, two paths:
//! 1. Add `prism-sdk` as a feature-gated path dep, gated behind
//!    `feature = "prism-experimental"` so the default build stays substrate-clean.
//! 2. Reimplement the prism `HttpClient` adapter in
//!    `policy::prism_shim::HttpClientShim` so the prism type's interface
//!    (`new`, `execute(req, network_config)`) lines up with `transport`.
//!
//! Neither is on the near-term path. Routing today goes through
//! `policy::routing::execute_psp`.

#[allow(dead_code)]
pub(crate) const PRISM_VENDORED_AT: &str = "vendor/prism/";
