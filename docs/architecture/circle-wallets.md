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
