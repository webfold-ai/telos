//! Mattermost bot — binary entry point.

use mattermost_bot::{events, health, propose, state::AppState};
use std::sync::Arc;
use tower_http::trace::TraceLayer;
use tracing_subscriber::{layer::SubscriberExt, util::SubscriberInitExt};

#[derive(Clone, Copy)]
struct MkSvc;

impl<T> tower::Service<T> for MkSvc {
    type Response = axum::response::IntoResponse;
    type Error = std::convert::Infallible;
    type Future = std::future::Ready<Result<Self::Response, Self::Error>>;
    fn poll_ready(
        &mut self,
        _cx: &mut std::task::Context<'_>,
    ) -> std::task::Poll<Result<(), Self::Error>> {
        std::task::Poll::Ready(Ok(()))
    }
    fn call(&mut self, _req: T) -> Self::Future {
        std::future::ready(Ok(axum::response::Response::builder()
            .status(404)
            .body(axum::body::Body::empty())
            .unwrap()
            .into_response()))
    }
}

#[tokio::main]
async fn main() -> Result<(), String> {
    tracing_subscriber::registry()
        .with(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "mattermost_bot=debug,tower_http=debug".into()),
        )
        .with(tracing_subscriber::fmt::layer())
        .init();

    let state = Arc::new(AppState::from_env()?);

    let webhook_secret = state.webhook_secret.clone();

    let app = axum::Router::new()
        .route("/health", axum::routing::get(health::health))
        .route("/propose", axum::routing::post(propose::propose))
        .route("/events", axum::routing::post(events::events))
        .layer(
            TraceLayer::new_for_http()
                .make_span_with(|req: &axum::extract::Request| {
                    tracing::info_span!("request", method = %req.method(), path = %req.uri())
                })
                .on_response(|res, latency, _span| {
                    tracing::info!(status = %res.status(), latency_ms = %latency.as_millis());
                }),
        )
        .layer(axum::middleware::from_fn(move |req, next| {
            let secret = webhook_secret.clone();
            async move {
                // Skip auth for health — Mattermost probes /health directly.
                if req.uri().path() == "/health" {
                    return next.run(req).await;
                }
                let auth = req
                    .headers()
                    .get("authorization")
                    .and_then(|v| v.to_str().ok())
                    .unwrap_or("");
                let expected = format!("Bearer {secret}");
                if auth == expected {
                    next.run(req).await
                } else {
                    let res = axum::response::Response::builder()
                        .status(401)
                        .body(axum::body::Body::empty())
                        .unwrap();
                    Err(axum::extract::rejection::Reject::new(
                        mattermost_bot::ApiError::Unauthorized(
                            "invalid or missing MM_WEBHOOK_SECRET".into(),
                        ),
                    ))
                }
            }
        }))
        .with_state(state);

    let listen_addr = std::env::var("LISTEN_ADDR").unwrap_or_else(|_| "0.0.0.0:8080".into());
    tracing::info!(" listening on {listen_addr}");

    let listener = tokio::net::TcpListener::bind(&listen_addr)
        .await
        .map_err(|e| format!("bind {listen_addr}: {e}"))?;

    axum::serve(listener, app)
        .with_graceful_shutdown(tokio::signal::ctrl_c().then(|_| async {
            tracing::info!("shutting down");
        }))
        .await
        .map_err(|e| format!("server error: {e}"))?;

    Ok(())
}
