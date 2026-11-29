# `margin-adapters` — Fold adapters for Margin

Provides the external-facing trait abstractions for Margin's settlement and evidence layer.

## Modules

| Module | Trait / Type | Purpose |
|---|---|---|
| [`payment`](src/payment.rs) | `PaymentAdapter` + `CircleTestnet` | x402 payment authorization (EIP-3009 off-chain, batch settlement on Arc) |
| [`evidence`](src/evidence.rs) | `EvidenceStore` + `MemoryEvidenceStore` | Append-only evidence records for ledger invariant 7 |
| [`treasury`](src/treasury.rs) | `TreasurySnapshotProvider` | Feeds `AgentContext` for the policy engine |

## Design principles

- **Trait-first**: All external integrations are behind narrow traits. The concrete implementation can be swapped without changing callers.
- **Decimal hygiene**: All money arithmetic via `margin_ledger::Dec` (strict decimal-string, 18 dp canonical). No floats.
- **Append-only evidence**: `EvidenceStore` only supports `store` (never delete or update). Idempotent re-stores are safe.
- **Testnet only**: `CircleTestnet` fail-closes on any network other than `arc-testnet`.

## x402 payment flow

```
Client                  Circle Gateway              Arc
  │                          │                       │
  │──── GET /resource ──────►│                       │
  │◄─── 402 Payment Required │                       │
  │      + PAYMENT-REQUIRED  │                       │
  │                          │                       │
  │──── EIP-3009 Auth ──────►│                       │
  │      (off-chain, zero    │                       │
  │       gas, signed by     │                       │
  │       operating wallet)  │                       │
  │◄─── 200 + resource ──────│                       │
  │      + PAYMENT-RESPONSE  │                       │
  │                          │                       │
  │                          │── batch settle ──────►│ (on-chain)
```

`CircleTestnet` mirrors this flow with in-memory state. Production replaces it with the real Circle SDK client.

## Evidence and the ledger

Every economic event in `services/ledger` must carry at least one `evidence_id` (ledger invariant 7). The adapter layer produces evidence records:

- **x402 payments**: `Evidence::from_payment_auth(auth, action_id)` stores the EIP-3009 authorization digest as evidence.
- **On-chain settlement**: the Arc tx hash becomes the `source_reference` on `payment.settled`.
- **Verification results**: external verification outputs stored by `EvidenceStore`.

The evidence store is NOT the ledger's event log — it is a separate index keyed by `evidence_id`. The ledger references evidence by ID; reconciliation sweeps cross-check on-chain state against the evidence store.

## Arc block

```
SCOPE:   margin-adapters crate only — external trait boundaries, not fold crate internals
CORPUS:  this file + src/{payment,evidence,treasury}.rs + tests
REFERENCE: circle-wallets.md §4 (x402 flow), §8 (failure table row 5/6)
GATE:    cargo test --no-default-features → all tests green
```

## Public / private dependency boundary

| Dependency | Type | Public ship? | Notes |
|---|---|---|---|
| `rust_decimal` | crates.io | ✅ | Pure Rust decimal arithmetic |
| `uuid` | crates.io | ✅ | No network calls |
| `serde` / `serde_json` | crates.io | ✅ | No network calls |
| `margin-ledger` | local path | ✅ | Part of this repo |
| `margin-policy` | local path | ✅ | Part of this repo |
| `fold-memoryfold` | path dep | ⚠️ | Requires `fold-memory` feature; private git deps |
| `fold-webfold` | path dep | ⚠️ | Requires `fold-web` feature; private git deps |
| `fold-autofold` | git dep | ⚠️ | Requires `fold-auto` feature; Webfold private |

The `fold-*` features are **optional and disabled by default**. The public CI build uses `--no-default-features` and ships without fold integrations. Swap plan:

- `fold-memory`: when `wirefold`/memoryfold deps go public → flip feature flag
- `fold-web`: when `transcode`/ruler deps go public → swap `path = "../../references/webfold"` for the public github mirror
- `fold-auto`: when `autofold-standalone` github.com/webfold-ai/autofold-standalone is public → add as git dep

See `services/fold-adapters/README.md` for the full fold integration surface.
