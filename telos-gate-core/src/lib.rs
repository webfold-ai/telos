//! telos-gate-core: what the telos tool-call gate needs that is not the policy engine.
//!
//! * [`wire`]: the `POST /v1/gate` request and response documents (version 1).
//! * [`receipt_log`]: an fsynced, append-only JSON-lines log of decision receipts.
//! * [`service`]: request validation, bearer auth, decide, record, answer: [`service::GateService`].
//! * [`http`]: a small strict HTTP/1.1 server around it.
//!
//! The engine is the [`service::Decider`] trait. The `telos-gate` binary implements it with
//! `telos_policy::PolicyEngine::authorize` and builds the receipt with `telos_receipt`;
//! nothing here depends on either, so this crate compiles and its tests run without them.
//!
//! Consumer: `sre-core`'s `TelosHttpGate` (wachd-rust, `sre/src/gate.rs`). The wire fixtures in
//! `wire::tests` are copied verbatim into that crate's tests; change both together.

#[cfg(feature = "native")]
pub mod cli;
#[cfg(feature = "native")]
pub mod http;
pub mod policy_binding;
pub mod receipt_log;
pub mod service;
pub mod util;
pub mod wire;
