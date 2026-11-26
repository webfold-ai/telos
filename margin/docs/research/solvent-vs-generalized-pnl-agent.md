# SOLVENT vs a Generalized Autonomous P&L Agent — algebraic model

> **Provenance:** fetched 2026-09-14 from Clay (CloudFront-signed URL, 96c67780.md, 35,383 bytes).
> **Status:** research input — defines the mathematical boundary between SOLVENT's unit-economic kernel and Margin's generalized tenant-level P&L agent.
> **Repo mapping:** the "proposed system" in this document = Margin. Invariant hierarchy (§Profit invariant hierarchy) and the EconomicAction protocol (§Recommended hybrid architecture) are normative for ARCHITECTURE.md.


## Direct answer

SOLVENT is best understood as a **single-product, prepaid, margin-gated fulfilment pipeline**. It receives an externally supplied research job and budget, estimates fulfilment cost, refuses low-margin work, collects Stripe payment, produces the brief, pays allowlisted vendors, and books job-level cash P&L. The project describes itself as a profitable, self-funding business and explicitly grounds that claim in pre-job margin gating and collect-before-fulfilment sequencing.[^1][^2][^3]

The proposed system is categorically broader: a **persistent, proactive, portfolio-optimizing economic agent operating a tenant’s business**. It observes the whole business, generates its own candidate interventions, allocates capital among revenue, cost, working-capital and treasury actions, executes through heterogeneous tools, measures incremental outcomes, and learns over time. In algebraic terms, SOLVENT answers a binary feasibility question for one given job; the proposed agent solves a constrained, partially observed, multi-period control problem.

## The core distinction

Let `business(agent)` mean the economic entity whose profit is being optimized.

```text
SOLVENT:
    business(agent) = the agent's own research-brief operation
    customer        = an external buyer
    decision        = accept or reject a supplied order

Proposed design:
    business(agent) = the connected MSP/SMB tenant
    customer        = one entity represented inside the tenant's economic graph
    decision        = which business intervention to discover, fund, execute and scale
```

That distinction changes almost everything. SOLVENT is a productized autonomous vendor; the proposed agent is delegated management infrastructure.

## SOLVENT system model

### Product boundary

SOLVENT sells one product: an on-demand research brief. Its public description says the client pays through Stripe, NVIDIA Nemotron fulfils the work, vendor spend is policy-screened, and the resulting revenue and expenses are posted to a treasury ledger.[^4][^2]

The effective business process is:

```text
inbound job
  -> validate
  -> estimate COGS
  -> quote at customer's stated budget
  -> accept or decline
  -> create Stripe checkout
  -> wait until paid
  -> produce research brief
  -> reconcile estimated and actual COGS
  -> deliver
  -> screen and pay vendors
  -> book job P&L
  -> issue receipt
```

This is a strong demonstration because the economic loop is visible, bounded and easily understood. It is also structurally narrow: demand, job definition and maximum willingness to pay arrive from outside the system.

### Pricing algebra

For job `j`, define:

```text
p_j  = customer-supplied budget in cents
T_j  = estimated Nemotron tokens
M_j  = estimated market-data calls
W_j  = estimated web-search calls
```

The code-level estimated fulfilment cost is:

```text
ĉ_j = round(30 T_j / 1000) + 120 M_j + 8 W_j + 40 + 5
```

The fixed coefficients represent, in cents, Nemotron inference, market-data requests, web searches, PDF rendering and email delivery. The quote price is not optimized:

```text
p_j = customer budget_j
```

Estimated gross profit and margin are:

```text
ĝ_j = p_j - ĉ_j
m̂_j = 100(p_j - ĉ_j) / p_j
```

With default policy, the acceptance indicator is:

```text
accept_j = 1 iff
    p_j >= 1500
    and p_j >= ĉ_j
    and m̂_j >= 35
```

Otherwise `accept_j = 0`. The repository describes this as structural profitability: unit cost is computed before quoting, and work below the margin floor never reaches Stripe.[^3]

### What is optimized

Strictly, SOLVENT does not solve an optimization problem. It evaluates a predicate:

```text
feasible(job_j) -> {accept, decline}
```

There is no search over prices, products, channels, suppliers, execution plans or alternative jobs. The customer’s budget becomes the price, the fulfilment recipe is substantially fixed, and the agent accepts every supplied job that passes the predicate.

A generous mathematical interpretation is:

```text
maximize    a_j ĝ_j
subject to  a_j in {0,1}
            a_j = 0 when any policy predicate fails
```

For one isolated job this produces the same result as the rule gate. Across several simultaneous jobs, however, it does not select the globally best portfolio; jobs are processed in arrival order.

### Cash and accounting

SOLVENT separates three ledger entry types:

```text
revenue > 0
expense > 0
capital > 0
```

Their signs are assigned by type. For ledger entries `e`, cash balance is:

```text
B = Σ revenue_e + Σ capital_e - Σ expense_e
```

Net profit excludes seed capital:

```text
Π = R - C
```

Net margin is:

```text
μ = 100(R - C) / R, when R > 0
```

This separation is important because bootstrap funds do not masquerade as trading revenue. The author’s demonstration reports seed capital separately from revenue, expense, profit and closing balance.[^2]

The accounting is nevertheless a compact cash ledger rather than a full business accounting model. It has no general journal with debit and credit legs, accounts receivable, accounts payable, accruals, inventory, depreciation, tax, entity consolidation, departmental dimensions or chart-of-accounts semantics.

### Unit economics

For completed jobs `J+` with positive revenue, SOLVENT computes arithmetic averages:

```text
average revenue = Σ R_j / |J+|
average cost    = Σ C_j / |J+|
average profit  = average revenue - average cost
contribution margin = 100(average profit / average revenue)
```

Actual job COGS is reconstructed from observed token usage, tool-call counts and fixed per-resource prices. Estimated versus actual cost drift is exposed, with a warning when actual cost exceeds estimate by more than 15%, but the original acceptance gate remains based on estimated cost.

### Runway algebra

From operating entries over observed wall-clock span `D`, SOLVENT computes:

```text
net operating cash = R - C
daily net cash      = (R - C) / D
spendable cash      = B - reserve
```

If daily net cash is nonnegative, status becomes cash-flow positive. If it is negative:

```text
runway days = max(0, (B - reserve) / -daily net cash)
```

The implementation refuses to project runway from less than one hour of operating history, which avoids treating a short demo burst as a meaningful daily burn rate.

### Forecast algebra

SOLVENT groups operating P&L by active calendar day. Given daily net observations `n_1 ... n_k`:

```text
mean daily net = mean(n)
daily volatility = sample standard deviation(n)
projected balance(H) = B + H mean(n)
uncertainty band(H)  = standard deviation(n) sqrt(H)
best(H)  = projected balance(H) + uncertainty band(H)
worst(H) = projected balance(H) - uncertainty band(H)
```

This is a transparent random-walk-style extrapolation, not a causal cash-flow forecast. It does not model scheduled invoices, payment terms, renewals, payroll, seasonality, pipeline conversion, customer churn or scenario-conditioned actions.

### Spend constraints

Let:

```text
s        = proposed vendor payment
S_24     = expenses posted in the preceding 24 hours
B        = current cash balance
R_min    = minimum reserve
s_max    = per-transaction cap
D_max    = rolling daily cap
V        = vendor allowlist
ĝ_j      = projected job profit
```

A vendor payment passes only if:

```text
vendor in V
and s <= s_max
and S_24 + s <= D_max
and B - s >= R_min
and ĝ_j > 0
```

The published design identifies the same control classes: vendor allowlisting, per-transaction limits, rolling spending limits, reserve protection and a no-negative-ROI rule. These controls run before the Stripe call, while optional Stripe Issuing cards can add a second cap at the payment instrument.[^2]

### Important limitation

“Cannot spend more than it earns” and “structurally incapable of working at a loss” are directionally correct descriptions of the intended demo, but they are stronger than the implemented algebra strictly proves. A positive **estimated** margin does not guarantee positive **realized** margin.[^1][^2]

The crucial distinction is:

```text
estimated profitability: p_j - ĉ_j > 0
realized profitability:  p_j - c_j > 0
```

where actual `c_j` can differ from estimate `ĉ_j`. The spend guard receives the originally projected job margin rather than continuously recomputing the residual realized margin after each resource payment. Therefore, if aggregate actual COGS drifted far enough while every individual payment remained allowlisted, under caps and above the treasury reserve, a job could theoretically finish with nonpositive realized P&L. Tool-call and token limits reduce that risk, but they are not an algebraic proof of realized profit.

### State machine

SOLVENT’s durable operational state is job-centric:

```text
pending_quote
  -> awaiting_payment
  -> paid_pending_fulfill
  -> in_progress
  -> completed
```

Failure paths produce a declined, failed or refunded outcome. Stages use idempotency keys, persisted state and resumable workers, so an interrupted checkout or fulfilment process can continue without intentionally repeating completed stages.

The central flow is sequential rather than deliberative. The LLM performs the research work and supports conversational tool calling, but profitability, payment acceptance and spend authorization are deterministic application code. That is a good design choice for financial invariants.

### Failure semantics

The practical failure policy is:

```text
validation failure -> decline
margin/policy failure before payment -> decline
payment absent -> remain pending
fulfilment or spend failure after payment -> refund
duplicate stage -> return cached result
worker interruption -> resume persisted job
```

This gives SOLVENT stronger transaction hygiene than many agent demos. However, “policy denied” generally terminates or refunds the fixed job; the system does not search for a cheaper model, alternative supplier, narrower scope or different execution plan.

### Agent and tool scope

The fulfilment agent has a small research capability set: web search, market data and summarization. The tool loop is bounded by maximum rounds and calls, which contains cost and runaway behavior.

Its conversational business tools expose treasury status, job lists, job status, quote preview and brief submission. This makes the surrounding agent operationally useful, but it still revolves around the fixed research-brief service rather than discovering arbitrary business actions.

### Memory model

SOLVENT uses three distinct persistence mechanisms:

- SQLite chat-session history, typically loading a short recent window.
- SQLite treasury, job, event and payment state.
- Workspace files such as `SOUL.md`, `BRAIN.md` and `AGENTS.md` for identity and operating context.

This is durable enough for conversational continuity and job recovery. It is not a temporal entity graph, causal action memory, business ontology, episodic consolidation pipeline or cross-system evidence graph.

### Interface and operations

The project includes CLI operation, an HTTP server, webhook handling, a worker, a hosted dashboard, server-sent events and Telegram integration. Stripe test-mode and live Nemotron are optional; the default mode is an offline deterministic simulation whose dollar figures are explicitly illustrative rather than production revenue.[^1][^2]

This matters for Tameion. The event requires genuine business usage and actual testnet-USDC flows; synthetic data alone does not count as traction. A straight SOLVENT port with renamed payment rails would therefore satisfy less of the Tameion thesis than the proposed tenant-level design.

## Proposed system model

### State space

At time `t`, define the tenant state as:

```text
x_t = (
    L_t,     ledger and account state
    B_t,     liquid balances by account/chain
    Q_t,     receivables and payables
    K_t,     contracts and commitments
    C_t,     customers, vendors and counterparties
    F_t,     forecasts and uncertainty
    E_t,     active experiments and attribution state
    M_t,     temporal memory and learned business model
    P_t,     policy and authorization versions
    Z_t      operational capacity and tool availability
)
```

The agent does not receive one predetermined job. It constructs an action set `A_t` from observed business state:

```text
A_t = generate_opportunities(x_t, research_t, memory_t)
```

Candidate actions may include collecting an invoice, changing payment timing, cancelling an unused licence, renegotiating a contract, changing prices, producing and distributing an offer, purchasing market data, deploying a feature, paying a contractor, or reallocating treasury.

### Action economics

For action `a`, define:

```text
C_a       = direct execution cost
O_a       = opportunity cost
ΔR_a      = incremental collected revenue
ΔS_a      = validated cost saving
ΔY_a      = realized treasury yield
ΔL_a      = expected losses, refunds and risk costs
ΔΠ_a      = ΔR_a + ΔS_a + ΔY_a - C_a - O_a - ΔL_a
τ_a       = time until useful evidence
q_a       = probability the action succeeds
u_a       = uncertainty distribution
```

Unlike SOLVENT, revenue is not necessarily known before execution. The key quantity is a distribution over incremental contribution profit:

```text
ΔΠ_a ~ D_a
```

The agent must distinguish:

```text
forecast profit  = model output before sufficient evidence
committed profit = signed revenue minus unavoidable committed cost
realized profit  = externally verified economic events
attributed profit = realized profit causally assigned to action a
```

No generated page, persona vote, lead, impression or pipeline value becomes realized profit merely because it is promising.

### Portfolio optimization

Let `z_a` be 1 when action `a` is selected. A basic risk-adjusted objective is:

```text
maximize over z:
    Σ_a z_a [E(ΔΠ_a) - λ CVaR_α(-ΔΠ_a) - κ τ_a - η CorrCost(a, portfolio)]
    + ν InformationValue(a)
```

Subject to:

```text
Σ_a z_a C_a <= available discretionary capital
B_t - protected reserve_t - Σ_a z_a committed cash_a >= 0
portfolio downside <= loss budget
vendor/channel/customer concentration <= configured limits
capacity usage <= Z_t
Cedar(a, x_t) = ALLOW
GoRules(a, x_t) = eligible
wallet_policy(a) = ALLOW
contract_policy(a) = ALLOW
attribution_plan(a) exists
stop_condition(a) exists
```

SOLVENT’s binary margin gate is a special case of this model with one action, known price, fixed fulfilment plan, no information value, no correlation and no portfolio choice.

### Profitability cannot be guaranteed

A stochastic external business cannot literally guarantee that every action realizes a profit. Customer behavior, search rankings, competitor responses, fraud, model error and delayed collection remain uncertain.

What can be guaranteed is:

```text
1. no action breaches the hard cash and authority envelope;
2. no production action launches without positive risk-adjusted economics;
3. maximum possible loss is bounded ex ante;
4. losing actions are stopped at predefined evidence thresholds;
5. realized outcomes are never relabelled;
6. cumulative risk of ruin remains below policy tolerance.
```

A defensible production gate is:

```text
LCB_(1-α)(ΔΠ_a) > 0
```

where `LCB` is a lower confidence or credible bound. This is materially stronger than checking only `E(ΔΠ_a) > 0`.

### Exploration problem

Requiring `LCB(ΔΠ_a) > 0` for every novel action creates a deadlock: the system can never gather the evidence needed to make the lower bound positive. The design therefore needs two capital envelopes.

```text
production envelope:
    LCB(ΔΠ_a) > 0

exploration envelope:
    E(ΔΠ_a) + InformationValue(a) > 0
    maximum_loss(a) <= experiment_cap
    total_exploration_loss <= bootstrap_exploration_budget
```

Exploration losses must be posted as losses, not hidden as “learning.” Successful evidence can promote an action class into the production envelope. This preserves honest P&L while allowing the agent to improve.

### Capital recursion

Let:

```text
K_0       = fixed bootstrap capital
Π_t^real  = cumulative realized attributable profit
ρ         = reinvestment fraction in [0,1]
X_t       = cumulative exploration losses
```

Then discretionary earned capital can be:

```text
earned_budget_t = max(0, ρ Π_t^real)
available_budget_t = remaining_bootstrap_t + earned_budget_t
```

A more conservative form first restores any drawdown:

```text
earned_budget_t = ρ max(0, Π_t^real - unrecovered_drawdown_t)
```

This is the generalized equivalent of SOLVENT’s collect-before-spend rule. It permits proactive investment without confusing initial capital with earned revenue.

### Solvency constraint

The protected reserve should be dynamic rather than a fixed cash constant:

```text
Reserve_t =
    known liabilities due within H
  + payroll and critical operating spend within H
  + forecast-error buffer
  + policy risk reserve
  + settlement/liquidity buffer
```

The hard constraint becomes:

```text
liquid_assets_t - committed_outflows_t - proposed_spend_t >= Reserve_t
```

SOLVENT uses a fixed reserve floor. The proposed agent uses a liability- and forecast-aware reserve, which is necessary when operating another business’s treasury.

### Attribution algebra

For revenue or marketing actions, total P&L movement is not equivalent to action impact. The system needs an incremental estimator.

For a randomized holdout:

```text
ATE_a = mean(Y_treatment) - mean(Y_control)
attributed profit_a = ATE_a * exposed population - incremental variable cost_a
```

For time-series interventions, the agent may use a synthetic control, Bayesian structural time series or matched pre/post estimator. Directly reconciled actions, such as cancelling a subscription or collecting a named invoice, can use deterministic document and payment evidence.

PostHog can provide product events, funnels, experiments and feature-flag exposure. Langfuse can separately trace model/tool activity, latency, token usage, cost and automated evaluations. Neither should be treated as the accounting ledger.[^5][^6][^7][^8]

### Memory and learning

The proposed memory system stores temporally valid facts, entities, source episodes, action hypotheses, forecasts, policy decisions, execution receipts and observed outcomes. Graphiti’s public model is relevant because it incrementally builds temporally aware graphs from structured and unstructured data while retaining source provenance.[^9][^10]

The important distinction is not merely “more memory.” It is **economically indexed memory**:

```text
memory key = (
    business entity,
    action class,
    context regime,
    forecast,
    observed outcome,
    attribution confidence,
    policy version
)
```

That allows the system to answer: “When this business previously tried a similar action under comparable conditions, what was predicted, what happened, and which belief should change?” SOLVENT’s recent-message memory cannot provide that form of longitudinal decision intelligence.

### Simulation role

MatrAIx provides persona-driven infrastructure for testing systems and products against diverse simulated users. In the proposed design, personas estimate failure modes, preference heterogeneity and likely responses before scarce capital is committed.[^11][^12]

They are not customers, conversions or revenue. Tameion explicitly rejects synthetic datasets as traction; a real business and real economic decisions must remain on the other side of the agent.

### Capability model

SOLVENT effectively knows a small, fixed fulfilment recipe. The proposed system represents each tool as an economically and operationally typed capability:

```text
Capability = (
    input schema,
    output schema,
    quote function,
    monetary cost,
    latency distribution,
    side effects,
    authority requirements,
    reversibility,
    verification method,
    compensation method,
    reliability history
)
```

The planner can therefore compare alternatives such as direct API versus browser automation, cheap model versus expensive model, generated video versus text campaign, or one data provider versus another. RightNow AI’s `auto` concept—compiling observed agent behavior into capability-confined WASM—is useful after a workflow has become stable and verified, not during initial discovery.[^13]

### Authorization model

SOLVENT’s application-layer rules are clear and testable, but remain local Python checks plus payment-provider controls. The proposed design separates:

```text
commercial eligibility -> GoRules ZEN
principal/action/resource authorization -> Cedar
constraint satisfiability -> SMT/optimizer
transaction signing limits -> Circle wallet policy
irreducible budget rules -> Arc smart contract
runtime isolation -> sandbox/workload identity
```

Cedar evaluates whether a principal may perform an action on a resource in context; its authorization semantics support explicit permits and forbids. ZEN is a Rust business-rules engine with bindings across common application languages. Circle Agent Wallets can impose spending limits and recipient controls, while Arc uses USDC for native gas and contract interaction.[^14][^15][^16][^17]

Full autonomy then means:

```text
if all independent policy layers allow:
    execute without asking
else:
    replan automatically
```

It does not mean placing policy inside the model prompt or giving the planner direct access to unrestricted signing keys.

### Audit model

SOLVENT’s receipt summarizes topic, status, earned amount, COGS, net P&L, margin, balance and job reference. The proposed receipt must preserve the entire decision proof:

```text
receipt(a) = hash(
    observed state,
    candidate alternatives,
    forecasts and uncertainty,
    selected action,
    objective contribution,
    policy versions and decisions,
    capability quote,
    signed authorization digest,
    execution request and result,
    external verification,
    accounting entries,
    attribution result,
    next decision
)
```

Anchoring receipt hashes or Merkle roots on Arc produces tamper-evident ordering without putting sensitive tenant data onchain. The evidence itself remains offchain under tenant access control.

## Side-by-side difference

| Dimension | SOLVENT | Proposed P&L agent |
|---|---|---|
| Economic identity | Agent’s own research-brief business | Delegated operator of a tenant business |
| Trigger | Inbound customer job | Continuous observation plus self-generated opportunities |
| Product scope | One research deliverable | Revenue, cost, AP/AR, treasury, vendor and growth actions |
| Primary decision | Accept or decline one supplied job | Select and sequence a constrained action portfolio |
| Price | Customer budget becomes price | Price can itself be a decision variable |
| Profit test | Estimated job margin threshold | Distributional incremental profit plus solvency and downside constraints |
| Revenue timing | Collected before fulfilment | May precede or follow investment; must be forecast and attributed |
| Accounting | Cash ledger with revenue, expense and capital | Double-entry operational ledger with cash/accrual and commitments |
| Forecasting | Historical daily mean and volatility | Driver-based cash-flow and scenario model conditioned on actions |
| Risk | Fixed caps, allowlist, reserve and projected ROI | CVaR/downside, concentration, dynamic reserve, action and portfolio limits |
| Planning | Fixed pipeline | Receding-horizon planning and re-optimization |
| Failure response | Decline, pending or refund | Replan, substitute, shrink, rollback, kill or compensate |
| Memory | Recent chat, SQLite state and workspace files | Temporal business graph plus causal action/outcome memory |
| Tools | Small bounded research set | Typed capability market across research, CRM, SEO, media, code and finance |
| Experimentation | Not central | Holdouts, staged rollouts, persona preflight and causal attribution |
| Observability | Events, logs and dashboard | Langfuse traces/evals plus PostHog experiments plus financial ledger |
| Authorization | Python guardrails and Stripe controls | Cedar, ZEN, SMT, signer/wallet policy and Arc contract |
| Payments | Stripe incoming payment and virtual-card vendor spend | Arc/USDC, x402, wallet transfers, contracts, CCTP/Gateway where justified |
| Multi-tenancy | Not the core model | Tenant-isolated state, policy, wallet, memory and audit graph |
| Learning | Limited job/session continuity | Update action priors from attributed business outcomes |
| Autonomy depth | Autonomous fulfilment of accepted orders | Autonomous economic management under delegated authority |
| Tameion fit | Useful precedent, but payment rail and default demo do not satisfy the whole event | Directly built around Arc, real business usage, agency and traction |

## Algebraic inclusion relation

SOLVENT can be represented as a restricted sub-policy inside the generalized design.

Let generalized action `a_j` be “accept and fulfil research brief `j`.” Set:

```text
candidate set A_t = {a_j}
ΔR_a = p_j
C_a = ĉ_j
uncertainty = 0 for gating purposes
attribution = direct payment-to-job reconciliation
portfolio capacity = one job at a time
price decision = fixed at customer budget
execution plan = fixed research pipeline
```

Then the proposed optimizer reduces to:

```text
select a_j iff p_j - ĉ_j > 0
and margin floor, reserve and authorization constraints pass
```

Therefore:

```text
SOLVENT ⊂ generalized autonomous P&L architecture
```

But the reverse is false. SOLVENT lacks the state, action-generation, causal attribution, multi-period optimization and authority model required to express the generalized system.

## What should be reused

The following SOLVENT concepts are worth retaining nearly unchanged:

- Separate bootstrap capital from revenue.
- Estimate economic cost before execution.
- Collect external payment references and reconcile them to jobs.
- Keep deterministic money rules outside the LLM.
- Use fixed transaction, rolling budget, allowlist and reserve controls.
- Make job/action stages idempotent and resumable.
- Refund or compensate after paid fulfilment failure.
- Reconcile estimated versus actual COGS.
- Expose unit economics and a simple operator dashboard.
- Provide an offline demo, but label all simulated economics honestly.

The project is a particularly useful proof that a small agent can close an earn–spend–book loop and make its economic state visible. It should be used as the **unit-economic kernel and demonstration pattern**, not as the whole architecture.[^2]

## What should be replaced

The following parts should not become foundational in the generalized agent:

- Customer budget as price.
- Fixed per-resource cost constants as the only costing method.
- Estimated job margin as a permanent authorization token.
- A three-kind cash ledger as the tenant accounting source of truth.
- Arrival-order processing instead of portfolio selection.
- Fixed reserve instead of liability-aware reserve.
- Application-layer policy as the final authority boundary.
- Recent-chat history as institutional memory.
- Tool output as sufficient evidence of success.
- Simple historical extrapolation as the primary forecast.
- “Job completed” as equivalent to “business outcome realized.”

## Recommended hybrid architecture

The clean integration is to extract a generalized `EconomicAction` protocol from SOLVENT’s job pipeline:

```text
EconomicAction
  quote()
  forecast_distribution()
  authorize()
  reserve_capital()
  execute()
  verify()
  reconcile()
  attribute()
  compensate()
  learn()
```

Then implement the original SOLVENT brief as the first adapter:

```text
ResearchBriefAction implements EconomicAction
```

Other adapters follow:

```text
CollectInvoiceAction
CancelSubscriptionAction
RenegotiateVendorAction
LaunchSEOExperimentAction
CreateAndDistributeVideoAction
ChangePriceAction
PayMilestoneAction
PurchaseX402DataAction
RebalanceTreasuryAction
```

This preserves the strongest part of SOLVENT—the economically explicit vertical slice—while avoiding a fork that remains trapped in a single product workflow.

## Profit invariant hierarchy

The proposed system should use four different invariants rather than one ambiguous “must be profitable” claim.

### Transaction invariant

```text
No payment exceeds action, category, tenant, rolling, wallet or contract limits.
```

### Solvency invariant

```text
Post-action liquid assets >= protected reserve + committed liabilities.
```

### Ex-ante production invariant

```text
LCB_(1-α)(incremental contribution profit) > 0.
```

### Ex-post truth invariant

```text
claimed realized profit <= externally verified and reconciled attributable profit.
```

SOLVENT implements a useful approximation of the first two and an expectation-based form of the third. The proposed design adds distributional risk, causal attribution and an explicit truth boundary around reported profit.

## Most important implementation warning

Do not build the generalized design as “SOLVENT plus twenty tools.” That would preserve SOLVENT’s linear control structure while merely increasing the attack surface and token bill.

The architectural inversion must be:

```text
Wrong:
    inbound task -> choose tools -> complete task -> report P&L

Correct:
    business state -> generate economic actions -> optimize portfolio
    -> authorize -> execute -> verify -> attribute -> update P&L and beliefs
```

OpenResearch, the custom crawler, MatrAIx, OpenSEO, CRM, computer use, video-use, Remotion, Lean, Langfuse, PostHog and Evidence are capabilities around this kernel. OpenResearch can parallelize evidence-gathering agents; Evidence can render version-controlled SQL-and-Markdown data products. Neither replaces the economic controller.[^18][^19][^20][^21]

## Tameion positioning

Tameion judges agency and traction at 30% each, Circle tool use and innovation at 20% each. It requires a public repository and short recorded demo, encourages a live product, and expects a real business to be using the system with testnet-USDC payments genuinely flowing.

SOLVENT’s strongest inherited demonstration is the closed money loop. The proposed submission should show a more advanced loop:

```text
observe real tenant P&L
-> discover a profit opportunity
-> compare alternatives
-> purchase one justified input over x402
-> execute without confirmation inside policy
-> move testnet USDC on Arc
-> verify the external result
-> attribute the economic effect
-> scale, modify or kill autonomously
-> publish a replayable receipt
```

That is not merely a better SOLVENT. It changes the agent from **a business that protects its own gross margin** into **a bounded economic actor that improves another business’s operating system**.

---

## References

1. [ianalloway/solvent-agent: An AI agent ...](https://github.com/ianalloway/solvent-agent) - An AI agent that runs as a profitable, self-funding business. It sells research briefs. It collects ...

2. [I Gave an AI Agent a Stripe Key and Walked Away. Here's What It ...](https://allowayai.substack.com/p/i-gave-an-ai-agent-a-stripe-key-and) - Triggers NVIDIA Llama-3.1-Nemotron-Ultra to automatically write the project brief. 4. Guardrails & V...

3. [solvent-agent/README.md at main](https://github.com/ianalloway/solvent-agent/blob/main/README.md) - Key design choices: Structural profitability — pricing.py computes unit cost before quoting. If marg...

4. [ARCHITECTURE.md - ianalloway/solvent-agent](https://github.com/ianalloway/solvent-agent/blob/main/ARCHITECTURE.md) - SOLVENT is an AI agent that operates as a profitable, self-funding business. It sells research brief...

5. [LLM Observability & Application Tracing (Open Source)](https://langfuse.com/docs/observability/overview) - Open source application tracing and observability for LLM apps. Capture traces, monitor latency, tra...

6. [Evaluation of LLM Applications - Langfuse](https://langfuse.com/docs/evaluation/overview) - With Langfuse you can capture all your LLM evaluations in one place. You can combine a variety of di...

7. [Product analytics - Docs - PostHog](https://posthog.com/docs/product-analytics) - Product analytics answers what people actually do in your product. Build trends, funnels, retention,...

8. [Feature flags - Docs](https://posthog.com/docs/feature-flags) - Feature flags let you ship code without shipping the feature. Wrap a change in a flag, roll it out t...

9. [GitHub - getzep/graphiti: Build Real-Time Knowledge Graphs for AI Agents](https://github.com/getzep/graphiti/tree/main) - Build Real-Time Knowledge Graphs for AI Agents. Contribute to getzep/graphiti development by creatin...

10. [What Is a Temporal Knowledge Graph? Definition - Zep](https://www.getzep.com/ai-agents/temporal-knowledge-graph/) - A temporal knowledge graph records when each fact was true and where it came from. Standard vs tempo...

11. [MatrAIx-ai/MatrAIx-Persona-8B: Simulate Before Reality. - GitHub](https://github.com/MatrAIx-ai/MatrAIx-Persona-8B) - Simulate Before Reality. . Contribute to MatrAIx-ai/MatrAIx-Persona-8B development by creating an ac...

12. [MatrAIx Handbook](https://matraix-ai.github.io/MatrAIx-Persona-8B/) - Documentation for MatrAIx — a population-scale, persona-driven infrastructure for evaluating AI syst...

13. [GitHub - RightNow-AI/auto: the agi compiler: records llm ...](https://github.com/RightNow-AI/auto) - Built by RightNow AI. Auto compiles recorded LLM-agent behavior into verified, capability-confined w...

14. [Agent wallets - Circle Docs](https://developers.circle.com/agent-stack/agent-wallets) - your agent autonomously hold, spend, trade, and earn USDC. Set USDC spending limits for outbound tra...

15. [Build and deploy with Arc Foundry - Arc Docs](https://docs.arc.network/arc/tutorials/deploy-on-arc) - Arc uses USDC as its native gas token—transaction fees are paid in USDC instead of a separate crypto...

16. [gorules/zen: Open-source Business Rules Engine ...](https://github.com/gorules/zen) - ZEN Engine is a cross-platform, open-source Business Rules Engine (BRE) written in Rust, with native...

17. [Authorization | Cedar Policy Language Reference Guide](https://docs.cedarpolicy.com/auth/authorization.html) - How Cedar authorization works

18. [GitHub - alphaXiv/OpenResearch: Run parallel research agents with any model](https://github.com/alphaXiv/OpenResearch) - Run parallel research agents with any model. Contribute to alphaXiv/OpenResearch development by crea...

19. [alphaXiv/openresearch-cli: Run parallel research agents ...](https://github.com/alphaXiv/openresearch-cli) - Run parallel research agents with any model. Contribute to alphaXiv/openresearch-cli development by ...

20. [GitHub - evidence-dev/evidence: Business intelligence as code](https://github.com/evidence-dev/evidence) - Evidence is an open-source, code-based alternative to drag-and-drop business intelligence tools. Cre...

21. [Evidence - Business Intelligence as Code](https://evidence.dev/) - Evidence is an open source, code-based alternative to drag-and-drop BI tools. Build polished data pr...

