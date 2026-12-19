//! telos-bridge: the governed MCP bridge from 0sec to local Telos and Orca.
//!
//! The MCP framing is `conduit-mcp`'s (the one protocol core); the Cedar gate
//! is `telos-policy`'s existing `PolicyEngine::authorize` entry point; the
//! receipts are `telos-receipt`'s canonical shape written through
//! `telos-gate-core`'s durable log. This crate owns only the bridge: the tool
//! surface, the token slot, the HTTP/TLS front and the order of those steps.
//! The design is `docs/design/telos-bridge.md`.

pub mod backends;
pub mod bridge;
pub mod catalog;
pub mod config;
pub mod http;
pub mod policy;
pub mod server;
pub mod slot;
pub mod tls;
