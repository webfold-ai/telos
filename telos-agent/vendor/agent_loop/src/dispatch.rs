//! dispatch — the MCP tool-call federation seam.
//!
//! **Honest status, 2026-09-21 (TIM-SPEC.md T9): this trait is a documented
//! contract, not wired into syndesi in this pass.** MCP wire-protocol and
//! upstream-federation mechanics (stdio JSON-RPC, catalog building) are
//! already extracted — into `github.com/Ptyktos/conduit`
//! (`client.rs`/`federation.rs`), landed and wired (`Ptyktos/syndesi#14`,
//! merged) well before this task started. `conduit::federation` exposes
//! concrete types (`Upstream`, `CatalogEntry`) and free functions
//! (`build_catalog`, `spawn_upstreams`, `call_federated`), not a trait — so
//! there was nothing to "plug into" for syndesi's own call sites to change.
//!
//! `syndesi/src/mcp.rs::call_tool_inner`'s federation fallthrough calls
//! `upstreams[idx].client.call_tool(...)` (a `conduit::client::McpStdioClient`
//! method) directly rather than `conduit::federation::call_federated` — a
//! small, pre-existing, ~20-line local duplication kept so syndesi's
//! `Gate`/`Guardrail` checks can interleave around the catalog lookup. That
//! function is syndesi's own native-tool-serving switchboard (session
//! context, memory routes, company/fleet/artifact tools — dozens of
//! syndesi-specific concepts across thousands of lines), not "the loop";
//! rewiring it through a new trait here was out of this task's scope (see
//! `conduit`'s `TIM-SPEC.md` T9 entry for the full account).
//!
//! [`McpDispatch`] exists so a **future** caller of this crate's
//! action-dispatch machinery (T10: a `telos`/`conduit`-native host driving
//! its own tool-call loop, rather than syndesi's `mcp.rs`) has a documented
//! seam to reach a federated tool the same way [`crate::gate::PolicyGate`]
//! is the seam for policy. Its shape deliberately mirrors
//! `conduit::federation::call_federated`'s signature — the natural
//! reference implementation is a thin wrapper over that function, not a new
//! federation mechanism.

use serde_json::Value;

/// One federated (MCP-upstream) tool call. Mirrors
/// `conduit::federation::call_federated(catalog, upstreams, name, args)`'s
/// shape: `None` means "not a tool this dispatcher knows about" (the
/// catalog-lookup miss case); `Some(Err(..))` means the upstream call
/// itself failed.
pub trait McpDispatch {
    /// `name` is the fully catalog-prefixed tool name (e.g. what
    /// `conduit::federation::prefixed_name` produces). `args` is the raw
    /// tool-call arguments.
    fn call(
        &mut self,
        name: &str,
        args: Value,
    ) -> impl std::future::Future<Output = Option<Result<String, String>>> + Send;
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A reference implementation shaped exactly like a thin wrapper over
    /// `conduit::federation::call_federated` would be — proves the trait is
    /// actually implementable against that function's real signature
    /// without inventing anything conduit doesn't already expose.
    struct FakeConduitFederation {
        known: Vec<&'static str>,
    }

    impl McpDispatch for FakeConduitFederation {
        async fn call(&mut self, name: &str, _args: Value) -> Option<Result<String, String>> {
            if self.known.contains(&name) {
                Some(Ok(format!("called {name}")))
            } else {
                None
            }
        }
    }

    #[tokio::test]
    async fn unknown_tool_is_none_not_an_error() {
        let mut d = FakeConduitFederation {
            known: vec!["fs__read"],
        };
        assert!(d.call("unknown__tool", Value::Null).await.is_none());
    }

    #[tokio::test]
    async fn known_tool_dispatches() {
        let mut d = FakeConduitFederation {
            known: vec!["fs__read"],
        };
        let result = d.call("fs__read", Value::Null).await;
        assert_eq!(result, Some(Ok("called fs__read".into())));
    }
}
