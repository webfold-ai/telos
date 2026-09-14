# Circle wallets, Arc budget contract, x402 — the settlement layer

> **Status:** architecture spec (as-planned). Implementing service: `services/arc-adapter`.
> Money rules: `docs/ARCHITECTURE.md#canonical-money-rules` — decimal strings, never floats.
> Bootstrap: 50 USDC (Arc/Circle testnet) · protected reserve 10 USDC · testnet keys only, live keys refused.
> Sources cited per section were fetched and read on 2026-09-14 (Mintlify `.md` endpoints + npm registry).

## 1. Why this layer exists

Margin's objective function is realized, attributable operating profit. Every economic claim the
agent makes must bottom out in a verifiable on-chain movement of USDC on **Arc**, or it does not
count. The settlement layer is therefore not a payment bolt-on; it is the ground truth the whole
control hierarchy stands on:

- The **ledger** (`services/ledger`) refuses `payment.settled` / `payment.sent` events without an
  Arc transaction reference (invariant 4, `services/ledger/src/event.rs` →
  `EventType::requires_arc_reference`). This doc defines where that reference comes from.
- The **control hierarchy** (docs/ARCHITECTURE.md) puts the on-chain contract at layer 1, above
  Cedar and the planner. This doc defines that contract.
- The **RESEARCH stage** pays for data/API access per fetch (x402). Those are paid actions: they
  carry a spend band, produce receipts, and must attribute cost to the action that caused them.

Scope of this layer: wallet topology, custody, the budget envelope contract on Arc, x402
micropayments, and the failure/reconciliation contract with the ledger. It does not cover Cedar
policy content (`policies/cedar/margin.cedar`) or P&L constraint logic.

## 2. Circle Agent Wallets — what we build on

Circle's agent stack gives us wallets an agent can operate **without ever holding a raw private
key**, inside server-defined spending controls.

Facts (verified 2026-09-14):

- **Agent Wallets** are built on Circle user-controlled wallets with **2-of-2 MPC key management**
  — key shares are never exposed to the agent, Circle cannot unilaterally move funds, and the
  human operator retains custody. The agent operates the wallet through the **Circle CLI**
  (`@circle-fin/cli`, v1.0.0 on npm) rather than integration code.
  <https://developers.circle.com/agent-stack/agent-wallets>
- **Spending policies** are first-class: per-transaction / daily / weekly / monthly transfer
  limits (`circle wallet limit set`), `recipient-allowlist` / `recipient-blocklist` for USDC
  destinations, and `contract-allowlist` / `contract-blocklist` for contract interactions.
  <https://developers.circle.com/agent-stack/agent-wallets/wallet-operations/custom-policies>
- All transfers are **sanctions-screened** before on-chain submission (same source).
- **Developer-controlled wallets** (server-side custody, key generation/signing via Circle API
  with an entity secret) exist for the opposite split: the operator's process is the only client,
  no end-user in the loop. <https://developers.circle.com/wallets/dev-controlled>
- **Modular wallets** (smart-contract accounts, ERC-4337, passkeys, gasless via paymaster) are the
  third model. <https://developers.circle.com/wallets/modular>

### 2.1 What "session keys" mean in Margin

The classic session-key pattern (a scoped, expiring key the agent holds for a bounded task) does
**not** appear in the Agent Wallet path — by design. MPC custody means there is no raw key to hand
out. Margin gets the same control from three composable mechanisms instead:

| Session-key property | Margin equivalent |
|---|---|
| Time-bounded | Policy limits are time-bound (daily/cycle); budget-contract releases carry a cycle id and expire with the authorization cycle |
| Amount-bounded | Per-transaction wallet limit + on-chain cycle allocation (§5) |
| Scope-bounded (what it may call) | `contract-allowlist` pinned to USDC + budget contract + Gateway wallet; Cedar capability check (`circle.x402.pay` et al.) |

If a future phase needs true session keys (e.g. sub-agents signing locally), the migration path is
modular wallets with a session-key module — noted as an option, not the plan of record.

### 2.2 Position: which wallet types we use

- **Treasury** — developer-controlled wallet, driven only by the policy engine through
  `services/arc-adapter`. Holds the bootstrap capital and the protected reserve.
- **Operating wallet** — Circle Agent Wallet (user-controlled MPC) with CLI/API spending policies,
  receives bounded allocations from the treasury via the budget contract.
- **Gateway balance** — a carve-out of the operating allocation deposited into the Arc Gateway
  Wallet contract for gasless x402 nanopayments (§4, §7).

Custody detail in §6; topology and flows in §5.

## 3. Arc — USDC-native gas and the budget envelope contract

Arc is an open Layer-1 purpose-built for programmable money, with USDC as the **native gas token**
and **sub-second deterministic finality** (BFT consensus; a transaction is unconfirmed or final —
no reorgs). <https://docs.arc.io/arc/concepts/deterministic-finality>

Arc facts that shape the design (all from docs.arc.io, fetched 2026-09-14):

- **USDC is native gas** — no ETH anywhere in the stack; fees are predictable and dollar-sized.
  <https://docs.arc.io/arc/concepts/stable-fee-design>
- **Deterministic finality, <1 s** — no confirmation-count thresholds, no reorg handling. This
  collapses the classic "how many confirmations before I book revenue?" question: a receipt seen
  in a finalized block *is* the settlement event (§8 still handles failed/missing txs).
- **Arc is testnet-only today**; testnet USDC comes from the Circle Faucet
  (<https://faucet.circle.com>). This aligns with the hackathon's testnet-settlement rule and with
  Margin's own "testnet keys only, live keys refused" invariant.
- **Decimal trap:** on Arc the native USDC gas asset uses **18 decimals**, while the USDC ERC-20
  interface at `0x3600000000000000000000000000000000000000` (Arc Testnet) uses **6 decimals** —
  and the docs explicitly warn against mixing them. Margin's `Dec` type is decimal-string,
  scale-18 canonical (`services/ledger/src/decimal.rs`); the arc-adapter converts at the RPC
  boundary once, in one place, and logs both representations on every conversion.
  <https://docs.arc.io/arc/references/contract-addresses> ·
  <https://docs.arc.io/arc/references/evm-differences>
- **Gateway contracts on Arc Testnet:** `GatewayWallet 0x0077777d7EBA4688BDeF3E311b846F25870A19B9`,
  domain 26 (same source).

### 3.1 The budget envelope contract (`contracts/arc`)

Layer 1 of the control hierarchy is an on-chain spend ceiling that no off-chain component — not
Cedar, not the planner, not a compromised control-plane — can talk its way past. It is the
on-chain twin of the ledger's bootstrap/earned budget split.

Interface sketch (Solidity pseudocode; final source lands in `contracts/arc/`):

```solidity
contract BudgetEnvelope {
    // Set once by the operator (treasury guardian). Testnet addresses only.
    address public immutable treasury;      // dev-controlled wallet
    address public immutable operating;     // agent operating wallet
    address public immutable usdc;          // Arc USDC (ERC-20 interface, 6 dp)

    uint256 public constant PROTECTED_RESERVE = 10e6;  // 10 USDC, 6 dp — floor, never spent
    uint96  public maxExposure;             // total cap across cycles (40 USDC at bootstrap)
    uint32  public cycleLength;             // authorization-cycle length in seconds
    uint64  public currentCycle;

    mapping(uint64 => uint256) public cycleCeiling;    // allocation released this cycle
    mapping(uint64 => uint256) public cycleSpent;      // cumulative spent this cycle
    address public pauseGuardian;          // human emergency stop
    bool    public paused;

    // Treasury releases an allocation for a cycle, after Cedar+ZEN+P&L all passed off-chain.
    function release(uint64 cycle, uint256 amount, bytes32 cedarDecisionId) external onlyTreasury;

    // Operating wallet spends: per-transfer ceiling, reserve intact, envelope not exceeded.
    function spend(address to, uint256 amount, bytes32 actionId) external onlyOperating notPaused;

    // Reconciliation write-back (§8): book an x402 batch settlement that already happened.
    function settleBatch(bytes32 gatewayTxHash, uint256 amount) external onlyTreasury;

    function pause() external onlyPauseGuardian;
}
```

Rules the contract enforces (and nothing above it may weaken):

1. `treasury balance − released-but-unspent ≤ PROTECTED_RESERVE` is impossible to violate: releases
   over `maxExposure` revert; the envelope is funded with 50 − 10 = 40 USDC and the reserve stays
   in the treasury wallet, untouched by the contract.
2. `spend` reverts when `cycleSpent + amount > cycleCeiling[currentCycle]` — spend above allocation
   is refused **on-chain**, even if every off-chain gate was bypassed.
3. Recipient screening: `spend` only pays addresses that passed the wallet-level
   `recipient-allowlist`; the contract additionally refuses `to == treasury` (no exfiltration loop).
4. `paused` blocks all `spend` — the human emergency stop, layer 6, has an on-chain hook.
5. Every mutating call emits an event (`Released`, `Spent`, `BatchSettled`, `Paused`) carrying the
   Cedar decision id / action id; arc-adapter listens and turns events into ledger lines.

Why a contract *and* wallet policies: wallet limits are per-transaction/time and enforced by
Circle; the envelope adds cycle-scoped allocations tied to the authorization stack and keeps the
reserve structurally unreachable. Defense in depth — either alone is bypassable by a different
failure mode (policy misconfiguration vs. compromised control-plane).

## 4. x402 — per-fetch HTTP payments

x402 is the open standard for HTTP-native payments built on the `402 Payment Required` status
code: the server declares payment requirements (`PAYMENT-REQUIRED` header), the client retries with
a signed payment payload (`PAYMENT-SIGNATURE`), and the server returns the resource plus
confirmation (`PAYMENT-RESPONSE`). x402 itself is negotiation-only; payment method is pluggable.
<https://developers.circle.com/gateway/nanopayments/concepts/x402> · standard + SDKs:
<https://github.com/x402-foundation/x402> (originated as coinbase/x402)

Circle **Gateway Nanopayments** is the payment method Margin uses:

- The operating wallet deposits USDC once into the Gateway Wallet contract (one on-chain tx),
  creating a Gateway balance.
- Each fetch, the agent signs an **EIP-3009 `TransferWithAuthorization`** message against the
  `GatewayWalletBatched` domain — **off-chain, zero gas**.
- The seller/facilitator submits the authorization to Gateway; funds are locked and the seller's
  pending balance credited **immediately** (resource served without waiting for on-chain
  settlement); Gateway later **batch-settles** thousands of authorizations in a single on-chain
  transaction, making sub-cent (down to $0.000001) payments economical.
  <https://developers.circle.com/gateway/nanopayments/concepts/batched-settlement>

Batching has a ledger consequence (§8): individual fetches produce signed authorizations, but the
on-chain tx reference arrives only at batch settlement — so Margin books nanopayments as
`fee.paid` (committed) at fetch time with the authorization digest as `source.reference`, and
promotes/anchors them via `payment.settled` when the batch lands.

Packages: Circle-side batching helper `@circle-fin/x402-batching` (npm, v3.4.0 — "Gasless, batched
settlement for x402 payments via Circle Gateway"); protocol client `x402-fetch` (npm, v1.2.0);
agent-side surface is Circle CLI `circle pay` / Agent Marketplace discovery
(<https://developers.circle.com/agent-stack/agent-nanopayments>,
<https://developers.circle.com/agent-stack/agent-marketplace>).

## 5. Wallet architecture for Margin

```text
                    human operator (emergency stop, custody of record)
                          │ configures policies, holds no per-action role
                          ▼
   ┌────────────────────────────────────────────────────────────────┐
   │ TREASURY  (developer-controlled wallet, Circle MPC + entity    │
   │  secret)  50 USDC bootstrap  ·  10 USDC protected reserve      │
   │            never spends except release() into the envelope     │
   └───────────────┬────────────────────────────────────────────────┘
                   │ release(cycle, allocation, cedarDecisionId)   ← layer-1 tx
                   ▼
   ┌────────────────────────────────────────────────────────────────┐
   │ BUDGET ENVELOPE CONTRACT (Arc, §3.1)                           │
   │  cycleCeiling / cycleSpent / maxExposure / PROTECTED_RESERVE   │
   └───────────────┬────────────────────────────────────────────────┘
                   │ funds callable only by ↓ (onlyOperating)
                   ▼
   ┌────────────────────────────────────────────────────────────────┐
   │ OPERATING WALLET (Circle Agent Wallet, user-controlled 2-of-2  │
   │  MPC; spending policies: per-tx limit, recipient-allowlist,    │
   │  contract-allowlist = {USDC, BudgetEnvelope, GatewayWallet})   │
   │   ├─ on-chain spends  → BudgetEnvelope.spend() → tx hash       │
   │   └─ Gateway deposit  → x402 nanopayment balance (§4, §7)      │
   └───────────────┬────────────────────────────────────────────────┘
                   │ every result: tx hash / authorization digest
                   ▼
   ┌────────────────────────────────────────────────────────────────┐
   │ LEDGER (services/ledger) — payment.settled / payment.sent /    │
   │  fee.paid events; Arc tx ref mandatory on payment.* (inv. 4);  │
   │  decision receipt (hash anchored on Arc) per EXECUTE step      │
   └────────────────────────────────────────────────────────────────┘
```

### 5.1 Policy mapping — the authority stack for one paid action

The chain of custody from "planner picked an action" to "ledger line exists", with the refusing
layer named for each failure mode:

```text
ActionProposal (packages/schemas/action-proposal.schema.json; estimated_cost.base/worst_case
 as decimal strings, lower_bound_profit > 0)
   │
   1. On-chain envelope   cycleSpent + worst_case ≤ cycleCeiling? else REVERT
   │                       (checked pre-flight via arc-adapter read, enforced on spend)
   2. Cedar (default-deny) may this agent invoke capability `circle.x402.pay` /
   │                       `arc.transfer` on this resource? records decision id
   3. GoRules ZEN         commercial bands: price ceiling per fetch, vendor terms
   │
   4. P&L constraint eng. lower_confidence_bound(profit) > 0 · reserve intact ·
   │                       max loss bounded · attribution method chosen · stop
   │                       conditions + rollback plan present
   5. BUDGET CONTRACT     release(allocation) moves cycle funds inside the
   │                       envelope to the operating wallet's callable balance
   6. OPERATING WALLET    executes: spend() for transfers, or EIP-3009 signature
   │                       for x402 fetches — produces tx hash / auth digest
   7. LEDGER              payment.settled (Arc tx hash in source.reference) or
                           fee.paid (auth digest); receipt emitted; hash → Arc
```

Notes on the mapping:

- **Release granularity:** one `release()` per authorization cycle, sized
  `Σ worst_case_cost` of admissible actions + research band, capped by remaining envelope. Not
  per-action — per-action releases would burn gas and add tx surface without adding control (the
  per-action bound is Cedar + constraint engine + per-transaction wallet limit).
- **Denied at any layer → replan.** The planner never sees a bypass; layers 1 and 5 are on-chain
  and layers 2–4 are versioned in the decision receipt (`rule_versions`), so a denied action is
  auditable after the fact.
- **Ledger invariant 4 hookup:** `EconomicEvent.source = { system: "arc", reference: <tx hash> }`
  for `payment.settled` / `payment.sent` — exactly what `requires_arc_reference()` demands
  (`services/ledger/src/event.rs`). x402 fetches post as `fee.paid` (no Arc ref required by the
  invariant) until their batch settles (§8).

## 6. Key custody

- **The agent never holds raw keys.** Treasury is a developer-controlled wallet whose key
  operations go through the Circle Wallets API gated by the entity secret; the operating wallet is
  user-controlled 2-of-2 MPC where the second share sits with the human operator. No private key,
  mnemonic, or root key material ever enters Margin's process space, env, or memory dumps.
- **Policy-engine control:** only `services/policy` (via `services/arc-adapter` as the sole
  transport) may request a treasury signature, and only after a recorded Cedar decision id.
  The arc-adapter refuses signing requests that arrive without one (belt to the contract's braces).
- **Entity secret & API key** live in the operator's secret store, injected as env vars at deploy
  (§9). They are not commited, never logged, and rotated on any suspicion of exposure.
- **Testnet only:** `MARGIN_ARC_NETWORK=arc-testnet` is the default and, in the arc-adapter,
  the only accepted value — a mainnet/live key in `CIRCLE_API_KEY` is refused at startup
  (fail-closed), matching the hackathon rule and Arc's current testnet-only status.
- **Emergency stop:** `pauseGuardian` on the envelope (on-chain) + Circle wallet freeze
  (custodial) + supervisor kill (process). Three independent stops; none requires per-action
  human approval.

## 7. x402 in the RESEARCH stage

Research fetches are paid actions and flow through the same authority stack — they are not
"too small to govern". Per cycle:

1. **Band, not per-fetch approval:** the constraint engine grants a research spend band (decimal
   USDC, e.g. `0.50`/cycle) inside the cycle allocation; Cedar authorizes capability
   `circle.x402.pay` against that band. Individual fetches (typically $0.001–$0.01) execute
   within the band without further approvals — asking a human per fetch is exactly what Margin
   must not do.
2. **Per-fetch flow:** GET → `402 Payment Required` → arc-adapter checks price ≤ per-fetch ceiling
   (ZEN band) and band remaining → signs EIP-3009 authorization → retry → `200` + resource +
   `PAYMENT-RESPONSE` confirmation.
3. **Receipt + attribution:** every paid fetch emits a ledger `fee.paid` line with
   `source = { system: "arc", reference: <authorization digest> }`, linked to the hypothesis and
   action id that caused it (attribution: `direct_reconciliation` at fetch granularity). The
   signed authorization is evidence; it is stored with the decision receipt.
4. **Band exhaustion:** band spent → fetches degrade to free sources for the rest of the cycle;
   the planner sees the band as a constraint, not a suggestion.
5. **Seller discovery** via the Agent Marketplace / Discovery API
   (<https://developers.circle.com/agent-stack/agent-marketplace/discovery-api>) — recipients are
   screened against the recipient allowlist before the first paid fetch.

## 8. Failure & reconciliation

Arc's deterministic finality removes reorg risk by construction — "a confirmed transaction stays
confirmed, no retry or rollback logic needed"
(<https://docs.arc.io/arc/concepts/deterministic-finality>). The failure modes that remain, and
the ledger's answer to each (ledger is append-only; corrections are compensating entries, never
edits):

| # | Failure | Detection | Ledger response |
|---|---|---|---|
| 1 | **Tx submitted, not yet finalized** | arc-adapter polls; sub-second expectation | Nothing booked until receipt seen. `payment.sent` is posted with the tx hash only after the tx is in a finalized block. |
| 2 | **Tx failed / reverted on-chain** (envelope revert, gas, blocklist) | Receipt with status=failure | No economic event (no value moved). The attempt + revert reason go on the decision receipt; the action returns to the planner as denied-at-layer-1. |
| 3 | **Tx finalized but ledger write crashed** (partial settlement: chain moved, books didn't) | Reconciliation sweep: every chain tx in the window must have exactly one `payment.settled` line | Sweep re-posts the missing `payment.settled` with the same `idempotency_key` (`tx-hash:payment:settled:<hash>`) — ledger dedupes on idempotency key, so replay is safe. |
| 4 | **Ledger line exists, no chain tx** (booked ahead of settlement — should be impossible) | Same sweep, inverse direction | Compensating entry: `reserve.loss_booked` for the amount + alert + supervisor pause of the capability that produced it. Treated as an invariant breach, not a config issue. |
| 5 | **x402 fetch paid, resource not served** (200 never arrives after auth) | arc-adapter: auth digest with no `PAYMENT-RESPONSE` | `fee.paid` stands (the authorization was signed and will be batch-settled), plus an evidence record; the band debits. Repeated failures land the seller on the blocklist. Cost of doing business at sub-cent scale — not worth a dispute flow. |
| 6 | **x402 batch settles later than expected** | Gateway `BatchSettled` event listener | Each batch tx hash anchors its member authorizations: matching `fee.paid` lines get their Arc ref recorded and a `payment.settled` event materializes the on-chain movement. Books were already conservative (committed, not realized). |
| 7 | **Double-signing / retry storms** (agent retries a paid fetch) | arc-adapter idempotency: fetch keyed by `(action_id, url)`; duplicate auth attempts blocked client-side | No second `fee.paid`. If one slips through on-chain, it reconciles as #6 and the band accounting catches the drift within the cycle. |
| 8 | **Envelope drift** (off-chain view of `cycleSpent` disagrees with chain) | Pre-flight read + post-tx event log comparison each cycle boundary | Chain wins, always. Off-chain state is a cache; the cycle close posts adjusting entries so the next release is sized from chain truth. |

Reconciliation runs at every cycle boundary (RECONCILE stage) and is itself a paid-action-free,
always-on duty: chain scan (envelope + operating + Gateway events) → ledger diff → compensating
entries → alert on any class-#4 finding. The sweep's own outputs are decision receipts too.

## 9. Config & env sketch (keys via env, never committed)

```bash
# .env — operator-held, gitignored, testnet values only. Live keys are refused at startup.
MARGIN_ARC_NETWORK=arc-testnet            # only accepted value; anything else fails closed

# Circle (Agent Wallets + developer-controlled treasury)
CIRCLE_API_KEY=                           # from Circle console; testnet app id
CIRCLE_ENTITY_SECRET_CIPHERTEXT=          # dev-controlled-wallet entity secret (encrypted blob)
CIRCLE_TREASURY_WALLET_ID=                # developer-controlled wallet id (bootstrap 50 USDC)
CIRCLE_OPERATING_WALLET_ID=               # agent wallet id (bounded allocation)
CIRCLE_APP_ENV=development                # circle sandbox/testnet context

# Arc
ARC_RPC_URL=https://testnet.rpc.arc.io    # Canteen-hosted Arc testnet RPC also acceptable
ARC_CHAIN_ID=                             # from https://docs.arc.io/arc/references/connect-to-arc
ARC_BUDGET_ENVELOPE=0x…                   # deployed BudgetEnvelope (contracts/arc)
ARC_USDC=0x3600000000000000000000000000000000000000   # Arc Testnet USDC (ERC-20 iface, 6 dp)
ARC_GATEWAY_WALLET=0x0077777d7EBA4688BDeF3E311b846F25870A19B9  # GatewayWallet, domain 26
ARC_PAUSE_GUARDIAN=0x…                    # human emergency-stop address

# Economics (decimal strings — never floats, per docs/ARCHITECTURE.md)
MARGIN_BOOTSTRAP_USDC=50.000000000000000000
MARGIN_PROTECTED_RESERVE_USDC=10.000000000000000000
MARGIN_MAX_EXPOSURE_USDC=40.000000000000000000
MARGIN_RESEARCH_BAND_USDC=0.500000000000000000      # per-cycle x402 band (§7)
```

Runtime rules:

- Startup validation: refuse to boot if `MARGIN_ARC_NETWORK != arc-testnet`, if the key material
  plausibly targets mainnet (env-sanity + Circle app env cross-check), or if
  `bootstrap ≠ reserve + max_exposure` (decimal-exact comparison via `Dec`).
- The envelope contract is deployed once per testnet reset; its immutable addresses are pinned in
  env, and the arc-adapter verifies them against
  <https://docs.arc.io/arc/references/contract-addresses> at deploy time.
- Secrets are injected by the supervisor from the operator's secret store; nothing here is ever
  committed, and `scripts/` contains a pre-commit hook that scans for `0x` keys / `CIRCLE_` values
  in tracked files.

## 10. Acceptance tests

Each test is runnable against Arc/Circle testnet; ids map to `packages/evals`.

**Contract / envelope**

- T1 `spend above allocation refused by budget contract` — release 1 USDC for a cycle, attempt
  `spend(2 USDC)`; expect on-chain revert; expect no ledger line; expect decision receipt with
  layer-1 denial.
- T2 `spend with no release refused` — `spend()` before any `release()` this cycle reverts.
- T3 `protected reserve unreachable` — attempt to `release()` the full 50 USDC envelope funding
  (or any path leaving treasury < 10 USDC); revert. Treasury balance never drops below reserve in
  any test sequence.
- T4 `pause blocks spend` — `pauseGuardian.pause()` → `spend()` reverts; unpause restores.
- T5 `operating wallet cannot reach treasury` — `spend(to=treasury, …)` reverts (exfiltration
  guard).

**Wallet / custody**

- T6 `agent process contains no raw key material` — scan env, heap dumps, and arc-adapter logs of
  a full paid cycle for private-key-shaped secrets; zero findings.
- T7 `spending policy enforced independent of Margin` — with Margin's gates entirely bypassed
  (direct CLI transfer attempt above the wallet limit), Circle policy still refuses.
- T8 `live-key refusal` — set `MARGIN_ARC_NETWORK=arc-mainnet`; arc-adapter exits non-zero at
  startup.

**x402 / research**

- T9 `x402 fetch produces receipt + ledger line` — one paid fetch against a test x402 service:
  `fee.paid` event exists with authorization digest in `source.reference`, linked to the action
  id; decision receipt carries the signed authorization as evidence.
- T10 `research band exhaustion degrades gracefully` — band set to the price of one fetch; second
  paid fetch is refused locally (no 402 round-trip), capability falls back to free sources, ledger
  shows exactly one `fee.paid`.
- T11 `batch settlement promotes to settled` — after Gateway batch settlement, the `fee.paid`
  authorization digests match a `payment.settled` event whose `source.reference` is the batch tx
  hash.

**Ledger / reconciliation**

- T12 `payment.settled without Arc ref rejected` — direct ledger insert of a `payment.settled`
  with non-Arc `source.system` fails (invariant 4).
- T13 `partial settlement recovery` — kill the ledger between tx finalization and event posting;
  run the reconciliation sweep; exactly one `payment.settled` materializes (idempotent on re-run).
- T14 `failed tx books nothing` — force a reverting spend; assert zero economic events, one
  decision receipt with the revert reason.
- T15 `decimal hygiene end-to-end` — amounts round-trip `ActionProposal → contract → ledger`
  as decimal strings; canonical form `^-?\d+\.\d{2,18}$` preserved; the 18-dp (native gas) vs
  6-dp (ERC-20) conversion happens exactly once, at the arc-adapter boundary.

## 11. References

Circle (developers.circle.com, fetched 2026-09-14):

- Agent stack overview — <https://developers.circle.com/agent-stack>
- Agent Wallets — <https://developers.circle.com/agent-stack/agent-wallets>
- Wallet spending policies (limits, allow/blocklists) —
  <https://developers.circle.com/agent-stack/agent-wallets/wallet-operations/custom-policies>
- Agent Nanopayments — <https://developers.circle.com/agent-stack/agent-nanopayments>
- Agent Marketplace + Discovery API —
  <https://developers.circle.com/agent-stack/agent-marketplace/discovery-api>
- x402 concept — <https://developers.circle.com/gateway/nanopayments/concepts/x402>
- Gateway batched settlement —
  <https://developers.circle.com/gateway/nanopayments/concepts/batched-settlement>
- Developer-controlled wallets — <https://developers.circle.com/wallets/dev-controlled>
- Modular wallets — <https://developers.circle.com/wallets/modular>

Arc (docs.arc.io, fetched 2026-09-14):

- Deterministic finality — <https://docs.arc.io/arc/concepts/deterministic-finality>
- Stable fee design (USDC as gas) — <https://docs.arc.io/arc/concepts/stable-fee-design>
- EVM differences (incl. 18 vs 6 decimal trap) — <https://docs.arc.io/arc/references/evm-differences>
- Contract addresses (Arc Testnet) — <https://docs.arc.io/arc/references/contract-addresses>
- Connect to Arc (RPC) — <https://docs.arc.io/arc/references/connect-to-arc>
- Agentic economy (ERC-8004 / ERC-8183) — <https://docs.arc.io/build/agentic-economy>

x402 standard & packages:

- x402 standard repo (x402 Foundation; originated at coinbase/x402) —
  <https://github.com/x402-foundation/x402>
- `x402-fetch` (npm v1.2.0) — <https://www.npmjs.com/package/x402-fetch>
- `@circle-fin/x402-batching` (npm v3.4.0) — <https://www.npmjs.com/package/@circle-fin/x402-batching>
- `@circle-fin/cli` (npm v1.0.0) — <https://www.npmjs.com/package/@circle-fin/cli>

In-repo (authoritative neighbors):

- `docs/ARCHITECTURE.md` — control hierarchy, canonical money rules
- `services/ledger/src/event.rs` — invariant 4 (`requires_arc_reference`), event types
- `services/ledger/src/decimal.rs` — `Dec`, strict decimal-string parsing, canonical 18-dp output
- `packages/schemas/` — `decision-receipt`, `economic-event`, `action-proposal` JSON Schemas
- `policies/cedar/margin.cedar` — layer-2 default-deny policy (capability `circle.x402.pay`)
- `contracts/arc/` — budget envelope + receipt anchor contracts (to be implemented per §3.1)

