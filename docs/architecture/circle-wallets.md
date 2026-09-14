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
