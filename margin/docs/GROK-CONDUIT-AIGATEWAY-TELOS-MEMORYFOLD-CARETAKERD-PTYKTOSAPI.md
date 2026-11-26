# Grok: conduit + ai-gateway + ptyktos-coding-agent + telos + memoryfold + caretakerd + ptyktos-api

**Why this doc exists:** before Phase 1 of the Margin product
design package (`docs/PRODUCT-DESIGN-PACKAGE.md` §10) touches any
wire, every relevant substrate repo needs to be **grokked** — its
actual surface, what's already implemented, what's stubbed, and
where the redundancy lives. The user has explicitly said **don't
make redundant repeating shit**. This document is the result of
pulling all seven repos and reading their surfaces.

**Method:** every claim below traces to a file path. No marketing
copy, no inferred capability — only what the code says today.

---

## 1 · One-page substrate map (the actual boundaries)

| Repo | What it actually is | Boundary (what it owns) |
|---|---|---|
| **`Ptyktos/conduit`** | Rust integration layer between agent runtimes and tools/skills/context services. Modules: `federation` (MCP server over stdio + Streamable HTTP), `client` (upstream MCP), `tool_registry` + `catalog_server` (HTTP tool catalog + credential injection), `codemode` (TS code-mode), `agent_skill` (skill adapters), `artifact` (content-addressed publish — *disabled* — see below), `hcom` (coordination bus — *disabled* — see below), `hooks` (tool-gate). | **The MCP + hcom event bus + tool catalog.** Anything agent-callable or agent-publishable lands here. |
| **`Ptyktos/ai-gateway`** | Traceloop Hub fork — OpenAI-compatible LLM gateway in Rust. Modules: `ai_models`, `auth`, `config`, `pipelines`, `policies` (calls `sangsec` for prompt layer), `providers`, `routes`, `state`, `types`. *artifact_routes* is commented out (depends on `conduit::artifact`). | **Every model call goes through here.** Observability, headroom, circuit breakers, provider routing, prompt-policy (sangsec). |
| **`Ptyktos/ptyktos-coding-agent`** | Ptyktos fork of oh-my-pi. CLI binary `ptyktos` with subcommands: `memory`, `checkpoint`, `explain`, `gate`, **`event` (conduit-shaped event ledger)** , `ont`. Has the `ptyktos-natives` cdylib with napi-rs exports and 15 TS extensions (in `extensions/`). | **The agent host runtime.** Memory + checkpoint + event publishing + ontology projection + the gates. **Already has a `ptyktos event` subcommand — that's the bridge into conduit.** |
| **`Ptyktos/telos`** | "Shared agent completion-loop governance." 6-crate workspace: `telos-client`, `telos-injection`, `telos-policy` (Cedar + GoRules ZEN JDM + P&L gate — the canonical decision engine), `telos-receipt` (canonical `DecisionReceipt` shape + memoryfold persistence), `telos-workorder` (WorkOrder compiler + context-read gate + blocker classifier + evidence ledger — see redundancy §2), `telos-signature`. | **The cross-repo policy gate.** Every WorkOrder transition passes through telos; only `allow` verdicts unlock the `done` event. **Separate layer from ai-gateway's `sangsec`-based prompt layer.** |
| **`Ptyktos/memoryfold`** | "Fold-native episodic memory retrieval." Production substrate: `memos`, `auto`, `checkpoint`, `codegraph_index`, `git_history`, `json_compat`, `pyramid`, `qa`, `room`, `room_context_tree`, `screen`, `session_log`, `spanscore`. ADD-only ingest; BM25 + FusionModel retrieval. | **Cross-session, identity-scoped episodic memory + git checkpoints.** This is the substrate margin's "deeply personal" memory hooks into. |
| **`Ptyktos/caretakerd`** | The Ptyktos caretaker daemon — "receives HMAC-signed evidence events from `ptyktos ci` and stores them as caretakers." `src/main.rs` (20k LOC) + `src/agent_usage.rs` + `src/lean/` (Lean proof gate). | **The canonical receipt store.** Every `ptyktos ci` run emits an HMAC-signed evidence event that caretakerd ingests. **This is the durability substrate for the `ptyktos-governance-check` second gate** — do not build a parallel receipt store. |
| **`Ptyktos/ptyktos-api`** | Headless research API: arXiv search, YouTube transcripts, web scraping, cited answer generation, personal bookmark/collection archiving. Built on `bedrock + wirefold + sangdb + kleis + hexis + boostfold + autofold`. Already wires **`MeteroidPair`** (the actual billing integration) + `Stripe` + kleis-issued bearer auth. **Documented gap**: "Meteroid's public REST API has no wallet/credit-balance equivalent to FlexPrice's old `Wallet{balance, credit_balance}`, so this path currently returns an error rather than a real balance." | **The headless research API + the existing billing integration.** Use `MeteroidPair` + `Stripe` from here — do not build a redundant wallet primitive. The wallet gap is known and is the Formance-wallet path margin should fill. |

---

## 2 · Redundancy that has to be resolved (the "don't make redundant repeating shit" list)

Three duplicate-or-near-duplicate surfaces exist today. Every
Phase-1 wire has to **pick one canonical home** for each concept and
*not* add a new one.

### 2.1 · `margin/crates/workorder` ↔ `telos/telos-workorder`

**Confirmed duplication.** The two files differ only in the
dependency list — `telos-workorder`'s `Cargo.toml` description is:

> "P0: WorkOrder compiler, context-read gate, blocker classifier,
> evidence ledger. **Moved verbatim from margin's
> `crates/workorder`** — no margin-specific coupling found in the
> source (the margin-ledger path dependency was unused by any visible
> logic and is dropped here)."

The duplication has happened; consolidation hasn't. **Recommended
canonical home:** `telos/telos-workorder`. **Recommended migration:**
margin re-deps `telos-workorder` (instead of carrying its own
`crates/workorder`); the unused `margin-ledger` path dep on the
margin side is dropped. This is a one-PR refactor that **must** land
before Phase 1 so Margin's events use the same WorkOrder shape
`conduit::hcom` already knows about.

### 2.2 · Policy-plane boundaries

Three policy surfaces exist, each at a different layer:

| Surface | Owns | Does *not* own |
|---|---|---|
| `ai-gateway/src/policies.rs` | Prompt-layer (sangsec substring rules: `pi-ignore-previous`, `pi-system-override`, `pi-tool-hijack`, `pi-ignore-instructions`). | State-transition verdicts; per-WorkOrder commercial policy |
| `telos/telos-policy` (Cedar + GoRules ZEN JDM + P&L gate) | Cross-repo state-transition verdicts. Default-deny on every transition. The *decision engine*. | Prompt-layer substring rules (already covered by ai-gateway) |
| `margin/services/policy` | Margin-specific commercial rules (re-skin of telos-policy + margin's Cedar/GoRules configs). | Prompt-layer |

**Recommended canonical home:** `telos/telos-policy` is the policy
*engine*; `ai-gateway/src/policies.rs` is the prompt-layer; margin's
`services/policy` becomes a thin config layer that hands Cedar +
GoRules JDM to telos. **Do not** add another policy plane.

### 2.3 · Caretaker + governance checker duplication

`caretakerd` (HMAC-signed receipt store) and
`ptyktos-governance-check` (webfold-bench PR #4) overlap in
governance-evidence-collection. They are *different layers*:

- `ptyktos-governance-check` runs *at PR time* (DoD gate, evidence
  ledger on disk).
- `caretakerd` runs *at runtime* (HMAC-signed event ingestion,
  durability).

The recommended mapping: `ptyktos-governance-check`'s on-disk
artifacts become the **JSON payload** that `ptyktos ci` posts
HMAC-signed to `caretakerd`. One format, two stores (PR-time +
runtime), two consumers (the gate + the daemon). **Do not** add a
third receipt store.

---

## 3 · Conduit's disabled state (the most important fact)

Both `conduit::artifact` and `conduit::hcom` are **disabled** —
the `conduit/src/lib.rs` comment is explicit:

> `// TEMPORARILY disabled: depends on conduit::artifact, which
> conduit itself has disabled upstream (conduit/src/lib.rs)
> pending a bedrock sangdb-API-drift fix unrelated to this crate.`

**This is the single most important fact for Phase 1.** The Phase 1
plan in `PRODUCT-DESIGN-PACKAGE.md` §10 — *"Margin events to
conduit"* — was written assuming `conduit::hcom` ships. **It does
not.** The `conduit` daemon exposes the `POST /api/v1/hcom/publish`
endpoint, but the `conduit::hcom` Rust module is gated.

**Three options for Phase 1:**

1. **Restore `conduit::hcom` upstream** (the bedrock sangdb-API-drift
   fix). This is the proper fix; without it, no Ptyktos repo can
   `use conduit::hcom`. Risk: the bedrock sangdb-API-drift fix is
   flagged "unrelated" — could be a multi-day substrate change.
2. **Publish events to conduit over HTTP directly** (the path
   `ptyktos-coding-agent/extensions/conduit-helpers.ts` already
   uses — `POST /api/v1/hcom/publish`). Margin's `services/events/`
   becomes an `reqwest`-based HTTP client, *not* a `conduit::hcom`
   Rust dependency. Same shape, no substrate fix needed. Risk: the
   Python / TS clients and the Rust client go through slightly
   different code paths.
3. **Defer Phase 1** until the substrate fix lands.

**Recommendation:** option 2 for Phase 1 (unblocks the personal-
assistant feed this quarter); option 1 in parallel (so the Rust
clients catch up). The phase-1 PR opens a small `services/events/`
crate in margin that owns the HTTP client + the `event://margin/...`
URI scheme + the baseline-GREEN/mutant-RED mutation controls; the
event payloads reference `telos-workorder` (after the §2.1
consolidation) so the WorkOrder shape is canonical.

---

## 4 · What ptyktos-api's "wallet" already covers (don't rebuild)

The user said "ptyktos-api has the wallet shit already." Verifying:

- `MeteroidPair` struct (`ptyktos-api/src/opsfold.rs:64`) — billing client.
- `Stripe` client (`ptyktos-api/src/opsfold.rs:65`) — payment routing.
- `src/billing/meteroid.rs` — usage event posting to Meteroid.
- Bearer auth (`src/sovereign_api.rs:127`) — kleis-issued API key.
- **Documented wallet gap**: Meteroid's public REST API has no
  `Wallet{balance, credit_balance}` equivalent. The path that needs
  it returns an error today.

**What this means for Margin:** do not implement a wallet. Use
`ptyktos-api`'s `MeteroidPair` + `Stripe` for billing + payment
routing. The *balance / hold / escrow / reserve* logic that Margin
needs lives in `margin/services/wallet/` (the user's existing Rust
code) but it talks to **Meteroid** (for the billing surface) and
**Formance** (for the ledger surface), not to a new wallet primitive.

---

## 5 · What caretakerd owns vs what we add

`caretakerd/src/main.rs` (20k LOC) is the daemon. It receives
HMAC-signed evidence events from `ptyktos ci`. The contract:

- **Producer:** `ptyktos ci` (the CI runner) signs an evidence event
  with an HMAC over a canonical JSON payload.
- **Consumer:** `caretakerd` ingests the event, stores it, exposes
  it via a query API (per `caretakerd/README.md` and the
  `src/main.rs` API surface).
- **Do not** add another HMAC-signing producer. Margin's
  evidence-recording surface should reuse `ptyktos ci`'s signing path
  (the HMAC key + payload format) so a Margin `Receipt` is
  indistinguishable from a `ptyktos ci` `Receipt` downstream.

---

## 6 · What memoryfold is vs what we add

`memoryfold` ships as a real production substrate. The
Phase-1 work does *not* add memory primitives — it adds the wire
that publishes Margin events to `conduit::hcom` (or the HTTP
fallback per §3) so memoryfold can subscribe.

Specifically: the `memoryfold::room_context_tree` module is the
*per-session context tree* that the Phase-1 personal-assistant feed
consumes. When a Margin state transition publishes to conduit,
memoryfold can write one `Episode` per event into the right room —
**the memory substrate already does this**; no new memory code is
required.

---

## 7 · The corrected Phase 1 scope (after grokking)

| # | Work | Files (≤3/task per the Ptyktos DoD) | Effort |
|---|---|---|---|
| **1.0** | **Consolidate `margin/crates/workorder` → `telos/telos-workorder`** (the redundancy fix) — margin re-deps `telos-workorder`; delete `margin/crates/workorder` | `margin/Cargo.toml`, `margin/crates/*/Cargo.toml` (drop the path dep), `margin/services/*/Cargo.toml` (re-dep) | ~2 days |
| **1.1** | **Add `margin/services/events/`** — the HTTP client to `conduit` daemon (`POST /api/v1/hcom/publish`) with the `event://margin/{workorder_id}/{state}` URI scheme. Uses `reqwest` (same wire as `ptyktos-coding-agent/extensions/conduit-helpers.ts`). | `margin/services/events/src/lib.rs`, `margin/services/events/Cargo.toml`, `margin/services/events/tests/` | ~3 days |
| **1.2** | **Hook event emission** into the existing Margin services (`services/ledger/src/event.rs::append`, `services/attribution/`, `services/solvent/`, `services/mattermost-bot/src/events.rs`) — every existing append becomes one event publish | one file per service (≤3 files/task) | ~3 days |
| **1.3** | **Add the `ptyktos ops margin events tail` subcommand** (mirror of `ptyktos ops margin pnl`) that `GET /api/v1/hcom/tail`s conduit | `ptyktos-coding-agent/extensions/ptyktos-margin-events.ts`, the napi-rs binding in `ptyktos-natives`, the CLI subcommand dispatcher | ~3 days |
| **1.4** | **Mutation controls** — `tools/margin/mutants/event_drop.sh` + `event_uri_mismatch.sh` (BASELINE GREEN → MUTANT RED → RESTORE GREEN) — adds to `margin/tools/controls.sh` | `tools/margin/mutants/event_*.sh` | ~1 day |
| **1.5** | **Restore `conduit::hcom` upstream** (parallel work, blocks future Rust clients but not the HTTP path) — fix the `bedrock sangdb-API-drift` per the `conduit/src/lib.rs` comment | `conduit/src/lib.rs` (un-gate the `hcom` mod), `conduit/src/hcom.rs` (audit + tests) | ~5–10 days |
| **1.6** | **End-to-end test** — the personal-assistant feed fires a real Margin event (the `DISCOVER → … → REINVEST` operating loop runs once), the `ptyktos ops margin events tail` consumer prints the event stream, mutation controls pass | the tests live in `services/events/tests/` + a small e2e binary | ~1 day |

Total Phase 1: **~18 days** (the §2.1 consolidation added). Still
under the ~25-day window the original estimate allocated, but it
*eliminates* the redundancy instead of compounding it.

---

## 8 · The Phase 1 non-scope (what we explicitly do *not* build)

Per the redundancy audit:

- ❌ **No new policy engine** — telos/telos-policy is the engine;
  ai-gateway's `policies.rs` is the prompt layer; margin re-uses both.
- ❌ **No new receipt store** — `caretakerd` is the daemon; margin's
  evidence-recording surface emits through the existing
  `ptyktos ci` HMAC-signing path.
- ❌ **No new wallet primitive** — `ptyktos-api`'s `MeteroidPair` +
  Stripe is the billing substrate; margin's wallet is the user's
  existing Rust code talking to Meteroid + Formance.
- ❌ **No new memory substrate** — `memoryfold` is real and
  production; Phase 1 only adds the event publish that memoryfold
  consumes.
- ❌ **No new WorkOrder primitive** — `telos/telos-workorder` is
  canonical after the §2.1 consolidation; margin re-deps it.

---

## 9 · Open questions (escalate, don't assume)

1. **Who owns the `conduit::hcom` restoration** (Phase 1.5)? The
   comment says "bedrock sangdb-API-drift fix unrelated to this crate"
   — that's a substrate-level fix that may need its own PR to a
   separate repo. The agent should not pretend to fix it in Phase 1.
2. **What's the canonical event URI scheme** — `event://margin/...`?
   `ptyktos://margin/...`? The Ptyktos substrate uses
   `ptyktos://agent_architecture/runtime_environment` URIs per the
   recent download-file references; the convention may want to be
   `ptyktos://margin/{workorder_id}/{state}` for consistency.
3. **`Margin` vs `ptyktos` brand surface** — should `ptyktos ops
   margin events` be `ptyktos ops events --source margin`? The
   existing ptyktos CLI has a `ptyktos event` subcommand that's
   generic; adding `--source` keeps the brand-agnostic contract.
