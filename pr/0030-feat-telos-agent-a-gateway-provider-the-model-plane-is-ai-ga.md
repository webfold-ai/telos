# PR #30: feat(telos-agent): a `gateway` provider — the model plane is ai-gateway's job

- Author: yokoszn
- State: closed (merged)
- Created: 2026-11-27T01:49:28Z
- Merged: 2026-11-27T02:28:13Z
- Closed: 2026-11-27T02:28:13Z
- URL: https://github.com/webfold-ai/telos/pull/30
- Head: yokoszn/agent-gateway-provider @ 1cc1d7a23fa8c20dc4befab2e64a5feb1503bd53
- Base: main

## Body

The loop already speaks one OpenAI-compatible dialect (`providers/openai_compat.rs`: SSE, one retry classifier, the credential resolver). It had no way to name the surface that fronts every vendor.

```rust
"gateway" | "ai-gateway" => { /* base: providers.gateway.base_url, else AI_GATEWAY_URL */
    url: format!("{base}/chat/completions"),
    env_keys: &["AI_GATEWAY_TOKEN", "AI_GATEWAY_API_KEY"],
    ...
}
```

- Invent no default endpoint (like `xiaomi`): unconfigured is a usage error naming both sources.
- Trailing slash trimmed, so the path cannot become `/api/v1//chat/completions`.
- `model: gateway/<id>` — the id is whatever the gateway's `/api/v1/models` returns.

## Why this and not a port

`telos-agent` already has the tool executors (`tools/{read,edit,patch,grep,webfetch,lsp,hash,memory,notes,schedule,spill,subagent,sandbox,path_jail}.rs` plus `shell`, aliased `bash`, and MCP over stdio and HTTP), the session store (`transcript.rs`, `conversation.rs`, `eventlog.rs`, `eventlog_record.rs`, `emission/{events,projection,tokenizer}.rs`) and the loop (`model_loop*` with compaction, window, recovery, prior turns; `approvals.rs`, `jobs.rs`). The model plane was the only piece named for someone else — and `webfold-ai/ai-gateway` is it: measured 200 in 2.16 s through OpenRouter, and a full coding-agent turn through it (ai-gateway#36).

## Test

`gateway_is_the_model_plane_and_invents_no_endpoint` — the url shape, the provider name, the credential env keys, the `ai-gateway` alias, and the slash trim. **59 provider tests pass** on the box (`cargo test -p telos-agent --lib providers::`); `cargo clippy -p telos-agent --lib` reports no new warnings.

Refs: `caretaker-x-entireio-the-BhNS3POjQZeiyiXjCzTwcJ`

## Reviews (0)

## Review comments (0)

## Issue comments (0)
