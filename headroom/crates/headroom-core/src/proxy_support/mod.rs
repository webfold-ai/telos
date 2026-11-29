//! proxy_support — proxy-specific bits extracted from the deleted
//! `crates/headroom-proxy/` crate.
//!
//! ai-gateway already wires `headroom-core` as router-wide middleware
//! (`pipelines/headroom_compress.rs`). The proxy crate was a parallel
//! axum implementation; those axum-specific modules have been moved
//! here as public modules so ai-gateway (or any consumer) can pull
//! them via `headroom_core::proxy_support::*`.
//!
//! Each module is self-contained:
//! - `sse`:           byte-level SSE framer + Anthropic/OpenAI state machines
//! - `observability`: Prometheus metrics + `/metrics` endpoint
//! - `websocket`:     WebSocket reverse-proxy handler
//! - `headers`:       hop-by-hop header filter + X-Forwarded-* injection
//! - `responses_items`: per-item-type parsing for OpenAI Responses API

pub mod headers;
pub mod observability;
pub mod responses_items;
pub mod sse;
pub mod websocket;
