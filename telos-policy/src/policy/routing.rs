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
    let auth_value = psp_auth_value(psp_api_key).map_err(ExecuteError::Transport)?;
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

/// The PSP `authorization` header value, `Bearer <key>`.
///
/// Parsed through `HeaderValue::from_str`, the only conversion transport v0.5.1 leaves for a
/// runtime string: an invalid key (a CR/LF, another C0 control, DEL) is the crate's typed parse
/// error, never a panic.
fn psp_auth_value(psp_api_key: &str) -> Result<HeaderValue, HttpError> {
    format!("Bearer {psp_api_key}").parse()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Pin the invalid-header behaviour that the move to transport v0.5.1 introduced: the crate
    /// dropped `From<String> for HeaderValue`, so the header parses through `FromStr`. A
    /// well-formed key is unchanged; an invalid one is now the crate's parse error where the
    /// conversion used to panic (RFC 9110 field-value: no CR/LF, no other C0 control but HTAB,
    /// no DEL).
    #[test]
    fn an_invalid_psp_key_is_a_parse_error_not_a_panic() {
        let ok = psp_auth_value("psk_live_abc123").expect("a visible-ASCII key parses");
        assert_eq!(ok.to_str().unwrap(), "Bearer psk_live_abc123");

        // The newline is the header-injection case; DEL is the other refused class.
        for bad in ["psk\ninjected: 1", "psk\u{7f}"] {
            match psp_auth_value(bad) {
                Err(HttpError::Parse(message)) => assert!(
                    message.contains("invalid header value"),
                    "the error names the refusal: {message}"
                ),
                Err(other) => panic!("expected the crate's parse error, got {other:?}"),
                Ok(value) => panic!("an invalid key parsed: {value:?}"),
            }
        }
    }
}
