# Legal & Compliance Risk Model — Margin (AU / EU / US)

> **Provenance:** written 2026-09-14 against the system definition in `docs/research/solvent-vs-generalized-pnl-agent.md` (Margin = generalized tenant-level P&L agent: Cedar/ZEN/Circle/Arc, autonomous economic actions on a tenant's business).
> **Status:** engineering-grade risk model by the build agent. **Not legal advice.** Every blocker-grade item below must go through qualified counsel in each jurisdiction before production money moves.
> **Scope:** deploying/operating Margin for business tenants (MSP/SMB), including TWN self-dogfood, across Australia, the EU, and the US.

---

## 1. What triggers law (system characterization)

From the algebraic model, the properties that create legal exposure are:

| # | System property | Legal trigger |
|---|---|---|
| P1 | Agent executes payments in tenant money (USDC on Arc, x402, wallet transfers) | Money transmission / payment services / VASP regimes |
| P2 | Agent (or its infra) may hold or control wallet keys for tenant funds | Custody — the single biggest amplifier in all three regions |
| P3 | Agent acts on delegated authority without per-action human confirmation | Agency law, delegation validity, "autonomous conduct" liability |
| P4 | Agent reads the tenant's *entire* business graph: customers, invoices, contracts | Data protection at processor depth; breach chains |
| P5 | Agent runs attribution experiments and per-customer actions (pricing, outreach) | Profiling, automated decision-making, marketing/advertising law |
| P6 | Agent generates and distributes outbound content (offers, campaigns) | Consumer protection, spam, AI transparency duties |
| P7 | Agent publishes receipts with hashes on-chain | Mostly benign; personal-data-on-chain must be structurally impossible |
| P8 | Agent learns/rebalances treasury, changes prices | Financial-advice boundary; pricing fairness |

The hackathon posture (testnet USDC, own-business dogfood) neutralizes P1/P2 today and shrinks P4–P6 to internal-data processing. **The model below rates the production posture.**

---

## 2. The four structural questions (these dominate everything else)

### Q1 — Custody: who controls the keys when the agent spends?
- **EU:** providing custody and execution of crypto transfers for others = crypto-asset service (MiCA Title V) → CASP authorization, capital, prudential, conduct. Live and fully enforced since 2026.
- **US:** agent-controlled movement of third-party value = potential money transmission (state MTLs; FinCEN CVC guidance; 18 U.S.C. §1960 unlicensed transmission).
- **AU:** exchanging USDC↔AUD = DCE registration under AML/CTF; a purchased/payment facility holding tenant value engages PSO Act analysis; managing others' money can stray into AFSL territory.

**Position:** Margin must be architected so the answer is *always "the tenant"* — tenant-owned wallets, Circle Agent Wallet policies bound to the tenant's own mandates, agent as authorized initiator, never an intermediary taking possession. If Margin ever takes possession even transiently (collecting payments into Margin-controlled addresses before sweep), Q1 becomes a licensing blocker in all three regions. The `transaction signing limits → Circle wallet policy` layer in the research doc is the load-bearing mitigation.

### Q2 — Delegation: is the agent's authority to act legally valid?
- All three regions accept automated contract formation (E-TA/eIDAS/E-SIGN; UCC) **provided a legal person is identifiable as principal** — the tenant, never the AI (no legal personality anywhere relevant).
- The delegation instrument (the Cedar policy + mandate) functions as the authority record. EU PSD2 Art 3(b)-style "agent of the payer with explicit consent" is the carve-out that keeps payment execution *by* an agent outside payment-services licensing; preserving that exclusion is a design constraint, not a lawyer's afterthought.
- **Position:** every autonomous action needs an auditable chain: tenant mandate → policy version → action → receipt. We already emit this; make the mandate itself a versioned, signed artifact.

### Q3 — Profiling & automated decisions about individuals
- Per-customer pricing, payment-chasing intensity, and attribution holdouts targeting natural persons (sole traders especially) = profiling.
- **EU:** GDPR Art 22 (automated decisions with legal/similarly significant effects — individualized pricing qualifies), Art 35 DPIA (mandatory: systematic monitoring + profiling), AI Act Art 50 transparency for AI-human interaction (in application since Aug 2026). Margin is a **processor** to the tenant's controller — DPAs, SCCs for any US model/API egress.
- **US:** state ADMT regimes (CCPA/CPRA profiling + ADMT rules with phased compliance; Colorado AI Act for consequential decisions, effective mid-2026 as amended); FTC §5 unfairness/deception for manipulative autonomy.
- **AU:** Privacy Act APPs — collection notice coverage, use consistency, overseas disclosure (APP 8) for US-hosted LLMs; 2024 tranche-1 reforms (statutory privacy tort) raise the cost of sloppy handling.
- **Position:** attribution holdouts on identified individuals need a consent/opt-out path and disclosure in the tenant's privacy notice; individualized pricing actions should default to segments, not persons, until counsel clears person-level pricing in each region.

### Q4 — Autonomous outbound conduct (the agent's "voice")
- Agent-generated offers/campaigns land on real recipients: **AU** ACL s18 misleading conduct + Spam Act 2003 (consent, sender ID); **EU** UCPD + ePrivacy/opt-in + AI Act Art 50 "you are interacting with AI" disclosure; **US** FTC Act §5 + CAN-SPAM + TCPA (if any autodialed/AI-voice contact — avoid entirely).
- **Position:** every outbound capability carries a mandatory disclosure template + jurisdiction-gated suppression list. This is a capability-layer schema field, not a policy afterthought.

---

## 3. Risk matrix (severity × domain)

Severity: **B** = blocker (licensing/prohibition-grade), **H** = high (material fines/liability), **M** = medium (compliance cost/condition), **L** = low.

| Domain | AU | EU | US | Driver |
|---|---|---|---|---|
| Money transmission / payment services | M→H if custody | **B** if custody; M if pure tenant-agent | **H** if custody/transmission | P1,P2 |
| Crypto custody (CASP/e-money) | M | **B** if keys controlled | H (state MTL/BitLicense) | P2 |
| AML/CTF & sanctions | M (DCE reg. if exchange) | H (AMLD6 transfer-of-funds) | **H** (FinCEN + OFAC strict liability) | P1 |
| Privacy / profiling / ADM | M (APPs, reforms) | **H** (GDPR 22/35, DPA/SCC) | M→H (state ADMT) | P4,P5 |
| AI-specific regulation | L (voluntary std for now; guardrails proposed) | M (AI Act — transparency, not Annex III by default) | M (state AI acts, FTC) | P5,P6 |
| Consumer protection / advertising | H (ACL s18, Spam Act) | H (UCPD, ePrivacy) | H (FTC, CAN-SPAM/TCPA) | P6 |
| Financial-advice boundary (treasury actions) | H (AFSL personal advice) | M (MiFID boundary) | H (Advisers Act) | P8 |
| Agency / e-contracting validity | M | M | M | P3 |
| Tax / accounting integrity | M | M | M | receipts help |
| Liability for autonomous harm | M | H (new PLD covers software) | M→H (negligence/§5) | P3,P8 |

**Reading:** with custody avoided and tenant-owned wallets, there is no automatic blocker in any region; the residual H-grade items are sanctions screening (US/OFAC strict liability), GDPR ADM/profiling, and outbound-conduct law. Without custody avoidance, EU is a licensing wall (MiCA CASP) and the US is a 50-state patchwork.

---

## 4. Jurisdiction notes

### Australia
- **AUSTRAC:** registration as DCE if exchanging digital currency for money (USDC↔AUD either direction). Payment-only flows in USDC are lower risk; exchange triggers registration + AML/CTF program.
- **ASIC:** an agent that *selects treasury allocations* for a tenant can wander into financial product advice (Corporations Act s766B) or AFSL territory; constrain to payment execution + bill payment, not investment selection. Info Sheet 225 framing applies.
- **ACL:** s18 misleading/deceptive conduct attributed to the tenant (and possibly TWN as involved person) for agent-generated claims. Unfair contract terms regime (penalties raised sharply) applies to agent-drafted terms.
- **Privacy:** APPs apply if tenant turnover > $3M; APP 8 accountability for US model APIs; notifiable data breaches for the business graph.
- **AI policy:** no binding horizontal AI law; Voluntary AI Safety Standard alignment is cheap signal; mandatory guardrails for high-risk AI remain proposal-stage — monitor.

### EU (heaviest regime for this system)
- **MiCA:** custody/executing transfers for others = CASP. Avoid by never controlling tenant keys. USDC is an e-money token; *using* it is not a regulated activity — *servicing* it for others is.
- **GDPR:** Margin = processor. Required: DPAs with every tenant, SCCs/adequacy for US model egress, DPIA before profiling go-live, Art 22 safeguards for person-level decisions, records of processing. Attribution holdouts = profiling of individuals.
- **AI Act (Reg 2024/1689):** default classification = limited-risk transparency (Art 50: disclose AI interaction, label synthetic content), *not* Annex III high-risk — unless the agent is deployed by/for credit institutions or evaluates creditworthiness of natural persons for essential services, which we must not silently drift into (invoice-chasing intensity ≠ creditworthiness assessment; keep it that way). GPAI obligations sit with model providers; deployer duties (human oversight, logs, information) apply to tenants with Margin tooling for them.
- **PSD2 → PSD3/PSR (in legislative flux):** preserve the payer's-agent exclusion; avoid becoming an intermediary in the payment chain.
- **New Product Liability Directive:** software explicitly in scope — Margin the product can be "defective" and TWN liable for damage; the invariant hierarchy (bounded loss, stop conditions) is also a liability-defense architecture. Document it that way.
- **UCPD/ePrivacy:** opt-in marketing, no dark-pattern autonomy.

### US
- **Money transmission:** state MTL patchwork + federal §1960. Custody-free, tenant-mandated initiation is the mitigation; Circle-partner wallet structures shift the licensing burden onto regulated entities.
- **OFAC:** strict liability for dealing with sanctioned counterparties — agent-executed vendor payments **must** screen at the capability layer, pre-signing, with the screening evidence in the receipt. Non-negotiable before any mainnet use.
- **FinCEN:** CVC guidance — brokering/exchanging/transmitting; same custody analysis.
- **Advisers Act:** treasury "rebalancing" that selects investments for others risks investment-advice characterization; business-payment execution does not. Keep portfolio optimization over *business actions*, not *securities selection*.
- **FTC:** §5 unfairness/deception; algorithmic disgorgement precedent means training-data and autonomy representations must be accurate.
- **State law:** CCPA/CPRA ADMT (phased), Colorado AI Act (consequential-decision duties, effective 2026 as amended), Utah AI disclosures, NYDFS BitLicense if NY-nexus custody. Multi-state tenants → configure per-tenant jurisdiction profiles.
- **TCPA:** avoid autonomous voice/SMS entirely at first.

---

## 5. Design mitigations → component mapping

| Legal requirement | Margin component (exists / backlog) |
|---|---|
| No custody, tenant-owned wallets | Circle wallet policy layer (design) — **verify key control in code review** |
| Auditable delegation chain | Cedar policy versions + signed mandates (**backlog: mandate schema**) |
| Sanctions screening pre-payment | **Backlog: screening capability, receipt field `sanctions_check`** — P0 before mainnet |
| AI-interaction transparency | Outbound comms template (**backlog: disclosure strings, jurisdiction gate**) |
| Profiling safeguards | Attribution holdout config (**backlog: consent/opt-out registry, segment-default pricing**) |
| Human oversight / kill switch | `margin-supervisord emergency-stop` + Cedar default-deny (exists) |
| Record-keeping / auditability | Append-only receipts + hash anchoring (exists) |
| Data protection stack | Tenant isolation (design) — **backlog: DPA template, SCC map, DPIA template** |
| Liability bounding | Invariant hierarchy: hard envelope, bounded max loss, stop conditions (exists as tests) |

---

## 6. Posture

- **Now (hackathon, testnet, TWN self-dogfood):** exposure is minimal. Testnet USDC is not value; dogfood data is our own. Ship it.
- **First external tenant (any region):** DPA + mandate + jurisdiction profile required before connection. No exceptions.
- **Mainnet money movement:** gated on counsel sign-off for the tenant's jurisdiction + sanctions screening live + custody audit proving tenant key control.

## 7. Open questions for counsel

1. Does Circle Agent Wallet policy-based execution satisfy "no custody by Margin" in each region, given Margin authors the policy? (Key-control attribution is the whole game.)
2. AU: is USDC-denominated collection and vendor payment *without* fiat exchange fully outside DCE designation?
3. EU: does per-customer payment-chasing intensity constitute Art 22 "similarly significant" effect in practice?
4. US: state-by-state MTL posture for a custody-free authorized-initiator model — is the "agent of the payer" analogy accepted by state regulators or only FinCEN?
5. All: liability allocation TWN ↔ tenant for autonomous-action damage — contract template needed.
