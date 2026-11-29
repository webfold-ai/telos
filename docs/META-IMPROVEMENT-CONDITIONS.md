# The meta-improvements + the 0→1 conditions

**Source of truth for the ecosystem inventory:** the ecosystem inventory (removed from this repository) (94
Peregrine repos, as-of 2026-09-28) + `PEREGRINE-AUDIT.md` (the omp.sh v18.3.1
fork audit) + `SYNTHESIS-SWOT.md` (syndesi vs oh-my-pi vs peregrine-coding-agent)
+ this repo's `SWOT-VS-COMPETITORS.md` (incumbent models) + the
live webfold-ai org GitHub data.

**Rule of evidence:** every condition below names the repo + file path
already on disk; every meta-improvement names the wire to make.

**The frame:** the user is right that webfold/extraction is half of one
ring of the platform. The other half — the agent + substrate + ops
layers — is where the actual 0→1 lives. This document is what the
meta-improvements look like across the whole stack.

---

## 1 · The 94-repo map (one paragraph)

| Layer | Repos | Job |
|---|---|---|
| **Substrate** (the Rust-native primitives) | `wirefold`, `apeiron`, `kleis`, `sangdb`, `sangdb-core`, `sangdb-server`, `memoryfold`, `modelfold`, `guardfold`, `telos`, `telos-verify`, `verdict`, `sangsec`, `conduit`, `transport`, `bedrock`, `biota`, `termfold`, `service-twin`, `swarm`, `workflow-worker`, `framefold`, `transcode`, `glossa`, `diagram-design`, `seed-format`, `aim`, `wimse`, `sdirstat` | The Peregrine substrate: zero-third-party primitives every higher layer composes. |
| **Acquisition + governance** | `webfold`, `webfold-fleet`, `webfold-bench`, `web-search-bench`, `superdocuments`, `superdocuments-bench`, `corpusforge`, `pii-svc`, `pii-redactor`, `wirefold-crypto`, `lexigraph`, `pademelon`, `youtube-transcript-mcp`, `arxiv-search` | The web-side platform (Ring 0–5 of the data-rings model). |
| **Agent layer** | `peregrine-coding-agent` (this repo), `syndesi` (146k LOC, `src/loop_/` is the native agent loop), `syndesi-webui`, `intent` (Rust-native RRSI agent harness), `auto` (RightNow AI — agent → wasm compiler), `autofold-standalone`, `agentvfs`, `AT-SPI2-cua`, `autonoma-gui`, `workfold` (shared unit-of-work primitives) | The coding/agent layer — where the buyer is. |
| **Eval / bench** | `agent-evals` (110+ adapters, renamed from benchfold), `memorybench`, `peregrine-evals` (sovereign eval orchestration, 16 layers × 4 modes), `peregrine-testbed`, `spbench`, `faultbox` | The proof surface — every claim is reproducible. |
| **Orchestration / infra** | `temporal-workers`, `temporal-deploy`, `temporal-workflows`, `fleet-daemon`, `fleet-health`, `sre-alerting`, `relayfold` (k8s Helm chart), `caretaker` (forge-neutral maintenance control plane), `ai-gateway` (LLM gateway with OTel + headroom + telos), `hosting-runtime`, `kleis`, `hexis`, `tas-media-proxy` | The run + govern plane. |
| **Tasmanian Cloud (commercial)** | `tasmanian.cloud` product site (live, "Join the waitlist"), `tas-cloud-portal`, `tascloud-cli`, `hosting-runtime`, `kleis`, `hexis`, `ferrousgate`, `tas-media-proxy` | The sovereign hosting product (Proxmox primary + BinaryLane overflow). |
| **Marketing / strategy** | `web-agents-marketing` (catalog + SWOTs + Bland-parallel + bench-next), `foundry-marketing`, `devux-marketing`, `ml-marketing`, `peregrine-website`, `webfold-website`, `glossa-website`, `margin-site`, `investfold`, `peregrine-testbed` | The buyer-facing surface. |

The current star/fork count across the public Peregrine GitHub org
(verified `2026-09-30`): every substrate / agent / governance repo
**0 stars / 0 forks**, except `webfold` at 1 star. TasCloud has the only
real revenue base (the MSP business in Tasmania); `tasmanian.cloud`
is on a waitlist.

---

## 2 · The 12 meta-improvements (the "trivial wins from incumbents")

These are not per-repo cleanups. These are **wires** between repos that
flip each repo from "shipped" to "load-bearing." Each names the two
ends and the wire.

### Meta-1 · webfold → coding-agent RAG wire

**Today:** `peregrine-coding-agent` has `@peregrine/peregrine-memory` (the
drop-in SQLite replacement) and the napi-rs `memoryRecall` function
that walks an ontology. **No wire from `webfold`/`superdocuments` into
that recall path.** The agent's memory is whatever the agent itself
saves, not whatever the platform's extraction pipeline produces.

**The wire:** a `peregrine ingest <url|file>` extension hook that calls
`webfold::record::extract` → `superdocuments::document::convert_*` →
writes one `sangdb::ontology::agent_sessions` row per page, with the
provenance fields pre-populated from `DocumentGraph`. The agent's
`memoryRecall` then walks the same ontology — extraction becomes
memory, memory becomes context.

**Models after:** Cursor's `@codebase` indexing (background, transparent,
per-file provenance). Notion AI's source-grounded RAG.

**Effort:** ~3 days. **Wire file:** `extensions/peregrine-ingest.ts` +
`crates/peregrine-natives/src/lib.rs` `#[napi] pub fn ingest_extract(...)`.

### Meta-2 · corpusforge governance → agent tool-call wire

**Today:** `corpusforge scan` runs on the developer's machine against
files; the peregrine-coding-agent `permission-gate.ts` runs a regex gate
on every bash call. **They don't talk to each other.** The agent can
emit PII in its output without `pii-svc` seeing it; the agent can call a
tool that fetches an ungoverned URL without `corpusforge scan` seeing
it.

**The wire:** route every agent output through `pii-svc::redact` (the
inline `SecretLaw` + `PiiLaw` in `syndesi/src/threat.rs`, ~1.3 µs/submit)
**and** every tool-call response through `corpusforge corpus scan`
before the model sees it. The `permission-gate.ts` already has the
hook point; `pii-redactor` is the Dioxus no-network binary already
shipping.

**Models after:** Cursor's privacy mode; GitHub Copilot's content
exclusion. The differentiator is "structural, not advisory" — same
claim as `SWOT-BLAND-PARALLEL.md`'s "policy in the weights, not the
prompt."

**Effort:** ~2 days. **Wire file:** `extensions/peregrine-gate.ts` →
`pii-svc::redact` + `corpusforge::scan`.

### Meta-3 · modelfold countlm → agent local-LM wire

**Today:** `modelfold` ships `countlm` — a suffix-count LM whose entire
state is a wirefold `FreqMap`. The peregrine-agent's agent loop
calls OpenCode-Go via reqwest (per `SYNTHESIS-SWOT.md`). **No wire from
`countlm` into the agent loop.** Every agent call is a remote API round
trip with token cost.

**The wire:** `peregrine-coding-agent` exposes a `countlm` provider adapter
that the existing `meta.rs` provider catalog can route to. Cheap local
calls for the "codebase recall" / "file search" / "rename refactor" /
"suggest next edit" loops; remote calls only for the hard-reasoning
loops. The substrate already supports it; the wire is the adapter.

**Models after:** Cursor's `cursor-small` (their local model); Copilot's
on-device hints; Aider's repo-map.

**Effort:** ~5 days (countlm napi-rs exposure + provider adapter +
fallback routing). **Wire file:** `packages/ai/providers/countlm.ts`.

### Meta-4 · ferrousgate + telos → single policy plane

**Today:** `telos` (Cedar + ZEN JDM + OPA policy gate, 4 sub-crates) and
`ferrousgate` (OIDC + SpiceDB ReBAC, in `temporal-workers`) are two
parallel policy engines with separate configuration. A single agent
action needs both to authorise; today they're authored separately.

**The wire:** `telos` evaluates the *content* of a call
("can this exact command run?"); `ferrousgate` evaluates the *caller*
("is this subject authorised?"). Stack them: `telos` first (cheap,
in-process), `ferrousgate` only on telos-ambiguous calls. One
configuration plane; one audit trail.

**Models after:** Cedar's `Authorizer::is_authorized` (which already
chains policies); AWS IAM policy types (identity-based vs
resource-based).

**Effort:** ~5 days. **Wire file:** `crates/pi-natives/src/gate.rs` +
`telos-verify/` proofs.

### Meta-5 · sangsec → agent tool-call wire (security)

**Today:** `peregrine/sangsec` is "SangSec.lean ported to Rust, agent
scanner, LSM sandbox." **Not wired into the agent's tool-call path.**
The agent can `curl https://malicious-domain` and the platform doesn't
notice.

**The wire:** `extensions/peregrine-gate.ts` also calls
`sangsec::agent_scanner::scan_url(url)` + `sangsec::agent_scanner::scan_command(cmd)`
before every tool call. The capability packs (the `webfold-bench` darkweb-iocs
pack, the MISP fingerprint pack) feed directly into the scanner.

**Models after:** Cline's "dangerously skip" warning; Cursor's terminal
allowlist; Aider's URL filtering. The differentiator is the fingerprint
packs ship *with* the substrate (already merged in `webfold-bench` PR
#8 — darkweb-iocs).

**Effort:** ~3 days. **Wire file:** `extensions/peregrine-gate.ts` →
`sangsec::agent_scanner`.

### Meta-6 · AT-SPI2-cua → agent desktop-reach wire

**Today:** `Peregrine/AT-SPI2-cua` exposes Linux/GNOME structural
computer-use (accessibility bus perception + `/dev/uinput` action) over
MCP stdio. **Not wired into the agent loop.** The agent is
browser-only today; cannot act on a native file picker, a desktop
notification, a GTK app, a Wayland-only window.

**The wire:** the agent loop's `tool_call` resolver accepts
`atspi://` URIs alongside `file://`, `http://`, `peregrine://`. The
agent can now navigate the desktop, not just the browser. Combined
with the `webfold-view` ego-lite embedded browser (the shared
human+agent model the user is building), the agent reaches every
surface a human can reach on a Linux box.

**Models after:** Anthropic's Computer Use (vision-based, but the
accessibility-tree path is faster + stealth-resistant); OpenAI's
Operator (browser-only — we're broader on desktop).

**Effort:** ~10 days. **Wire file:** `extensions/peregrine-tool-resolver.ts`
+ `crates/peregrine-natives/src/atspi.rs` (new `#[napi]` exports).

### Meta-7 · ai-gateway → single LLM plane

**Today:** `ai-gateway` is the LLM gateway (OpenTelemetry + headroom +
telos); the coding agent's `meta.rs` provider catalog bypasses it
(direct reqwest to OpenCode-Go). **Two parallel LLM call paths.**
No unified observability, no unified rate-limit, no unified policy.

**The wire:** the agent's `meta.rs` provider catalog routes through
`ai-gateway`'s HTTP API. Every model call gets OTel traces, headroom
budgeting, telos policy evaluation. Single control plane.

**Models after:** Cloudflare AI Gateway; Portkey; LiteLLM. The
differentiator is `ai-gateway` is *also* the gate into Peregrine's own
`countlm` (Meta-3) and the sovereign fallback.

**Effort:** ~5 days. **Wire file:** `packages/ai/providers/peregrine.ts`
+ `ai-gateway/src/routes/`.

### Meta-8 · conductor (already shipped) → tool registry

**Today:** `conduit` (already shipped) does MCP federation, code mode,
hooks, artifact server. **The agent doesn't use it as the primary tool
registry.** The agent's `tool_call` resolver is hard-coded; the tools
ship in the binary.

**The wire:** `peregrine-coding-agent`'s tool registry queries
`conduit::catalog_server` over HTTP. Tools become discoverable,
versionable, publishable (an org's internal Peregrine tool catalog).
Same shape as Anthropic's MCP registry / OpenAI's tool registry.

**Models after:** Stripe's API registry; Anthropic's MCP server
directory; HuggingFace Spaces.

**Effort:** ~3 days. **Wire file:** `crates/pi-natives/src/tools.rs`.

### Meta-9 · workflow-worker + workfold → durable agent action

**Today:** `workfold` (shared unit-of-work primitives, WorkOrder /
WorkItem / Change / tracker ontology — landed 2026-09-27) and
`workflow-worker` (long-lived saga-executing daemon, signed-envelope
queue) are the durable-action substrate. **The coding agent's actions
are not durable.** A multi-step agent task that crashes mid-flight loses
state.

**The wire:** every agent action that has multi-step consequences
becomes a `WorkOrder` in the `workfold` ontology, dispatched to the
`workflow-worker` daemon, durably persisted in `sangdb`. The agent's
loop becomes: plan → enqueue WorkOrders → wait for completion → continue.

**Models after:** Temporal's durable execution (which
`temporal-workers` already uses for data pipelines — the agent loop
gets the same property for free); Stripe's idempotency keys.

**Effort:** ~5 days. **Wire file:** `extensions/peregrine-workflow.ts`.

### Meta-10 · agent-evals + peregrine-evals → one CI gate per Peregrine repo

**Today:** `agent-evals` has 110+ adapters; `peregrine-evals` is the
sovereign orchestration (16 layers × 4 modes). **Not every Peregrine repo
runs them.** The webfold DoD (PR #3) names `peregrine-governance-check`
as the standing gate; `peregrine-evals` should be the *second* gate per
repo.

**The wire:** every Peregrine substrate repo's CI runs
`peregrine-governance-check` (DoD/Lean/claims) AND `peregrine-evals` (16
layers × 4 modes — code quality, security, governance, perf) on every
PR. The gate is one binary (`peregrine-evals`) with one output format
(JSON + summary.md) consumed by the existing Peregrine governance
checker.

**Models after:** Adevinta's Hadolint + Trivy + Snyk stack;
Bloomberg's internal ptest pipeline.

**Effort:** ~2 days. **Wire file:** `.github/workflows/peregrine-evals.yml`
template.

### Meta-11 · memoryfold + kleis + sangdb → the agent's persistent self

**Today:** `peregrine-coding-agent` already wires these three via the
`peregrine-memory` package + the `kleis` AOF + `sangdb` SQLite.
**The wiring is per-agent, not per-org.** The Peregrine platform's
identity substrate (`aim` — NHI provider + RFC 8693 token exchange,
WIMSE identity; `wimse` — SPIFFE/WIMSE URI parsing) is not yet
connected.

**The wire:** an agent's `kleis` AOF + `sangdb` SQLite are
identity-scoped (via `aim`'s NHI) rather than per-binary. An org
shares memory, checkpoints, and event history across all its agents
without a custom sync layer. The cryptography is `wirefold-crypto`'s
PQC.

**Models after:** MemGPT / Letta's memory persistence; ChatGPT's
cross-device memory; Anthropic's project-scoped memory.

**Effort:** ~7 days. **Wire file:** `crates/pi-natives/src/memory.rs`
+ `aim/` + `wimse/` glue.

### Meta-12 · domain-ontologies + service-twin → the agent's world model

**Today:** `domain-ontologies` (extracted from bedrock) + `service-twin`
(digital-twin projection loop over ontology) — the platform's world
model is real. **The agent doesn't read it.** The agent's "what exists
in this codebase / this org" is whatever the LSP + the file system
tell it, not the formal ontology.

**The wire:** `peregrine-coding-agent`'s context primer (the
`temporal-workers/crates/context-primer/` crate's recall path)
fetches from `service-twin` first, then falls back to filesystem walk.
The agent gets a typed, queryable world model of its host (what
services are deployed, what configs exist, what ontology classes apply)
without writing ad-hoc discovery code.

**Models after:** Stripe's internal "service catalog" + Datadog's
service map; Palantir Foundry's ontology layer (but without the
surveillance baggage).

**Effort:** ~7 days. **Wire file:** `extensions/peregrine-context-primer.ts`.

---

## 3 · The 7 conditions for 0→1

The improvements above are *what* to do. These are the *conditions*
without which doing them doesn't compound. Each is a gate; the
platform is at 0 until every gate passes.

### Gate 1 · One durable agent action

**Today:** the `peregrine-coding-agent` agent loop is in-memory; a
crashed session loses state. `workfold` + `workflow-worker` exist but
are not wired in.

**Condition:** A real multi-step agent task (build me a feature;
refactor these 50 files; review this PR) survives a process restart,
machine failure, and a 2-week clock without losing state. The proof is
a recorded run that does all three.

**The trivial win:** Temporal's durable-execution pattern is
already live in `temporal-workers`. The agent loop needs to call it.

### Gate 2 · One zero-third-party inference path end-to-end

**Today:** every agent LLM call is `reqwest` to OpenCode-Go. The
modelfold substrate is ready (`countlm` ships); the wire is missing.

**Condition:** A real coding task runs on `countlm` (local) for the
recall / rename / suggest-next-edit paths and on the remote model
only for hard-reasoning paths. The proof is the test suite
(`modelfold` + `agent-evals`) shows parity on the cheap paths and
better-than-remote on the hard paths.

**The trivial win:** Microsoft's Phi-3-mini proves the
cheap-LM-can-reason thesis; `countlm`'s wirefold Folding is a
*different* cheap-LM thesis (state-as-Table). Both land the same
product point.

### Gate 3 · One governance path that every tool call traverses

**Today:** `pii-svc`, `corpusforge`, `sangsec`, `telos`, `ferrousgate`
all exist. **None of them are on the agent's tool-call path** (Meta-2,
Meta-4, Meta-5).

**Condition:** every tool call (every bash, every file edit, every
URL fetch, every model response) is provably gated by all five. The
proof is a recorded run + a leaked test that shows: bypass any one →
the gate fails closed.

**The trivial win:** the BSD `seatbelt` / Linux `landlock` pattern —
every syscall must traverse the sandbox. Peregrine's version is
governance-shaped, not syscall-shaped.

### Gate 4 · One packaging surface (Dev / Team / Enterprise)

**Today:** `corpusforge scan` is the only Peregrine-shipped CLI; the
rest of the substrate is library-only or binary-only. No public
pricing page; no 3-tier packaging; no Trust Portal. `SWOT-BLAND-PARALLEL.md`
names this as Play 3.

**Condition:** `peregrine.com/pricing` exists, names the three tiers,
each tier has a real product surface behind it:
- **Dev:** `cargo install peregrine-coding-agent` + the existing
  Peregrine-evals smoke checks.
- **Team:** `cargo install peregrine-coding-agent --features team` →
  Peregrine-hosted ai-gateway + conduit + peregrine-mcp (Ring 3 surface).
- **Enterprise:** the Tasmanian Cloud sovereign stack + `aim`/`wimse`
  PQC identity + BAA/DPA templates + the Trust Portal (compliance
  evidence).

**The trivial win:** Bland's three-tier pricing structure (Start /
Build / Enterprise) maps cleanly onto Peregrine's existing substrate.

### Gate 5 · One Trust Portal

**Today:** no `/trust` page exists. `SWOT-BLAND-PARALLEL.md` Play 1
is the spec; nothing ships.

**Condition:** a single static page that a buyer's security reviewer
can hit on day one of the eval and find: supply-chain attestations
(deny/audit/sbom/spbench outputs — already run in CI), the Lean
proof corpus with `lake build` output, the pinned-dependency
table with commit hashes, the pen-test summary, the data-residency
matrix.

**The trivial win:** the substrate already emits every artefact
this page needs. The page is a re-package.

### Gate 6 · One external developer who's not Clay

**Today:** `peregrine-coding-agent` is forked from `earendil-works/pi`
and the only PEREGRINE-AUDIT.md (in webfold-ai/peregrine-agent, `docs/`) confirms it. The 0-star / 0-fork reality
across every Peregrine substrate / governance / agent repo (verified
`2026-09-30`) means **zero external developers**. There is no
distributed-product feedback loop.

**Condition:** one non-team developer installs `peregrine-coding-agent`
this quarter, uses it on a real codebase, and ships feedback. The
proof is a recorded installation + a published issue (with code, not
just narrative).

**The trivial win:** don't try to get to 100. Get to 1. Then to 10.
Then 100. The Thiel "0→1" threshold is *one* external user who
chose it. Once that's there, the rest compounds.

### Gate 7 · One product surface that's complete

**Today:** every Peregrine repo is a partial surface. The doc layers
keep growing (the ecosystem inventory (removed from this repository) lists 94 repos; the user has to combine
them to get a complete product). The buyer can't *buy* a single
thing yet.

**Condition:** **one** Peregrine-shipped product, end-to-end, with a
real user. The candidate products (the meta-improvement wires above):
- The sovereign coding agent (Meta-1 through Meta-6 + Meta-9 + Meta-11) =
  peregrine-coding-agent as a hosted product on Tasmanian Cloud.
- The sovereign RAG knowledge base (Meta-1 + Meta-7 + Meta-12) =
  peregrine-mcp + webfold + corpusforge as the knowledge pipeline.
- The sovereign data refinery (Ring 4–6 of the data-rings model) =
  temporal-workers + superdocuments + webfold sink + corpusforge + pii-svc.

**Pick one. Ship it. Get Gate 6.**

---

## 4 · The 0→1 sequence (what to do this quarter)

Each step is one PR wave (single-writer, Arc Block, the Peregrine DoD).
The sequence is sequential because later steps depend on earlier ones
landing cleanly.

| Step | Work | Gates moved |
|---|---|---|
| **0** | Merge every in-flight PR (PR #4 web-agents-marketing + #5 web-agents-marketing are open; verify webfold #6, webfold-view #3). | Sets up the audit trail. |
| **1** | **Meta-2 + Meta-5** — wire `pii-svc::redact` and `sangsec::agent_scanner` into the agent's tool-call path. ~5 days. | Gate 3 (partial). |
| **2** | **Meta-3** — `countlm` provider adapter in the agent's `meta.rs`. ~5 days. | Gate 2 (partial). |
| **3** | **Meta-4 + Meta-7** — `telos` + `ferrousgate` stack; `ai-gateway` becomes the LLM plane. ~10 days. | Gate 3 (complete) + Gate 2 (complete). |
| **4** | **Meta-1** — `webfold` ingest extension into the agent's memory. ~3 days. | Gate 1 (partial — extraction becomes memory). |
| **5** | **Meta-9** — `workfold` + `workflow-worker` for durable agent actions. ~5 days. | Gate 1 (complete). |
| **6** | **Meta-11 + Meta-12** — identity-scoped memory + service-twin world model. ~14 days. | Gate 1 + Gate 2 hardening. |
| **7** | **Gate 4 packaging** — `peregrine.com/pricing` + the three tiers; ship the Dev tier first. | Gate 4 (complete). |
| **8** | **Gate 5 Trust Portal** — single static page from existing artefacts. ~1 day. | Gate 5 (complete). |
| **9** | **Gate 6** — get the first external developer. | Gate 6 (complete). |
| **10** | **Gate 7** — declare the sovereign coding agent the first complete product. | Gate 7 (complete). |

After Gate 7 the platform has its first 0→1. Everything else (the
remaining 11 meta-improvements, the data refinery, the security
product) is *which way to grow*, not *whether to exist*.

---

## 5 · What this document does not propose

- **No new Peregrine substrate repos.** Everything referenced ships
  today. The 12 meta-improvements are *wires* between existing repos,
  not new crates.
- **No rewrite of any repo listed.** `peregrine-coding-agent`'s upstream
  fork audit (PEREGRINE-AUDIT.md, in webfold-ai/peregrine-agent) explicitly states which repos stay
  upstream as-is; this doc respects that.
- **No governance change.** The Peregrine DoD standard (webfold-ai/webfold
  PR #3) + `peregrine-governance-check` (webfold-ai/webfold-bench PR #4) +
  the evidence-grade discipline carry through unchanged.
