//! Native gateway-status routing after authorization, with PSP calls over
//! the Webfold `transport::http_client` kernel.
use super::gsm::{lookup_from_error_info, GsmErrorInfo, GsmInfo, GsmLookup};
use crate::{ActionProposal, AgentContext, Decision, PolicyEngine};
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

/// PSP transport through Webfold's `transport::http_client`. Auth runs first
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
    let auth_value: HeaderValue = format!("Bearer {psp_api_key}")
        .parse()
        .map_err(ExecuteError::Transport)?;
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
