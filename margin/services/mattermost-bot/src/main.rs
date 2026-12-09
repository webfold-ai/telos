//! Entry point — configure tracing, build app state, start the servelet server.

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

    tracing::info!("mattermost-bot listening on {addr}");

    servelet_h1::serve(addr, router(state))
        .await
        .expect("servelet server error");
}
