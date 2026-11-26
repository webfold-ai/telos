# Zero-Finance Evaluation: Rust Remake Recommendations for Margin

> **Status:** engineering research artifact — not legal or financial advice.
> **Decision (2026-09-15):** zero code reuse. 0 Finance is MIT/Apache-2 (see `LICENSE`, `packages/LICENSE` at root). Mike OSS is AGPL v3 — separate decision already made in `legal-agent-landscape.md`. All remakes below are clean-room implementations using Margin's existing primitives: Cedar default-deny, GoRules ZEN JDM, Rust `rust_decimal`, Circle CLI via `arc-adapter`.
> **Sources:** clone at `~/projects/references/zero-finance` (353 TypeScript files, pnpm monorepo); Margin repo at `~/projects/margin`.

---

## (a) Capability Surface — File:Line Mapped

### 1. Invoices

**Entry point:** `packages/web/src/lib/ai-email/invoice-service.ts:117` — `createInvoiceForUser(params: CreateInvoiceParams)`

**Schema** (`invoice-service.ts:31–58`):
```typescript
interface CreateInvoiceParams {
  recipientEmail: string;
  recipientName?: string;
  recipientCompany?: string;
  amount: number;       // e.g. 2500.00
  currency: string;    // USD, EUR, USDC
  description: string;
  billingAddress?: string;
  preferredAccountType?: 'us_ach' | 'iban'; // auto-detected from currency
  recipientTaxId?: string;
  notes?: string;
  dueDate?: string;    // ISO or "Net 30"
}
```

**AI email inbound flow:** `packages/web/src/app/api/ai-email/route.ts` — forwards to `createInvoiceForUser`. Workspace identity is `workspaceId@ai.0.finance` (roadmap/ai-email-security-upgrade.md:1 — migrating to `ai-{firstname}.{lastname}@zerofinance.ai`).

**Status lifecycle** (`packages/web/src/db/schema.ts:189`): `InvoiceStatus = 'db_pending' | 'pending' | 'accepted' | 'paid' | 'rejected'`. On `status: 'paid'` → `mark-as-paid-button.tsx:31` calls `updateStatusMutation.mutate({ id: invoiceId, status: 'paid' })`.

**What 0 Finance does NOT have:** invoice templating, line-item markup, tax calculation, PDF generation (they forward email; the invoice IS the email).

---

### 2. Transfers + Approval Gates

**CLI entry:** `packages/cli/src/index.ts:570` — `transfers propose` (ACH/IBAN via Align API). MCP tool `propose_bank_transfer` at `route.ts:146`.

**Approval gate workflow** (`route.ts:148`, `route.ts:1120`):
1. Agent calls `propose_bank_transfer` → DB row created with `status: 'pending_user_approval'`.
2. User sees proposal in 0 Finance dashboard (`unified-activity.tsx`).
3. User approves → `actionProposalsRouter.markExecuted` (`route.ts:221,414`) → `dispatchWebhookEvent` (`route.ts:307,343`) → Align API executes transfer.
4. Transfer status: `pending` → `approved` (user clicked) → `executed` (chain confirmed) or `failed`.

**`actionProposals` table** (`db/schema.ts:930`):
```typescript
proposalType: 'crypto_transfer' | 'savings_deposit' | 'savings_withdraw'
status: 'pending' | 'approved' | 'executed' | 'failed' | 'canceled'
proposedByAgent: boolean().default(true)   // line 955
txHash?: string                            // set after execution
payload: VaultPayload                      // arbitrary JSON
```

**Key detail:** `proposedByAgent = true` (line 955) means the agent wrote the proposal. The human-in-loop is not a policy decision — it's a user-actionable UI gate. The `markExecuted` mutation (line 414) writes `status: 'executed'` and `txHash` after the relayer posts.

**Receipt matching** (`packages/docs/cli/reference.mdx:349`): `zero attachments add --transaction-id tx_xxx --file ./receipt.pdf`. No automated matching — manual attach, stored in `transaction-attachments` table (`db/schema/transaction-attachments.ts`).

---

### 3. Yield Optimization

**MCP tools** (`route.ts` → `tools/yield-tools.ts:8`): `vaults.list`, `vaults.get`, `vaults.quote`, `vaults.instructions`, `vaults.deposit`, `vaults.withdraw`, `vaults.sandbox_faucet`.

**Auto-earn cron** (`app/api/cron/auto-earn/route.ts`): sweep idle Safe USDC to a vault on a configurable percentage schedule. Uses `FluidkeyEarnModule.sol` (line 53: `AUTO_EARN_ABI`). Relayer PK at line 50 (`packages/fluidkey-earn-module/deployments/fluidkey-earn-module/base/deployment-info.json`: address `0xDb7c529890aBfa09De186ed72152f39FB7202eAf`).

**Vault registry** (`server/earn/tracked-vaults-config.ts:7`): curated list, insurance metadata. Insured vaults: **Chainproof/Lockton** (up to $1M coverage). **Gauntlet USDC Prime on Base** (address `0xeE8F4eC5672F09119b96Ab6fB59C27E1b7e44b61`) is primary insured vault. **Morpho × Gauntlet** for higher-yield (uninsured). APY fetched from Morpho Blue API (`vault-apy-service.ts:97`), default 8% (800 bps, line 15: `DEFAULT_APY_BPS = 800`).

**Approval gate for yield:** `actionProposalsRouter` (line 24) handles `savings_deposit` and `savings_withdraw` as proposal types. Same `pending → approved → executed` flow.

---

### 4. Wallets

**Default chain:** Base (chain ID 8453) for everything — USDC address `0x833589fCD6eDb6E08f4c7C32D4f71b54bdA02913` (`route.ts:40`). Ethereum wallet created by default on agent login.

**Safe (multi-sig) architecture:** `userSafes` table, `safeType: 'primary'`. Safe transaction service: `SAFE_TRANSACTION_SERVICE_URL = 'https://safe-transaction-base.safe.global'` (`auto-earn/route.ts:57`). The FluidkeyEarnModule (`FluidkeyEarnModule.sol:375`) is a relayer that bypasses Safe signing for the `autoEarn` call — the cron job has the relayer PK.

**Privy** for identity: `agent-login` creates a Privy user, provisions a wallet, creates a workspace, and issues a `WorkspaceApiKey` scoped to that workspace (`workspace-api-keys.ts:22`).

---

## (b) Agent Auth Model — `zero auth agentlogin`

**Flow** (`cli/src/index.ts:249`): `AgentLoginOptions` → POST `/api/cli/agent-login` (with `adminToken` in body) → creates Privy user + workspace + `WorkspaceApiKey`.

**`agent-login` handler** (`app/api/cli/[...slug]/route.ts:1496`):
```typescript
// requireAdmin(request) at line 1497 — needs a server-side admin token
const { rawKey, keyId } = await createApiKey({
  workspaceId,
  name: keyName || 'Agent API Login',
  createdBy: privyDid,
  expiresAt: expiresAtInput ? new Date(expiresAtInput) : undefined,
});
```

**Admin token gate:** `requireAdmin(request)` at line 1497. The `adminToken` is a server-side secret — not the API key. This means agent provisioning is a privileged operation that requires the deployment operator's secret. Agents cannot self-provision — they need an admin token first.

**`WorkspaceApiKey` schema** (`workspace-api-keys.ts:22`):
```typescript
workspaceId: uuid FK → workspaces.id
name: string        // "Claude Desktop", "Agent API Login"
keyPrefix: string   // first 8 chars for identification
keyHash: text       // SHA-256 of full key (raw shown once on creation)
createdBy: string   // Privy DID of creator
expiresAt: timestamp | null  // null = never
revokedAt: timestamp | null  // null = active
```

**Permission model:** API key is workspace-scoped. All MCP tools extract `workspaceId` from the validated API key (`route.ts` `authenticateRequest` → `ApiKeyContext.workspaceId`). No role/permission bits on the key — the workspace IS the permission boundary. KYB status (`workspace.insurance_status`) gates insured vault access.

**No agent-specific RBAC:** a single workspace can have multiple API keys (`workspaceApiKeys` is many-rows-per-workspace). All agents in the same workspace share the same `workspaceId` context. There's no `agent_id` field on the key — the `createdBy` field is the human's Privy DID.

---

## (c) Genuinely Good vs. VC-Theater

### Good (Worth Remaking in Rust for Margin)

1. **`actionProposals` as structured intent log** (`db/schema.ts:930`): `proposedByAgent: boolean`, `payload: jsonb`, `status` enum, `txHash`. This is the right primitive for the AUTHORIZE → EXECUTE handoff. Margin already has `ArcTransaction.compute_digest()` and `VerifiedReceipt` — a proposal table would complement this by tracking off-chain intent before the tx is built.

2. **Approval gate UX pattern**: `pending → user clicks → executed`. The proposal persists so the agent can observe its state. This maps cleanly to Margin's AUTHORIZE stage where the human reviews and the agent then executes.

3. **`vaults.list` with insurance metadata** (`tracked-vaults-config.ts`): curated registry with `isInsured`, `insuranceCoverage`, `risk` tier. For Margin's idle USDC treasury management, a vault registry with on-chain APY fetching (Morpho Blue) is directly useful.

4. **Auto-earn sweep cron** (`auto-earn/route.ts`): percentage-of-balance sweep on a schedule. This is the exact shape Margin needs for idle USDC in operating/treasury wallets — though Margin would use Circle USDC on Base, not Safe.

5. **`incomingDeposits` table** (`db/schema.ts:811`): tracks inbound tx hashes, `swept` flag, sweep percentage. Good data model for the POST stage reconciliation.

6. **The yield PRD** (`research/yield-as-infra-api-first-prd.md`): "Bank is an API, self-custody by default, yield is a third-party integration." This philosophy is correct. The `vaults.instructions` tool (returns calldata) is the right abstraction — Margin provides instructions, the user signs.

### Meh / VC-Theater

1. **"8% APY" marketing**: The 8% is a Morpho Blue rate, not guaranteed. It's an unsecured variable rate. The insured vault (Chainproof/Lockton) caps coverage at $1M. Landing page "8% APY" is marketing — the actual rate floats.

2. **Privy-wrapped identity**: The `agentlogin` flow requires Privy, which is a hosted SaaS. For Margin (self-hosted MSP), this is a third-party dependency that cannot be self-hosted. Margin needs its own key-issuer.

3. **Relayer PK for auto-earn**: The FluidkeyEarnModule cron holds a relayer private key (`auto-earn/route.ts:50: RELAYER_PK`). This is a hot-key security smell — the relayer can sweep all Safe funds. Ackee audit (roadmap/yield-fee-implementation.md:19) mitigates but doesn't eliminate the centralization risk.

4. **AI email invoice creation**: The AI email workflow (`workspaceId@ai.0.finance`) is a shared inbox pattern. The AI reads the email, calls `createInvoiceForUser`. No LLM invocation in the code path visible in the clone — it's just an inbound email → structured invoice mapping. Not impressive AI.

5. **No real receipt matching**: Attachments are manual. "Receipt matching" is `zero attachments add`. The roadmap (`roadmap/transaction-attachments.md`) lists "Smart Features (Phase 3)" as not started — AI categorization, smart matching, bulk export are all unimplemented.

6. **MCP tool surface is thin**: `propose_bank_transfer`, `propose_crypto_transfer`, `vaults.list`, `create_invoice` — 15 tools total (`route.ts:126`). The MCP server is a CRUD wrapper over the DB + Align API. No complex reasoning, no policy evaluation.

7. **The FluidkeyEarnModule is a single-signer wrapper**: It just forwards `autoEarn()` calls to Morpho vaults. The actual yield comes from Morpho Blue. The module adds schedule + sweep logic but the core is Morpho's ERC-4626 vaults.

---

## (d) Integration Design for Margin

### Loop Stage Mapping

| 0 Finance Capability | Margin Loop Stage |
|---|---|
| `createInvoice` | **POST** — invoice issued, await payment |
| `propose_bank_transfer` / `propose_crypto_transfer` | **AUTHORIZE** — proposal persisted, human must approve |
| `markExecuted` + `txHash` written | **EXECUTE** — `ArcAdapter.send()` broadcasts |
| `verify_settlement` (chain read) | **SETTLE** — `ArcAdapter.verify_settlement()` confirms |
| `vaults.list` + APY fetch | **TREASURY** (idle USDC in operating wallet) |
| `auto-earn sweep` | **TREASURY** — configurable % to vault |
| `incomingDeposits` sweep tracking | **POST** — reconcile inbound |
| `attachments add` | **POST** — receipt attached to transaction |

### Rust Shape: Proposal Table in `services/ledger` or new `services/proposals`

Following `db/schema.ts:930` (`actionProposals`), add to Margin's event-sourced ledger:

```rust
// services/proposals/src/lib.rs
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TransferProposal {
    pub id: Uuid,
    pub intent_digest: String,     // ArcTransaction.compute_digest() pre-sign
    pub from_wallet: WalletId,
    pub to_address: String,         // hex
    pub amount_usdc: Dec,
    pub chain_id: u64,
    pub proposed_by: AgentId,
    pub status: ProposalStatus,
    pub tx_hash: Option<TxHash>,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub enum ProposalStatus {
    Pending,    // awaiting human approval
    Approved,   // human clicked, agent may broadcast
    Executed,   // tx confirmed on chain
    Rejected,   // human denied
    Expired,    // TTL exceeded
}
```

The `intent_digest` binds the proposal to the exact `ArcTransaction` fields — preventing a different tx from being executed against the same proposal record.

### Cedar Policy Sketch: Transfer Approval Gate

Following `policies/cedar/margin.cedar` (default-deny, `context` maps to `state_observed`):

```cedar
// Transfer proposal approval: permit agent to mark proposal Approved
// only when the transfer meets spend-band rules AND human is identified.
permit (
  principal is Margin::Agent,
  action == Action::"proposal.approve_transfer",
  resource is Margin::TransferProposal
)
when {
  // JDM decision: spend within band AND counterparty screened
  context.jdm_approve_spend == "approved" &&
  context.counterparty_screened == true &&
  // proposal must be Pending (can't re-approve executed)
  resource.status == "pending"
};

// Hard forbid: no agent may approve its own high-value transfer.
forbid (
  principal is Margin::Agent,
  action == Action::"proposal.approve_transfer",
  resource is Margin::TransferProposal
)
when {
  // High-value: > 10 USDC AND same agent proposed AND same agent would execute
  context.is_self_proposed == true &&
  context.is_high_value == true
};
```

This uses `context` (Cedar string-typed) populated from JDM output — exactly as `commercial-rules.json` works: JDM `approve_vendor_spend` returns `"approved"` or `"deny"`, and Cedar reads it as a context string.

### JDM Rule Sketch: Yield Decision for Idle USDC

Following `rules/jdm/commercial-rules.json` (layer 3, mutable commercial decisions):

```json
{
  "name": "yield-decisions",
  "description": "Treasury: idle USDC yield activation threshold",
  "version": "0.1.0",
  "decisions": [
    {
      "name": "yield_deposit",
      "kind": "programmatic",
      "logic": {
        "if": [
          {
            "and": [
              { "var": "input.spendable_usdc_gte_20" },
              { "var": "input.apy_bps_gte_500" },
              { "var": "input.vault_is_insured" },
              { "var": "input.cedar_treasury_allowed" }
            ]
          },
          {
            "var": "input.recommended_vault_address"
          },
          "deny"
        ]
      }
    },
    {
      "name": "yield_sweep_band",
      "kind": "table",
      "table": "auto_sweep_bands",
      "input": {
        "balance_usdc": { "var": "input.spendable_usdc" }
      }
    }
  ],
  "tables": {
    "auto_sweep_bands": [
      { "input": { "balance_usdc_max": "100.00", "sweep_pct": 0 } },
      { "input": { "balance_usdc_max": "500.00", "sweep_pct": 50 } },
      { "input": { "balance_usdc_max": "infinity", "sweep_pct": 80 } }
    ]
  }
}
```

**Vault source for APY:** Margin would call Morpho Blue Subgraph directly (`POST https://blue-api.morpho.org/graphql`, `vault-apy-service.ts:97` in zero-finance) instead of relying on 0 Finance's cached snapshots. The self-hostable remnant of 0 Finance's yield system is the ERC-4626 vault adapter + Morpho APY query.

**What cannot be reused:** the Chainproof/Lockton insurance integration (`tracked-vaults-config.ts:57: provider: 'Lockton/Chainproof'`) — this is a private partnership. The self-hostable equivalent is uninsured Morpho Blue vaults.

### Arc-Adapter Extension for Proposal Lifecycle

```rust
// In services/arc-adapter/src/lib.rs — add after verify_settlement

/// Persist a transfer proposal before broadcasting.
/// The digest is computed from the exact tx fields; the proposal record
/// survives even if the agent restarts before settlement.
pub fn propose(&self, tx: &ArcTransaction) -> Result<TransferProposal, ArcError> {
    let proposal = TransferProposal {
        id: Uuid::new_v4(),
        intent_digest: tx.compute_digest(),
        from_wallet: self.wallet.id,
        to_address: tx.to.clone(),
        amount_usdc: tx.amount_usdc.clone(),
        chain_id: self.chain_id,
        proposed_by: self.agent_id,
        status: ProposalStatus::Pending,
        tx_hash: None,
        created_at: Utc::now(),
    };
    self.ledger.append(proposal.clone())?;
    Ok(proposal)
}

/// Called after human approval — returns the tx ready for send().
pub fn approve(&self, proposal_id: Uuid) -> Result<ArcTransaction, ArcError> {
    let intent = self.ledger.find_proposal(proposal_id)?;
    if intent.status != ProposalStatus::Pending {
        return Err(ArcError::ProposalNotPending);
    }
    // Rebuild ArcTransaction from stored intent; verify digest matches.
    Ok(self.build_tx_from_intent(&intent)?)
}
```

---

## (e) Yield: 8% APY — What Is Real, What Is Not

**Source:** `packages/web/src/components/landing/savings-demo.tsx:10` — `const APY = 8` (hardcoded in demo). Landing page testimonial (`testimonials-section.tsx:41`) references "high-yield vault earned me an extra $2,400 this year."

**Actual APY source** (`vault-apy-service.ts:48`): `DEFAULT_APY_BPS = 800` (8%) is the fallback when the Morpho API call fails. The real rate floats.

**Vault list** (`tracked-vaults-config.ts:7`):
- **Insured:** Hyperithm USDC (Arbitrum), Gauntlet USDC Prime (Base + Optimism) — Chainproof/Lockton, up to $1M.
- **Uninsured (higher yield):** Morpho × Gauntlet on Base, Morpho Blue on Arbitrum.

**APY fetching** (`vault-apy-service.ts:48`): calls `fetchMorphoApy()` → Morpho Blue Subgraph at `https://blue-api.morpho.org/graphql`. Cache TTL 10 minutes.

**Insurance** (`tracked-vaults-config.ts:25`): `isInsured: true` on Gauntlet Prime, coverage from `Lockton/Chainproof`. This is a private broker relationship — not publicly auditable from the clone.

**Self-hostable remnant:** ERC-4626 vault integration + Morpho Subgraph APY query. The actual yield comes from Morpho Blue lending markets. Any project can replicate the vault-list + APY-fetch + deposit-instruction flow without 0 Finance.

**What is NOT reusable:**
- Chainproof/Lockton insurance (private partnership)
- FluidkeyEarnModule relayer (hot-key, non-free, requires Ackee audit)
- 0 Finance's vault snapshot DB (their `earnVaultApySnapshots` table)

**For Margin's idle USDC:** Margin already holds testnet USDC in operating/treasury wallets via Circle (`arc-adapter`). The self-hostable yield path is: query Morpho Blue Subgraph for current supply APY on Base USDC vault (`0xeE8F4eC5672F09119b96Ab6fB59C27E1b7e44b61`), display the rate, generate deposit calldata, have user sign. No relayer needed — Circle USDC stays in Margin's wallet, only instructions go to Morpho.

---

## Summary

| 0 Finance Feature | Margin Verdict | Implementation Path |
|---|---|---|
| Invoice creation | **Remake** | `services/invoicing` — issue invoice, POST stage |
| Approval gate + proposal table | **Remake** | `services/proposals` — `Pending → Approved → Executed` lifecycle |
| Receipt attachments | **Remake** (low priority) | `services/receipts` — attach to ledger event in POST |
| Vault registry + APY | **Remake** | `services/treasury` — Morpho Subgraph query, vault list, calldata builder |
| Auto-sweep cron | **Remake** (treasury) | JDM `auto_sweep_bands` table + scheduled job |
| Privy agent login | **Do not replicate** | Hosted SaaS; build own key-issuer |
| Chainproof insurance | **Do not replicate** | Private partnership; uninsured Morpho is self-hostable |
| FluidkeyEarnModule relayer | **Do not replicate** | Hot-key centralization risk |
| AI email invoice parsing | **Low priority** | Not impressive AI; just email→struct mapping |
