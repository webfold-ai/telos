//! The one per-vendor cache capability table, and the internal `lineage_key`
//! (`docs/DIAGNOSTICS.md` §2.5 "Vendor capability table" / "`lineage_key`").
//!
//! Cache semantics derive from this table rather than from branches sprinkled
//! through the loop. The `lineage_key` is internal: it keys projections and
//! affinity headers and **MUST NOT** be sent as a vendor's `prompt_cache_key`.

use std::collections::BTreeMap;
use std::sync::OnceLock;

use serde::{Deserialize, Serialize};

use crate::store::sha256_hex;

/// How a vendor's cache is addressed (`docs/study/reasonix.md` §1.8).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CacheCapability {
    /// Anthropic-style explicit `cache_control` breakpoints.
    ExplicitBreakpoints,
    /// DeepSeek-style automatic prefix cache; no markers on the wire.
    AutomaticPrefix,
    /// OpenAI/MiMo-style `previous_response_id` + digest guard.
    StatefulContinuation,
    /// Opt-in session-cache header (DashScope).
    OptInSessionCache,
    /// Gateway affinity header (OpenCode Go).
    GatewayAffinity,
    /// No cache semantics at all.
    Stateless,
}

/// One vendor's cache row.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProviderCapability {
    pub provider: String,
    pub capability: CacheCapability,
    /// Vendor lock-in TTL in milliseconds, when the vendor has one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ttl_ms: Option<i64>,
    /// Cache-write multiplier in per-mille (1250 = 1.25×), when billed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub write_multiplier_permille: Option<i64>,
    /// The header carrying lineage affinity, when the vendor accepts one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub affinity_header: Option<String>,
    /// Human note; never a control input.
    pub notes: String,
}

impl ProviderCapability {
    /// Whether the vendor accepts an explicit cache key parameter at all. Even
    /// when `true`, Intent does **not** send [`lineage_key`] as the vendor's
    /// `prompt_cache_key` (`docs/study/reasonix.md` §1.6 naming trap).
    pub fn accepts_cache_key_param(&self) -> bool {
        matches!(self.capability, CacheCapability::AutomaticPrefix)
    }

    /// Whether the stable-prefix envelope must be byte-stable. Every caching
    /// capability requires it; a stateless vendor does not.
    pub fn requires_stable_prefix(&self) -> bool {
        !matches!(self.capability, CacheCapability::Stateless)
    }
}

/// The frozen capability table (provider id → row).
pub fn provider_cache_table() -> BTreeMap<String, ProviderCapability> {
    fn build() -> BTreeMap<String, ProviderCapability> {
        let mut t = BTreeMap::new();
        let mut add = |provider: &str, capability: CacheCapability| {
            t.insert(
                provider.to_string(),
                ProviderCapability {
                    provider: provider.to_string(),
                    capability,
                    ttl_ms: None,
                    write_multiplier_permille: None,
                    affinity_header: None,
                    notes: String::new(),
                },
            );
        };
        add("anthropic", CacheCapability::ExplicitBreakpoints);
        add("deepseek", CacheCapability::AutomaticPrefix);
        add("moonshot", CacheCapability::AutomaticPrefix);
        add("openai", CacheCapability::StatefulContinuation);
        add("mimo", CacheCapability::StatefulContinuation);
        add("dashscope", CacheCapability::OptInSessionCache);
        add("opencode-go", CacheCapability::GatewayAffinity);
        add("stepfun", CacheCapability::Stateless);

        if let Some(row) = t.get_mut("anthropic") {
            row.ttl_ms = Some(300_000);
            row.write_multiplier_permille = Some(1_250);
            row.notes = "explicit cache_control breakpoints, 5m TTL, 1.25x writes".into();
        }
        if let Some(row) = t.get_mut("deepseek") {
            row.ttl_ms = Some(86_400_000);
            row.notes = "automatic prefix cache, no wire markers".into();
        }
        if let Some(row) = t.get_mut("openai") {
            row.notes = "previous_response_id + conversation digest guard".into();
        }
        if let Some(row) = t.get_mut("dashscope") {
            row.ttl_ms = Some(300_000);
            row.affinity_header = Some("x-session-cache".into());
            row.notes = "opt-in session-cache header; summaryRequired".into();
        }
        if let Some(row) = t.get_mut("opencode-go") {
            row.affinity_header = Some("x-opencode-session".into());
            row.notes = "gateway affinity header".into();
        }
        if let Some(row) = t.get_mut("stepfun") {
            row.notes = "stateless responses".into();
        }
        t
    }
    // The table is frozen and immutable, so one build per process serves every
    // caller; `provider_cache_table` keeps handing out owned rows.
    static TABLE: OnceLock<BTreeMap<String, ProviderCapability>> = OnceLock::new();
    TABLE.get_or_init(build).clone()
}

/// The capability row for a WIRE provider id, or `None` when the id is not in
/// the table at all (an unknown vendor is not a caching vendor).
///
/// The table's ids and the adapter registry's ids are not the same namespace:
/// the wire registry spells the OpenCode Zen gateway `opencode` and Xiaomi's
/// MiMo `xiaomi`, while the table names the first by its gateway id
/// (`opencode-go`, which is also that adapter's `auth_name`) and the second by
/// its model family (`mimo`). The join lives HERE, beside the table it reads, so
/// a provider layer cannot resolve a row by string-guessing an alias.
pub fn provider_cache_row(provider: &str) -> Option<ProviderCapability> {
    let row_id = match provider {
        "opencode" => "opencode-go",
        "xiaomi" => "mimo",
        other => other,
    };
    provider_cache_table().get(row_id).cloned()
}

/// Fold a model reference and session/parent identity into a stable lineage
/// key. It excludes message counts, timestamps and projection hashes by
/// construction — none are inputs.
pub fn lineage_key(model_ref: &str, session: &str, parent: Option<&str>) -> String {
    let parent = parent.unwrap_or("");
    let material = format!("{model_ref}\u{1f}{session}\u{1f}{parent}");
    format!("lin_{}", &sha256_hex(material.as_bytes())[..32])
}

/// The wire parameters a provider adapter may set for a capability. The result
/// is sorted (a `BTreeMap`) so it can never leak iteration order, and it never
/// contains `prompt_cache_key`.
pub fn wire_cache_params(
    capability: CacheCapability,
    lineage: &str,
    previous_response_id: Option<&str>,
    affinity_header: Option<&str>,
) -> BTreeMap<String, String> {
    let mut params = BTreeMap::new();
    match capability {
        CacheCapability::StatefulContinuation => {
            if let Some(id) = previous_response_id {
                params.insert("previous_response_id".into(), id.to_string());
            }
        }
        CacheCapability::OptInSessionCache | CacheCapability::GatewayAffinity => {
            if let Some(header) = affinity_header {
                params.insert(header.to_string(), lineage.to_string());
            }
        }
        CacheCapability::ExplicitBreakpoints
        | CacheCapability::AutomaticPrefix
        | CacheCapability::Stateless => {}
    }
    params
}

/// The invariant, as a function a test can call: Intent never puts the lineage
/// key into the vendor's `prompt_cache_key`.
pub fn sends_prompt_cache_key(capability: CacheCapability) -> bool {
    let params = wire_cache_params(capability, "lin_x", Some("resp_1"), Some("x-affinity"));
    params.contains_key("prompt_cache_key")
}

/// The lineage an adapter computes AT THE WIRE BOUNDARY, where the session
/// identity is not in scope: the model reference folded with the digest of the
/// stable prefix that request is about to send. Two turns of one conversation
/// share it; a changed system prompt, instruction or tool list does not.
///
/// The material is domain-tagged `wire`, so this can never equal the value
/// [`lineage_key`] produces for the same strings.
pub fn wire_lineage_key(model_ref: &str, stable_prefix: &str) -> String {
    let material = format!("wire\u{1f}{model_ref}\u{1f}{stable_prefix}");
    format!("lin_{}", &sha256_hex(material.as_bytes())[..32])
}

/// What ONE request carries for its stable prefix, split by where it goes. An
/// empty side means "this vendor's class has no field in that position" — the
/// adapter sets nothing rather than inventing a field name.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CacheWireHint {
    /// Request HEADERS to set, name → value. Only the header-addressed classes
    /// (`OptInSessionCache`, `GatewayAffinity`) populate this, and the header
    /// name is the vendor's own, carried by the row.
    pub headers: BTreeMap<String, String>,
    /// Request-BODY fields to set, name → value. Only the body-addressed class
    /// (`StatefulContinuation`) populates this.
    pub body_fields: BTreeMap<String, String>,
}

impl CacheWireHint {
    pub fn is_empty(&self) -> bool {
        self.headers.is_empty() && self.body_fields.is_empty()
    }
}

/// The wire hint for one request, decided from the vendor's class alone.
///
/// Which classes reach the wire, and which provably cannot:
///
/// - `GatewayAffinity` / `OptInSessionCache` → the vendor's own header, on every
///   request. This is the one class the OpenAI-compatible `chat/completions`
///   surface can carry today, and the header name comes from the row, never from
///   a literal at a call site.
/// - `StatefulContinuation` → `previous_response_id`, a RESPONSES-API field. It
///   is emitted only when the caller has a response id to send, and nothing on
///   the `chat/completions` route produces one, so today this side is empty.
/// - `AutomaticPrefix` → nothing: the vendor caches the prefix with NO wire
///   marker, so a request that already sends a byte-stable prefix is already
///   optimal and adding a field would be noise the vendor may reject.
/// - `ExplicitBreakpoints` → nothing HERE. `cache_control` is a field on a
///   content block of the Anthropic Messages API; no adapter in this registry
///   speaks that surface, so there is no request to mark.
/// - `Stateless` → nothing, by definition.
///
/// An unregistered provider id is `None`: unknown is not caching.
pub fn cache_wire_hint(
    provider: &str,
    model_ref: &str,
    stable_prefix: &str,
    previous_response_id: Option<&str>,
) -> CacheWireHint {
    let Some(row) = provider_cache_row(provider) else {
        return CacheWireHint::default();
    };
    let params = wire_cache_params(
        row.capability,
        &wire_lineage_key(model_ref, stable_prefix),
        previous_response_id,
        row.affinity_header.as_deref(),
    );
    let mut hint = CacheWireHint::default();
    match row.capability {
        CacheCapability::OptInSessionCache | CacheCapability::GatewayAffinity => {
            hint.headers = params;
        }
        CacheCapability::StatefulContinuation => {
            hint.body_fields = params;
        }
        CacheCapability::ExplicitBreakpoints
        | CacheCapability::AutomaticPrefix
        | CacheCapability::Stateless => {}
    }
    hint
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn capability_table_covers_every_vendor_class() {
        let t = provider_cache_table();
        assert!(t["deepseek"].requires_stable_prefix());
        assert_eq!(t["anthropic"].write_multiplier_permille, Some(1_250));
        assert!(!t["stepfun"].requires_stable_prefix());
        assert_eq!(
            t["openai"].capability,
            CacheCapability::StatefulContinuation
        );
        assert_eq!(
            t["opencode-go"].affinity_header.as_deref(),
            Some("x-opencode-session")
        );
    }

    #[test]
    fn lineage_key_is_stable_and_excludes_counts_and_timestamps() {
        let a = lineage_key("deepseek/deepseek-chat", "sess-1", Some("parent-0"));
        let b = lineage_key("deepseek/deepseek-chat", "sess-1", Some("parent-0"));
        assert_eq!(a, b);
        assert_ne!(
            a,
            lineage_key("deepseek/deepseek-chat", "sess-2", Some("parent-0"))
        );
        // No length/order/material leak: the key is a fixed-prefix hex fold.
        assert!(a.starts_with("lin_"));
        assert_eq!(a.len(), 4 + 32);
    }

    #[test]
    fn the_vendor_prompt_cache_key_is_never_emitted() {
        for cap in [
            CacheCapability::ExplicitBreakpoints,
            CacheCapability::AutomaticPrefix,
            CacheCapability::StatefulContinuation,
            CacheCapability::OptInSessionCache,
            CacheCapability::GatewayAffinity,
            CacheCapability::Stateless,
        ] {
            assert!(
                !sends_prompt_cache_key(cap),
                "lineage_key MUST NOT be sent as prompt_cache_key for {cap:?}"
            );
        }
        // The automatic-prefix vendor accepts a key parameter, but Intent still
        // does not send the lineage key as one.
        assert!(provider_cache_table()["deepseek"].accepts_cache_key_param());
        let params = wire_cache_params(
            CacheCapability::GatewayAffinity,
            "lin_abc",
            None,
            Some("x-opencode-session"),
        );
        assert_eq!(
            params.get("x-opencode-session").map(String::as_str),
            Some("lin_abc")
        );
        assert!(!params.contains_key("prompt_cache_key"));
    }

    /// The wire registry spells two vendors by ids the table does not use. The
    /// join is here, so a provider layer resolves a row without string-guessing.
    #[test]
    fn the_wire_registry_ids_join_to_their_rows() {
        assert_eq!(
            provider_cache_row("opencode").map(|r| r.capability),
            Some(CacheCapability::GatewayAffinity)
        );
        assert_eq!(
            provider_cache_row("xiaomi").map(|r| r.capability),
            Some(CacheCapability::StatefulContinuation)
        );
        assert_eq!(
            provider_cache_row("opencode")
                .and_then(|r| r.affinity_header)
                .as_deref(),
            Some("x-opencode-session")
        );
        // An id the table never registered is unknown, not caching.
        assert!(provider_cache_row("openrouter").is_none());
        assert!(provider_cache_row("google").is_none());
    }

    /// The header class is the ONE that reaches this registry's wire surface,
    /// and the header name is the vendor's own.
    #[test]
    fn the_gateway_class_emits_the_vendors_header_and_nothing_else() {
        let hint = cache_wire_hint("opencode", "opencode/space-bunny-free", "pfx_a", None);
        assert_eq!(
            hint.headers.get("x-opencode-session").map(String::as_str),
            Some(wire_lineage_key("opencode/space-bunny-free", "pfx_a").as_str())
        );
        assert!(hint.body_fields.is_empty());
        assert!(!hint.headers.contains_key("prompt_cache_key"));
        // DashScope's header class resolves the same way under its own id.
        let dq = cache_wire_hint("dashscope", "dashscope/qwen", "pfx_a", None);
        assert!(dq.headers.contains_key("x-session-cache"));
    }

    /// The three classes that cannot reach this surface emit NOTHING. A test
    /// that asserts emptiness is what keeps a later edit from inventing a field
    /// name for a vendor that has none.
    #[test]
    fn the_silent_classes_emit_nothing() {
        for (provider, cap) in [
            ("deepseek", CacheCapability::AutomaticPrefix),
            ("moonshot", CacheCapability::AutomaticPrefix),
            ("anthropic", CacheCapability::ExplicitBreakpoints),
            ("stepfun", CacheCapability::Stateless),
            ("openrouter", CacheCapability::Stateless),
        ] {
            let hint = cache_wire_hint(provider, "m/x", "pfx_a", Some("resp_1"));
            assert!(
                hint.is_empty(),
                "{provider}/{cap:?} must emit nothing: {hint:?}"
            );
        }
    }

    /// `StatefulContinuation` fills its BODY side when it has an id and stays
    /// empty when it does not, rather than sending an empty parameter. Nothing
    /// on the `chat/completions` route produces one, so the live side is empty —
    /// and this is the rule that would fire the day one does.
    #[test]
    fn the_stateful_class_fills_the_body_side_only_with_an_id() {
        let without = cache_wire_hint("xiaomi", "xiaomi/mimo-7b", "pfx_a", None);
        assert!(without.is_empty(), "{without:?}");
        assert!(without.body_fields.is_empty());
        let with = cache_wire_hint("xiaomi", "xiaomi/mimo-7b", "pfx_a", Some("resp_7"));
        assert_eq!(
            with.body_fields
                .get("previous_response_id")
                .map(String::as_str),
            Some("resp_7")
        );
        assert!(with.headers.is_empty());
        assert!(!with.body_fields.contains_key("prompt_cache_key"));
    }

    /// The wire fold is stable across turns of one prefix, differs when the
    /// prefix differs, and is domain-tagged away from the session lineage.
    #[test]
    fn the_wire_lineage_is_stable_per_prefix_and_never_the_session_key() {
        let a = wire_lineage_key("opencode/x", "pfx_a");
        assert_eq!(a, wire_lineage_key("opencode/x", "pfx_a"));
        assert_ne!(a, wire_lineage_key("opencode/x", "pfx_b"));
        assert_ne!(a, wire_lineage_key("opencode/y", "pfx_a"));
        assert!(a.starts_with("lin_"));
        assert_eq!(a.len(), 4 + 32);
        assert_ne!(a, lineage_key("opencode/x", "pfx_a", None));
    }
}
