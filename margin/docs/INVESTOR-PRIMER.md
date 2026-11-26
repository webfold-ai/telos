# Margin: investor and technical-founder primer

This is the current source for explaining Margin to a buyer, investor or hackathon judge. It follows the Webfold brief: lead with a real problem, state the product and its buyer, then give the bounded proof and its limits. A design target is not a shipped capability. A testnet transfer is not customer revenue.

## The 30-second pitch

> A technical group can sell services, build software and host customer workloads, but the orders, delivery costs, usage, invoices and cash often sit in different systems. Margin connects each unit of work to the money it earns and costs, then gives an agent a bounded budget to act on that economics and record the verified result. We are building it first for our own back office across TWN Systems, Ptyktos and Tasmanian Cloud.

## The problem

The group operates in three related but distinct ways: TWN Systems delivers technology services; Ptyktos builds software products; Tasmanian Cloud is building local hosting. A service job, a software licence and a hosted workload have different cost drivers. In each case, the price, delivery or provisioning, people and infrastructure costs, invoice and collected cash must connect before the business can know its contribution profit.

For service work, that means linking scope, time, work classification and billing. For software, it means understanding the engineering, distribution and support cost of a product order. For hosting, it means connecting provisioned capacity and usage to infrastructure cost, support and billed service. These are operating problems in our businesses, not claimed Margin outcomes.

## The product

Margin is an autonomous operator for a technical business. It reads operational records, reconciles revenue and cost, identifies a bounded action, applies economic and access policy before execution, checks the external result and settles the books. The product's unit of value is a verified business action with a traceable economic result.

The first workflow is an own-back-office order-to-cash and cost-to-serve reconciliation:

```text
customer order or work item + agreed price + delivery/provisioning
    + operating cost + invoice/payment
    → reconcile the unit economics
    → surface missing cost, unbilled work or an overrun with evidence
    → select one authorized corrective action
    → verify the change and its financial effect
```

Start with one business line and a read-only reconciliation. Expand to an action only when the source records, authority, policy and cost ceiling are clear. Changes to customer work, product entitlements, hosted infrastructure, invoices, messages or payments each need their own capability boundary and external verification.

## Why this team is working on it

Clay Townsend is building from Tasmania while working full time in managed services. That experience informs Margin's view of service operations and unit economics; it is background, not the identity of the customer or pilot.

Margin is built within TWN Group:

- **TWN Systems** helps organisations get their technology work moving when business systems fail or slow them down.
- **Ptyktos** builds software that makes information from websites, documents and video easier to find and use. Webfold is one of its products.
- **Tasmanian Cloud** is an Australian-owned, Launceston-based hosting business building local virtual servers and S3-compatible storage with local support.

The named collaborators across Ptyktos research and engineering include Clay Townsend, Liam Lloyd and Lucas Rose-Winters. The published author line documents this shared work; it does not mean each person built every Margin component. Supervised software agents also take part in the build workflow and are distinct from human collaborators.

## How Margin prices work before doing it

The current planner takes a nominal cost estimate and multiplies it by a configured overrun factor to produce a worst-case cost. It then checks the action against the available budget, a protected reserve and a positive lower-bound return calculation. These are concrete controls in the current Rust planner.

The current calculation is a rule, not a calibrated probability model. The code reviewed does not yet compare every executor-reported actual cost against the authorized worst-case ceiling before posting it. That check belongs at the execution boundary, backed by wallet or contract limits where money moves. Until that control and cost-calibration evidence are in place, describe estimation as a design with partial implementation—not a guarantee that no job can overrun.

If the estimate is wrong, the product should stop additional paid work at the authorized limit, preserve the result and evidence, reconcile the actual cost, then shrink or replan the remaining work under a new quote. It must not borrow from another job's envelope or silently increase the ceiling.

## Budgets for sub-agents

The intended operating model assigns each sub-agent a task envelope and treats its work as a cost center. A child should receive only the wallet authority and amount its task requires. When the allocation is exhausted, it stops paid work, records a checkpoint and returns control for a new decision. It may still do explicitly permitted no-cost analysis or settlement work.

The current code has tenant-level bootstrap and earned-budget fields. It does not yet implement a separate wallet or ledger account for each sub-agent. Per-agent wallets and budget exhaustion behavior are design requirements, not shipped Margin features.

## Why settle work as it completes

Immediate posting gives the operator a current view of realized cash and cost, with forecasts and commitments clearly marked. It can show whether a recovery action paid for itself before another round of spend is authorized. It also creates a trace from the original business event to the decision, execution, verification and accounting entry. The current repo contains ledger and receipt components; it does not establish continuous production settlement from a live business.

## First user and first process

The first customer is the group's own back office. Begin with one operating line and reconcile its orders or work items from agreed price through delivery or provisioning, actual operating cost, invoice and payment. The initial workflow reports missing cost, unbilled work, underpriced delivery or overrun candidates with their source evidence. It is read-only until the business accepts the baseline and grants an explicit action capability.

The Tameion plan calls for a real operating workflow. The repo's reconciliation artifacts include seeded or simulated data, while checked-in dogfood documents have described conflicting candidate demos. Until one of our own business lines, its external action and attributable result are evidenced together, Margin has no verified profit result to report. A proposed Glossa licence transaction must not be described as completed traction.

## Evidence and implementation boundary

| Claim | What the repo supports | How to say it |
|---|---|---|
| Own-business operating context | TWN Systems, Ptyktos and Tasmanian Cloud have different work and cost models. | “This is the operating context behind our first workflow.” Do not present the design as a measured Margin outcome. |
| Economic gate | The planner computes worst-case cost using an overrun factor and checks reserve, budget and positive lower-bound profit. | “The prototype contains pre-execution economic checks.” |
| Ledger and receipts | Rust ledger and control-plane components record decimal-safe economic events and decision receipts. | “Core accounting and receipt components are implemented in the repo.” Do not imply live books or Arc anchoring for every receipt. |
| Arc/Circle | The project includes testnet settlement work. | Name a testnet transaction only with its receipt; never call test funds customer revenue. |
| Real operating results | No verified own-business reconciliation and attributable result are established by the current public-facing artifacts. | Do not claim customer revenue, savings or production impact. |
| Sub-agent funds | Design material specifies per-agent cost centers; code has tenant-level bootstrap and earned budgets. | “Per-agent wallets and budgets are planned.” |

The proof sequence is: approved operating records → frozen baseline → bounded action → external verification → reconciled ledger result → attributable change. Until each link is present, describe the capability or plan, not the business outcome.

## Interview answers

### 1. Tell us a bit about yourself: where you're building from, your background and the business you run.

“I’m Clay Townsend. I’m building from Tasmania while working full time in managed services. I’m also building within TWN Group with Liam Lloyd and Lucas Rose-Winters. We run three distinct businesses: TWN Systems helps organisations resolve technology problems; Ptyktos builds software that makes information easier to use; Tasmanian Cloud is building local hosting here in Tasmania.

“Margin is the operator we’re building for those businesses. It connects each order or unit of work to delivery, cost, invoice and cash, then gives an agent a bounded way to act on the economics.”

### 2. How and when did Webfold start?

“Webfold grew out of our Ptyktos/Fold work on making web information usable by software. Its standalone repository began on 12 September 2026, when we extracted it from the wider Fold work; that is the date of the current repository, not necessarily the first day we had the idea. The product addresses a practical need: teams should not each have to build their own browser and cleanup pipeline just to use web information.”

### 3. Why was scraping interesting when there are many tools already?

“The interesting problem is not collecting URLs. It is getting dependable, useful information out of sources that are noisy, inconsistent and often built for people rather than software. The value comes when a business or agent can use the extracted information without manually copying and cleaning it. That connects to a broader Ptyktos theme: remove the preparation work that keeps useful information trapped in websites, documents and video.”

### 4. Who were Webfold’s first users, what did they teach you, and how often have you talked to users?

"The evidence I can stand behind today is internal use and public fixture-based evaluation, not a named cohort of paying Webfold customers. Those first users were the people using our own software and engineering workflows; they taught us that speed alone is insufficient, because extraction quality and unwanted text leakage matter just as much. I haven't kept a formal interview count or cadence, so I won't invent one: user contact has been through ongoing internal use and direct feedback, alongside fixture testing, rather than a structured customer-research programme. Margin is different: its first user is our own back office across technology services, software and hosting. We can exercise that problem directly, then decide which part is useful to sell to other operators. I stay close to service operations through my full-time work in managed services."

### 5. You say Webfold is 46× faster than Firecrawl. Where does the speed come from?

“I would not lead with 46×. Our current investor brief supports a narrower comparison: on 54 Firecrawl HTML-extractor fixtures, Webfold's conversion median was 14.0 microseconds versus 70.5 for the extractor, about 5× faster on that component test. Quality on that fixture set was 0.955 versus 1.000, so speed comes with a known extraction-quality gap. The main design difference is a single-pass Rust scanner that works directly over HTML bytes instead of building a DOM. Multi-page template folding can remove repeated site furniture, but we have not measured it as a speedup. Raw WARC throughput is a different workload and configuration; I would not divide unrelated pages-per-second figures and call it a full-service comparison.

“Margin is a separate product. It may use Webfold for a research task, but Webfold's benchmark is not evidence of Margin's business outcome.”

### 6. What does “design an agent that is a business, not a tool that needs one” mean in practice?

“A tool completes a call and hands the operating problem back to a person. A business has to find valuable work, price it, deliver it, collect or verify the result, account for the costs and decide what to do next. Margin is meant to own that closed loop inside a bounded business. In our group, that means linking a service job, software order or hosted workload to its costs and receipts, then taking an authorized action and measuring the result—not just showing another dashboard.”

### 7. Each job is priced and margin-gated first. How can it price work it has not done, and what if the estimate is wrong?

“It starts with a quote based on observed inputs, known delivery costs and an explicit overrun allowance. In the current code, the planner multiplies nominal cost by an overrun factor, checks the available budget and reserve, and requires a positive lower-bound return. That is an initial rule, not a calibrated forecasting model. We still need to compare actual spend against the authorized ceiling at the execution boundary. If the estimate is wrong, Margin should stop at the cap, reconcile what it actually spent, and replan the remaining scope under a fresh decision.”

### 8. What does a sub-agent do when its budget runs out mid-task?

“The design is that the child agent cannot reach beyond its assigned task envelope. It stops paid work, writes a checkpoint, reports the result and leaves the parent operator to re-scope or stop. The parent must not quietly top it up from another task's budget. Today we have tenant-level bootstrap and earned budget in code; independent sub-agent wallets are still part of the design, not an implemented feature.”

### 9. What changes when each unit of work settles as soon as it completes?

“The operator can see realized cost and cash while decisions are still being made. It can stop an action that is losing money or authorize the next action using the result, instead of waiting until month-end to reconstruct what happened. That only works if forecasts, commitments and realized entries stay separate and each entry links back to verified work. Margin has ledger and receipt components; a continuous live-business settlement loop is still the target we need to prove.”

### 10. The first customer is your own back office. What process are you handing over, and are you solo or with a team?

“The first process is our own order-to-cash and cost-to-serve reconciliation. We take one product or service line, connect its order and agreed price to delivery or provisioning, operating cost, invoice and payment, then flag missing cost, unbilled work or an overrun. We start read-only and show the source evidence. The first customer is our own back office across TWN Systems, Ptyktos and Tasmanian Cloud.

“I’m building with Liam Lloyd and Lucas Rose-Winters across our research and engineering work. We also use supervised software agents in the build process. I keep the human collaborators and the software agents distinct.”

### 11. Any advice for builders listening?

“Start from work people already do and understand what it costs when it goes wrong. Talk to the people responsible for that work, pick one narrow outcome, and instrument it before adding autonomy. Then make the agent earn more authority through verified results. A real closed loop on one painful task is a better foundation than a demo with twenty integrations and no accountable outcome.”

## Related businesses

- [TWN Systems](https://twn.systems/) — technology services for organisations whose business systems interrupt work.
- [Ptyktos](https://github.com/Ptyktos) — software that helps people and AI use information from websites, documents and video.
- [Tasmanian Cloud](https://tasmanian.cloud/) — local Tasmanian hosting, currently in private beta.

## Sources and implementation notes

- `docs/tameion-build-brief.md` — product and engineering target.
- `docs/plan/definition-of-success.md` — Tameion proof gates; check its date before quoting status.
- `docs/DOGFOOD_PLAN.md` — internal first-customer workflow plan.
- `docs/DOGFOOD_REAL_BUSINESS_PLAN.md` — first workflow and proof requirements; former $499 example retained only as a retired, unsupported proposal.
- `services/planner/src/lib.rs` — cost-overrun estimate, reserve and positive-return checks.
- `crates/adapters/src/treasury.rs` — tenant-level bootstrap and earned budget fields.
- `apps/control-plane/src/plane.rs` — execution, ledger and receipt path; Telos receipt persistence is best effort.
- Webfold benchmark boundaries: [Webfold investor primer](https://github.com/Ptyktos/web-agents-marketing/blob/main/docs/INVESTOR-PRIMER-WEBFOLD.md).
