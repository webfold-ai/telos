# Margin + Intent + Telos — the Ptyktos personal-assistant product design package

**Scope of this document:** the full design-doc package for the
Ptyktos sovereign personal-assistant product. The headline product is
**Margin** (autonomous P&L business operator); **Intent** is the
research mode (the "what changed, what to do about it"); **Telos** is
the policy substrate that gates every action. Together they are the
Ptyktos answer to a category the user named explicitly — Instinct AI
(instinct.com, ~$10B valuation at the $1B Series C three days before
this doc was written, per Bing search; TechCrunch: "Instinct's
powerful AI assistant is raising privacy and security" concerns).
**This is not a copy of Instinct.** It's the Ptyktos substrate
applied to the same shape Instinct opened — the same delight-instinct,
the same text-or-call interface, the same "no new interfaces" stance
— but built on sovereign Rust substrate, with structural
governance, and with the **assurance thesis** (Margin) as the
differentiation.

**This package supersedes** the earlier `ASSURANCE-PRODUCT-THESIS.md`
(Margin's product positioning) by binding it to the personal-assistant
shape and naming the Instinct reference.

---

## 1 · The category we are building into

### Instinct AI — what it is (verbatim from instinct.com, pulled 2026-09-30)

> "Instinct is a personal assistant that understands what you're working
> on and what's important to you. It connects to your applications and
> devices — email, messaging, screen, audio, location, and more.
> **The interface is simple: there are no new interfaces.** It's
> trained to use a phone and a computer. You can text or call it.
> It uses its devices in the same way that humans do. Instinct's
> core model is trained to understand and handle the deeply personal
> nuances of everyday life — following up on threads you've dropped,
> proactively calling or texting you, arranging a ride to the
> airport, booking a handyman for your apartment, and much more."

Funding: **~$10B valuation at the $1B Series C three days before
this doc was written** (Bing search result, 2026-09-22). Earlier
$2.5B round ~1 month prior. Category: **personal-assistant
operating-system** (the agent is the OS, your phone and computer are
its I/O).

TechCrunch critique: "Instinct's powerful AI assistant is raising
privacy and security" concerns — sweeping access, broad terms of
service, deep device integration. The critique is our *opening*: the
Ptyktos answer is **sovereign** (self-hosted Rust), **structurally
governed** (Lean-proven guardrails, not prompt-instructions), and
**transparent** (every action is a `conduit::event` any subscriber can
see).

### The five truths we steal from Instinct

1. **"No new interfaces."** The user talks (text or call); the agent
   does the rest. The Ptyktos host surfaces are the existing terminal,
   the existing chat, the existing webhook — not a new app.
2. **"Uses its devices the way humans do."** The agent's tool resolver
   uses every human-reachable surface — the file system, the browser
   (`webfold-view`), the desktop (`AT-SPI2-cua`), the shell, the
   network — through Ptyktos substrate, not through a third-party API
   the user must trust.
3. **"Connects to your applications and devices — email, messaging,
   screen, audio, location."** Every external signal is a typed
   `Source` in `workfold`'s ontology, ingested via the substrate's
   existing pipelines (`webfold` for web, `AT-SPI2-cua` for desktop,
   `temporal-workers` subscriptions for feeds, `pii-redactor` + `pii-svc`
   for sensitive content, `sangsec` for untrusted code).
4. **"Proactively calls or texts you."** Events at the centre
   (`conduit::event`); MCP / Slack / email / SMS at the edge (per the
   MCP `subscriptions/listen` research). The agent initiates; the
   user is notified via the channel they already live in.
5. **"Deeply personal nuances."** Cross-session, identity-scoped
   memory (`memoryfold` + `kleis` + `sangdb` + `aim` + `wimse`). Not
   just "what the user did" but "what the user was doing, why, what
   they were trying to do, what got in the way, how it landed."

### The five truths we change

1. **Self-hosted, sovereign Rust.** Not a SaaS — the user owns the
   binary, the substrate, the data, the lineage. `ptyktos-coding-agent`
   is the install command; `margin` is the agent; the substrate is the
   Ptyktos stack.
2. **Assurance, not vibes.** Margin's job is the *verified, reconciled,
   attributable* answer to "is my company solvent right now?" — on
   every `WorkOrder` transition, halts the loop on delta, never
   pretends.
3. **Structural governance, not prompt-instructions.** Every state
   transition runs through `telos` (Cedar + GoRules ZEN + the P&L
   constraint engine). The `Template::fold` commutativity, the SSRF
   defence invariant, the `mix2` odd-pair guard, the tag-containment
   bound — all machine-checked in Lean 4 (`webfold/proof/`,
   `webfold-view/proof/`).
4. **Identity you control.** `aim` NHI + `wimse` SPIFFE/WIMSE identity
   + `hashtrinity-crypto` PQC. Not a single vendor's auth model —
   the user's identity substrate is theirs.
5. **Provenance you can audit.** Every action is a `conduit::event`
   with a stable URI; every state transition is a `workfold::WorkOrder`
   with attribution; every ledger entry is a `sangdb` row with the
   `service-twin` ontology reference. Auditable. Replayable.
   Falsifiable.

---

## 2 · The product surface (what the founder uses)

Five visible surfaces — three ship today, two ship this quarter.

| # | Surface | What it shows | When it answers | Ships |
|---|---|---|---|---|
| 1 | **Text/call interface** (the Ptyktos MCP host + the Cezar-themed unified web UI) | The founder types or talks; the agent answers in the same channel; every answer is auditable | The founder in their terminal, in their chat, on a phone call | **Phase 0** — the `ptyktos ops` CLI + the existing MCP host in `ptyktos-coding-agent` |
| 2 | **Margin CLI** (`margin` binary in `margin/run/`) | `status`, `pnl`, `runway`, `opportunities`, `explain`, `audit`, plus the operating-loop commands (`discover → … → reinvest`) | The founder in their terminal; CI scripts; the agent | **Today** |
| 3 | **Evidence Dashboard** (`apps/evidence-dashboard/`) | The reviewer-facing P&L / runway / actions / audit surface | The investor / board / external auditor | **Today** |
| 4 | **Mattermost Bot** (`apps/mattermost-bot/`) | `/margin status`, `/margin explain`, `/margin opportunities`, `/margin audit` | The team in their chat | **Today** |
| 5 | **Personal-assistant feed** (new — the Instinct-shaped surface) | A continuous stream of proactive insights: *"You dropped the X thread 3 days ago — Margin reached out to Y on your behalf."* / *"Burn rate shifted 14% this week — here's the break-down."* / *"A new invoice for $Z is pending Cedar review."* | The founder in their inbox / Slack / phone notification; the agent surfaces *what matters*, not a feed of everything | **Phase 1** — built on `conduit::event` + multi-channel edge adapters |

The five surfaces share **one ontology** (`workfold`'s `WorkOrder` + the
11 Margin `kind` extensions), **one event log** (`conduit::event`),
**one policy plane** (`telos`), **one memory substrate**
(`memoryfold` + `kleis` + `sangdb` + `aim` + `wimse`), **one LLM
plane** (`ai-gateway`), **one notification layer** (`conduit`
events-first + MCP / Slack / email / SMS edge adapters).

---

## 3 · The architecture (where the wires land)

This is the wire-map from `ptyktos-coding-agent/OPERATIONS-SURFACE-SPEC.md`
applied to the Ptyktos substrate, anchored by Margin's existing
`margin/services/` and the substrate's existing crates.

```text
Founder's input (text/call/email/Slack/webhook)
   │
   ▼
ptyktos ops CLI (margin/run/)                  ← text/call interface
ptyktos-coding-agent MCP host (conduit::catalog_server)
   │
   ▼
Margin service (margin/services/margin/)        ← the headline product
   │
   ├── telos policy gate (every state transition)        ← Pillar 3: structural governance
   │     ├── Cedar (default-deny)
   │     ├── GoRules ZEN (commercial rules)
   │     └── P&L constraint engine (lower_confidence_bound > 0)
   │
   ├── workfold ontology (every action is a typed WorkOrder) ← Pillar 2: provenance
   │     └── workfold::WorkOrder with Margin kind extensions
   │
   ├── memoryfold (episodic memory + BM25 + FusionModel)     ← the "deeply personal"
   │     ├── kleis AOF (append-only per-agent state)
   │     ├── sangdb SQLite (ontology-backed persistent store)
   │     ├── aim NHI + wimse SPIFFE/WIMSE identity
   │     └── hashtrinity-crypto PQC layer
   │
   ├── intent (research mode — "what changed, what to do")   ← the research agent
   │     ├── intent-core (pure Rust RRSI method)
   │     ├── intent-agent (evolvable harness)
   │     └── intent-tui (operator console)
   │
   ├── ai-gateway (the single LLM plane)                     ← every model call
   │     ├── ai-gateway OpenTelemetry
   │     ├── ai-gateway headroom (token budgeting)
   │     └── ai-gateway telos (the same policy gate)
   │
   ├── conduit (events at centre, MCP at edge)               ← the notification layer
   │     ├── conduit::event (durable event log)
   │     ├── conduit::catalog_server (MCP server)
   │     ├── conduit::artifact (artifact server)
   │     └── conduit::hcom (event ledger)
   │
   ├── acquisition pipeline (the "uses devices the way humans do")
   │     ├── webfold (web extraction + WARC + stealth + MCP)
   │     ├── superdocuments (PDF / DOCX / XLSX / OCR)
   │     ├── AT-SPI2-cua (Linux/GNOME desktop reach)
   │     ├── webfold-view (embedded ego-lite browser)
   │     └── temporal-workers subscriptions (arXiv / CKAN / feeds / GitHub / …)
   │
   ├── governance pipeline (every external signal is safe)
   │     ├── pii-svc / pii-core (PII + secret detection)
   │     ├── corpusforge (scan / redact / ontology / aibom)
   │     ├── sangsec (agent-scanner, sandbox)
   │     └── ferrousgate (OIDC + SpiceDB ReBAC)
   │
   └── treasury substrate (the assurance substrate)
         ├── Formance CE (atomic double-entry ledger)
         ├── Hyperswitch + Stripe (payment routing)
         ├── Meteroid (usage-based billing)
         ├── Rust wallet (the user's code)
         ├── Circle Arc (on-chain settlement for Margin's own USDC treasury)
         └── captable (Ptyktos-owned, in opsfold)

   │
   ▼
conduit::event (durable per-state-transition event log)
   │
   ├── MCP subscriptions/listen (every MCP-aware agent host)
   ├── Slack / Mattermost / email / SMS / webhook (human channels)
   ├── OS notification (Rakazo/autonoma-gui inbox)
   └── Web push / SSE (the founder's web UI)
```

The four wire layers — **policy (telos)**, **provenance (workfold)**,
**memory (memoryfold + aim + wimse + hashtrinity-crypto)**, **events
(conduit)** — wrap every action Margin takes. The Rust substrate
(biota + appfold + sangdb + hashtrinity + apeiron + bedrock) is
**invisible** to the founder but **load-bearing** for every wire.

---

## 4 · The memory design (the "deeply personal" substrate)

The user said "deeply personal nuances" was Instinct's promise. On
Ptyktos substrate, the equivalent is the *cross-session, identity-
scoped, structurally-governed* memory.

| Layer | What it holds | Lifecycle | Wire |
|---|---|---|---|
| **Episodic memory** (`memoryfold`) | The semantic + lexical + entity + temporal retrieval over a hashed-feature store | Each `WorkOrder` writes one episode; the agent reads on recall; the BM25 + FusionModel scores | `memoryfold` already ships |
| **Append-only state** (`kleis`) | The AOF per-agent (every checkpoint, every event, every intent) | Never deleted; the only deletion is redaction by `pii-svc` | `kleis` already ships |
| **Persistent store** (`sangdb`) | The ontology-backed relational store (per-user, per-org, per-session) | Append-only event log + relational projections; ontology-driven migrations | `sangdb` + `sangdb-core` already ship |
| **Identity** (`aim` + `wimse`) | NHI provider (Non-Human Identity) + RFC 8693 token exchange + WIMSE/SPIFFE URI parsing | Per-agent, per-org, per-session | ships in `aim`/`wimse` |
| **Crypto** (`hashtrinity-crypto`) | PQC (post-quantum) layer for memory at rest + in transit | Per-episode encryption | ships as Ptyktos flagship |
| **PII redaction** (`pii-svc` + `pii-redactor`) | The gate that ensures memory *never* holds secrets, PII, or credentials | Inline on every memory write | `pii-svc` + `pii-redactor` ship |

**The privacy boundary is structural, not advisory.** Instinct's
TechCrunch critique is the answer on Ptyktos: every memory write
passes through `pii-svc::redact`; every memory read passes through
`corpusforge::scan`; the agent never sees raw secrets. The
*governance plane is the same plane as the memory plane* — not a
separate prompt-level guardrail that can be bypassed by the model.

---

## 5 · The policy design (the structural governance substrate)

Telos is the policy engine. Every Margin action — every
`workfold::WorkOrder` transition, every Margin `discover → …
reinvest` step, every intent research move — runs through it.

| Telos component | What it does | When it gates |
|---|---|---|
| **Cedar (default-deny)** | Every action is denied by default; the agent must present a positive policy that matches | Every action, every transition |
| **GoRules ZEN (commercial rules)** | The commercial-rules engine that encodes Margin's policy (e.g., "spend ≤ $X on customer Y; rate-limit Z; require approval for K") | Every commercial action |
| **P&L constraint engine** | The lower-confidence-bound check (`lower_confidence_bound(incremental_contribution) > 0`); the bounded-max-loss check; the protected-reserve check; the stop-conditions check | Every spend, every reinvest |
| **Lean 4 proofs** (`webfold/proof/`, `webfold-view/proof/`) | The machine-checked structural guardrails: Template::fold commutativity, SSRF defence, mix2 odd-pair, tag containment | Every code path (via `cargo test` + `lake build` + `ptyktos-governance-check`) |
| **`sangsec` agent-scanner** | URL + command scanning; sandbox enforcement for any untrusted execution | Every URL fetch + every bash call |
| **`pii-svc::redact`** | Inline PII / secret detection on every input + every output | Every model call |
| **Ptyktos DoD** (`Ptyktos/webfold` PR #3) | The standing Definition-of-Done (five pillars, evidence grades, Arc Block, negative mutation controls) | Every PR + every release |

The 6-state machine (SHOPPING → AWAITING_APPROVAL → QUIESCING →
PAYMENT → VERIFYING → RESUMED) from the AU agent-payment research
lives inside the P&L constraint engine — every transition is a
`telos` verdict.

---

## 6 · The notification design (events at centre, MCP at edge)

The user's MCP research confirmed: **MCP `subscriptions/listen` is the
right transport for AI-agent notifications**; the host decides what
to do with the event. So Margin's notification layer is *events at
the centre, MCP at the edge*.

```text
Margin state transition
  ↓
conduit::event (durable event log; per-state-transition)
  ├── MCP subscriptions/listen (every MCP-aware agent host:
  │     ptyktos-coding-agent, Rakazo/autonoma-gui, Claude Code, Codex)
  ├── Slack / Mattermost / email / SMS / webhook (human channels)
  ├── OS notification (Rakazo/autonoma-gui inbox — the "text Instinct
  │     to get started" equivalent)
  └── Web push / SSE (the founder's web UI — the personal-assistant feed)
```

**The personal-assistant feed** (the Instinct-shaped surface the user
named) is *just one edge adapter* — the Web push / SSE edge that
turns `conduit::event` items into a chronologically-ordered,
context-grouped, priority-ranked feed. It is *not* the substrate;
the substrate is the event log. The feed is a presentation.

**Every event** is durable (`conduit::event` is append-only), replayable
(`conduit::event` has a sequence + a stable URI), and falsifiable
(every event ties back to a `workfold::WorkOrder` + a `telos` verdict +
a `memoryfold` episode).

---

## 7 · The trust + privacy design (the structural differentiator)

Instinct's TechCrunch critique — sweeping access, broad terms of
service, deep device integration — is the *opening* for the Ptyktos
answer. The Ptyktos answer is *not* a marketing claim; it's the
structural shape of the substrate.

| Trust principle | Instinct's posture | Ptyktos's posture |
|---|---|---|
| **Where does the data live?** | Vendor SaaS (US-hosted) | **Self-hosted Rust binary** (Tasmania Proxmox + BinaryLane + Iroh; AU sovereign) |
| **Who can see the data?** | Vendor + any subprocessor | **The user + the user's identity-scoped agent** (no subprocessor) |
| **What is the auth model?** | Vendor OAuth | **`aim` NHI + `wimse` SPIFFE/WIMSE** + `ferrousgate` OIDC + SpiceDB ReBAC |
| **What can the agent do?** | Sweeping access, broad terms | **`telos` policy gate** on every action; Lean-proven structural guardrails |
| **What happens when the agent acts?** | Vendor decides | **Every action is a `conduit::event` + a `workfold::WorkOrder` + a `sangdb` row + a `telos` verdict** — auditable, replayable, falsifiable |
| **Where do the secrets live?** | Vendor KMS | **`kleis` AOF + `hashtrinity-crypto` PQC** + **OpenBao** (for vendor-secret wrapping in Phase 5+) |
| **What does "deleting my data" look like?** | Vendor support ticket | **A `WorkOrder(kind=Delete, target=org)`** that runs through every substrate and emits a `conduit::event` confirming deletion |
| **What does "auditing the agent" look like?** | Vendor log + trust portal | **The `conduit::event` log is the audit trail**; the `ptyktos-evals` second gate is the verification; the `workfold::Attribution` is the per-action record |

The **Trust Portal** is `web-agents-marketing/docs/SWOT-BLAND-PARALLEL.md`
Play 1 — the same single-page site that surfaces supply-chain
attestations + Lean proofs + pinned-revision table. Margin's Trust
Portal adds the **assurance ledger** (the live reconciliation
proofs) and the **spend audit** (every Margin `kind=Spend` action
with the merchant, the amount, the evidence).

---

## 8 · The assurance design (the headline differentiation)

This is the heart of Margin's product thesis (per
`ASSURANCE-PRODUCT-THESIS.md`). The decisive architectural test from
the user's Formance research:

> Customer liabilities + partner/payable liabilities + unsettled or
> disputed exposure versus actual cash and processor receivables — by
> legal entity, rail, and currency.

…evaluated **continuously** (per `WorkOrder` transition), not at
month-end. **Halts the operating loop on delta.**

| Layer | Where it lives | When it runs |
|---|---|---|
| **Ledger** (`Formance CE` atomic double-entry) | `margin/services/ledger/` | Every spend, every receipt, every reconciliation cycle |
| **Payment routing** (`Hyperswitch` + Stripe) | `margin/services/payments/hyperswitch/` | Every customer charge |
| **Billing** (`Meteroid`) | `margin/services/billing/` | Every subscription / usage event |
| **Wallet** (Rust) | `margin/services/wallet/` | Every balance / hold / escrow / reserve |
| **Settlement** (Circle Arc USDC) | `margin/services/arc/` | Every Margin-funded spend |
| **Reconciliation** (Margin's continuous cycle) | `margin/services/reconcile/` | Every `WorkOrder` post-execution snapshot diffed against pre-execution |
| **Hold** | `margin/services/halt/` | The reconciliation-failure event halts the operating loop |

The **per-`WorkOrder` reconciliation** is the product. It is the
delta between pre-execution state and post-execution state across
every substrate, checked against every processor. A non-zero delta
emits a `Margin::Halt::ReconciliationFailure` event and stops the
loop.

---

## 9 · The acquisition design (the "uses devices the way humans do" substrate)

| Human surface | Ptyktos substrate | What it gives the agent |
|---|---|---|
| **Web browser** | `webfold` + `webfold-view` (embedded ego-lite browser) | URL → clean Markdown + provenance; embedded browser in the app |
| **Linux/GNOME desktop** | `AT-SPI2-cua` (accessibility bus perception + `/dev/uinput` action) | The agent clicks, types, navigates the desktop — OS-level reach |
| **macOS / Windows desktop** | (Phase 5+, via `webfold-view`'s WebDriver-style adapter) | Cross-platform desktop |
| **Email** | `temporal-workers` subscriptions + `pii-svc::redact` | Read + summarise + respond |
| **Messaging** (Slack, etc.) | `opsfold::integrations::slack` + `conduit` event subscription | Read + post + react |
| **Screen / audio / location** | AT-SPI2-cua + future mobile substrate | The Instinct shape, on Ptyktos substrate |
| **Shell** | `ptyktos-coding-agent`'s existing bash tool + `sangsec::agent_scanner` | Sandboxed command execution |
| **Filesystem** | `webfold::fetch` + `memoryfold` episodes + `kleis` AOF | Read + write + observe |

Every human surface has a **Ptyktos-native substrate** that the agent
uses the same way the user does — through the existing substrate's
`Source` / `WorkOrder` / `telos` / `conduit::event` wiring.

---

## 10 · The build plan (what ships this quarter + next)

The work is *wiring + policy + reconciliation + the personal-assistant
feed*, not new Rust primitives. Backend Rust is **drivial** because
biota + appfold + sangdb + hashtrinity + apeiron + bedrock all ship.

| Phase | Work | Effort | Owner |
|---|---|---|---|
| **0** | Merge in-flight PRs; ensure `margin` + `ptyktos-coding-agent` + `opsfold` main branches ship | ~1 day | caretaking |
| **1** | **Margin events to conduit**: publish every Margin state transition to `conduit::event` with a stable `event://margin/{workorder_id}/{state}` URI; the personal-assistant feed subscribes | ~5 days | margin + conduit |
| **2** | **Margin MCP server**: register the 9 Margin MCP tools (`status`, `pnl`, `runway`, `opportunities`, `explain`, `audit`, plus the loop commands) in `conduit::catalog_server`; napi exports in `ptyktos-natives`; TS extensions in `ptyktos-coding-agent/extensions/` | ~5 days | margin + conduit + ptyktos-coding-agent |
| **3** | **Telos policy gate on Margin**: every state transition requires `telos::Verdict::Allow`; the existing Cedar + GoRules ZEN config extends with the Margin-specific rules | ~5 days | margin + telos |
| **4** | **Continuous reconciliation (`reconcile --continuous`)**: Formance + Hyperswitch + Arc on every `WorkOrder`; halt on delta; the assurance thesis lands | ~10 days | margin + formance + hyperswitch |
| **5** | **Identity-scoped memory (`aim` + `wimse` in `memoryfold`)**: per-org memory + per-agent memory + cross-session recall; the "deeply personal nuances" substrate | ~7 days | memoryfold + aim + wimse + ptyktos-coding-agent |
| **6** | **Personal-assistant feed**: the Web push / SSE edge adapter over `conduit::event`; the chronologically-ordered, context-grouped, priority-ranked feed | ~5 days | opsfold + margin |
| **7** | **Multi-channel Phase 4 (Slack + email)**: the outbound-only edge adapters | ~5 days | opsfold |
| **8** | **Cezar-themed unified web UI** (`opsfold::ui::theme::margin` + the 5 product surfaces in one browser) | ~13 days | opsfold |
| **9** | **4 priority `ptyktos-evals` benchmarks** (AIRS-Bench + DeepResearch Bench + BrowseComp-Plus + EXP-Bench) as the second CI gate per Ptyktos repo | ~15 days | ptyktos-evals + ptyktos-coding-agent |
| **10** | **Phase-5 design doc** for the AU agent-payment rails (6-state machine + OpenBao + Screenpipe kill-switch + Airwallex Issuing + Mastercard Agent Pay partner access) | ~2 days | margin + telos |
| **11** | **Trust Portal** (per `SWOT-BLAND-PARALLEL.md` Play 1) — supply-chain attestations + Lean proofs + pinned-revision table + Margin assurance ledger + spend audit | ~3 days | web-agents-marketing + margin |
| **12** | **`ptyktos-governance-check` + `ptyktos-evals` second CI gate** for the margin repo | ~1 day | caretaking + margin |

Total Phase 0–12 effort: **~76 days**. Of this, **~62 days is
wiring/policy/integration**; **~14 days is the bench/trust-portal
overhead**. **Zero new Rust primitives** — every repo named ships
today.

---

## 11 · The positioning (what we say, to whom)

### To the founder (the user)

> **Margin is the assurance thesis on Ptyktos substrate.** The same
> shape Instinct opened — a personal assistant that uses your devices
> the way humans do, no new interfaces, deeply personal — but
> sovereign (self-hosted Rust), structurally governed (Lean-proven
> guardrails), and reconciled (every action attributable, every ledger
> entry verified). **Text or call Margin.** Margin acts; you audit.

### To the buyer (the founder of an AI-native company)

> **Margin is the autonomous CFO/COO that gives your AI-native
> company assurance.** At any instant, Margin can prove — by legal
> entity, by rail, by currency — what is owed, what is settled, and
> what is at risk. Every action passes through `telos` policy; every
> outcome reconciles against Formance + Hyperswitch + Circle Arc;
> every state transition is a `conduit::event` you can subscribe to.
> **The substrate is sovereign. The math is verified. The bill is
> clear.**

### To the privacy-and-security reviewer (the Instinct critique audience)

> **Ptyktos Margin is what Instinct should have been.** Self-hosted
> Rust (Tasmania sovereign), structural governance (Lean-proven), every
> action auditable (conduit::event log), every memory redaction-gated
> (pii-svc), every spend policy-checked (telos + Cedar + GoRules
> ZEN). **Your data stays on your hardware. Your agent's authority
> is bounded by your policy. Your audit trail is the substrate's
> event log, not a vendor trust portal.** Read the proofs yourself.

### To the developer (the coding agent)

> **MCP, napi, CLI, REST.** Every Margin action is a callable tool on
> every wire format. Subscribe to `event://margin/{workorder_id}/{state}`
> via MCP `subscriptions/listen` (per the 2026-07-28 spec); the event
> arrives, the agent decides what to do. **No new SDK.**

---

## 12 · The single line

**Margin + Intent + Telos are the Ptyktos personal-assistant stack:
sovereign Rust substrate, structural governance, continuous
reconciliation, events-first notifications, and the text-or-call
interface every founder already knows how to use. Built on what's
already shipped. Ships this quarter.**
