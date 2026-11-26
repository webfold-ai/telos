# Margin Capability Inventory

> Autonomous P&L agent for MSP economics. Built at `/home/hermes/projects/margin`.
> Read-only audit — no cargo, no code writes.
> Repo: Rust workspace (2026-09-15).
> Stack: Arc testnet (USDC) · Circle CLI · Cedar (default-deny) · GoRules ZEN JDM · rust_decimal

---

## How to read this document

Each capability is catalogued by:
- **Module/file** — exact source location
- **What it does** — 1–2 sentences
- **External calls** — upstream systems invoked
- **Input → output** — the data shape at the boundary

Capabilities are organized into **6 categories**:
1. [Money / Treasury](#1-money--treasury)
2. [Authorization / Policy](#2-authorization--policy)
3. [P&L / Planning](#3-pll--planning)
4. [Data Extraction / Diligence](#4-data-extraction--diligence)
5. [Interface / Delivery](#5-interface--delivery)
6. [Platform / Infrastructure](#6-platform--infrastructure)

---

## 1. Money / Treasury

### `services/arc-adapter` — Arc testnet USDC execution and settlement

**File:** `services/arc-adapter/src/lib.rs` (and `circle_cli.rs`)

**What it does:** Drives the Circle Agent Wallet via Circle CLI (`/home/hermes/.npm-global/bin/circle`), executes USDC transfers, verifies on-chain settlement, and converts Arc transaction results into ledger events. This is the **only service that signs or broadcasts transactions**.

**External calls:**
- Circle CLI (`circle wallets`, `circle transfer`, `circle transaction`)
- Arc testnet RPC (chain client trait)
- Arc budget envelope contract (on-chain)

**Input → output:**
```rust
// ArcAdapter<C> — generic over chain client
ArcAdapter::new(wallet: Wallet, chain: C, chain_id: u64) -> Result<Self, ArcError>
ArcAdapter::send(proposal: &ActionProposal) -> Result<ArcTransaction, ArcError>
// ArcTransaction: { digest, from, to, amount, status }
// → verified_settlement: VerifiedReceipt → Ledger::Event
ArcAdapter::verify_settlement(tx: &ArcTransaction) -> Result<VerifiedReceipt, ArcError>
ArcAdapter::confirm_by_hash(hash: &str) -> bool  // poll/verify
```

**Key types:** `ArcTransaction`, `SettlementStatus`, `VerifiedReceipt`, `SolvencySnapshot`, `CircleTx`, `CircleCliClient`

---

### `crates/adapters/treasury.rs` — Treasury snapshot provider

**File:** `crates/adapters/src/treasury.rs`

**What it does:** Reads the event-sourced ledger and produces a `TreasurySnapshot` consumed by `AgentContext` (the policy engine's input). Maintains the bootstrap/earned budget separation.

**External calls:** None (reads from in-memory `Arc<Ledger>`)

**Input → output:**
```rust
// TreasurySnapshotProvider::new(ledger: Arc<Ledger>)
TreasurySnapshotProvider::snapshot() -> TreasurySnapshot

// TreasurySnapshot fields:
{
  tenant_id: String,
  earned_budget_available: Dec,     // Σ realized revenue − Σ realized expenses
  bootstrap_budget_remaining: Dec,  // capital.injected − bootstrap payments sent
  protected_reserve: Dec,           // fixed 10.000000000000000000 USDC
  solvent: bool,
  total_debits: Dec,
  total_credits: Dec
}
```

---

### `services/ledger` — Event-sourced double-entry ledger

**File:** `services/ledger/src/lib.rs`, `ledger.rs`, `event.rs`, `accounts.rs`, `decimal.rs`

**What it does:** Append-only event log with double-entry bookkeeping. Enforces 7 invariants at append time: decimal-only arithmetic, class separation (realized/committed/forecast/capital), append-only corrections as compensating entries, Arc tx references on settled payments, balanced trial balance, bootstrap/earned separation, evidence references.

**External calls:** None (local persistence via Postgres/DuckDB — interface only)

**Input → output:**
```rust
Ledger::new(tenant_id: Uuid) -> Ledger
Ledger::append(event: Event) -> Result<(), LedgerError>   // 7-invariant gate
Ledger::compensate(original_id: Uuid, reason: &str) -> Result<Uuid, LedgerError>
Ledger::trial_balance_by_currency() -> HashMap<Currency, (Dec, Dec)>
Ledger::snapshot() -> Snapshot
Journal::journal_head() -> [u8; 32]   // merkle root for Arc anchor

// Event shape:
{
  event_id: Uuid,
  tenant_id: Uuid,
  occurred_at: timestamp,
  recorded_at: timestamp,
  event_type: EventType,        // e.g. "payment.settled", "revenue.collected"
  amount: Dec,                  // decimal-string only
  currency: Currency,            // USDC
  accounting_class: AccountingClass,  // revenue | expense | asset | liability | capital
  realization: Realization,     // realized | committed | forecast | capital
  source: { system: "arc", reference: "tx-hash" },
  evidence_ids: Vec<Uuid>,
  confidence: f64,
  idempotency_key: String
}
```

**Chart of accounts** (key entries at `accounts.rs`):
- `bootstrap_budget`, `earned_budget`, `protected_reserve` — capital class
- `revenue`, `cost_of_goods_sold`, `operating_expense` — income statement
- `cash`, `accounts_receivable`, `accounts_payable` — balance sheet
- `uncommitted_pipeline` — forecast-only, never posted as realized

---

### `crates/adapters/payment.rs` — x402 payment adapter

**File:** `crates/adapters/src/payment.rs`

**What it does:** `PaymentAdapter` trait + `CircleTestnet` mock. Handles x402 payment requests, payment auth tokens, and results for the capability gateway. Used by `arc-adapter` to frame x402 purchases.

**External calls:** Circle CLI (mock in test, real in prod)

**Input → output:**
```rust
trait PaymentAdapter {
    fn pay(&self, auth: PaymentAuth, amount: Dec) -> Result<PaymentResult, PaymentError>;
    fn refund(&self, original: &PaymentResult) -> Result<PaymentResult, PaymentError>;
}
struct CircleTestnet { /* mock */ }
struct PaymentAuth { /* bearer token, idempotency */ }
struct PaymentResult { /* tx_ref, status */ }
```

---

## 2. Authorization / Policy

### `services/policy` — Cedar × ZEN × P&L three-layer authorization engine

**File:** `services/policy/src/engine.rs` (primary), `proposal.rs`, `types.rs`

**What it does:** The **central decision authority**. Runs three sequential layers: (1) Cedar policy evaluation (default-deny, identity/capability), (2) GoRules ZEN JDM spend-band lookup, (3) P&L constraint gate (solvency, max loss, attribution, stop conditions). First deny wins.

**External calls:**
- Cedar WASM (`cedar_policy::PolicySet::from_str`, `evaluate`)
- `rules/jdm/commercial-rules.json` (GoRules ZEN JSON)

**Input → output:**
```rust
// Entry point:
PolicyEngine::authorize(agent: &AgentContext, prop: &ActionProposal) -> Decision

// ActionProposal (from planner):
{
  capability: Capability,
  purpose: String,
  estimated_cost_worst_case: Dec,
  lower_bound_profit: Dec,
  maximum_loss: Dec,
  protected_reserve: Dec,
  worst_case_cash_after: Dec,
  attribution_method: String,  // "holdout" | "ab_test" | "before_after" | ...
  has_stop_conditions: bool,
  has_rollback: bool,
  counterparty_screened: bool,
  evidence_ids: Vec<String>
}

// Decision output:
{
  allowed: bool,
  layer: Option<DecisionLayer>,  // Cedar | Zen | PnlGate | Integrity
  reason: String,
  policy_versions: HashMap<String, String>  // cedar + zen content hashes
}

// DecisionLayer enum:
DecisionLayer::Cedar    // identity/capability
DecisionLayer::Zen      // spend bands
DecisionLayer::PnlGate // solvency/loss/attribution
DecisionLayer::Integrity  // evidence/claims integrity
```

**P&L gate** (`engine.rs` lines 150–170 approx): exact `rust_decimal::Dec` comparisons for `lower_bound_profit > 0`, `worst_case_cash >= protected_reserve`, `estimated_cost <= available_budget`, `maximum_loss <= action_loss_limit`.

**Spend bands** from JDM:
| purpose | daily_cap | per_action_cap |
|---------|-----------|----------------|
| research | 2.00 USDC | 0.50 USDC |
| marketing | 5.00 USDC | 2.00 USDC |
| tooling | 10.00 USDC | 5.00 USDC |
| settlement | 50.00 USDC | 50.00 USDC |

---

### `policies/cedar/margin.cedar` — Cedar policy document

**File:** `policies/cedar/margin.cedar`

**What it does:** Declarative authorization policy in Cedar 4.x. Three sections:

1. **Capability invocation** — requires `attribution_method ∈ valid_set`, `has_stop_conditions == true`, `has_rollback == true`
2. **Hard forbids** — unscreened counterparties, missing stop/rollback, self-authority-widening (`policy.edit`, `cedar.edit`, `contract.upgrade_without_timelock`)
3. **Publish gate** (diligence layer 5) — requires `all_evidence_verified == true` and `discloses_overrides == true`

**External calls:** None (static policy file, parsed at `PolicyEngine` startup)

**Input → output:** Policy is compiled into `cedar_policy::PolicySet` at `PolicyEngine::from_sources`. Entities constructed at eval time:
- `Margin::Agent::"agent-{tenant_id}"`
- `Margin::Capability::"{capability_name}"`
- `Action::"invoke"` or `Action::"publish"`

---

### `rules/jdm/commercial-rules.json` — GoRules ZEN JDM ruleset

**File:** `rules/jdm/commercial-rules.json`

**What it does:** Mutable commercial decision tables in JSON format. Two tables:
- `currency_limits` — spend bands per purpose (research/marketing/tooling/settlement)
- `vendor_terms` — net-day and prepayment rules per vendor class

One programmatic decision: `approve_vendor_spend` requires `cost_within_daily_cap == true` AND `cedar_allowed == true` AND `lower_bound_profit_positive == true`.

**External calls:** None (parsed at `PolicyEngine::from_sources`)

---

### `services/diligence/integrity.rs` — Claims integrity engine (Layer 5 publish gate)

**File:** `services/diligence/src/integrity.rs`

**What it does:** **Six-law publish gate** for outbound diligence material. Runs after Cedar/ZEN/P&L authorize. Enforces: (1) unknown field names refuse with edit-distance suggestion, (2) every claim's evidence byte-verifies against `SourceStore`, (3) superseded facts refuse unless explicitly pinned, (4) cross-field arithmetic identities exact on `Dec`, (5) asserted features must be `Enforced` (not just stored), (6) room must be Live + not expired.

**External calls:** `SourceStore` (evidence store), `SupersessionIndex`, `FeatureRegistry`

**Input → output:**
```rust
// PublishRequest:
{
  claims: Vec<Claim>,
  overrides: Vec<ManualOverride>,
  asserted_features: Vec<String>
}

// PublishVerdict:
PublishVerdict::Publish { disclosures: Vec<String> }
PublishVerdict::Refused { reason: String, suggestion: Option<String> }
```

---

## 3. P&L / Planning

### `services/planner` — Constructive submittability planner

**File:** `services/planner/src/lib.rs`

**What it does:** Takes a `SpendIntent` (raw goal) and produces an `ActionProposal` that is **constructively submittable** — all fields required by the policy engine are populated. Refuses to build proposals that would fail policy. **Cannot override policy layers.**

**External calls:** `PolicyEngine::spend_band()` for honest planning-time refusal

**Input → output:**
```rust
// SpendIntent (input):
pub struct SpendIntent {
    pub objective: String,
    pub capabilities: Vec<Capability>,
    pub estimated_cost: Dec,
    ...
}

// ActionProposal (output):
pub struct ActionProposal {
    pub capability: Capability,
    pub purpose: String,
    pub estimated_cost_worst_case: Dec,
    pub lower_bound_profit: Dec,
    pub maximum_loss: Dec,
    pub protected_reserve: Dec,
    pub worst_case_cash_after: Dec,
    pub attribution_method: String,
    pub has_stop_conditions: bool,
    pub has_rollback: bool,
    pub counterparty_screened: bool,
    pub evidence_ids: Vec<String>,
}

// Errors:
pub enum PlanError {
    InsufficientBudget,
    NoValidCapability,
    AttributionRequired,
    StopConditionsRequired,
    RollbackRequired,
    CounterpartyNotScreened,
    ...
}
```

---

### `services/solvent` — P&L constraint engine and job cycle management

**File:** `services/solvent/src/lib.rs`, `gate.rs`, `job.rs`, `cycle.rs`

**What it does:** Two sub-systems:

**3a. `gate.rs` — P&L constraint gate (layer 4b in the policy stack):**
```rust
pub fn margin_gate(budget_cents: i64, estimated_cogs_cents: i64) -> bool
pub enum SpendGuard { Allowed, Denied }
pub enum SpendGuardReason {
    BudgetExhausted,
    CogsExceedsBudget,
    ProtectedReserveBreached,
    ...
}
pub fn evaluate(guard: &SpendGuard, ...) -> SpendGuardReason
```

**3b. `job.rs` + `cycle.rs` — Job lifecycle and cycle management:**
```rust
pub enum JobStage {
    Discovered,
    Preflight,
    Accepted,    // budget locked
    Running,
    Verifying,
    Completed,
    Failed,
    Cancelled,
}

pub struct Job {
    pub id: Uuid,
    pub stage: JobStage,
    pub job_input: JobInput,
    pub actual_cogs: Option<i64>,
    pub margin_cents: Option<i64>,
}

pub struct CycleOutcome {
    pub receipts: Vec<DecisionReceipt>,
    pub updated_jobs: Vec<Job>,
    pub ledger_snapshot: Snapshot,
}
```

---

### `crates/adapters/evidence.rs` — Evidence store trait

**File:** `crates/adapters/src/evidence.rs`

**What it does:** `EvidenceStore` trait + `MemoryEvidenceStore` implementation. Provides `store()`, `retrieve()`, and `verify()` over evidence records. Used by `diligence` for claim evidence verification.

**External calls:** None (in-memory in prod; interface is storage-backend agnostic)

---

### `packages/domain-packs` — MSP domain vocabulary

**File:** `packages/domain-packs/`

**What it does:** Canonical domain entity types for an MSP (IT managed services): clients, contracts, subscriptions, tickets, SLAs, vendors, invoices, line items. Provides the shared vocabulary used across ledger, diligence, and planning.

---

## 4. Data Extraction / Diligence

### `services/diligence/claims.rs` — Structured extraction claims

**File:** `services/diligence/src/claims.rs`

**What it does:** Per-field extraction registry with confidence scoring and **manual override tracking** (fundlens pattern). Unknown fields refuse with Damerau-Levenshtein edit-distance suggestions (typo failsafe). Every claim carries original evidence + reverse-chronological override log. **Overrides are disclosed, never silent.**

**External calls:** `SourceStore` for evidence byte-verification

**Input → output:**
```rust
pub struct Claim {
    pub field: String,
    pub value: ValueType,        // Decimal(Dec) | Vocab(String) | Text(String) | Date(String)
    pub confidence: Confidence,   // None | Low | Medium | High
    pub evidence: EvidenceRef,
    pub overrides: Vec<ManualOverride>,  // reverse-chronological
}

pub struct ManualOverride {
    pub field: String,
    pub original_value: String,
    pub override_value: String,
    pub overridden_by: String,
    pub reason: String,
    // disclosure_line(): "OVERRIDE field: original -> override by override_by (reason)"
}

Confidence::publishable() -> bool  // High | Medium only

FieldRegistry // typo failsafe via Damerau-Levenshtein distance
```

---

### `services/diligence/features.rs` — Feature enforcement registry

**File:** `services/diligence/src/features.rs`

**What it does:** Tracks product feature enforcement status. Enforces the **watermark rule**: a flag that is `StoredOnly` (exists in DB but not enforced at serve time) may **never** be claimed to users. Only `Enforced` features are claimable.

**External calls:** None

**Key types:**
```rust
pub enum EnforcementStatus {
    Enforced,     // safe to claim
    StoredOnly,   // exists but NOT enforced — never claim this
    NotReal,      // does not exist
}

FeatureRegistry::seed_margin() // pre-seeded with Margin's known features:
// evidence_stamp: Enforced
// room_watermark: StoredOnly (not enforced at serve)
// room_allow_download: StoredOnly
// nda_gate: Enforced
// room_expiry: Enforced
// viewer_analytics_identity: Enforced
```

---

### `services/diligence/room.rs` — Data room model

**File:** `services/diligence/src/room.rs`

**What it does:** Data room with fail-closed variant resolution. Rooms have `AccessMode` (Public/Email/Passcode/Allowlist), `RoomState` (Live/Locked/Archived), NDA text, expiry timestamp. Unknown viewer → zero documents, **never a fallback room**. **TIMESTAMP LAW**: all times are ISO-8601 `YYYY-MM-DDTHH:MM:SSZ` strings compared lexicographically (no chrono dependency).

**External calls:** None (pure in-memory model)

**Key types:**
```rust
pub enum AccessMode { Public, Email, Passcode, Allowlist }
pub enum RoomState { Live, Locked, Archived }

Room::resolve_for(viewer_email, lookup_fn) -> Room  // fail-closed

pub struct ServeOutcome {
    pub slug: String,
    pub watermarked: bool,    // hardcoded false (StoredOnly feature)
    pub downloadable: bool,   // hardcoded false (StoredOnly feature)
}
```

---

## 5. Interface / Delivery

### `apps/control-plane` — The autonomous loop owner

**File:** `apps/control-plane/src/lib.rs`, `plane.rs`, `port.rs`, `receipt.rs`, `arc_executor.rs`

**What it does:** **The spine of the entire system.** Implements the full loop: `OBSERVE→RECONCILE→DIAGNOSE→GENERATE→RESEARCH→SIMULATE→SELECT→AUTHORIZE→EXECUTE→VERIFY→ATTRIBUTE→LEARN`. Owns `AgentContext`, `PolicyEngine`, `Executor` port, and the append-only receipt log. **Never authorizes or signs itself** — those are delegate-only.

**Key loop** (from `plane.rs`):
```
run_intent(intent: SpendIntent, cycle_id: &str, ledger: &mut Ledger) -> Outcome

1. GENERATE+SELECT: Planner::plan(intent) → ActionProposal
2. AUTHORIZE: PolicyEngine::authorize(agent, proposal) → Decision
3. EXECUTE: executor.execute(proposal) → ExecutionReport
4. VERIFY: executor.confirm(external_reference) — tool success ≠ verification
5. POST: ledger.append(event) → DecisionReceipt
6. RECEIPT: DecisionReceipt hash anchored (Merkle root → Arc)
```

**Invariant:** Same `action_id` never executes or posts twice (idempotency via `seen_actions: HashMap<Uuid, usize>`).

**Key types:**
```rust
pub enum Outcome {
    Executed { receipt: DecisionReceipt, report: ExecutionReport },
    Failed { receipt: DecisionReceipt, report: ExecutionReport },
    Refused { reason: String },  // no receipt (refused has no executed state)
}

pub struct ExecutionReport {
    pub external_reference: Option<String>,  // Arc tx hash
    pub tool_output: serde_json::Value,
    pub executed_at: String,  // ISO-8601
}
```

---

### `services/mattermost-bot` — Mattermost HTTP bot interface

**File:** `services/mattermost-bot/src/lib.rs`, `propose.rs`, `events.rs`, `health.rs`

**What it does:** Axum HTTP server exposing three REST endpoints behind `MM_WEBHOOK_SECRET` bearer auth:

| Method | Path | Description |
|--------|------|-------------|
| `GET` | `/health` | Liveness probe |
| `POST` | `/propose` | Accepts `SpendIntent` → returns `Decision` |
| `POST` | `/events` | Appends `Event` to the ledger |

**External calls:** `Ledger::append()`, `Planner::plan()`, `PolicyEngine::authorize()`

**Input → output:**
```rust
// POST /propose → Decision
pub struct ProposeRequest { pub intent: SpendIntent }

// POST /events → Snapshot
pub struct EventsRequest { pub event: Event }
pub struct EventsResponse { pub snapshot: Snapshot }
```

Auth: `Authorization: Bearer <MM_WEBHOOK_SECRET>` via timing-safe constant-time comparison.

---

### `apps/evidence-dashboard` — Reviewer-facing P&L dashboard

**File:** `apps/evidence-dashboard/` (in Cargo workspace)

**What it does:** Serves the reviewer-facing dashboard: executive P&L, cash runway, opportunity portfolio, active actions, Circle/Arc transaction explorer, decision receipt replay, policy denials, attribution results, Langfuse cost metrics.

**External calls:** `Ledger`, `PolicyEngine`, Arc/ Circle (read-only), PostHog (events)

---

## 6. Platform / Infrastructure

### `packages/schemas` — Canonical data model

**File:** `packages/schemas/`

**What it does:** JSON Schema definitions for all boundary types: `Event`, `ActionProposal`, `DecisionReceipt`, `SpendIntent`, `AgentContext`, `Capability`, `Opportunity`, `AttributionResult`. **Single source of truth** for wire formats across all services.

---

### `packages/contracts` — JSON Schema capability contracts

**File:** `packages/contracts/`

**What it does:** Versioned JSON Schema contracts for every service boundary. Implements the capability contract pattern:
```text
capability.describe() → schema, price model, side effects, permissions
capability.quote(input) → expected cost and expiry
capability.preflight(input) → deterministic checks
capability.execute(input, authorization_token, idempotency_key) → result
capability.verify(result) → external evidence
capability.compensate(result) → rollback where possible
```

---

### `packages/evals` — Offline and online evaluation suites

**File:** `packages/evals/`

**What it does:** Deterministic evaluation datasets and runners:
- Offline: reconciliation, forecasting, opportunity generation, policy adherence, prompt injection, duplicate invoices, misleading tool output, attribution
- Online: evidence grounding, economic consistency, policy compliance, completion, explanation fidelity

---

### `supervisor/` — Supervisor/root orchestrator

**File:** `supervisor/` (Rust workspace member)

**What it does:** Root-level orchestration of the Margin system. Coordinates service startup, configuration, and health monitoring across the workspace members.

---

### `tools/feedgen` — Feed/generation tool

**File:** `tools/feedgen/src/main.rs`, `lib.rs`

**What it does:** A generation tool (purpose TBD from context — likely content or data feed generation for the agent's marketing/SEO capabilities).

---

### `packages/adapters/` — Adapter trait definitions

**File:** `packages/adapters/` (distinct from `crates/adapters`)

**What it does:** Shared trait definitions for the adapter system. The `crates/adapters` implements these against the fold/bedrock stack.

---

## Loop Stage Capability Map

| Loop Stage | Primary Capability | Files |
|---|---|---|
| OBSERVE | Ingest ledger, invoices, analytics, CRM state, prior actions | `services/ledger`, `crates/adapters/evidence.rs` |
| RECONCILE | Canonical P&L, trial balance, data-quality report | `services/ledger` (snapshot, trial_balance) |
| DIAGNOSE | Revenue leakage, margin compression, idle cash detection | `services/planner`, `services/solvent/gate.rs` |
| GENERATE | Hypothesis generation with economics, stop/rollback plans | `services/planner` (SpendIntent → ActionProposal) |
| RESEARCH | Parallel evidence gathering (OpenResearch pattern) | Capability gateway adapters |
| SIMULATE | Preflight testing (MatrAIx persona pattern) | Capability gateway adapters |
| SELECT | Portfolio optimization under P&L constraints | `services/planner` |
| AUTHORIZE | Cedar → ZEN → P&L stack | `services/policy/engine.rs` |
| EXECUTE | Arc USDC transfer, x402 purchase, capability invocation | `services/arc-adapter`, `crates/adapters/payment.rs` |
| VERIFY | On-chain settlement confirmation, external state check | `services/arc-adapter::verify_settlement`, `arc_executor.confirm` |
| ATTRIBUTE | Holdout / A/B / matched-control / direct reconciliation | `services/attribution` (build) |
| LEARN | Decision receipt, temporal memory update, routine compilation | `apps/control-plane/receipt.rs`, `services/solvent/receipt.rs` |

---

## Capability Registrations

### Cedar entity types (from `margin.cedar` + engine construction)
- `Margin::Agent::"agent-{tenant_id}"` — agent identity per tenant
- `Margin::Capability::"{name}"` — named capability (e.g. `circle.x402.pay`, `circle.wallet.transfer`, `policy.edit`, `cedar.edit`, `diligence.publish`)
- `Action::"invoke"` — capability invocation
- `Action::"publish"` — diligence publish action

### AgentContext fields (policy engine input)
```rust
pub struct AgentContext {
    pub tenant_id: String,
    pub earned_budget_available: Dec,
    pub bootstrap_budget_remaining: Dec,
}
```

### Capability enum (from `services/policy/src/types.rs`)
```rust
pub enum Capability {
    CircleX402Pay,       // x402 payment via Circle
    CircleWalletTransfer, // USDC wallet transfer
    ReadOnly(String),    // named read-only capability
    CircleX402Pay(),     // from types.rs:18
    CircleWalletTransfer()  // from types.rs:26
}
```

---

## Integration Points

| Integration | Location | Nature |
|---|---|---|
| **Syndesi MCP** | Conceptual (MCP layer, do not modify) | Local Model Context Protocol — agent tool dispatch |
| **Circle CLI** | `services/arc-adapter/src/circle_cli.rs` | `circle wallets`, `circle transfer`, `circle transaction` |
| **Arc testnet** | `services/arc-adapter` | Budget envelope contract, USDC transfers, receipt anchors |
| **fold/memoryfold** | `services/memory-adapter` | Temporal episodic entity/temporal retrieval |
| **fold/webfold+transcode** | Capability adapter | Invoice/contract/filing ingestion, hostile HTML |
| **fold/autofold** | Capability adapter | Workflow compilation (RightNow AI-style) |
| **Mattermost** | `services/mattermost-bot` | HTTP webhook bot, REST interface |
| **Evidence dashboard** | `apps/evidence-dashboard` | SQL/Markdown P&L reporting |
| **PostHog** | Capability adapter (future) | Product events, experiments, kill switches |
| **Langfuse** | Capability adapter (future) | Tracing, eval |

---

## Appendix: Existing Research Docs (building on)

| File | Relevance |
|---|---|
| `docs/research/legal-agent-landscape.md` | Legal AI landscape, Mike OSS reverse-engineering |
| `docs/research/legal-procedural-rules-proposal.md` | Legal procedural workflows, Cedar+JDM sketches |
| `docs/research/zero-finance-evaluation.md` | 0 Finance TS evaluation, Rust remake recommendations |
| `docs/ARCHITECTURE.md` | As-built layer status |
| `docs/tameion-build-brief.md` | Full product brief, loop stages, economic rules |
| `docs/architecture/circle-wallets.md` | Circle/Arc integration design |
| `docs/architecture/verification-benchmarking.md` | Verification benchmarks |

---

## Appendix: Hard Rules Summary (from code)

1. **Decimal only** — `rust_decimal::Dec` everywhere; decimal strings at every boundary
2. **Class separation** — realized ≠ committed ≠ forecast ≠ capital; forecasts never post as realized
3. **Bootstrap ≠ earned** — separate accounts; earned only from realized profit
4. **Default deny** — Cedar denies unless permit matches; forbids override permits
5. **Policy hierarchy** — planner **never** overrides Cedar/ZEN/P&L layers
6. **Tool success ≠ verification** — external reference must be independently confirmed
7. **Idempotency** — same `action_id` replays receipt, never re-executes
8. **No silent overrides** — manual overrides always disclosed at publish (fundlens law)
9. **Fail closed on unknown** — unknown field names, room viewers → zero/deny with suggestion
10. **Protected reserve** — 10 USDC floor; `worst_case_cash >= protected_reserve` always enforced
11. **Attribution mandatory** — every paid action needs an attribution method
12. **Stop + rollback required** — every paid action needs stop conditions and a rollback plan
13. **Counterparty screened** — unscreened counterparties are a hard forbid
