# Margin — the assurance thesis, the agent-callable surface, and the integrations

**The product thesis, restated (not invented):** Margin is the
autonomous P&L business operator for AI-native companies. Its job is
**assurance** — at any instant, on the cadence the founder cares about,
the founder can ask *"is my company solvent, governable, and moving
the right direction?"* and get a *verified, reconciled* answer. The
delight-instinct of a unicorn personal AI is the UX shape; the *margin
modelling* is the substance. Intent is Margin's research mode (helps
the founder investigate why a number moved, what changed, what to do).
Telos is the policy substrate that enforces every state transition.

**Three research inputs from the user (noted verbatim):**
- *AU agent-payment rails* (`there any things like stripe SPT in australia`): there is no
  self-serve Australian equivalent to Stripe SPT today. Mastercard Agent
  Pay exists via partners (IPSI / Maincode in the Australian trial);
  Visa Intelligent Commerce has a sandbox; Airwallex Issuing is the
  practical own-funded path. The real architectural answer is
  **Kasm + OpenBao + Screenpipe kill-switch + PII-redactor + a 6-state
  machine** (SHOPPING → AWAITING_APPROVAL → QUIESCING → PAYMENT →
  VERIFYING → RESUMED) with *capture off* during PAYMENT and the
  customer finishing checkout on their own device whenever possible.
  This is the *future autonomous-spend workflow*; it's Phase 5+, not
  this quarter.
- *MCP notifications*: yes — the MCP 2026-07-28 spec supports
  `subscriptions/listen` for server-pushed events to clients. But the
  *host* (Claude Code, Rakazo, any agent runtime) decides what to do.
  The principle: **events at the centre, MCP at the edge**. Margin's
  notification layer is events-first; every channel (MCP, Slack, email,
  webhooks) is an edge adapter.
- *Formance CE + Rust wallet + Meteroid + Hyperswitch*: the user has
  built the *software control plane of a small fintech* — ledger
  (Formance), wallet (Rust), billing (Meteroid), payment
  orchestration (Hyperswitch + Stripe). The decisive architecture test
  (per the user's notes): *can you reconcile, by legal entity + rail +
  currency, **daily**, customer liabilities + partner/payable
  liabilities + unsettled/disputed exposure vs. actual cash and
  processor receivables, halting spending when it breaks, replaying
  every event without double-credit?* That's the Margin operating
  standard. **The AprA classification boundary** (ADI / purchased-
  payment-facility / remittance) is the legal ceiling above the
  software, not a software concern.

**Repo role:** Margin is the **headline product**. Intent (the
research agent — see `ptyktos-coding-agent/RESEARCH-AGENT-TECHNIQUES.md`)
is the *research mode* that lives inside Margin. Telos is the *policy
substrate* that gates every Margin action. The unified ops/intent
surface (`ptyktos-coding-agent/OPERATIONS-SURFACE-SPEC.md`) is the
*delivery vehicle* — the human-facing front-end for Margin's
assurance loop, the place where the founder sees Margin's work
explained.

**Rule of evidence:** every feature named below traces to a specific
file path already on disk in `margin/` (the operating loop + Formance +
Hyperswitch + Meteroid integration) or to a specific input the user
named (the three research files). No roadmap items dressed as shipped.

---

## 1 · The assurance loop (Margin's job-to-be-done)

The operating loop already ships in `margin/README.md`:

```
DISCOVER → PACKAGE → MARKET → SCREEN (KYC) → SETTLE (ARC) → PROVISION → EXECUTE → VERIFY → ATTRIBUTE → RECONCILE → REINVEST
```

The **assurance thesis** is the *one extra column* the user wants on
every step: a *verified, reconciled, attributable* answer to *"what
is the financial truth right now?"* at every state transition.

For every `WorkOrder` Margin enacts (the operating loop is just one
specialisation of `ptyktos-coding-agent`'s `WorkOrder` ontology from
`ptyktos-coding-agent/OPERATIONS-SURFACE-SPEC.md` § 4), Margin emits:

- A **commercial intent** (what we're trying to do, in cash terms).
- A **policy gate verdict** (Cedar default-deny; GoRules ZEN
  commercial rules; the P&L constraint engine from
  `margin/services/planner/`).
- A **pre-execution state snapshot** (the relevant subset of the
  Formance ledger + Hyperswitch processor state + Circle Arc on-chain
  state).
- A **post-execution state snapshot** (same).
- An **attribution record** (`workfold::Attribution` — which contract,
  which event, which receipt).
- A **reconciliation delta** (if any) + an **automatic halt** if
  reconciliation fails.

The cadence: **on every `WorkOrder` transition, not at the end of
the month**. Daily close is a *specialisation* of this loop, not a
distinct one.

This is the **architectural test from the user's Formance notes**:

> Customer liabilities + partner/payable liabilities + unsettled or
> disputed exposure versus actual cash and processor receivables — by
> legal entity, rail, and currency.

…evaluated **continuously**, not at month-end. The test is the spec
for what "assurance" means at any instant.

---

## 2 · Margin's position in the Ptyktos stack

| Layer | Repo | What it does | Margin's relationship |
|---|---|---|---|
| **Operator product** | `margin/` (this repo) | Autonomous P&L business operator; operating loop; Cedar + GoRules ZEN + Formance + Hyperswitch + Meteroid + Circle Arc | **The headline product.** |
| **Research mode** | `ptyktos-coding-agent/intent/` (Rust-native RRSI agent harness) | The agent evolves itself; the research-mode AI for *"why did this number move?"* | Lives inside Margin as a sub-tool. |
| **Policy substrate** | `telos` (Cedar + ZEN JDM + OPA policy gate, 4 sub-crates) | Every state-machine transition runs through `telos` | Margin's `MarginService` gates every action through `telos` — `WorkOrder` cannot enter the next state without a `telos::Verdict::Allow`. |
| **Identity / authz** | `ferrousgate` (OIDC + SpiceDB ReBAC) | Caller authorisation | Margin's per-`WorkOrder` caller identity is a `ferrousgate` subject. |
| **Acquisition / RAG** | `webfold` + `superdocuments` | URL → clean Markdown + provenance + `DocumentGraph` | Margin's `DISCOVER` step uses `webfold::index crawl` to ingest competitor / lead / partner pages. |
| **Governance** | `corpusforge` + `pii-svc` + `sangsec` | scan / redact / agent-scanner | Every `WorkOrder`'s evidence attaches to a `corpusforge::scan` receipt; every `Margin::spend` path passes `sangsec::agent_scanner`. |
| **Workflow substrate** | `workfold` (WorkOrder / WorkItem / Change / tracker ontology) + `workflow-worker` (durable saga daemon) | The "every action is a typed artifact" substrate | **Margin is `workfold`'s most important client.** Every operating-loop step is a `WorkOrder`. |
| **Identity-scoped memory** | `memoryfold` + `kleis` + `sangdb` + `aim` + `wimse` | Cross-session, per-org agent memory | Margin's per-org `MarginService` retains a `memoryfold` episode per loop iteration. |
| **LLM plane** | `ai-gateway` | Single OTel / headroom / telos plane | Margin's planner calls the LLM via `ai-gateway` (Meta-6 wire from `META-IMPROVEMENT-CONDITIONS.md`). |
| **Notifications (events-first, MCP at edge)** | `conduit` (MCP federation + catalog + artifact + hcom event ledger) | Every state transition is a `conduit::event`; every channel (MCP, Slack, email, webhook) is an edge adapter | Margin publishes to `conduit`; every consumer subscribes via MCP `subscriptions/listen` or via the channel's native API. |
| **Bench / governance** | `ptyktos-governance-check` (webfold-bench PR #4) + `ptyktos-evals` | DoD gates; the second CI gate per repo | Margin ships these as its release gates (no override). |
| **Human front-ends** | `ptyktos-coding-agent` (TUI + MCP host) + `autonoma-gui` (Rakazo — desktop/web/mobile teammate surface) | The human's eyes on Margin's work | The user said "viod + zeron" — those aren't Ptyktos repo names; the actual Ptyktos GUIs are `ptyktos-coding-agent` (TUI) and `autonoma-gui` (Rakazo, the desktop/web/mobile teammate UI). The user is steering toward both being the human-facing surfaces for Margin. |
| **Tasmanian Cloud (commercial)** | `tasmanian-cloud/` | Sovereign hosting product (Proxmox + BinaryLane) | Margin's hosting substrate for customer deployments. |
| **Backend substrate** | `biota` (+ `appfold`) + `bedrock` + `sangdb` + `hashtrinity` + `apeiron` | The Rust stack Margin stands on | The user said **backend Rust is "drivial"** because biota + appfold + sangdb + hashtrinity + apeiron already carry it. The Margin work is wiring + policy + state machine + ontology, not new Rust. |

The 11 input repos that the unified-ops spec consolidates (kaneo,
operately, faved.to, open-mercato/cezar, alphaXiv/OpenResearch,
Research-Pilot, DeepScientist, Curie, Arbor, fabro) all become
**consumers** of Margin's assurance output — every project board,
every OKR dashboard, every bookmark library, every research-agent
dashboard surfaces Margin's verified, reconciled state rather than
computing its own.

---

## 3 · The 5 product surfaces (what Margin looks like)

Margin has five visible surfaces. Three ship today; two ship in the
next two quarters.

| Surface | What it shows | When it answers | Ships |
|---|---|---|---|
| **Margin CLI** (`margin` binary in `margin/run/`) | The operating-loop commands: `discover`, `package`, `market`, `screen`, `settle`, `provision`, `execute`, `verify`, `attribute`, `reconcile`, `reinvest`, plus `status`, `explain`, `pnl`, `runway` | The founder in their terminal | **Today** |
| **Margin Evidence Dashboard** (`apps/evidence-dashboard/`) | The reviewer-facing P&L/runway/actions/audit surface | The investor / board / external auditor | **Today** |
| **Margin Mattermost Bot** (`apps/mattermost-bot/`) | `/margin status`, `/margin explain`, `/margin opportunities`, `/margin audit` — the team's chat surface | The team in their chat | **Today** |
| **Margin MCP Server** (`margin` exposes `ptyktos.ops/margin.{status,pnl,runway,opportunities,explain,audit}` as MCP tools; wire per `ptyktos-coding-agent/OPERATIONS-SURFACE-SPEC.md` §4) | The agent's eyes on Margin's state — every coding agent that supports MCP `subscriptions/listen` (per the MCP 2026-07-28 spec) gets Margin's event stream | The agent (ptyktos-coding-agent, Rakazo/autonoma-gui, Claude Code, Codex, anything MCP-aware) | **Phase 2 of the unified-ops build** (this quarter) |
| **Margin Embedded Client** (the Cezar/Open-Mercato UI re-skinned into `opsfold::ui::theme::margin`) | A rich web UI that hosts the Margin dashboard + the founder's day-to-day operator surface (intent / opsfold / margin / workfold all in one browser) | The founder in their browser | **Phase 1 of the unified-ops build** (this quarter) |

The five surfaces share **one ontology** (`workfold`'s `WorkOrder` +
`Margin::WorkOrder` extension kinds `Discover / Package / Market /
Screen / Settle / Provision / Execute / Verify / Attribute /
Reconcile / Reinvest`), **one event log** (`conduit::event` per state
transition), **one policy plane** (`telos`), **one LLM plane**
(`ai-gateway`), **one notification layer** (`conduit` events-first +
MCP / Slack / email / webhook edge adapters).

---

## 4 · The notifications pattern (events at centre, MCP at edge)

The user's research confirmed: **MCP `subscriptions/listen` is the
right transport for AI-agent notifications**, but the *host* (Claude
Code, Rakazo, anything MCP-aware) decides what to do with the event.
So Margin's notification pattern follows the principle the user named:

```
Margin (state transition)
  → conduit::event (the one event log, durable)
       ├── web push / OS notification (Rakazo/autonoma-gui inbox)
       ├── Slack / Mattermost / email (human channels, Phase 4)
       ├── MCP subscriptions/listen (every MCP-aware agent host)
       └── WebSocket / SSE / webhook (custom edges)
```

**Every** Margin state transition publishes one event to `conduit`.
The event has a stable `event://margin/{workorder_id}/{state}` URI;
MCP clients can `subscriptions/listen` for that URI. Rakazo's
inbox, Slack, and email are *edge adapters* that translate the event
into the channel's native shape.

**What the agent does with an event** is the *agent's* problem — the
Margin side only guarantees durable delivery + replay. The agent host
that wants to wake the model on an event implements its own
*event-handler hook*; Ptyktos-coding-agent's existing `conduit::agent_skill`
wires the standard handlers (add to memory, post to inbox, surface
in the next model turn, resume a paused `WorkOrder`).

**This is the principle from the user's MCP research applied uniformly:**
events at the centre, MCP at the edge. Slack / Mattermost / email are
just more edges.

---

## 5 · The treasury substrate (the Formance + Hyperswitch + Meteroid + Rust-wallet stack)

The user has built the *software control plane of a fintech*:

| Component | Source | What it gives Margin | Where it lands in Margin |
|---|---|---|---|
| **Formance CE** (`formance.com/platform/ledger`) | Atomic double-entry ledger | Margin's source-of-truth ledger | `margin/services/ledger/` |
| **Hyperswitch** (`hyperswitch.io`) + Stripe | Payment routing + processing | Margin's payment initiation | `margin/services/payments/hyperswitch/` |
| **Meteroid** (`meteroid.com`) | Usage-based billing + subscriptions + invoices | Margin's commercial terms engine | `margin/services/billing/` |
| **Rust wallet** (the user's code) | The wallet behaviour around Formance | Margin's balance / hold / escrow / reserve logic | `margin/services/wallet/` |

**The architectural test** (from the user's Formance notes, restated):

> For any instant: customer liabilities + partner/payable liabilities +
> unsettled/disputed exposure **versus actual cash and processor
> receivables** — by legal entity, rail, and currency.

…evaluated **continuously** (per Margin's assurance loop, §1).

Margin ships this test as a `reconcile --continuous` mode: every
`WorkOrder`'s post-execution state snapshot is diffed against the
pre-execution snapshot; the diff is checked against Formance + the
processor + Arc; a non-zero delta halts the operating loop and emits a
`Margin::Halt::ReconciliationFailure` event.

**The AprA classification** (per the user's notes): Formance's
double-entry ledger is *not* a deposit-taking institution;
Hyperswitch's orchestration is *not* the underlying deposit-taker.
The line where Margin becomes a bank-shaped product is when customer
balances become transferable to third parties or to each other. Until
then, Margin is *commercial customer-credit + treasury + spending
automation* — APRA's purchased-payment-facility classification is
the legal question above the software, not a software concern. The
*reconciliation test* is what proves to the founder (and any future
regulator) that the software's claim of customer credit matches what
the processor actually settled.

---

## 6 · The AU agent-payment rails (the future autonomous-spend workflow)

This is **Phase 5+**, not this quarter. Margin's near-term spend path
is *the founder's instruction → Margin enacts within the budget Cedar
authorisation*; the *autonomous agent spends on its own* is gated by
the architecture test in §5.

When Margin's spend path needs to handle *customer-owned* cards or
*autonomous agent card credentials* (Phase 5+), the user's research
gives the architectural answer:

| Phase | What Margin needs | The answer from the user's research |
|---|---|---|
| **5.0 · Assisted checkout** | Agent shops; customer finishes payment in their own browser on the merchant's page | No vendor lock-in. Capture off in the agent's environment. Direct link from Margin to the merchant's checkout. |
| **5.1 · OpenBao / pii-redactor / Screenpipe kill-switch** | Hold API keys + session credentials; minimise non-payment data exposure; **kill all capture (Screenpipe, DOM, accessibility, screenshots, VNC)** during the PAYMENT state | OpenBao Transit + response wrapping for *secrets at rest + single-use short-TTL capabilities*; the PII-redactor is *defence in depth, not a payment rail*. The kill-switch is mandatory, not optional. |
| **5.2 · Airwallex Issuing** (or equivalent own-funded card programme) | API-issued, spend-controlled virtual cards for *Margin-funded purchases* (not customer-card delegation) | Airwallex Issuing is the practical Australian path for *own-funded* autonomous spend. The credit-card data still enters the checkout environment, so PCI scope applies; the spend controls (merchant category, amount, time, single-use) reduce the blast radius. |
| **5.3 · Mastercard Agent Pay / Visa Intelligent Commerce** | Customer-owned card delegation to a named seller | Real Australian transactions have happened via IPSI / Maincode, but not as a public self-serve product. Phase 5.3 is *seek partner access* — not a build milestone. |

**The 6-state machine** that the user's research names becomes Margin's
spend state machine in Phase 5:

| State | Exclusive controller | Permitted observation | Exit |
|---|---|---|---|
| `SHOPPING` | Margin agent | Allowlisted, locally redacted page observations | Basket ready |
| `AWAITING_APPROVAL` | Margin coordinator | Frozen item/price/merchant summary | Customer approves the exact scope |
| `QUIESCING` | Margin coordinator | None | Capture + agent lease revoked; verified off |
| `PAYMENT` | Customer (or restricted payment worker) | None | Merchant reports success/failure/challenge |
| `VERIFYING` | Receipt verifier | Sanitised confirmation only | Order ID + amount + merchant reconciled |
| `RESUMED` | Margin (fresh safe session) | New context only | Fulfilment work continues |

**The rule that gates the state machine is the same Cedar + GoRules
ZEN + P&L constraint pipeline that already gates every Margin
action** — `telos` evaluates every transition. Phase 5 work is the
state-machine implementation in `margin/services/payments/state_machine.rs`,
not new Rust primitives.

---

## 7 · The 5–8 things to ship this quarter (mapped to Margin's existing surface)

The user's framing was "backend Rust is drivial" — so the work is
*wiring + policy + state machine + integration*, not new substrate.

| # | Action | Where it lands | Effort |
|---|---|---|---|
| **1** | Publish every Margin state transition to `conduit::event` with a stable `event://margin/{workorder_id}/{state}` URI | `margin/services/events/` + `crates/ptyktos-natives/src/margin.rs` new napi exports | ~5 days |
| **2** | Register the 9 Margin MCP tools (status, pnl, runway, opportunities, explain, audit, etc.) in `conduit::catalog_server` | `margin/services/mcp/` + `crates/ptyktos-natives/src/margin.rs` napi exports | ~5 days |
| **3** | Wire `telos` into the operating-loop transitions (every state change requires a `telos::Verdict::Allow`; the existing `MarginService` calls into the policy gate) | `margin/services/telos_gate.rs` + the existing Cedar/GoRules config | ~5 days |
| **4** | Ship the reconciliation-on-every-`WorkOrder` mode (`reconcile --continuous` against Formance + Hyperswitch + Arc; non-zero delta halts the loop) | `margin/services/reconcile/` + the `services/ledger/` extension | ~10 days |
| **5** | Build the unified-ops UI shell (Cezar theme + `opsfold::ui::theme::margin` + the five Margin surfaces in one browser) | `opsfold` UI repo | ~13 days (Phase 1 of the unified-ops build) |
| **6** | Add the four new `ptyktos-evals` benchmarks (AIRS-Bench + DeepResearch Bench + BrowseComp-Plus + EXP-Bench) to the second CI gate | `ptyktos-evals/` adapters + `ptyktos-coding-agent/CI gate | ~15 days (the priority benchmarks from `RESEARCH-AGENT-TECHNIQUES.md`) |
| **7** | Wire the AU agent-payment rails research into a Phase-5 design doc (the 6-state machine + Kasm + OpenBao + Screenpipe kill-switch + Airwallex Issuing + Mastercard Agent Pay partner access) | `margin/docs/AU-PAYMENT-RAILS.md` | ~2 days |
| **8** | Ship the `ptyktos-governance-check` + `ptyktos-evals` second gate to `margin`'s CI | `margin/.github/workflows/` | ~1 day |

Total Phase 0–3 effort: **~56 days**. The non-Margin work is the
unified-ops UI shell and the eval-bench adapters (which the
`ptyktos-evals` repo owns). The Margin work is the wiring + policy +
reconciliation + event/MCP surface — *not* new Rust primitives.

---

## 8 · The product-narrative framing (for the founder + the board)

The story Margin tells, in the one paragraph that the founder reads:

> **Margin is the autonomous CFO/COO that gives an AI-native company
> assurance.** At any instant, Margin can prove — by legal entity, by
> rail, by currency — what is owed, what is settled, and what is at
> risk. Every action it takes passes through `telos` policy, every
> outcome is reconciled against Formance + Hyperswitch + Circle Arc,
> and every state transition is a `conduit::event` that any agent or
> human can subscribe to via MCP / Slack / email / webhook. The
> substrate is sovereign — biota, sangdb, hashtrinity, apeiron,
> bedrock — and the operating loop is: DISCOVER → PACKAGE → MARKET
> → SCREEN → SETTLE → PROVISION → EXECUTE → VERIFY → ATTRIBUTE →
> RECONCILE → REINVEST.

The product positioning is **assurance** (not productivity, not
autonomy-in-the-abstract). The headline claim — *verified, reconciled,
attributable, continuously* — is the one a CFO or board member can
defend at audit time.

The delight-instinct of a unicorn personal AI is the *delivery shape*
(conversational, agentic, embedded in the founder's chat); the
margin modelling is the *substance* (the ledger, the reconciliation
test, the policy gate). Both are first-class.

---

## 9 · What this document does not propose

- **No new Ptyktos substrate repos.** Every repo named (margin,
  intent, telos, ferrousgate, webfold, superdocuments, corpusforge,
  pii-svc, sangsec, workfold, workflow-worker, sangdb, hashtrinity,
  apeiron, biota, appfold, conduit, ai-gateway, service-twin,
  domain-ontologies, memoryfold, kleis, ptyktos-coding-agent,
  autonoma-gui, tasmanian-cloud) ships today.
- **No rewrite of any Ptyktos surface.** Margin's operating loop
  (`margin/README.md`), Formance + Hyperswitch + Meteroid integration
  (`margin/services/`), Cedar + GoRules ZEN policy config
  (`margin/policies/`), and the audit ledger (`margin/services/ledger/`)
  all stay.
- **No new vendor lock-in.** The substrate is sovereign Rust; the
  only closed-source dependencies are Circle Arc (on-chain settlement)
  + the user-named payment rails (Airwallex Issuing, Mastercard Agent
  Pay, Visa Intelligent Commerce) for Phase 5.
- **No Ptyktos-DoD change.** The Ptyktos DoD standard + `ptyktos-governance-check` + `ptyktos-evals` apply unchanged — they're the gates this doc's items 6 and 8 wire in.

---

## 10 · The single line

**Margin is the assurance thesis: a CFO-grade AI operator for an
AI-native company, on a sovereign Rust stack, behind a policy gate,
with every event durable and every state transition subscribable.**
The substrate is built. The work is wiring + policy + reconciliation
+ the agent-callable surface — and that ships this quarter.
