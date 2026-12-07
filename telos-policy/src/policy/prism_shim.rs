//! Integration note: the payment-service-processor call surface.
//!
//! Routing in `policy::routing` calls a payment service provider with
//! `authorize-then-POST`: given a Cedar-permitted proposal, send a POST with a
//! bearer token and read the response bytes. `policy::routing::execute_psp`
//! implements that on top of `transport::http_client`.
//!
//! An open-source Prism connector workspace was once cloned under
//! `vendor/prism/` for design parity only. It was never a path dependency (its
//! SDK pulls in `reqwest`, `tonic` and `uniffi`, none of which this substrate
//! uses), and it is not part of this repository; no Prism source is compiled
//! here. The module name is kept for the path `policy::prism_shim` that
//! `policy/mod.rs` already declares.
