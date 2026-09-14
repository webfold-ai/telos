# Circle wallets, Arc budget contract, x402 — the settlement layer

> **Status:** architecture spec (as-planned). Implementing service: `services/arc-adapter`.
> Money rules: `docs/ARCHITECTURE.md#canonical-money-rules` — decimal strings, never floats.
> Bootstrap: 50 USDC (Arc/Circle testnet) · protected reserve 10 USDC · testnet keys only.

<!--
Sections land incrementally. Skeleton:
1. Why this layer exists
2. Circle Agent Wallets — programmable wallets, policies, session keys
3. Arc — USDC-native gas, budget contract pattern
4. x402 — per-fetch HTTP payments
5. Wallet architecture for Margin (treasury / operating, policy mapping)
6. Key custody
7. x402 in the RESEARCH stage
8. Failure & reconciliation
9. Config / env sketch
10. Acceptance tests
11. References
-->
