//! Live-network smoke tests for the OpenAI-compatible adapter.
//!
//! Split out of `openai_compat.rs` (which sits at the 1200-line per-file cap,
//! `crates/intent-cli/src/tooling/gates.rs` `MAX_FILE_LINES`) so the wire
//! assembly keeps room. Every test here is `#[ignore]`d and needs a real
//! credential:
//!
//! ```sh
//! cargo test -p telos-agent --lib -- --ignored providers::openai_compat_live
//! ```

#[cfg(test)]
mod tests {
    use crate::providers::credentials::ResolverOptIn;
    use crate::providers::openai_compat::OpenAiCompat;
    use crate::providers::{
        ChatProvider, EndpointCtx, ModelRef, RequestBound, TurnRequest, WireMessage,
    };

    const BOUND: RequestBound = RequestBound {
        output_tokens: 8_192,
        reasoning_tokens: 4_096,
    };

    fn ask(model: &str, ctx: EndpointCtx) {
        let model_ref = ModelRef::parse(model).expect("ref");
        let (mut client, provenance) = OpenAiCompat::connect(
            &model_ref,
            &ctx,
            &ResolverOptIn {
                allow_auth_json: true,
                ..Default::default()
            },
        )
        .expect("connect");
        eprintln!("{provenance}");
        let req = TurnRequest {
            model: model_ref,
            messages: vec![WireMessage {
                role: "user".into(),
                content: "Reply with exactly: OK".into(),
                tool_calls: Vec::new(),
                tool_call_id: None,
            }],
            tools: Vec::new(),
            bound: BOUND,
        };
        let resp = client.stream_turn(&req).expect("stream");
        assert!(resp.content.contains("OK"), "got {:?}", resp.content);
    }

    /// Live deepseek call, explicit opt-in required like production.
    #[test]
    #[ignore]
    fn live_deepseek_stream() {
        ask("deepseek/deepseek-chat", EndpointCtx::default());
    }

    /// Live Gemini call over the OpenAI-compat surface. The credential is
    /// presented as a bearer token (the native `x-goog-api-key` header is not
    /// understood by `/v1beta/openai/`). Explicit opt-in, ignored by default.
    #[test]
    #[ignore]
    fn live_google_stream() {
        ask("google/gemini-2.5-flash", EndpointCtx::default());
    }

    /// Live Vertex call: the global endpoint with the `‹publisher›/‹model›`
    /// wire spelling. Needs `GOOGLE_CLOUD_PROJECT` and `GOOGLE_VERTEX_TOKEN`
    /// (`gcloud auth print-access-token`); ignored by default.
    #[test]
    #[ignore]
    fn live_vertex_stream() {
        let project = std::env::var("GOOGLE_CLOUD_PROJECT")
            .expect("GOOGLE_CLOUD_PROJECT is required for the live Vertex test");
        let location = std::env::var("GOOGLE_CLOUD_LOCATION").unwrap_or_else(|_| "global".into());
        ask(
            "google/gemini-3.8-flash",
            EndpointCtx {
                google_project: Some(project),
                google_location: Some(location),
                ..Default::default()
            },
        );
    }
}
