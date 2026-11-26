# LLM Gateway — Bifrost aggregation of the five coding plans

> **Status:** architecture decision + wiring spec. Verified against `maximhq/bifrost` @ clone 2026-09-14 (`~/projects/references/bifrost`).
> **Decision:** OmniRoute is rejected (duplicated dashboard/cost governor conflicts with Margin's envelope). **Bifrost** is the LLM gateway: OpenAI + Anthropic compatible surfaces, Go, MIT. Margin keeps route *policy* and budget ceilings; Bifrost executes fan-out, fallback and key management.

## Provider mapping (the five plans)

| Plan | Bifrost provider | Mechanism (verified in source) | Confidence |
|---|---|---|---|
| **opencode go** | `opencode` (native) | `NewOpencodeGoProvider` → `https://opencode.ai/zen/go`, subscription gateway, native `/v1/responses` (`core/providers/opencode/opencode.go:33-41`) | High — first-class |
| **GLM coding** | `anthropic` w/ custom `BaseURL` | Provider honors `NetworkConfig.BaseURL` override; default `api.anthropic.com` only if unset (`core/providers/anthropic/anthropic.go:107-111`) → point at the GLM Anthropic-compatible endpoint | High |
| **Kimi coding** | `anthropic` w/ custom `BaseURL` | Same mechanism → Moonshot Anthropic-compatible endpoint | High |
| **MiniMax token plan** | `anthropic` or `openai` w/ custom `BaseURL` | Same BaseURL override → MiniMax OpenAI/Anthropic-compatible endpoint; token-plan quotas enforced upstream | High |
| **Codex Pro** | `openai` + host passthrough | UpstreamURL passthrough to `chatgpt.com/backend-api/codex/responses` exists (`core/providers/openai/passthrough_test.go:15-21`); Codex CLI→Bifrost wiring documented (`docs/cli-agents/codex-cli.mdx`) | **Medium — see caveat** |

### Codex Pro caveat (honest)

The documented Codex CLI path (`model_providers.bifrost` in `config.toml`, `env_key = "OPENAI_API_KEY"`) authenticates with an **API key**, not ChatGPT-plan OAuth. The chatgpt.com backend passthrough test proves the URL routing works, but whether Bifrost forwards a ChatGPT OAuth session token for plan-rate-limit billing is **unverified**. Practical stance:

- Default route for `gpt-5-codex`-class models = opencode go / GLM / Kimi via Bifrost.
- Codex Pro keeps riding its own CLI directly (outside the gateway) for human-driven work until the OAuth passthrough is proven. Re-test at build phase; if it works, Codex Pro becomes the premium tier in the same fallback chain.

## Deployment shape

```text
agents (TrueForge/adapter, research, website)
        │  OpenAI- or Anthropic-compatible client SDK
        ▼
   BIFROST  :8080   ← plugins: routing (fallback chains), semanticcache,
        │             governance (budget caps per virtual key), maxim telemetry
        ├── opencode go   (subscription, first-class)
        ├── anthropic→GLM (custom BaseURL)
        ├── anthropic→Kimi(custom BaseURL)
        ├── openai→MiniMax(custom BaseURL)
        └── openai→Codex (chatgpt.com passthrough — conditional)
```

## Fallback chains (initial policy)

- `margin/planner`: opencode go → GLM coding → Kimi coding (long-context planning)
- `margin/research`: Kimi coding → GLM coding → MiniMax (web-scale context)
- `margin/codegen`: opencode go → GLM coding → MiniMax
- `margin/cheap`: MiniMax → GLM (classification, extraction, summaries)
- Codex Pro: opt-in tier for human operators only, pending OAuth caveat above.

Rules:
1. Fallback order is a **policy input from Margin**, not a Bifrost-internal choice: Margin's planner declares the chain per task class; Bifrost executes it. (Keeps C_model enforceable at the envelope.)
2. Every gateway call carries a Margin action-id header; Bifrost logs (`plugins/telemetry`) are the raw feed for the ledger's model-cost line. Token counts MUST be recorded per call — no amortized guessing.
3. Subscription-plan quota windows (5h/weekly resets) are tracked in Margin's supervisor state, not in Bifrost — Margin demotes a plan in the chain when its window trips (pattern lifted from OmniRoute's quota-window semantics; Bifrost executes the demotion).
4. Headroom (context compression) sits **client-side before the gateway call** or as sidecar proxy — see `docs/architecture/context-management.md`. Bifrost stays clean of compression.

## Config sketch (transport config, keys via env — never committed)

```json
{
  "providers": {
    "opencode": { "providers": { "opencode-go": { "apiKey": "${OPENCODE_GO_KEY}", "baseURL": "https://opencode.ai/zen/go" } } },
    "anthropic": {
      "providers": {
        "glm-coding":  { "apiKey": "${GLM_CODING_KEY}",  "baseURL": "${GLM_ANTHROPIC_BASEURL}" },
        "kimi-coding": { "apiKey": "${KIMI_CODING_KEY}", "baseURL": "${KIMI_ANTHROPIC_BASEURL}" }
      }
    },
    "openai": {
      "providers": {
        "minimax": { "apiKey": "${MINIMAX_KEY}", "baseURL": "${MINIMAX_BASEURL}" }
      }
    }
  },
  "plugins": { "governance": { "budgets": { "perVirtualKey": true } }, "telemetry": { "prometheus": true } }
}
```

(Authoritative field names: `transports/config.schema.json` — verify at build phase before locking.)

## Acceptance criteria

- All four high-confidence plans answer through `:8080` with a single virtual key per Margin service.
- A killed provider (SIGKILL the MiniMax container / bad key) fails over mid-stream without agent-visible error.
- Ledger's C_model reconciles to Bifrost telemetry within 1% per cycle.
- Codex Pro OAuth passthrough: tested, documented verdict either way by end of build phase (day 4).

## Failure handling

| Failure | Required behaviour |
|---|---|
| Bifrost down | Agents fail closed on NEW model calls; running actions complete on cached policy; supervisor marks gateway degraded in heartbeat |
| Provider quota window trips | Margin demotes plan in chain; Bifrost routes to next; event recorded |
| Telemetry gap | Ledger books C_model at plan-card ceiling for the gap window (conservative, never under-count) |
| Virtual key leaked | Governance budget cap bounds blast radius; rotate via env, no redeploys |
