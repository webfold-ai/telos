//! conduit's gateway, as a process.
//!
//! The serving and model-plane configuration:
//!
//! | variable | meaning | absent |
//! |---|---|---|
//! | `CONDUIT_ADDR` | bind address (`127.0.0.1:8080`) | `127.0.0.1:8099` |
//! | `CONDUIT_ACCOUNTS` | path to `accounts.json`, or the JSON itself | required |
//! | `CONDUIT_RATE_CARD` | path to a rate-card JSON, or the JSON itself | `hosted_default()` |
//! | `CONDUIT_AI_GATEWAY_ORIGIN` | bare HTTPS origin of Webfold AI Gateway | off |
//! | `CONDUIT_AI_GATEWAY_TOKEN_FILE` | file containing the trusted proxy bearer | required in AI Gateway mode |
//! | `CONDUIT_UPSTREAM` | legacy OpenAI-compatible upstream base URL | required in legacy mode |
//! | `CONDUIT_UPSTREAM_KEY` | bearer for that legacy upstream | required in legacy mode |
//! | `CONDUIT_ALLOW_BYOK` | `1` to offer BYOK | off |
//! | `CONDUIT_ALLOW_BYO_INFERENCE` | `1` to offer bring-your-own-inference | off |
//! | `CONDUIT_MODELS` | comma-separated model ids to serve | required |
//! | `CONDUIT_LOCAL_MODELS` | comma-separated ids served by our own stack | none |
//! | `CONDUIT_LOCAL_UPSTREAM` | legacy, unauthenticated local upstream | required for local models only in legacy mode |
//!
//! The upstream leg is `servelet-client`, the server leg `servelet-h1`, and the
//! routes are the same `servelet-router::Router` the tests dispatch through — so
//! what runs here is what was measured, not a parallel wiring of it.
//!
//! A missing required variable is an error and the process exits non-zero: a
//! gateway that starts without an upstream or without accounts would serve 401s
//! or fake prices, and both are worse than not starting.

use conduit::accounts::StaticAccounts;
use conduit::gateway::{Dispatch, GatewayError, ModelRow};
use conduit::meter::{KeySource, RateCard};
use conduit::scope::Rule;
use conduit::servelet_gateway::{Accounts, Completion, Gateway, Upstream};
use servelet_core::HeaderValue;
use std::future::Future;
use std::io::Read;
use std::pin::Pin;
use std::sync::{Arc, Mutex};

/// The outbound leg: an OpenAI-compatible `/v1/chat/completions` upstream.
struct HttpUpstream {
    base_url: String,
    api_key: String,
    ai_gateway: bool,
    client: servelet_client::Client,
}

impl HttpUpstream {
    fn new(base_url: String, api_key: String, ai_gateway: bool) -> Self {
        Self {
            base_url: base_url.trim_end_matches('/').to_string(),
            api_key,
            ai_gateway,
            client: servelet_client::Client::builder().redirect(false).build(),
        }
    }
}

fn platform_authorization(key: &str) -> Result<HeaderValue, GatewayError> {
    let invalid = || GatewayError::Forbidden {
        code: "upstream_credential_invalid",
    };
    // The older supported client accepts raw bytes, so check the bearer before encoding.
    if key.is_empty() || !key.bytes().all(|b| b.is_ascii_graphic() && b != b',') {
        return Err(invalid());
    }
    format!("Bearer {key}").parse().map_err(|_| invalid())
}

impl Upstream for HttpUpstream {
    fn complete<'a>(
        &'a self,
        dispatch: &'a Dispatch,
        body: Vec<u8>,
    ) -> Pin<Box<dyn Future<Output = Result<Completion, GatewayError>> + Send + 'a>> {
        Box::pin(async move {
            // Both local and paid inference use the authenticated model plane in
            // AI Gateway mode. Legacy local providers remain keyless. BYO
            // credentials and endpoints are not provisioned by this process.
            let bearer = match dispatch.keys {
                KeySource::Platform => Some(self.api_key.as_str()),
                KeySource::Own => self.ai_gateway.then_some(self.api_key.as_str()),
                KeySource::Tenant | KeySource::TenantEndpoint => {
                    return Err(GatewayError::Forbidden {
                        code: "tenant_credential_not_configured",
                    })
                }
            };
            let url = format!("{}/chat/completions", self.base_url);
            let mut builder = self
                .client
                .post(url)
                .header("content-type", HeaderValue::from_static("application/json"));
            if let Some(key) = bearer {
                builder = builder.header("authorization", platform_authorization(key)?);
            }
            let body = if self.ai_gateway {
                // Derived from the authorized dispatch, not from a raw inbound header.
                builder = builder.header(
                    "x-webfold-tenant",
                    tenant_assertion(&dispatch.attribution.tenant)?,
                );
                text_chat_body(&body)?
            } else {
                body
            };
            let resp = builder
                .body(body)
                .send()
                .await
                .map_err(|_| GatewayError::Forbidden {
                    code: "upstream_unreachable",
                })?;
            if !resp.status.is_success() {
                return Err(GatewayError::Forbidden {
                    code: "upstream_error",
                });
            }
            let payload: serde_json::Value =
                serde_json::from_slice(&resp.body).map_err(|_| GatewayError::Forbidden {
                    code: "upstream_malformed",
                })?;
            // Token counts are the provider's. A response without them is a
            // refusal: a guessed count is a guessed bill.
            let input = payload
                .get("usage")
                .and_then(|u| u.get("prompt_tokens"))
                .and_then(serde_json::Value::as_u64)
                .ok_or(GatewayError::Forbidden {
                    code: "upstream_usage_missing",
                })?;
            let output = payload
                .get("usage")
                .and_then(|u| u.get("completion_tokens"))
                .and_then(serde_json::Value::as_u64)
                .ok_or(GatewayError::Forbidden {
                    code: "upstream_usage_missing",
                })?;
            Ok(Completion {
                input_tokens: input,
                output_tokens: output,
                payload,
            })
        })
    }
}

fn tenant_assertion(value: &str) -> Result<HeaderValue, GatewayError> {
    let invalid = || GatewayError::Forbidden {
        code: "upstream_tenant_invalid",
    };
    if value.is_empty()
        || value.len() > 128
        || !value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-_.:".contains(&b))
    {
        return Err(invalid());
    }
    value.parse().map_err(|_| invalid())
}

fn text_chat_body(body: &[u8]) -> Result<Vec<u8>, GatewayError> {
    let invalid = || GatewayError::Forbidden {
        code: "upstream_text_chat_only",
    };
    let parsed: serde_json::Value = serde_json::from_slice(body).map_err(|_| invalid())?;
    let fields = parsed.as_object().ok_or_else(invalid)?;
    if fields
        .keys()
        .any(|key| !matches!(key.as_str(), "model" | "messages" | "stream" | "max_tokens"))
        || fields
            .get("stream")
            .is_some_and(|value| value.as_bool() != Some(false))
        || !fields
            .get("messages")
            .and_then(|value| value.as_array())
            .is_some_and(|messages| {
                !messages.is_empty()
                    && messages.iter().all(|message| {
                        message.as_object().is_some_and(|fields| fields.len() == 2)
                            && matches!(
                                message.get("role").and_then(|value| value.as_str()),
                                Some("user" | "assistant")
                            )
                            && message
                                .get("content")
                                .and_then(|value| value.as_str())
                                .is_some()
                    })
            })
    {
        return Err(invalid());
    }
    // Send the checked JSON, not raw bytes that another parser might read differently.
    serde_json::to_vec(&parsed).map_err(|_| invalid())
}

fn gateway_base(origin: &str) -> Result<String, String> {
    let invalid = || "CONDUIT_AI_GATEWAY_ORIGIN must be a bare HTTPS origin".to_string();
    let origin = origin.trim();
    let authority = origin.strip_prefix("https://").ok_or_else(invalid)?;
    if authority.is_empty()
        || !authority
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b".-:[]".contains(&b))
    {
        return Err(invalid());
    }
    Ok(format!("{origin}/api/v1"))
}

fn inference_upstreams() -> Result<(Arc<dyn Upstream>, Option<Arc<dyn Upstream>>), String> {
    let origin = std::env::var("CONDUIT_AI_GATEWAY_ORIGIN").ok();
    let token_file = std::env::var_os("CONDUIT_AI_GATEWAY_TOKEN_FILE");
    match (origin, token_file) {
        (Some(origin), Some(path)) => {
            if [
                "CONDUIT_UPSTREAM",
                "CONDUIT_UPSTREAM_KEY",
                "CONDUIT_LOCAL_UPSTREAM",
            ]
            .iter()
            .any(|key| std::env::var_os(key).is_some())
            {
                return Err("AI Gateway mode cannot be mixed with legacy upstream settings".into());
            }
            let base = gateway_base(&origin)?;
            let file = std::fs::File::open(path)
                .map_err(|_| "Cannot open CONDUIT_AI_GATEWAY_TOKEN_FILE")?;
            let meta = file
                .metadata()
                .map_err(|_| "Cannot inspect CONDUIT_AI_GATEWAY_TOKEN_FILE")?;
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                if meta.permissions().mode() & 0o077 != 0 {
                    return Err(
                        "CONDUIT_AI_GATEWAY_TOKEN_FILE must not be accessible by group or others"
                            .into(),
                    );
                }
            }
            if !meta.is_file() || meta.len() > 4096 {
                return Err("Invalid CONDUIT_AI_GATEWAY_TOKEN_FILE".into());
            }
            let mut key = String::new();
            file.take(4097)
                .read_to_string(&mut key)
                .map_err(|_| "Cannot read CONDUIT_AI_GATEWAY_TOKEN_FILE")?;
            if key.len() > 4096 {
                return Err("Invalid CONDUIT_AI_GATEWAY_TOKEN_FILE".into());
            }
            key.truncate(key.trim_end_matches(['\r', '\n']).len());
            platform_authorization(&key).map_err(|_| "Invalid CONDUIT_AI_GATEWAY_TOKEN_FILE")?;
            let gateway: Arc<dyn Upstream> = Arc::new(HttpUpstream::new(base, key, true));
            Ok((gateway.clone(), Some(gateway)))
        }
        (None, None) => {
            let upstream = HttpUpstream::new(
                env_required("CONDUIT_UPSTREAM")?,
                env_required("CONDUIT_UPSTREAM_KEY")?,
                false,
            );
            let local = std::env::var("CONDUIT_LOCAL_UPSTREAM").ok().map(|base| {
                Arc::new(HttpUpstream::new(base, String::new(), false)) as Arc<dyn Upstream>
            });
            Ok((Arc::new(upstream), local))
        }
        _ => Err(
            "CONDUIT_AI_GATEWAY_ORIGIN and CONDUIT_AI_GATEWAY_TOKEN_FILE must be set together"
                .into(),
        ),
    }
}

fn env_required(name: &str) -> Result<String, String> {
    std::env::var(name).map_err(|_| format!("{name} is required"))
}

fn read_json(spec: &str) -> Result<String, String> {
    if spec.trim_start().starts_with('{') {
        return Ok(spec.to_string());
    }
    std::fs::read_to_string(spec).map_err(|e| format!("cannot read {spec}: {e}"))
}

fn flag(name: &str) -> bool {
    matches!(
        std::env::var(name).ok().as_deref(),
        Some("1") | Some("true")
    )
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let addr = std::env::var("CONDUIT_ADDR").unwrap_or_else(|_| "127.0.0.1:8099".to_string());
    let accounts_json = read_json(&env_required("CONDUIT_ACCOUNTS")?)?;
    let accounts =
        StaticAccounts::from_json(&accounts_json).map_err(|e| format!("{}: {e:?}", e.code()))?;
    if accounts.is_empty() {
        return Err("CONDUIT_ACCOUNTS contains no accounts: every call would 401".into());
    }

    let card = match std::env::var("CONDUIT_RATE_CARD") {
        Ok(spec) => serde_json::from_str::<RateCard>(&read_json(&spec)?)?,
        Err(_) => RateCard::hosted_default(),
    };

    let models = env_required("CONDUIT_MODELS")?;
    let local_models: Vec<String> = std::env::var("CONDUIT_LOCAL_MODELS")
        .unwrap_or_default()
        .split(',')
        .map(str::trim)
        .filter(|m| !m.is_empty())
        .map(str::to_string)
        .collect();
    let rows: Vec<ModelRow> = models
        .split(',')
        .map(str::trim)
        .filter(|m| !m.is_empty())
        .map(|m| {
            if local_models.iter().any(|l| l == m) {
                ModelRow::local(m, "chat")
            } else {
                ModelRow::new(m, "chat", 0, None)
            }
        })
        .collect();
    if rows.is_empty() {
        return Err("CONDUIT_MODELS names no model".into());
    }
    // A model that is served but not priced would be refused at settle time;
    // refuse it at startup instead, where an operator sees it.
    for row in &rows {
        if !card.models.contains_key(&row.tool.id) {
            return Err(format!("{} is not on the rate card", row.tool.id).into());
        }
    }

    let (upstream, local_upstream) = inference_upstreams()?;
    if !rows.iter().any(|r| r.local) {
        // Nothing local: fine, the deployment only resells rented models.
    } else if local_upstream.is_none() {
        return Err("Local models require the AI Gateway mode or CONDUIT_LOCAL_UPSTREAM".into());
    }

    // The default policy: an account with the role may chat and may read its own
    // usage. An operator replaces this with the tenant's own rules; the shape is
    // the same `scope::Rule` list the tool catalog uses.
    let policy = vec![
        Rule::allow()
            .for_capability("chat")
            .for_role("chat:invoke")
            .requiring_agent(),
        Rule::allow().for_capability("usage").for_role("usage:read"),
    ];

    let gw = Arc::new(Gateway {
        card,
        rows,
        policy,
        upstream,
        local_upstream,
        accounts: Arc::new(accounts) as Arc<dyn Accounts>,
        store: Mutex::new(Default::default()),
        allow_byok: flag("CONDUIT_ALLOW_BYOK"),
        allow_byo_inference: flag("CONDUIT_ALLOW_BYO_INFERENCE"),
    });

    let router = gw.router();
    eprintln!("conduit gateway listening on {addr}");
    servelet_h1::serve(addr, router).await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use servelet_core::{HeaderName, Method, Request, StatusCode};
    use std::time::Duration;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    #[test]
    fn upstream_bearer_must_be_one_well_formed_field() {
        let value = platform_authorization("fixture-1").unwrap();
        assert_eq!(value.as_bytes(), b"Bearer fixture-1");
        for invalid in [
            "",
            "two words",
            "one,two",
            "one\r\ntwo",
            "tab\there",
            "del\x7f",
        ] {
            assert!(platform_authorization(invalid).is_err());
        }
    }

    #[test]
    fn gateway_address_cannot_carry_a_path_or_an_embedded_credential() {
        assert_eq!(
            gateway_base("https://gateway.example:3111").unwrap(),
            "https://gateway.example:3111/api/v1"
        );
        for invalid in [
            "http://gateway.example",
            "https://a@gateway.example",
            "https://gateway.example/api/v1",
            "https://gateway.example?key=fixture",
        ] {
            assert!(gateway_base(invalid).is_err());
        }
    }

    #[tokio::test]
    async fn nexus_shaped_turns_use_the_bound_tenant_for_local_and_paid_models() {
        // Real Conduit auth, policy, metering and outbound client. The loopback
        // receiver checks the AI Gateway wire contract using synthetic tenants.
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let card = RateCard::hosted_default();
        let ids: Vec<_> = card.models.keys().take(2).cloned().collect();
        let (paid, local) = (&ids[0], &ids[1]);
        let upstream: Arc<dyn Upstream> = Arc::new(HttpUpstream::new(
            format!("http://{addr}/api/v1"),
            "test-platform-bearer".into(),
            true,
        ));
        let gateway = Arc::new(Gateway {
            card,
            rows: vec![ModelRow::new(paid, "chat", 0, None), ModelRow::local(local, "chat")],
            policy: vec![Rule::allow().for_capability("chat").for_role("chat:invoke").requiring_agent()],
            upstream: upstream.clone(),
            local_upstream: Some(upstream),
            accounts: Arc::new(StaticAccounts::from_json(r#"{"accounts":[
                {"token":"fictional-nexus-a","tenant":"ws-one","agent":"nexus","roles":["chat:invoke"]},
                {"token":"fictional-nexus-b","tenant":"ws-two","agent":"nexus","roles":["chat:invoke"]}
            ]}"#).unwrap()),
            store: Mutex::new(Default::default()),
            allow_byok: false,
            allow_byo_inference: false,
        });
        let request = |credential: &'static str,
                       claim: &'static str,
                       id: &'static str,
                       engine: &str,
                       tools: bool| {
            let mut json = serde_json::json!({"stream":false,"max_tokens":1024,
                "messages":[{"role":"user","content":"status"}]});
            json["model"] = serde_json::Value::String(engine.to_owned());
            if tools {
                json["tools"] = serde_json::json!([]);
            }
            let mut req = Request::new(Method::POST, "/v1/chat/completions".parse().unwrap());
            for (key, val) in [
                ("authorization", credential),
                ("x-webfold-tenant", claim),
                ("x-request-id", id),
            ] {
                req.headers
                    .insert(HeaderName::from_static(key), HeaderValue::from_static(val));
            }
            req.body = json.to_string().into_bytes();
            req
        };
        let expected = [("ws-one", paid.clone()), ("ws-two", local.clone())];
        let fixture = tokio::spawn(async move {
            for (tenant, engine) in expected {
                let (mut socket, _) = listener.accept().await.unwrap();
                let mut raw = vec![];
                let mut chunk = [0; 1024];
                loop {
                    let n = socket.read(&mut chunk).await.unwrap();
                    assert_ne!(n, 0);
                    raw.extend_from_slice(&chunk[..n]);
                    let text = std::str::from_utf8(&raw).unwrap();
                    let Some((headers, body)) = text.split_once("\r\n\r\n") else {
                        continue;
                    };
                    let headers = headers.to_ascii_lowercase();
                    let len: usize = headers
                        .lines()
                        .find_map(|h| h.strip_prefix("content-length: "))
                        .unwrap()
                        .parse()
                        .unwrap();
                    if body.len() < len {
                        continue;
                    }
                    assert!(headers.starts_with("post /api/v1/chat/completions "));
                    let tenant_header = format!("x-webfold-tenant: {tenant}");
                    assert_eq!(
                        headers
                            .lines()
                            .filter(|line| line.starts_with("x-webfold-tenant:"))
                            .collect::<Vec<_>>(),
                        [tenant_header.as_str()]
                    );
                    assert_eq!(
                        headers
                            .lines()
                            .filter(|line| line.starts_with("authorization:"))
                            .collect::<Vec<_>>(),
                        ["authorization: bearer test-platform-bearer"]
                    );
                    let json: serde_json::Value = serde_json::from_str(body).unwrap();
                    assert_eq!(json["model"], engine);
                    assert!(json.get("tools").is_none());
                    break;
                }
                let body = r#"{"choices":[{"finish_reason":"stop","message":{"role":"assistant","content":"status ok"}}],"usage":{"prompt_tokens":10,"completion_tokens":2}}"#;
                socket.write_all(format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).as_bytes()).await.unwrap();
            }
            assert!(
                tokio::time::timeout(Duration::from_millis(100), listener.accept())
                    .await
                    .is_err()
            );
        });

        let scenario = async {
            for (bearer, tenant, id, engine) in [
                ("Bearer fictional-nexus-a", "ws-one", "one", paid),
                ("Bearer fictional-nexus-b", "ws-two", "two", local),
            ] {
                let reply = gateway
                    .handle(request(bearer, tenant, id, engine, false))
                    .await;
                assert_eq!(reply.status, StatusCode::OK);
                let json: serde_json::Value = serde_json::from_slice(&reply.body).unwrap();
                assert_eq!(json["choices"][0]["message"]["content"], "status ok");
                assert!(reply.headers.get("x-conduit-usage-id").is_some());
            }
            let mismatch = gateway
                .handle(request(
                    "Bearer fictional-nexus-a",
                    "ws-two",
                    "bad",
                    paid,
                    false,
                ))
                .await;
            assert_eq!(mismatch.status, StatusCode::UNAUTHORIZED);
            let tool = gateway
                .handle(request(
                    "Bearer fictional-nexus-a",
                    "ws-one",
                    "tool",
                    paid,
                    true,
                ))
                .await;
            assert_eq!(tool.status, StatusCode::FORBIDDEN);
            fixture.await.unwrap();
        };
        tokio::time::timeout(Duration::from_secs(5), scenario)
            .await
            .unwrap();
    }
}
