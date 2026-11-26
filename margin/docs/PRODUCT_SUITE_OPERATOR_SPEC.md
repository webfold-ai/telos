# Margin Product Suite Operator Specification

> **Classification:** Architecture & Operational Integration Spec.  
> **Objective:** Concrete mechanical specification defining how Margin drives, markets, licenses, sells, engineers, and maintains the Sovereign Infrastructure Suite.

---

## 1. Subsystem Integration Matrix

| Suite Product | Margin Operational Role | Integration Boundary | Economic Impact on Margin P&L |
|---|---|---|---|
| **Glossa (Localization)** | Autonomous Global GTM & Doc Localization | CLI / MCP (`glossa extract && glossa sync`) | Expands addressable market to 20 languages; sells $29/mo Cloud & $499/mo Sovereign licenses. |
| **Ptyktos-Fraud (KYC/AML)** | Payment Screening & Sanctions Compliance | Native Rust Crate (`ptyktos_qa::fraud`) | Prevents chargebacks, blocks OFAC sanctioned wallets, auto-files SARs at $0 token cost. |
| **Ptyktos-Flags (Feature Gating)** | Real-Time License Tier Enforcement | In-process Crate (`ptyktos_qa::flags`) | Gates enterprise capabilities in 117 ns with zero network latency or LaunchDarkly fees. |
| **Ptyktos-QA (Testing & CI)** | Continuous Visual & Invariant Assurance | Binary / Crate (`ptyktos_qa::visual`, `::dom`)| Ensures 0 visual regressions and 100% WCAG AAA compliance on all deployed marketing and portals. |
| **Ptyktos-Gateway (AI Proxy)** | Autonomous Agent Token & Cost Optimizer | Internal Reverse Proxy (BLAKE3 Cache) | Cuts Margin's internal LLM inference bills by 35%–50% via sub-microsecond prompt caching. |
| **Webfold (Extraction)** | Autonomous Market & Competitor Lead Gen | Binary / Crate (`webfold`) | Scrapes developer forums, RFPs, and competitor sites for high-intent customer leads in 0.8ms. |
| **Sangsec (Sandbox & Sec)** | Isolated Tool & Webhook Execution Guard | Kernel LSM Crate (`sangsec::agentsec`)| Protects host infrastructure by locking agent subprocesses into Landlock Linux LSM worktrees. |

---

## 2. Product-by-Product Mechanical Workflows

### 1. Driving Glossa (Autonomous International Expansion)
* **Trigger:** Margin updates product copy, pricing tiers, or documentation in `apps/marketing` or `docs/`.
* **Action:**
  1. Margin invokes `glossa extract` in 7.7 µs to capture newly added strings.
  2. Margin checks the local translation memory before invoking LLM providers.
  3. Margin runs `glossa translate --locales es,fr,de,ja,zh,pt,ko,it` with the Integrity Gate.
  4. Margin verifies 0 Git merge conflicts and commits updated catalogs to Git.
* **Result:** Instant multi-lingual deployment across 8 major global markets with zero manual developer effort.

### 2. Driving Ptyktos-Fraud (Autonomous Compliance & Risk Gate)
* **Trigger:** Customer attempts to purchase an enterprise license or register an account via Circle Arc USDC or Stripe.
* **Action:**
  1. Margin constructs `KycClaim` and `SessionThreatContext` from buyer IP, wallet address, and device metadata.
  2. Margin invokes `ptyktos_qa::fraud::evaluate(...)` in **6.11 microseconds**.
  3. If risk score > 850 (e.g. OFAC sanctioned entity or bot interaction entropy < 0.20), Margin blocks the transaction and auto-emits a FinCEN/AUSTRAC SAR XML record to the audit ledger.
  4. If approved (score < 400), payment proceeds to Arc USDC settlement.

### 3. Driving Ptyktos-Flags (Autonomous Tier Provisioning)
* **Trigger:** A customer's Circle Arc USDC transaction is confirmed on-chain.
* **Action:**
  1. Margin's ledger service records the `payment.settled` event with transaction hash.
  2. Margin updates the in-process `CompiledFlags` registry, activating the `enterprise_sovereign_node` feature for that tenant.
  3. Feature checks throughout the application execute in **117 nanoseconds** with **0 heap allocations**, instantly enabling unlimited repository sync and custom glossaries.

### 4. Driving Ptyktos-QA & Changes-Page (Continuous Zero-Regression Delivery)
* **Trigger:** Margin autonomously generates an improved landing page layout or fixes a frontend bug.
* **Action:**
  1. Margin compiles the frontend and captures 800x600 viewport snapshots.
  2. Margin runs `ptyktos_qa::visual::diff(...)` using the 3x3 Anti-Aliased edge filter against baseline snapshots.
  3. Margin runs `ptyktos_qa::dom::audit(...)` ensuring 100% WCAG 2.1 AAA compliance.
  4. If and only if all tests pass with 0 regressions, Margin deploys the release and publishes an entry on `changes-page`.

### 5. Driving Webfold (Autonomous Competitive Intelligence & Lead Acquisition)
* **Trigger:** Scheduled marketing cycle (hourly).
* **Action:**
  1. Margin uses Webfold to scrape high-volume developer platforms (Hacker News, Reddit r/webdev, GitHub Issues on Lingo.dev and LaunchDarkly).
  2. Webfold extracts clean markdown in 0.8ms, filtering for complaints regarding slow CI build times, expensive LaunchDarkly MAU bills, or Crowdin merge conflicts.
  3. Margin synthesizes competitive migration reports and generates personalized outreach emails or documentation comparison sheets.

### 6. Driving Sangsec (Sovereign Kernel Isolation)
* **Trigger:** Margin receives a customer webhook, compiles user-submitted code, or evaluates an external plugin.
* **Action:**
  1. Margin instantiates a `sangsec::agentsec::SandboxGuard` in **75 microseconds**.
  2. The Linux Landlock LSM locks the worker process to read/write only inside `/tmp/sandbox/<tenant_id>`.
  3. Access to SSH keys, cloud credentials, host environment variables, and unauthorized outbound sockets is blocked by the Linux kernel.

---

## 3. The P&L Decision Math

Every proposed autonomous action $a$ evaluated by Margin must satisfy the strict **Economic Viability Theorem**:

$$\text{LCB}_{0.95}(\Delta \text{Revenue}(a) - \Delta \text{Cost}(a)) > 0$$

Where:
* $\Delta \text{Cost}(a) = \text{TokenCost} + \text{ComputeCost} + \text{ArcGasFee}$
* $\Delta \text{Revenue}(a) = \text{USDC}_{\text{realized}} \times P(\text{Conversion})$
* $\text{LCB}_{0.95}$ is the lower 95% confidence bound calculated over historical conversion attribution data.

If this condition fails, Margin **refuses to spend treasury funds**, reports the refusal to the Mattermost console, and enters a research phase to identify higher-yield opportunities.
