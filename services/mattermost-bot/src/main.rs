//! Entry point — configure tracing, build app state, start the axum server.

use mattermost_bot::{router, AppState};

#[tokio::main]
async fn main() {
    // Initialise tracing.
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::from_default_env()
                .add_directive("mattermost_bot=info".parse().unwrap()),
        )
        .init();

    // Build shared application state from environment.
    let state = AppState::from_env().expect("failed to initialise AppState from env");

    let addr = std::env::var("LISTEN_ADDR").unwrap_or_else(|_| "0.0.0.0:8080".into());
    let listener = tokio::net::TcpListener::bind(&addr)
        .await
        .expect("failed to bind TCP listener");

    tracing::info!("mattermost-bot listening on {addr}");

    axum::serve(listener, router(state))
        .await
        .expect("axum server error");
}
