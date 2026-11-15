//! Gateway status routing from decision-engine's Apache-2.0 GSM library,
//! and PSP-call transport over the Ptyktos `transport::http_client` kernel.
//!
//! The `vendor/prism/` reference copy of hyperswitch-prism (Apache-2.0, ~85MB,
//! 30+ workspace crates, pulls in reqwest+tonic+uniffi) is kept for design
//! parity but not path-deped — its dependency tree would conflict with the
//! Ptyktos substrate directive ("transport replaces reqwest/hyper/native-tls/openssl").
//! `execute_psp` here uses the substrate `transport::http_client` instead,
//! giving us the same PSP-call shape (request → authorize → response) without
//! the substrate violation.
use crate::{ActionProposal, AgentContext, Decision, PolicyEngine};
use gsm::{lookup_from_error_info, GsmErrorInfo, GsmInfo, GsmLookup};
use transport::http_client::Client as HttpClient;
use transport::http_types::{Error as HttpError, HeaderName, HeaderValue, StatusCode};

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

/// PSP transport: same shape as the prism SDK's `HttpClient::execute`, but
/// routed through the Ptyktos substrate `transport::http_client` kernel so
/// no reqwest/hyper dependency creeps into telos-policy. Auth is run first
/// via `cedar::evaluate`; on deny we surface the `Decision` instead of an
/// opaque error, so the receipt hashes the policy rejection, not a network
/// failure.
pub async fn execute_psp(
    engine: &PolicyEngine,
    agent: &AgentContext,
    proposal: &ActionProposal,
    client: &HttpClient,
    psp_url: &str,
    psp_api_key: &str,
    psp_body: Vec<u8>,
) -> Result<Vec<u8>, ExecuteError> {
    let authorization = super::cedar::evaluate(engine, agent, proposal).await;
    if !authorization.allowed {
        return Err(ExecuteError::Denied(Box::new(authorization)));
    }
    let auth_header: HeaderName = HeaderName::from("authorization");
    let auth_value: HeaderValue = HeaderValue::from(format!("Bearer {psp_api_key}"));
    let response = client
        .post(psp_url)
        .header(auth_header, auth_value)
        .body(psp_body)
        .send()
        .await
        .map_err(ExecuteError::Transport)?;
    if response.status() == StatusCode::UNAUTHORIZED {
        return Err(ExecuteError::AuthExpired);
    }
    Ok(response.bytes().await)
}

#[derive(Debug)]
pub enum ExecuteError {
    Denied(Box<Decision>),
    AuthExpired,
    Transport(HttpError),
}
