//! Gateway status routing from decision-engine's Apache-2.0 GSM library.
use crate::{ActionProposal, AgentContext, Decision, PolicyEngine};
use gsm::{lookup_from_error_info, GsmErrorInfo, GsmInfo, GsmLookup};

/// A denied proposal returns the actual Telos decision. A permitted proposal
/// returns the GSM result, which is `None` when no gateway rule matches.
pub async fn decide<S: GsmLookup>(
    engine: &PolicyEngine,
    agent: &AgentContext,
    proposal: &ActionProposal,
    store: &S,
    error: &GsmErrorInfo,
) -> Result<Option<GsmInfo>, Decision> {
    let authorization = super::cedar::evaluate(engine, agent, proposal).await;
    if !authorization.allowed {
        return Err(authorization);
    }
    Ok(lookup_from_error_info(store, error))
}

// PSP transport backed by Prism's Rust SDK (`prism::execute`, wrapping its
// `HttpClient::execute`) is deferred to a follow-up PR that vendors
// hyperswitch-prism at vendor/prism/ — see vendor/SOURCES.md.

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{DEFAULT_PERMIT_CEDAR, UNLIMITED_JDM};
    use gsm::ConfigGsmStore;

    fn store() -> ConfigGsmStore {
        ConfigGsmStore::from_csv_file(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/vendor/decision-engine/crates/gsm/data/gsm.csv"
        ))
        .unwrap()
    }

    fn error() -> GsmErrorInfo {
        GsmErrorInfo {
            connector: "adyen".into(),
            flow: "Payment".into(),
            sub_flow: "Authorize".into(),
            error_code: Some("2".into()),
            error_message: Some("Refused".into()),
            issuer_error_code: None,
            card_network: None,
        }
    }

    #[tokio::test]
    async fn authorized_payment_uses_real_gsm_retry_rule() {
        let engine = PolicyEngine::from_sources(DEFAULT_PERMIT_CEDAR, UNLIMITED_JDM).unwrap();
        let proposal = ActionProposal::zero_cost("payment-route");
        let route = decide(
            &engine,
            &AgentContext::no_budget("tenant"),
            &proposal,
            &store(),
            &error(),
        )
        .await
        .unwrap()
        .unwrap();
        assert_eq!(route.decision, "retry");
        assert_eq!(route.unified_code.as_deref(), Some("UE_3000"));
    }

    #[tokio::test]
    async fn cedar_denial_prevents_routing() {
        let engine =
            PolicyEngine::from_sources("forbid(principal, action, resource);", UNLIMITED_JDM)
                .unwrap();
        let proposal = ActionProposal::zero_cost("payment-route");
        let denied = decide(
            &engine,
            &AgentContext::no_budget("tenant"),
            &proposal,
            &store(),
            &error(),
        )
        .await
        .unwrap_err();
        assert!(!denied.allowed);
    }
}
