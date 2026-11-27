//! T1 — provider adapters. One OpenAI-compatible core (`chat/completions` +
//! SSE) with per-provider adapters; provider quirks MUST NOT enter the loop
//! (`docs/ARCHITECTURE.md` §5). The loop sees only [`ChatProvider`].
//!
//! - [`credentials`] — the credential resolver (explicit opt-in for foreign
//!   credential stores, provenance `provider=X source=Y`).
//! - [`sse`] — the incremental SSE parser + delta assembler shared by the real
//!   client and the mock (that sharing is what makes mock-loop tests mean
//!   something for real streams).
//! - [`retry`] — the single retry classifier; the only place a retry decision
//!   is made.
//! - [`openai_compat`] — the HTTP client. No internal retries: the loop calls
//!   the classifier.
//! - [`cache_wire`] — the stable-prefix cache hint: the projection of the
//!   capability table onto this request's wire headers and body fields.
//! - [`openai_compat_deadline`] / [`openai_compat_live`] — the adapter's
//!   deadline/transport-control tests and its live-network smoke tests, split
//!   out because `openai_compat` sits at the 1200-line per-file cap.
//! - [`mock`] — the fixture-replaying provider used by T2+.

pub mod cache_wire;
pub mod credentials;
pub mod mock;
pub mod openai_compat;
pub mod openai_compat_deadline;
pub mod openai_compat_live;
pub mod retry;
pub mod sse;

use serde::{Deserialize, Serialize};

use crate::types::{AgentError, ToolCall, ToolSpec};

/// A parsed model reference: `provider/model`, e.g. `deepseek/deepseek-chat`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModelRef {
    pub provider: String,
    pub model: String,
}

impl ModelRef {
    /// Parse `provider/rest`: the first `/` separates the provider from the
    /// model id; both sides must be non-empty; the provider is lowercased and
    /// the model id MAY contain further `/`. OpenRouter ids are namespaced
    /// (`openrouter/deepseek/deepseek-v4.1-flash`), so the model id is not
    /// restricted to a single segment.
    pub fn parse(s: &str) -> Result<Self, AgentError> {
        let s = s.trim();
        if let Some((p, m)) = s.split_once('/') {
            if !p.is_empty() && !m.is_empty() {
                return Ok(Self {
                    provider: p.to_lowercase(),
                    model: m.to_string(),
                });
            }
        }
        Err(AgentError::Usage(format!(
            "model reference must be provider/model, got {s:?}"
        )))
    }
}

/// What the wire layer needs per provider. Endpoint selection and auth shape
/// stay here (in the adapter), never in the loop.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProviderSpec {
    pub provider: String,
    /// URL template; `{project}`/`{location}` are substituted for Vertex.
    pub url: String,
    /// Environment variables in precedence order (first non-empty wins).
    pub env_keys: &'static [&'static str],
    /// Key inside a foreign `auth.json` (explicit opt-in only).
    pub auth_name: &'static str,
    /// Prefix for the model id on the wire. Vertex's `openapi` endpoint expects
    /// `‹publisher›/‹model›` (`google/gemini-3.8-flash`), while the Gemini
    /// OpenAI-compat surface takes the bare id; the difference is the endpoint's,
    /// so it lives here rather than in the loop.
    pub model_prefix: &'static str,
    /// `true` when the endpoint answers without a credential (verified live for
    /// the OpenCode Zen free tier). A credential is still resolved and its
    /// provenance recorded when one is configured; when none is found the
    /// request is sent unauthenticated with `source=none` rather than failing.
    pub auth_optional: bool,
}

/// Known providers: `deepseek`, `google`, `xiaomi`, `opencode`.
///
/// `opencode` is OpenCode Zen's OpenAI-compatible gateway
/// (`https://opencode.ai/zen/v1`). It is a distinct provider from `deepseek`
/// and `xiaomi` and MUST NOT be reached by masquerading as either: the route is
/// pinned here and the served model id is what the gateway returns. The free
/// `space-bunny-free` model currently answers without a credential; the adapter
/// still resolves one when configured so provenance is recorded (`auth.json`
/// entry `opencode-go`, or `OPENCODE_ZEN_API_KEY`/`OPENCODE_API_KEY`).
///
/// `google` speaks the OpenAI-compatible endpoint; when a Vertex project is
/// configured (`GOOGLE_CLOUD_PROJECT`, with `GOOGLE_CLOUD_LOCATION` for the
/// region, default `us-central1`) the adapter switches to the Vertex OpenAPI
/// surface, spells the model `‹publisher›/‹model›` on the wire, and
/// authenticates with an OAuth bearer token (`GOOGLE_VERTEX_TOKEN`, e.g.
/// `gcloud auth print-access-token`). The project is env-only today: there is
/// no `intent.toml` source for it.
/// `xiaomi` has no fabricated default URL: `providers.xiaomi.base_url` (or
/// `XIAOMI_BASE_URL`) must configure it.
pub fn provider_spec(provider: &str, ctx: &EndpointCtx) -> Result<ProviderSpec, AgentError> {
    match provider {
        "deepseek" => Ok(ProviderSpec {
            provider: "deepseek".into(),
            url: "https://api.deepseek.com/chat/completions".into(),
            env_keys: &["DEEPSEEK_API_KEY"],
            auth_name: "deepseek",
            model_prefix: "",
            auth_optional: false,
        }),
        "openrouter" => Ok(ProviderSpec {
            provider: "openrouter".into(),
            url: "https://openrouter.ai/api/v1/chat/completions".into(),
            env_keys: &["OPENROUTER_API_KEY"],
            auth_name: "openrouter",
            // OpenRouter ids are namespaced (`deepseek/deepseek-v4.1-flash`);
            // the model id is the wire name unchanged.
            model_prefix: "",
            auth_optional: false,
        }),
        "google" | "gemini" => Ok(google_spec(ctx)),
        "opencode" => Ok(ProviderSpec {
            provider: "opencode".into(),
            url: "https://opencode.ai/zen/v1/chat/completions".into(),
            // Env first, then the OpenCode `auth.json` entry (`opencode-go`),
            // which is only read with explicit opt-in.
            env_keys: &["OPENCODE_ZEN_API_KEY", "OPENCODE_API_KEY"],
            auth_name: "opencode-go",
            // Zen spells the model bare (`space-bunny-free`), not
            // `opencode/space-bunny-free`.
            model_prefix: "",
            auth_optional: true,
        }),
        "xiaomi" => {
            let base = ctx
                .xiaomi_base_url
                .clone()
                .ok_or_else(|| {
                    AgentError::Usage(
                        "xiaomi needs providers.xiaomi.base_url in intent.toml (or \
                         XIAOMI_BASE_URL); no default endpoint is invented"
                            .into(),
                    )
                })?
                .trim_end_matches('/')
                .to_string();
            Ok(ProviderSpec {
                provider: "xiaomi".into(),
                url: format!("{base}/chat/completions"),
                env_keys: &["XIAOMI_API_KEY"],
                auth_name: "xiaomi",
                model_prefix: "",
                auth_optional: false,
            })
        }
        // The model plane in front of every provider: `webfold-ai/ai-gateway` serves one
        // OpenAI-shaped surface and routes to whichever vendor should answer, so a runtime
        // needs no vendor adapter of its own. Like `xiaomi` it invents no default endpoint -
        // the gateway runs where its operator put it.
        "gateway" | "ai-gateway" => {
            let base = match ctx.gateway_base_url.clone() {
                Some(url) if !url.trim().is_empty() => url,
                _ => std::env::var("AI_GATEWAY_URL").map_err(|_| {
                    AgentError::Usage(
                        "gateway needs providers.gateway.base_url (or AI_GATEWAY_URL); no \
                         default endpoint is invented"
                            .into(),
                    )
                })?,
            };
            let base = base.trim_end_matches('/').to_string();
            Ok(ProviderSpec {
                provider: "gateway".into(),
                url: format!("{base}/chat/completions"),
                env_keys: &["AI_GATEWAY_TOKEN", "AI_GATEWAY_API_KEY"],
                auth_name: "ai-gateway",
                model_prefix: "",
                auth_optional: false,
            })
        }
        other => Err(AgentError::Usage(format!(
            "unknown provider {other:?} (known: deepseek, gateway, google, opencode, openrouter, xiaomi)"
        ))),
    }
}

fn google_spec(ctx: &EndpointCtx) -> ProviderSpec {
    if let Some(project) = ctx.google_project.clone() {
        let location = ctx
            .google_location
            .clone()
            .unwrap_or_else(|| "us-central1".into());
        // Vertex has regional hosts with a `{region}-` prefix and a global host
        // without one (`aiplatform.googleapis.com`). OpenCode configures
        // `location = "global"`, so the prefix cannot be presumed.
        let host = if location == "global" {
            "aiplatform.googleapis.com".to_string()
        } else {
            format!("{location}-aiplatform.googleapis.com")
        };
        ProviderSpec {
            provider: "google".into(),
            url: format!(
                "https://{host}/v1/projects/{project}/locations/{location}/\
                 endpoints/openapi/chat/completions"
            ),
            env_keys: &["GOOGLE_VERTEX_TOKEN", "GEMINI_API_KEY", "GOOGLE_API_KEY"],
            auth_name: "google",
            model_prefix: "google/",
            auth_optional: false,
        }
    } else {
        ProviderSpec {
            provider: "google".into(),
            url: "https://generativelanguage.googleapis.com/v1beta/openai/chat/completions".into(),
            env_keys: &["GEMINI_API_KEY", "GOOGLE_API_KEY"],
            auth_name: "google",
            model_prefix: "",
            auth_optional: false,
        }
    }
}

/// Configuration inputs for endpoint selection (from env + intent.toml).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct EndpointCtx {
    pub google_project: Option<String>,
    pub google_location: Option<String>,
    pub xiaomi_base_url: Option<String>,
    /// The model plane's base URL (`http://host:port/api/v1`). Absent means
    /// `AI_GATEWAY_URL` is consulted, and failing that the provider is a usage
    /// error - the gateway runs where its operator put it.
    pub gateway_base_url: Option<String>,
}

// ═══════════════════════════════════════════════
// The provider-agnostic turn interface
// ═══════════════════════════════════════════════

/// One conversation message as sent to the provider. Tool results use the
/// frozen append format from `types::ToolResult::wire`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct WireMessage {
    pub role: String,
    pub content: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub tool_calls: Vec<WireToolCall>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tool_call_id: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct WireToolCall {
    pub call_id: String,
    pub name: String,
    pub args: String,
    /// Echoed verbatim from the provider's own turn when present (Vertex/Gemini
    /// 3 `extra_content`). Absent means the provider does not use one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub provider_extra: Option<serde_json::Value>,
}

/// Token usage, cache- and reasoning-aware since W20b. Every bucket is
/// `Option`: an absent bucket is unknown, never zero (`docs/DIAGNOSTICS.md`
/// §0.3). `input_tokens` is the *uncached* input when the vendor reports a
/// cached subtotal (the buckets are disjoint).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Usage {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub input_tokens: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub output_tokens: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reasoning_tokens: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cache_read_tokens: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cache_write_tokens: Option<u64>,
    /// A provider-reported cost in USD (exact decimal), when a gateway reports
    /// one. It is only ever emitted with a rate version (never approximated).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cost_usd: Option<String>,
}

// ═══════════════════════════════════════════════
// W38: the request boundary's declared bound
// ═══════════════════════════════════════════════

/// W38 T1: the ceiling the model loop declares on every request it builds. A
/// NAMED figure, not a default that means "no limit": the loop's own request
/// always carries a ceiling, and the W39 admission path replaces it with the
/// reservation's priced ceiling.
///
/// It is sized above every recorded fixture in this repository (the largest
/// reported completion is 500 tokens) so an ordinary turn is not refused for
/// declaring a ceiling it respects.
pub const LOOP_REQUEST_BOUND: RequestBound = RequestBound {
    output_tokens: 8_192,
    reasoning_tokens: 4_096,
};

/// W38 T4: the per-model-call attempt ceiling the loop's own account enforces,
/// counted INDEPENDENTLY of `model_loop::LoopLimits::max_retries`.
///
/// The two are not the same bound. `max_retries` bounds how many times the
/// loop may OBEY the retry classifier; this bounds how many billable provider
/// requests one model call may make. A micro-USD bound alone admits an
/// unbounded number of tiny attempts, and a count bound alone admits one
/// attempt far larger than the allowance, so both stay necessary. At the
/// default `max_retries = 2` the two coincide (3 requests) and the loop's
/// behaviour is unchanged; a caller that raises `max_retries` past this figure
/// is bounded here instead.
pub const LOOP_ATTEMPTS_BOUND: u64 = 3;

/// Stable log marker for [`AttemptDecision::Refused`], so an exhausted account
/// is machine-recognizable and not a generic error string.
pub const RETRY_EXHAUSTED: &str = "retry_exhausted";

/// W38 T4: the loop cannot price a request — there is no rate table at this
/// boundary (W38 T5's `allocation_figure` core lives in `telos-core`, and the
/// draw against a real `Reservation` is W37's module / W39's admission's job) —
/// so the loop's account carries this NAMED marker as its micro-USD bound and
/// the COUNT bound is what binds. It is a marker, not a budget: no reader can
/// mistake `u64::MAX` for a chosen allowance, and W39 replaces it with a drawn
/// figure. The micro-USD half of the core is exercised directly by its own
/// tests rather than left unstated here.
pub const UNPRICED_MICRO_USD_BOUND: u64 = u64::MAX;

/// W38 T4: the per-model-call attempt account — a PURE decision core over four
/// integers. It holds no reservation, opens no socket and reads no clock.
///
/// It MUST NOT call `telos_runtime::budget::allocate`: `telos-agent` cannot
/// depend on `telos-runtime` (a cargo cycle, measured — the manifests declare
/// `telos-core` ← `telos-agent` ← `telos-runtime`), so the draw against a
/// real `Reservation` row is the CALLER's and this is the core that decides
/// from the drawn figures. That split is why the figures are four `u64`s
/// rather than a row handle.
///
/// It lives in the request boundary beside [`BoundRefusal`] because it is the
/// same discipline — a closed decision over declared figures at the point a
/// request becomes billable — and because the loop's own per-file cap
/// (`MAX_FILE_LINES = 1200`, `crates/intent-cli/src/tooling/gates.rs:10`) does
/// not have room for it. `model_loop` re-exports it, so the loop's public API
/// still reads as one account.
///
/// O(1) per call: no loop, no allocation, no growth; every method is at most
/// two comparisons and two additions on `u64`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AttemptAccount {
    attempts_used: u64,
    attempts_bound: u64,
    micro_usd_drawn: u64,
    micro_usd_bound: u64,
}

/// W38 T4: send it, or do not.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AttemptDecision {
    /// Send it. `attempt` is the 1-based ordinal of the request now permitted.
    Permit {
        attempt: u64,
        remaining_micro_usd: u64,
    },
    /// Do not send it: nothing is left to allocate.
    Refused(AttemptRefusal),
}

/// W38 T4: exhaustion is a TYPED refusal naming both figures. It is never
/// silent and never a loop.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AttemptRefusal {
    pub attempts_used: u64,
    pub attempts_bound: u64,
    pub micro_usd_drawn: u64,
    pub micro_usd_bound: u64,
    pub cause: AttemptCause,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AttemptCause {
    /// The count bound: one more request would be request number `bound + 1`.
    AttemptsBound,
    /// The money bound: the draw would exceed what the account holds.
    MicroUsdBound,
}

impl AttemptRefusal {
    /// The refusal as one line, naming attempts used and bound (and the money
    /// figures), so the log row and the control's assertion read the same
    /// string. O(1): a fixed number of integer formats.
    pub fn message(&self) -> String {
        format!(
            "{RETRY_EXHAUSTED}: attempts used {} of bound {}; micro-USD drawn {} of bound {} ({:?})",
            self.attempts_used,
            self.attempts_bound,
            self.micro_usd_drawn,
            self.micro_usd_bound,
            self.cause,
        )
    }
}

impl AttemptAccount {
    pub const fn new(attempts_bound: u64, micro_usd_bound: u64) -> Self {
        Self {
            attempts_used: 0,
            attempts_bound,
            micro_usd_drawn: 0,
            micro_usd_bound,
        }
    }

    /// The loop's own account: the named count bound and the named unpriced
    /// marker (see [`UNPRICED_MICRO_USD_BOUND`]).
    pub const fn for_loop() -> Self {
        Self::new(LOOP_ATTEMPTS_BOUND, UNPRICED_MICRO_USD_BOUND)
    }

    pub const fn attempts_used(&self) -> u64 {
        self.attempts_used
    }

    pub const fn micro_usd_drawn(&self) -> u64 {
        self.micro_usd_drawn
    }

    /// Charge ONE attempt of `draw_micro_usd` and permit it, or refuse without
    /// charging. A refusal leaves the account untouched, so an attempt that was
    /// not sent is not billed: with `attempts_bound = N` exactly `N` permits
    /// are ever issued and the `N + 1`th call is refused.
    pub fn permit(&mut self, draw_micro_usd: u64) -> AttemptDecision {
        if self.attempts_used >= self.attempts_bound {
            return AttemptDecision::Refused(self.refusal(AttemptCause::AttemptsBound));
        }
        let drawn = self.micro_usd_drawn.saturating_add(draw_micro_usd);
        if drawn > self.micro_usd_bound {
            return AttemptDecision::Refused(self.refusal(AttemptCause::MicroUsdBound));
        }
        self.attempts_used += 1;
        self.micro_usd_drawn = drawn;
        AttemptDecision::Permit {
            attempt: self.attempts_used,
            remaining_micro_usd: self.micro_usd_bound - drawn,
        }
    }

    fn refusal(&self, cause: AttemptCause) -> AttemptRefusal {
        AttemptRefusal {
            attempts_used: self.attempts_used,
            attempts_bound: self.attempts_bound,
            micro_usd_drawn: self.micro_usd_drawn,
            micro_usd_bound: self.micro_usd_bound,
            cause,
        }
    }
}

/// W38 T1: the ceiling ONE request declares. Both figures are `u64` token
/// counts and **zero is a refusal, never "unbounded"** — a request with no
/// ceiling is not a request a provider can cap, and a default cap is a cap
/// nobody chose. Every construction site names its figure.
///
/// The bound is a declaration, not an enforcement: whether it reaches the
/// provider is [`BoundCapable`], and whether the provider honoured it is
/// [`RequestBound::honoured_by`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RequestBound {
    /// Ceiling on billable completion tokens for this request.
    pub output_tokens: u64,
    /// Ceiling on the reasoning sub-bucket of the completion. A vendor that
    /// reports `completion_tokens` INCLUSIVE of reasoning is bounded by
    /// [`RequestBound::completion_ceiling`], never by this figure alone.
    pub reasoning_tokens: u64,
}

/// W38 T2/T3: the closed refusal set at the request boundary. Every variant
/// names its figures; there is no variant that means "proceed anyway", and no
/// `Default` that would let a request be sent unbounded.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BoundRefusal {
    /// `output_tokens == 0`: an unbounded output is refused, not sent.
    ZeroOutputBound,
    /// `reasoning_tokens == 0`: an unbounded reasoning budget is refused.
    ZeroReasoningBound,
    /// T2: the adapter has no provider-side ceiling for this request, so the
    /// declared figure has nothing to be enforced against. `requested` is the
    /// declaration that would have been unenforceable.
    NoProviderCeiling { requested: u64 },
    /// T3: the declared ceiling costs more than the row's remaining held
    /// allowance. Both figures are named so the refusal is not a shrug.
    AllowanceExhausted {
        ceiling_micro_usd: u64,
        held_micro_usd: u64,
    },
    /// T2/leg 1: the provider REPORTED more than the declared ceiling, so the
    /// cap was not honoured. The turn is refused before any cost row is
    /// emitted, rather than settled above the bound's figure.
    CapDisregarded {
        declared_tokens: u64,
        actual_tokens: u64,
    },
}

/// Stable log marker for [`BoundRefusal::CapDisregarded`], so a refused turn is
/// machine-recognizable and not a generic error string.
pub const CAP_DISREGARDED: &str = "cap_disregarded";

impl RequestBound {
    /// The vendor ceiling for the WHOLE completion: the output figure plus the
    /// reasoning figure, saturating. An adapter whose surface bounds total
    /// completion tokens sends this; one that bounds visible output alone
    /// sends [`RequestBound::output_tokens`].
    pub const fn completion_ceiling(self) -> u64 {
        self.output_tokens.saturating_add(self.reasoning_tokens)
    }

    /// T1: both figures must be non-zero. O(1): two comparisons.
    pub fn check(self) -> Result<(), BoundRefusal> {
        if self.output_tokens == 0 {
            return Err(BoundRefusal::ZeroOutputBound);
        }
        if self.reasoning_tokens == 0 {
            return Err(BoundRefusal::ZeroReasoningBound);
        }
        Ok(())
    }

    /// T2: a declared bound whose adapter reports [`BoundCapable::Declined`]
    /// has no provider-side ceiling and is refused as unbounded. O(1).
    pub fn enforceable(self, capability: &BoundCapable) -> Result<(), BoundRefusal> {
        match capability {
            BoundCapable::Enforceable { .. } => self.check(),
            BoundCapable::Declined { .. } => Err(BoundRefusal::NoProviderCeiling {
                requested: self.output_tokens,
            }),
        }
    }

    /// T3: the ceiling is DECLARED and refused when unaffordable. The
    /// reservation is never drawn to the ceiling here — settlement uses the
    /// provider-reported actuals (W37's T4/T6), so this is a ceiling check,
    /// not a debit. O(1): one comparison on two `u64`.
    pub fn affordable(
        self,
        ceiling_micro_usd: u64,
        held_micro_usd: u64,
    ) -> Result<(), BoundRefusal> {
        if ceiling_micro_usd > held_micro_usd {
            return Err(BoundRefusal::AllowanceExhausted {
                ceiling_micro_usd,
                held_micro_usd,
            });
        }
        self.check()
    }

    /// T2/leg 1: did the provider honour the declared ceiling? An ABSENT usage
    /// bucket is unknown, never a pass-with-zero and never a fail
    /// (`docs/DIAGNOSTICS.md` §0.3): only a REPORTED figure above a declared
    /// ceiling is a refusal, and it names both figures. O(1).
    pub fn honoured_by(self, usage: &Usage) -> Result<(), BoundRefusal> {
        if let Some(actual) = usage.output_tokens.filter(|n| *n > self.output_tokens) {
            return Err(BoundRefusal::CapDisregarded {
                declared_tokens: self.output_tokens,
                actual_tokens: actual,
            });
        }
        if let Some(actual) = usage
            .reasoning_tokens
            .filter(|n| *n > self.reasoning_tokens)
        {
            return Err(BoundRefusal::CapDisregarded {
                declared_tokens: self.reasoning_tokens,
                actual_tokens: actual,
            });
        }
        Ok(())
    }
}

/// W38 T2: what the adapter can PROVE it sent. `Enforceable` names the wire
/// field; an adapter that reports `Enforceable` while its provider drops the
/// field is a defect at the billing boundary. `Declined` is honest, not a
/// defect: those requests are not hard-capped, so their financial-control
/// label is ADVISORY (`docs/DIAGNOSTICS.md` §7.7) — that label is what keeps
/// `Declined` true rather than decorative.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BoundCapable {
    Enforceable { fields: &'static str },
    Declined { reason: String },
}

impl BoundCapable {
    /// Machine-readable label for a row (T8 consumes it on the runtime side).
    pub fn label(&self) -> &'static str {
        match self {
            BoundCapable::Enforceable { .. } => "HARD",
            BoundCapable::Declined { .. } => "ADVISORY",
        }
    }
}

/// One model request: the assembled conversation, the frozen tool list, and the
/// ceiling the provider is to enforce. W38 T1: there is no construction of a
/// `TurnRequest` that does not name a `RequestBound`; the type has no
/// `Default` and no spread escape, so the field cannot be forgotten.
#[derive(Clone, Debug, PartialEq)]
pub struct TurnRequest {
    pub model: ModelRef,
    pub messages: Vec<WireMessage>,
    pub tools: Vec<ToolSpec>,
    pub bound: RequestBound,
}

/// One assembled model response. Deltas never escape the provider layer.
///
/// `ttft_ms`/`stream_ms` are provider-measured (or mock-scripted) durations
/// (`docs/DIAGNOSTICS.md` §2): time from request send to the first streamed
/// token, and total stream time. `None` means "unknown", never zero — the loop
/// relays them into the `request` event and MUST NOT invent a value.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TurnResponse {
    pub content: String,
    pub tool_calls: Vec<ToolCall>,
    pub finish: String,
    pub usage: Usage,
    pub ttft_ms: Option<u64>,
    pub stream_ms: Option<u64>,
    /// W27 T4: collapsed reasoning metadata carried by the provider, when it
    /// reports any (DeepSeek `reasoning_content` and compatible spellings).
    /// `None` is "no reasoning", never an empty body.
    pub reasoning: Option<crate::types::Reasoning>,
    /// Opaque per-call metadata the provider requires echoed back with the tool
    /// result, keyed by call id. Vertex/Gemini 3 puts an unforgeable thinking
    /// signature in `extra_content.google.thought_signature` and rejects the
    /// next request when it is missing; the harness carries it verbatim and
    /// never interprets it. Empty for providers that do not use one.
    pub provider_call_extra: std::collections::BTreeMap<String, serde_json::Value>,
}

// ═══════════════════════════════════════════════
// The progress sink: live progress, never the settled record
// ═══════════════════════════════════════════════

/// The identity of ONE event in ONE provisional assistant message, as
/// `(turn, attempt, message_id, sequence)`.
///
/// `turn` is the loop's turn ordinal, `attempt` the 1-based provider attempt
/// inside the current model call, `message_id` the loop's name for the message
/// slot that attempt owns, and `sequence` the arrival ordinal within the
/// attempt. A consumer needs all four and nothing else: `sequence` orders,
/// `(turn, attempt, message_id)` groups, and a retry or failure names exactly
/// the tail to drop (its key, whole).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct ProgressKey {
    pub turn: u64,
    pub attempt: u64,
    pub message_id: String,
    pub sequence: u64,
}

impl ProgressKey {
    /// `(turn, attempt, message_id)`: the identity text coalescing groups on and
    /// the identity a retry voids. Two attempts are never the same id, so a
    /// retried tail can never be merged into the attempt that replaced it.
    pub fn attempt_id(&self) -> (u64, u64, &str) {
        (self.turn, self.attempt, self.message_id.as_str())
    }
}

/// The per-attempt key allocator, shared by the loop and the provider for the
/// duration of ONE attempt.
///
/// Both sides hold `&ProgressScope` (a `Cell<u64>` counter), so `sequence` is
/// allocated once per event in arrival order across the whole attempt instead
/// of being assigned twice or derived by the consumer. A scope belongs to one
/// attempt: the loop builds a new one per attempt, so its counter restarts at
/// zero with the identity.
#[derive(Clone, Debug)]
pub struct ProgressScope {
    turn: u64,
    attempt: u64,
    message_id: String,
    sequence: std::cell::Cell<u64>,
}

impl ProgressScope {
    pub fn new(turn: u64, attempt: u64, message_id: impl Into<String>) -> Self {
        Self {
            turn,
            attempt,
            message_id: message_id.into(),
            sequence: std::cell::Cell::new(0),
        }
    }

    /// The next key in this attempt. O(1): one increment on a `u64`.
    pub fn key(&self) -> ProgressKey {
        let sequence = self.sequence.get();
        self.sequence.set(sequence.saturating_add(1));
        ProgressKey {
            turn: self.turn,
            attempt: self.attempt,
            message_id: self.message_id.clone(),
            sequence,
        }
    }

    /// `(turn, attempt, message_id)` without allocating a sequence — the
    /// comparison a coalescer or a consumer makes before it orders anything.
    pub fn attempt_id(&self) -> (u64, u64, &str) {
        (self.turn, self.attempt, self.message_id.as_str())
    }
}

/// What ONE event says. There is deliberately no variant for usage, cost,
/// timing or settled content: those live in the returned [`TurnResponse`] and
/// in the emitted request/response rows, and a second copy here would be
/// double-counted by construction.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ProgressBody {
    /// The attempt's request has been sent. The first event of every attempt.
    AttemptStarted,
    /// A fragment of the assistant's visible text, in arrival order. Fragments
    /// concatenate to the settled content exactly — a code block's lines
    /// survive a chunk boundary because nothing is re-wrapped here.
    TextDelta { text: String },
    /// A fragment of the provider's collapsed reasoning, in arrival order.
    ReasoningDelta { text: String },
    /// A tool call's identity arrived. `name` may be empty: some providers send
    /// the id first and the name with the next fragment.
    ToolCallStarted { call_id: String, name: String },
    /// A tool call's argument fragment, carried verbatim and never parsed here.
    ToolCallFragment { call_id: String, fragment: String },
    /// The attempt failed and the classifier WILL retry it. The provisional tail
    /// under this key is void: it is neither a settled answer nor settled
    /// content, so a consumer drops or marks it and waits for the next attempt.
    AttemptRetrying { code: String },
    /// The attempt failed and will not be retried. Same rule as
    /// [`ProgressBody::AttemptRetrying`]: the tail under this key is void.
    AttemptFailed { code: String, message: String },
    /// The attempt's response is SETTLED. The authoritative content, usage,
    /// tool calls and finish reason are in the returned [`TurnResponse`]; this
    /// names the attempt so a consumer can reconcile its provisional tail
    /// against the record instead of keeping its own copy.
    AttemptCompleted { finish: String },
}

/// One live progress event: the key it belongs to and what it says.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProviderProgress {
    pub key: ProgressKey,
    pub body: ProgressBody,
}

impl ProviderProgress {
    pub fn new(scope: &ProgressScope, body: ProgressBody) -> Self {
        Self {
            key: scope.key(),
            body,
        }
    }

    /// Coalescible: visible text, and only visible text.
    pub fn is_text(&self) -> bool {
        matches!(self.body, ProgressBody::TextDelta { .. })
    }

    /// This event voids the provisional tail of its own attempt. A consumer
    /// folds it by dropping or marking the text it accumulated under the same
    /// `attempt_id` — never by appending.
    pub fn voids_attempt(&self) -> bool {
        matches!(
            self.body,
            ProgressBody::AttemptRetrying { .. } | ProgressBody::AttemptFailed { .. }
        )
    }

    /// The text this event carries, when it is a text or reasoning delta.
    pub fn text(&self) -> Option<&str> {
        match &self.body {
            ProgressBody::TextDelta { text } | ProgressBody::ReasoningDelta { text } => Some(text),
            _ => None,
        }
    }
}

/// Where live progress goes. One method, `&mut self`, no return value: a sink
/// that cannot keep up bounds itself, and a sink that panics is the sink's bug,
/// never the loop's.
pub trait ProgressSink {
    fn on_progress(&mut self, event: ProviderProgress);
}

impl<S: ProgressSink + ?Sized> ProgressSink for &mut S {
    fn on_progress(&mut self, event: ProviderProgress) {
        (**self).on_progress(event);
    }
}

/// The sink a provider call with no progress route uses. A real implementation,
/// not an absent one: [`ChatProvider::stream_turn`] discards through it, so the
/// discard path is exercised rather than special-cased.
pub struct NullProgress;

impl ProgressSink for NullProgress {
    fn on_progress(&mut self, _event: ProviderProgress) {}
}

/// The seam the loop drives. Sync by design (the harness is a single-threaded
/// state machine; concurrency is streams of the one loop, W26).
pub trait ChatProvider {
    fn stream_turn(&mut self, req: &TurnRequest) -> Result<TurnResponse, retry::ProviderError>;

    /// [`Self::stream_turn`] with a live progress sink: the adapter reports what
    /// it reads AS IT READS IT, keyed through `scope`, and returns the same
    /// authoritative [`TurnResponse`] as before.
    ///
    /// The DEFAULT reports nothing and calls [`Self::stream_turn`]: an adapter
    /// with no incremental source says so by saying nothing, rather than
    /// claiming a whole response arrived at once. `openai_compat` overrides it.
    /// The scope is borrowed for the call so the loop and the adapter draw
    /// `sequence` from one counter; the sink is `&mut` for the call only.
    fn stream_turn_with_progress(
        &mut self,
        req: &TurnRequest,
        scope: &ProgressScope,
        sink: &mut dyn ProgressSink,
    ) -> Result<TurnResponse, retry::ProviderError> {
        let _ = (scope, sink);
        self.stream_turn(req)
    }

    /// W38 T2: the ceiling this adapter can prove it sends for `req`. The
    /// DEFAULT is `Declined`, never `Enforceable`: an adapter that has not
    /// named the field it sends has proved nothing, and a default that claimed
    /// enforcement would make the ADVISORY label decorative. Adapters that
    /// send a ceiling field override this.
    fn bound_capability(&self, _req: &TurnRequest) -> BoundCapable {
        BoundCapable::Declined {
            reason: "adapter declares no provider-side ceiling".into(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn model_ref_parse_valid() {
        let m = ModelRef::parse("deepseek/deepseek-chat").expect("valid ref");
        assert_eq!(m.provider, "deepseek");
        assert_eq!(m.model, "deepseek-chat");
        let g = ModelRef::parse("Google/gemini-2.5-flash").expect("valid ref");
        assert_eq!(g.provider, "google");
        assert_eq!(g.model, "gemini-2.5-flash");
        // A namespaced OpenRouter id: the model id keeps its inner `/`.
        let o = ModelRef::parse("openrouter/deepseek/deepseek-v4.1-flash").expect("valid ref");
        assert_eq!(o.provider, "openrouter");
        assert_eq!(o.model, "deepseek/deepseek-v4.1-flash");
    }

    #[test]
    fn model_ref_parse_rejects_bare_and_broken() {
        for bad in ["deepseek-chat", "", "/m", "p/", " / "] {
            assert!(ModelRef::parse(bad).is_err(), "{bad:?} must not parse");
        }
    }

    #[test]
    fn endpoint_registry_covers_w01_providers() {
        let ctx = EndpointCtx::default();
        for p in ["deepseek", "google", "opencode", "openrouter", "xiaomi"] {
            assert!(provider_spec(p, &ctx).is_ok() || p == "xiaomi", "{p}");
        }
        assert!(provider_spec("anthropic", &ctx).is_err());
    }

    #[test]
    fn opencode_route_is_the_zen_gateway_and_auth_is_optional() {
        let spec = provider_spec("opencode", &EndpointCtx::default()).expect("opencode");
        assert_eq!(spec.url, "https://opencode.ai/zen/v1/chat/completions");
        assert_eq!(spec.provider, "opencode");
        // Zen spells the model bare; `opencode/space-bunny-free` →
        // `space-bunny-free` on the wire.
        assert_eq!(spec.model_prefix, "");
        assert_eq!(spec.auth_name, "opencode-go");
        assert!(
            spec.auth_optional,
            "the verified free route answers without a credential"
        );
        // The route MUST NOT be reachable by masquerading as another provider.
        let deepseek = provider_spec("deepseek", &EndpointCtx::default()).expect("deepseek");
        assert_ne!(deepseek.url, spec.url);
    }

    #[test]
    fn gateway_is_the_model_plane_and_invents_no_endpoint() {
        // Configured: one OpenAI-shaped surface, the trailing slash trimmed so the
        // path does not double (`/api/v1//chat/completions`).
        let spec = provider_spec(
            "gateway",
            &EndpointCtx {
                gateway_base_url: Some("http://10.0.63.10:3111/api/v1/".into()),
                ..Default::default()
            },
        )
        .expect("configured");
        assert_eq!(spec.url, "http://10.0.63.10:3111/api/v1/chat/completions");
        assert_eq!(spec.provider, "gateway");
        assert!(spec.env_keys.contains(&"AI_GATEWAY_TOKEN"), "{spec:?}");
        // `ai-gateway` is the same provider under the name the repo carries.
        assert_eq!(
            provider_spec(
                "ai-gateway",
                &EndpointCtx {
                    gateway_base_url: Some("http://10.0.63.10:3111/api/v1".into()),
                    ..Default::default()
                }
            )
            .expect("configured")
            .url,
            "http://10.0.63.10:3111/api/v1/chat/completions"
        );
    }

    #[test]
    fn xiaomi_requires_configured_base_url() {
        let err = provider_spec("xiaomi", &EndpointCtx::default()).unwrap_err();
        assert!(err.to_string().contains("base_url"), "{err}");
        let spec = provider_spec(
            "xiaomi",
            &EndpointCtx {
                xiaomi_base_url: Some("https://example.internal/v1".into()),
                ..Default::default()
            },
        )
        .expect("configured");
        assert_eq!(spec.url, "https://example.internal/v1/chat/completions");
    }

    #[test]
    fn google_switches_to_vertex_when_project_configured() {
        let plain = provider_spec("google", &EndpointCtx::default()).expect("plain");
        assert!(plain.url.contains("generativelanguage"));
        let vertex = provider_spec(
            "google",
            &EndpointCtx {
                google_project: Some("sanguine-499103".into()),
                ..Default::default()
            },
        )
        .expect("vertex");
        assert!(vertex.url.contains("sanguine-499103"), "{}", vertex.url);
        assert!(vertex.url.contains("us-central1-aiplatform"));
        // Vertex's openapi endpoint wants `‹publisher›/‹model›`; the Gemini
        // OpenAI-compat surface takes the bare id.
        assert_eq!(vertex.model_prefix, "google/");
        assert_eq!(plain.model_prefix, "");
        // `global` is a real Vertex location with no region prefix.
        let global = provider_spec(
            "google",
            &EndpointCtx {
                google_project: Some("sanguine-499103".into()),
                google_location: Some("global".into()),
                ..Default::default()
            },
        )
        .expect("global");
        assert!(
            global
                .url
                .contains("https://aiplatform.googleapis.com/v1/projects/"),
            "{}",
            global.url
        );
        assert!(!global.url.contains("global-aiplatform"), "{}", global.url);
    }

    // ── W38: the declared bound and its closed refusal set ──

    const BOUND: RequestBound = RequestBound {
        output_tokens: 8_192,
        reasoning_tokens: 4_096,
    };

    #[test]
    fn zero_on_either_end_is_a_refusal_not_an_unbounded_request() {
        assert_eq!(
            RequestBound {
                output_tokens: 0,
                reasoning_tokens: 1
            }
            .check(),
            Err(BoundRefusal::ZeroOutputBound)
        );
        assert_eq!(
            RequestBound {
                output_tokens: 1,
                reasoning_tokens: 0
            }
            .check(),
            Err(BoundRefusal::ZeroReasoningBound)
        );
        assert_eq!(BOUND.check(), Ok(()));
        assert_eq!(BOUND.completion_ceiling(), 8_192 + 4_096);
    }

    #[test]
    fn a_declined_capability_refuses_the_declaration_as_unbounded() {
        let declined = BoundCapable::Declined {
            reason: "no ceiling on this surface".into(),
        };
        assert_eq!(
            BOUND.enforceable(&declined),
            Err(BoundRefusal::NoProviderCeiling { requested: 8_192 })
        );
        assert_eq!(
            BOUND.enforceable(&BoundCapable::Enforceable {
                fields: "max_tokens"
            }),
            Ok(())
        );
        assert_eq!(declined.label(), "ADVISORY");
    }

    #[test]
    fn an_unaffordable_ceiling_names_both_figures() {
        assert_eq!(
            BOUND.affordable(120, 100),
            Err(BoundRefusal::AllowanceExhausted {
                ceiling_micro_usd: 120,
                held_micro_usd: 100,
            })
        );
        assert_eq!(BOUND.affordable(100, 100), Ok(()));
    }

    // ── the progress sink: the emission contract ──

    /// Render one event as one line: `kind@sequence` plus its payload. The
    /// whole assertion surface of the tests below, so an ordering or identity
    /// failure names the event instead of a `Debug` blob.
    fn render(event: &ProviderProgress) -> String {
        let payload = match &event.body {
            ProgressBody::TextDelta { text } | ProgressBody::ReasoningDelta { text } => {
                format!("={text:?}")
            }
            ProgressBody::ToolCallStarted { call_id, name } => format!(":{call_id}:{name}"),
            ProgressBody::ToolCallFragment { call_id, fragment } => {
                format!(":{call_id}+{fragment:?}")
            }
            ProgressBody::AttemptRetrying { code } | ProgressBody::AttemptFailed { code, .. } => {
                format!("({code})")
            }
            ProgressBody::AttemptCompleted { finish } => format!("/{finish}"),
            ProgressBody::AttemptStarted => String::new(),
        };
        format!("{}@{}", body_name(&event.body), event.key.sequence) + &payload
    }

    /// The exhaustive match is the control on the TYPE: `ProgressBody` gains no
    /// variant until this arm list names one, so "progress never carries usage,
    /// cost, timing or settled content" is a property of the enum rather than a
    /// runtime claim about a log.
    fn body_name(body: &ProgressBody) -> &'static str {
        match body {
            ProgressBody::AttemptStarted => "started",
            ProgressBody::TextDelta { .. } => "text",
            ProgressBody::ReasoningDelta { .. } => "reasoning",
            ProgressBody::ToolCallStarted { .. } => "tool",
            ProgressBody::ToolCallFragment { .. } => "tool+",
            ProgressBody::AttemptRetrying { .. } => "retrying",
            ProgressBody::AttemptFailed { .. } => "failed",
            ProgressBody::AttemptCompleted { .. } => "completed",
        }
    }

    fn events(log: &mut crate::host::progress::ProgressLog) -> Vec<String> {
        log.events.iter().map(render).collect()
    }

    fn feed(log: &mut crate::host::progress::ProgressLog, scope: &ProgressScope, text: &str) {
        log.on_progress(ProviderProgress::new(
            scope,
            ProgressBody::TextDelta {
                text: text.to_string(),
            },
        ));
    }

    /// Every event of one attempt is ordered by its own key, and the loop and
    /// the adapter draw `sequence` from ONE counter (both hold `&ProgressScope`),
    /// so the order is the arrival order rather than two counters merged after.
    #[test]
    fn sequence_is_allocated_once_per_event_within_an_attempt() {
        let scope = ProgressScope::new(3, 2, "t3c1a2");
        let first = scope.key();
        let second = scope.key();
        assert_eq!(first.turn, 3);
        assert_eq!(first.attempt, 2);
        assert_eq!(first.message_id, "t3c1a2");
        assert_eq!(first.sequence, 0);
        assert_eq!(second.sequence, 1, "{second:?}");
        assert_eq!(first.attempt_id(), (3, 2, "t3c1a2"));
        assert_eq!(scope.attempt_id(), (3, 2, "t3c1a2"));
        // A replacement attempt is a different id, so the two tails can never be
        // merged into one another.
        let replacement = ProgressScope::new(3, 3, "t3c1a3").key();
        assert_ne!(first.attempt_id(), replacement.attempt_id());
    }

    /// A retry and a terminal failure each void exactly ONE attempt's tail and
    /// say so through the variant, while completion settles: a consumer drops or
    /// marks the tail it accumulated under the same `attempt_id`, and never
    /// appends it to the settled answer.
    #[test]
    fn a_retry_or_failure_voids_exactly_its_own_provisional_tail() {
        use crate::host::progress::ProgressLog;
        let scope = ProgressScope::new(1, 1, "t1c1a1");
        let mut log = ProgressLog::default();
        log.on_progress(ProviderProgress::new(&scope, ProgressBody::AttemptStarted));
        feed(&mut log, &scope, "partial ");
        feed(&mut log, &scope, "answer");
        log.on_progress(ProviderProgress::new(
            &scope,
            ProgressBody::AttemptRetrying {
                code: "transport".into(),
            },
        ));
        let failed = ProviderProgress::new(
            &scope,
            ProgressBody::AttemptFailed {
                code: "malformed".into(),
                message: "chunk is not valid JSON".into(),
            },
        );
        let completed = ProviderProgress::new(
            &scope,
            ProgressBody::AttemptCompleted {
                finish: "stop".into(),
            },
        );
        assert!(!log.events[0].voids_attempt());
        assert!(!log.events[1].voids_attempt());
        assert!(!log.events[2].voids_attempt());
        assert!(log.events[3].voids_attempt(), "a retry voids its own tail");
        assert!(failed.voids_attempt());
        assert!(
            !completed.voids_attempt(),
            "completion settles, never voids"
        );
        assert_eq!(log.text_of((1, 1, "t1c1a1")), "partial answer");
        assert_eq!(
            events(&mut log),
            vec![
                "started@0",
                "text@1=\"partial \"",
                "text@2=\"answer\"",
                "retrying@3(transport)",
            ]
        );
        assert!(failed.key.sequence > log.events[3].key.sequence);
        assert_eq!(completed.text(), None);
    }

    #[test]
    fn a_reported_figure_above_the_ceiling_names_declared_and_actual() {
        // Absent buckets are unknown, never a pass-with-zero and never a fail.
        assert_eq!(BOUND.honoured_by(&Usage::default()), Ok(()));
        assert_eq!(
            BOUND.honoured_by(&Usage {
                output_tokens: Some(0),
                reasoning_tokens: Some(0),
                ..Usage::default()
            }),
            Ok(())
        );
        assert_eq!(
            BOUND.honoured_by(&Usage {
                output_tokens: Some(9_000),
                ..Usage::default()
            }),
            Err(BoundRefusal::CapDisregarded {
                declared_tokens: 8_192,
                actual_tokens: 9_000,
            })
        );
        assert_eq!(
            BOUND.honoured_by(&Usage {
                reasoning_tokens: Some(4_097),
                ..Usage::default()
            }),
            Err(BoundRefusal::CapDisregarded {
                declared_tokens: 4_096,
                actual_tokens: 4_097,
            })
        );
    }
}
